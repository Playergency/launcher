//! Directional focus for pad navigation: a [`Layer`] is a grid of focusable items (rows of
//! different lengths allowed), a [`FocusStack`] holds the screen's layer at the bottom and one
//! layer per open modal above it. There is always exactly one focused item: a layer cannot be
//! empty, and the root layer can never be popped.
//!
//! The model is index-only (rows and columns, no pixels), so it behaves the same at the Deck's
//! 614.4×384 logical px as on a 4K TV; drawing the focus is the renderer's job.
//!
//! Two rules for whoever builds a layer and draws it:
//!
//! - **Ids are unique within a layer.** Focus is found by id, so a second item with the same
//!   id could never be reached with the mouse and would lose the focus on every rebuild.
//!   Debug builds assert it.
//! - **Rows of different lengths are drawn left-aligned** (column 0 under column 0), because
//!   Up and Down keep the column index. A row drawn centred or right-aligned would make Down
//!   jump sideways on screen.

use crate::input::Dir;

/// One focusable item: a stable name plus an index for repeated items (option rows, tiles).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FocusId {
    pub name: &'static str,
    pub index: u32,
}

impl FocusId {
    /// An item with index 0.
    pub const fn new(name: &'static str) -> Self {
        Self::at(name, 0)
    }

    /// The `index`-th item called `name`.
    pub const fn at(name: &'static str, index: u32) -> Self {
        Self { name, index }
    }
}

/// A grid of focusable items with one focused. Invariant: no row is empty, there is at least
/// one row, and the cursor points at an item.
#[derive(Clone, Debug)]
pub struct Layer {
    rows: Vec<Vec<FocusId>>,
    row: usize,
    col: usize,
    /// The column Up/Down aim for, so passing a short row does not lose it.
    want_col: usize,
}

impl Layer {
    /// A layer over `rows` with the first item focused. Empty rows are dropped (row indices
    /// everywhere count only the rows kept); `None` when no item is left.
    pub fn new(rows: Vec<Vec<FocusId>>) -> Option<Layer> {
        let rows = non_empty(rows)?;
        debug_assert!(all_unique(&rows), "focus ids repeat within a layer");
        Some(Layer {
            rows,
            row: 0,
            col: 0,
            want_col: 0,
        })
    }

    /// A layer that cannot be empty: [`Layer::new`] over `rows`, or, when they hold no item,
    /// one row with only `first`.
    pub fn single(first: FocusId, rows: Vec<Vec<FocusId>>) -> Layer {
        Layer::new(rows).unwrap_or(Layer {
            rows: vec![vec![first]],
            row: 0,
            col: 0,
            want_col: 0,
        })
    }

    /// The focused item.
    pub fn current(&self) -> FocusId {
        self.rows[self.row][self.col]
    }

    /// The rows (never empty, no empty row).
    pub fn rows(&self) -> &[Vec<FocusId>] {
        &self.rows
    }

    /// Whether `id` is an item of this layer.
    pub fn contains(&self, id: FocusId) -> bool {
        self.position(id).is_some()
    }

    /// Moves the focus one step; false (and no change) at an edge, as there is no wrap.
    /// Up/Down aim for the remembered column, clamped to the target row's length; Left/Right
    /// set it. A blocked move leaves the remembered column alone.
    pub fn move_dir(&mut self, d: Dir) -> bool {
        match d {
            Dir::Up | Dir::Down => {
                let target = match d {
                    Dir::Up => self.row.checked_sub(1),
                    _ => Some(self.row + 1).filter(|&r| r < self.rows.len()),
                };
                let Some(row) = target else {
                    return false;
                };
                self.row = row;
                self.col = self.want_col.min(self.rows[row].len() - 1);
            }
            Dir::Left | Dir::Right => {
                let target = match d {
                    Dir::Left => self.col.checked_sub(1),
                    _ => Some(self.col + 1).filter(|&c| c < self.rows[self.row].len()),
                };
                let Some(col) = target else {
                    return false;
                };
                self.col = col;
                self.want_col = col;
            }
        }
        true
    }

    /// Focuses `id` (mouse hover); false and no change when it is not in this layer.
    pub fn set(&mut self, id: FocusId) -> bool {
        match self.position(id) {
            Some((row, col)) => {
                self.row = row;
                self.col = col;
                self.want_col = col;
                true
            }
            None => false,
        }
    }

    /// Tab (`forward`) or Shift+Tab: the next item in reading order (along the row, then the first item of the next
    /// row), wrapping round at the ends, as Tab does on a web page. A row `one_stop` says is one composite control (a
    /// tab bar, a slider of cards) is a single stop: Tab leaves it for the next row, and coming in lands on its first
    /// item (the caller moves that onto the item the row shows). False only when there is nowhere else to go.
    pub fn step(&mut self, forward: bool, one_stop: impl Fn(&[FocusId]) -> bool) -> bool {
        let stops: Vec<(usize, usize)> = (self.rows.iter().enumerate())
            .flat_map(|(r, row)| {
                let n = if one_stop(row) { 1 } else { row.len() };
                (0..n).map(move |c| (r, c))
            })
            .collect();
        let here = stops
            .iter()
            .position(|&(r, c)| r == self.row && (c == self.col || one_stop(&self.rows[r])))
            .unwrap_or(0);
        if stops.len() < 2 {
            return false;
        }
        let next = if forward {
            (here + 1) % stops.len()
        } else {
            (here + stops.len() - 1) % stops.len()
        };
        (self.row, self.col) = stops[next];
        self.want_col = self.col;
        true
    }

    /// The row of the focused item (counting only non-empty rows).
    pub fn row_of_current(&self) -> usize {
        self.row
    }

    /// Swaps in new rows (the screen's content changed). Empty rows are dropped. The focus stays
    /// on the same id if it is still there, else goes to the nearest item in the same row index
    /// (column clamped), else to the first item. A replacement with no item is ignored.
    ///
    /// The column Up/Down aim for is kept when the focused id stays in its column (live data
    /// arriving must not undo "I came from column 2"); otherwise it follows the new position.
    pub fn replace_rows(&mut self, rows: Vec<Vec<FocusId>>) {
        let Some(rows) = non_empty(rows) else {
            return;
        };
        debug_assert!(all_unique(&rows), "focus ids repeat within a layer");
        let kept = position_in(&rows, self.current());
        let (row, col) = kept.unwrap_or_else(|| {
            rows.get(self.row)
                .map_or((0, 0), |r| (self.row, self.col.min(r.len() - 1)))
        });
        if kept.is_none() || col != self.col {
            self.want_col = col;
        }
        self.rows = rows;
        self.row = row;
        self.col = col;
    }

    fn position(&self, id: FocusId) -> Option<(usize, usize)> {
        position_in(&self.rows, id)
    }
}

/// Row and column of the first occurrence of `id`.
fn position_in(rows: &[Vec<FocusId>], id: FocusId) -> Option<(usize, usize)> {
    rows.iter()
        .enumerate()
        .find_map(|(r, row)| row.iter().position(|&i| i == id).map(|c| (r, c)))
}

/// Whether no id occurs twice.
fn all_unique(rows: &[Vec<FocusId>]) -> bool {
    let mut seen = std::collections::HashSet::new();
    rows.iter().flatten().all(|id| seen.insert(*id))
}

/// `rows` without its empty rows; `None` when nothing is left.
fn non_empty(rows: Vec<Vec<FocusId>>) -> Option<Vec<Vec<FocusId>>> {
    let rows: Vec<_> = rows.into_iter().filter(|r| !r.is_empty()).collect();
    (!rows.is_empty()).then_some(rows)
}

/// The screen's layer at the bottom, one layer per open modal above it.
#[derive(Clone, Debug)]
pub struct FocusStack {
    root: Layer,
    modals: Vec<Layer>,
}

impl FocusStack {
    pub fn new(root: Layer) -> Self {
        Self {
            root,
            modals: Vec::new(),
        }
    }

    /// Opens a modal layer on top.
    pub fn push(&mut self, l: Layer) {
        self.modals.push(l);
    }

    /// Closes the top modal; false and no change when only the root is left.
    pub fn pop(&mut self) -> bool {
        self.modals.pop().is_some()
    }

    pub fn top(&self) -> &Layer {
        self.modals.last().unwrap_or(&self.root)
    }

    pub fn top_mut(&mut self) -> &mut Layer {
        self.modals.last_mut().unwrap_or(&mut self.root)
    }

    /// The focused item of the top layer.
    pub fn current(&self) -> FocusId {
        self.top().current()
    }

    /// The screen's layer, whatever is open above it.
    pub fn root(&self) -> &Layer {
        &self.root
    }

    /// Swaps in new rows for the screen's layer while a modal may be open above it (live data
    /// arrived): the same rules as [`Layer::replace_rows`], and the modal layers are untouched.
    pub fn replace_root_rows(&mut self, rows: Vec<Vec<FocusId>>) {
        self.root.replace_rows(rows);
    }

    /// Puts another screen's layer at the bottom (a screen was opened or closed under whatever
    /// modal is open). The new layer brings its own focus.
    pub fn replace_root(&mut self, root: Layer) {
        self.root = root;
    }

    /// Closes every modal.
    pub fn clear_modals(&mut self) {
        self.modals.clear();
    }

    /// 1 for the root alone, plus one per open modal.
    pub fn depth(&self) -> usize {
        1 + self.modals.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(r: usize, c: usize) -> FocusId {
        FocusId::at("cell", (r * 10 + c) as u32)
    }

    fn grid(lens: &[usize]) -> Vec<Vec<FocusId>> {
        lens.iter()
            .enumerate()
            .map(|(r, &n)| (0..n).map(|c| id(r, c)).collect())
            .collect()
    }

    #[test]
    fn tab_steps_in_reading_order_and_wraps() {
        let mut l = Layer::new(grid(&[2, 1, 3])).unwrap();
        let mut seen = vec![l.current()];
        for _ in 0..6 {
            assert!(l.step(true, |_| false));
            seen.push(l.current());
        }
        assert_eq!(
            seen,
            [
                id(0, 0),
                id(0, 1),
                id(1, 0),
                id(2, 0),
                id(2, 1),
                id(2, 2),
                id(0, 0)
            ]
        );
        assert!(l.step(false, |_| false));
        assert_eq!(
            l.current(),
            id(2, 2),
            "Shift+Tab wraps back to the last item"
        );
        // A composite row is one stop: Tab leaves it from any of its items, and lands on its first.
        let composite = |row: &[FocusId]| row.len() == 3;
        assert!(l.step(true, composite));
        assert_eq!(l.current(), id(0, 0));
        assert!(l.step(false, composite));
        assert_eq!(l.current(), id(2, 0));
        assert!(l.step(false, composite));
        assert_eq!(l.current(), id(1, 0));
        // Up/Down then aim for the column Tab landed on.
        assert!(l.move_dir(Dir::Up));
        assert_eq!(l.current(), id(0, 0));
        // One item: nowhere to go.
        let mut one = Layer::new(grid(&[1])).unwrap();
        assert!(!one.step(true, |_| false));
    }

    #[test]
    fn focus_id_constructors() {
        assert_eq!(FocusId::new("play"), FocusId::at("play", 0));
        assert_ne!(FocusId::at("row", 1), FocusId::at("row", 2));
    }

    #[test]
    fn grid_moves_and_stops_at_edges() {
        let mut l = Layer::new(grid(&[3, 3, 3])).unwrap();
        assert_eq!(l.current(), id(0, 0));
        let moved: Vec<bool> = (0..5).map(|_| l.move_dir(Dir::Right)).collect();
        assert_eq!(moved, [true, true, false, false, false]);
        assert_eq!(l.current(), id(0, 2));
        assert!(!l.move_dir(Dir::Up));
        assert_eq!(l.current(), id(0, 2));
        assert!(l.move_dir(Dir::Down));
        assert!(l.move_dir(Dir::Down));
        assert!(!l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(2, 2));
        assert_eq!(l.row_of_current(), 2);
        assert!(l.move_dir(Dir::Left));
        assert!(l.move_dir(Dir::Left));
        assert!(!l.move_dir(Dir::Left));
        assert_eq!(l.current(), id(2, 0));
    }

    #[test]
    fn ragged_rows_clamp_and_remember_column() {
        let mut l = Layer::new(grid(&[3, 1, 3])).unwrap();
        assert!(l.set(id(0, 2)));
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(1, 0));
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(2, 2));
        // Up keeps the remembered column too.
        assert!(l.move_dir(Dir::Up));
        assert!(l.move_dir(Dir::Up));
        assert_eq!(l.current(), id(0, 2));
        // Left/Right reset it; a blocked move at an edge leaves it alone.
        assert!(l.move_dir(Dir::Left));
        assert!(l.move_dir(Dir::Down));
        assert!(!l.move_dir(Dir::Right));
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(2, 1));
    }

    #[test]
    fn empty_rows_are_dropped_and_indices_count_kept_rows() {
        let rows = vec![vec![], vec![id(1, 0)], vec![], vec![id(3, 0), id(3, 1)]];
        let mut l = Layer::new(rows).unwrap();
        assert_eq!(l.rows().len(), 2);
        assert_eq!(l.row_of_current(), 0);
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(3, 0));
        assert_eq!(l.row_of_current(), 1);
    }

    #[test]
    fn set_unknown_is_refused() {
        let mut l = Layer::new(grid(&[2, 2])).unwrap();
        assert!(l.set(id(1, 1)));
        assert!(!l.set(FocusId::new("elsewhere")));
        assert_eq!(l.current(), id(1, 1));
        assert!(l.contains(id(0, 1)));
        assert!(!l.contains(FocusId::new("elsewhere")));
    }

    #[test]
    fn back_restores_previous_focus() {
        let mut root = Layer::new(grid(&[3, 3])).unwrap();
        assert!(root.set(id(1, 2)));
        let mut s = FocusStack::new(root);
        let modal = vec![vec![FocusId::new("ok"), FocusId::new("cancel")]];
        s.push(Layer::new(modal).unwrap());
        assert_eq!(s.depth(), 2);
        assert_eq!(s.current(), FocusId::new("ok"));
        assert!(s.top_mut().move_dir(Dir::Right));
        assert_eq!(s.current(), FocusId::new("cancel"));
        assert!(s.pop());
        assert_eq!(s.depth(), 1);
        assert_eq!(s.current(), id(1, 2));
        assert_eq!(s.top().current(), id(1, 2));
    }

    #[test]
    fn pop_on_root_is_noop() {
        let mut s = FocusStack::new(Layer::new(grid(&[2])).unwrap());
        assert!(s.top_mut().move_dir(Dir::Right));
        assert!(!s.pop());
        assert!(!s.pop());
        assert_eq!(s.depth(), 1);
        assert_eq!(s.current(), id(0, 1));
    }

    #[test]
    fn replace_rows_keeps_or_falls_back() {
        // Kept, even when it moved.
        let mut l = Layer::new(grid(&[3, 3])).unwrap();
        assert!(l.set(id(1, 1)));
        l.replace_rows(vec![vec![id(1, 1)], grid(&[3])[0].clone()]);
        assert_eq!(l.current(), id(1, 1));
        assert_eq!(l.row_of_current(), 0);

        // Gone: nearest item in the same row index (column clamped).
        let mut l = Layer::new(grid(&[3, 3])).unwrap();
        assert!(l.set(id(1, 2)));
        l.replace_rows(vec![vec![id(5, 0)], vec![id(6, 0), id(6, 1)]]);
        assert_eq!(l.current(), id(6, 1));
        assert_eq!(l.row_of_current(), 1);
        // The remembered column follows the new position.
        assert!(l.move_dir(Dir::Up));
        assert_eq!(l.current(), id(5, 0));

        // Gone and the row index no longer exists: the first item.
        let mut l = Layer::new(grid(&[3, 3, 3])).unwrap();
        assert!(l.set(id(2, 1)));
        l.replace_rows(vec![vec![], vec![id(7, 0), id(7, 1)]]);
        assert_eq!(l.current(), id(7, 0));

        // A replacement with no item is ignored.
        let mut l = Layer::new(grid(&[2, 2])).unwrap();
        assert!(l.set(id(1, 1)));
        l.replace_rows(vec![]);
        l.replace_rows(vec![vec![], vec![]]);
        assert_eq!(l.current(), id(1, 1));
        assert_eq!(l.rows().len(), 2);
    }

    #[test]
    fn replace_rows_keeps_the_remembered_column_when_the_id_stays_put() {
        // Came down from column 2 into a one-item row: Up should go back to column 2.
        let mut l = Layer::new(grid(&[3, 1, 3])).unwrap();
        assert!(l.set(id(0, 2)));
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(1, 0));
        // Live data: another row changes, the focused item stays where it is.
        l.replace_rows(vec![
            vec![id(0, 0), id(0, 1), id(0, 2), id(0, 3)],
            vec![id(1, 0)],
            vec![id(2, 0), id(2, 1), id(2, 2)],
        ]);
        assert_eq!(l.current(), id(1, 0));
        assert!(l.move_dir(Dir::Up));
        assert_eq!(l.current(), id(0, 2));

        // The id moved to another column: the remembered column follows it.
        let mut l = Layer::new(grid(&[3, 1, 3])).unwrap();
        assert!(l.set(id(0, 2)));
        assert!(l.move_dir(Dir::Down));
        l.replace_rows(vec![
            grid(&[3])[0].clone(),
            vec![id(9, 0), id(1, 0)],
            vec![id(2, 0), id(2, 1), id(2, 2)],
        ]);
        assert_eq!(l.current(), id(1, 0));
        assert!(l.move_dir(Dir::Down));
        assert_eq!(l.current(), id(2, 1));
    }

    #[test]
    fn root_rows_change_under_a_modal() {
        let mut s = FocusStack::new(Layer::new(grid(&[2, 2])).unwrap());
        assert!(s.top_mut().set(id(1, 1)));
        s.push(Layer::new(vec![vec![FocusId::new("ok")]]).unwrap());
        s.replace_root_rows(vec![vec![id(5, 0)], vec![id(1, 0), id(1, 1), id(1, 2)]]);
        // The modal keeps the focus; the screen below kept its own.
        assert_eq!(s.current(), FocusId::new("ok"));
        assert_eq!(s.root().current(), id(1, 1));
        assert_eq!(s.root().rows().len(), 2);
        assert!(s.pop());
        assert_eq!(s.current(), id(1, 1));

        s.push(Layer::new(vec![vec![FocusId::new("ok")]]).unwrap());
        s.replace_root(Layer::new(grid(&[1])).unwrap());
        assert_eq!(s.depth(), 2);
        assert_eq!(s.root().current(), id(0, 0));
        s.clear_modals();
        assert_eq!(s.depth(), 1);
    }

    #[test]
    #[should_panic(expected = "focus ids repeat")]
    fn repeated_ids_are_refused_in_debug_builds() {
        let _ = Layer::new(vec![vec![id(0, 0)], vec![id(0, 0)]]);
    }

    #[test]
    fn empty_layer_is_none() {
        assert!(Layer::new(vec![]).is_none());
        assert!(Layer::new(vec![vec![], vec![]]).is_none());
    }

    #[test]
    fn single_never_fails() {
        let only = FocusId::new("back");
        let l = Layer::single(only, vec![vec![]]);
        assert_eq!(l.current(), only);
        assert_eq!(l.rows(), [vec![only]]);
        let l = Layer::single(only, grid(&[2]));
        assert_eq!(l.current(), id(0, 0));
    }

    /// Deterministic 64-bit LCG (Knuth's MMIX constants); high bits are the usable ones.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % n as u64) as usize
        }
    }

    const NAMES: [&str; 3] = ["a", "b", "c"];

    /// Random rows, shrinking as `step` grows, with empty rows mixed in (and sometimes nothing).
    /// Ids are unique within the rows, as a layer requires.
    fn random_rows(rng: &mut Lcg, step: usize) -> Vec<Vec<FocusId>> {
        let max = 1 + 6usize.saturating_sub(step / 2000);
        let mut seen = std::collections::HashSet::new();
        (0..rng.next(max + 1))
            .map(|_| {
                (0..rng.next(max + 1))
                    .map(|_| FocusId::at(NAMES[rng.next(3)], rng.next(8) as u32))
                    .filter(|id| seen.insert(*id))
                    .collect()
            })
            .collect()
    }

    fn assert_sound(s: &FocusStack) {
        assert!(s.depth() >= 1);
        let top = s.top();
        assert!(!top.rows().is_empty());
        assert!(top.rows().iter().all(|r| !r.is_empty()));
        assert!(top.contains(s.current()));
        assert!(top.rows()[top.row_of_current()].contains(&s.current()));
    }

    #[test]
    fn random_walk_never_loses_focus() {
        let mut rng = Lcg(0x5EED_1234_ABCD);
        let mut s = FocusStack::new(Layer::new(grid(&[3, 1, 3])).unwrap());
        let dirs = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
        // How often each interesting case happened, so the walk provably covers them.
        let (mut moved, mut set_ok, mut max_depth, mut popped_root) = (0, 0, 1, 0);
        let (mut ignored, mut kept, mut fell_back) = (0, 0, 0);
        for step in 0..10_000 {
            match rng.next(6) {
                0 | 1 => {
                    moved += usize::from(s.top_mut().move_dir(dirs[rng.next(4)]));
                }
                2 => {
                    let candidate = FocusId::at(NAMES[rng.next(3)], rng.next(8) as u32);
                    let before = s.current();
                    if s.top_mut().set(candidate) {
                        set_ok += 1;
                        assert_eq!(s.current(), candidate);
                    } else {
                        assert_eq!(s.current(), before);
                    }
                }
                3 => {
                    if let Some(l) = Layer::new(random_rows(&mut rng, step)) {
                        s.push(l);
                        max_depth = max_depth.max(s.depth());
                    }
                }
                4 => {
                    let depth = s.depth();
                    assert_eq!(s.pop(), depth > 1);
                    popped_root += usize::from(depth == 1);
                }
                _ => {
                    let before = s.current();
                    let rows = random_rows(&mut rng, step);
                    let empty = rows.iter().all(Vec::is_empty);
                    let keeps = rows.iter().flatten().any(|&i| i == before);
                    s.top_mut().replace_rows(rows);
                    if empty || keeps {
                        assert_eq!(s.current(), before);
                    }
                    match (empty, keeps) {
                        (true, _) => ignored += 1,
                        (false, true) => kept += 1,
                        (false, false) => fell_back += 1,
                    }
                }
            }
            assert_sound(&s);
        }
        for (what, n) in [
            ("moved", moved),
            ("set", set_ok),
            ("pop on root", popped_root),
            ("ignored", ignored),
            ("kept", kept),
            ("fell back", fell_back),
        ] {
            assert!(n > 0, "the walk never hit {what}");
        }
        assert!(max_depth >= 3, "max depth {max_depth}");
    }
}
