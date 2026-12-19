//! The keyboard's grid and its state (`docs/on-screen-keyboard.md`, "Layout"): two pages of a
//! 10-column, 6-row grid, the key focus with wrapping and a remembered column, shift (off, one
//! letter, caps lock), the symbols page and the Polish forms while RT is held. A port of the pad
//! mod's `Keyboard` (Java, `mod/core/.../osk/`); same rows, same moves, same answers.

use super::edit::Op;
use crate::input::Dir;

pub const COLUMNS: usize = 10;
pub const ROWS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Letters,
    Symbols,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Off,
    Once,
    Lock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    Char(char),
    Shift,
    Page,
    Space,
    Backspace,
    Enter,
}

/// One key: what it is, its row, the first grid column it covers and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub kind: KeyKind,
    pub row: usize,
    pub col: usize,
    pub span: usize,
}

impl Key {
    fn covers(&self, c: usize) -> bool {
        c >= self.col && c < self.col + self.span
    }
}

/// The character rows (0 to 4) of each page; row 5 is the function row, the same on both.
const LETTER_ROWS: [&str; 5] = [
    "1234567890",
    "qwertyuiop",
    "asdfghjkl-",
    "zxcvbnm,.?",
    "ąćęłńóśźż!",
];
const SYMBOL_ROWS: [&str; 5] = [
    "1234567890",
    "@#$%&*()/\\",
    "-_=+[]{};:",
    "'\"<>^~`|,.",
    "€°„”«»–…!?",
];
/// The function row: kind and span, left to right.
const FUNCTION_ROW: [(KeyKind, usize); 5] = [
    (KeyKind::Shift, 2),
    (KeyKind::Page, 2),
    (KeyKind::Space, 3),
    (KeyKind::Backspace, 1),
    (KeyKind::Enter, 2),
];

/// The Polish letters' base letters, in the order of the Polish row (AltGr on the Polish
/// programmer's layout: a ą, c ć, e ę, l ł, n ń, o ó, s ś, x ź, z ż).
const POLISH_BASE: &str = "acelnosxz";
pub const POLISH_LETTERS: &str = "ąćęłńóśźż";

/// The Polish form of `c` (either case), or `c` itself when it has none.
pub fn polish(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match POLISH_BASE.chars().position(|b| b == lower) {
        Some(i) => {
            let p = POLISH_LETTERS.chars().nth(i).unwrap_or(c);
            if c.is_uppercase() { upper(p) } else { p }
        }
        None => c,
    }
}

/// Whether `c` has a Polish form.
pub fn composes(c: char) -> bool {
    POLISH_BASE.contains(c.to_lowercase().next().unwrap_or(c))
}

fn upper(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// The keys of `page`, row by row.
pub fn keys(page: Page) -> Vec<Vec<Key>> {
    let rows = match page {
        Page::Letters => &LETTER_ROWS,
        Page::Symbols => &SYMBOL_ROWS,
    };
    let mut out: Vec<Vec<Key>> = rows
        .iter()
        .enumerate()
        .map(|(row, chars)| {
            chars
                .chars()
                .enumerate()
                .map(|(col, c)| Key {
                    kind: KeyKind::Char(c),
                    row,
                    col,
                    span: 1,
                })
                .collect()
        })
        .collect();
    let mut col = 0;
    out.push(
        FUNCTION_ROW
            .iter()
            .map(|&(kind, span)| {
                let k = Key {
                    kind,
                    row: ROWS - 1,
                    col,
                    span,
                };
                col += span;
                k
            })
            .collect(),
    );
    out
}

/// The keyboard's state while it is open. A new one starts on `q` (row 1, column 0), letters,
/// no shift, as the keyboard does each time it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyboard {
    page: Page,
    shift: Shift,
    polish: bool,
    row: usize,
    col: usize,
    /// The column vertical moves keep (a wide key of the function row does not lose it).
    memo: usize,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            page: Page::Letters,
            shift: Shift::Off,
            polish: false,
            row: 1,
            col: 0,
            memo: 0,
        }
    }
}

impl Keyboard {
    pub fn page(&self) -> Page {
        self.page
    }
    pub fn shift(&self) -> Shift {
        self.shift
    }
    pub fn polish(&self) -> bool {
        self.polish
    }

    fn at(&self, r: usize, c: usize) -> Key {
        // Every row covers all ten columns (a test checks it), so a key is always found.
        keys(self.page)[r]
            .iter()
            .copied()
            .find(|k| k.covers(c))
            .unwrap_or(Key {
                kind: KeyKind::Space,
                row: r,
                col: c,
                span: 1,
            })
    }

    /// The focused key.
    pub fn focused(&self) -> Key {
        self.at(self.row, self.col)
    }

    /// Puts the focus on the key covering grid cell `(r, c)` (a click, a test); cells off the
    /// grid are ignored.
    pub fn focus(&mut self, r: usize, c: usize) {
        if r >= ROWS || c >= COLUMNS {
            return;
        }
        self.row = r;
        self.col = self.at(r, c).col;
        self.memo = c;
    }

    /// One focus step; every edge wraps to the far side of the same row or column. Up and down
    /// keep the remembered column; left and right step by key and remember its first cell.
    pub fn step(&mut self, d: Dir) {
        match d {
            Dir::Up | Dir::Down => {
                let dy = if d == Dir::Up { ROWS - 1 } else { 1 };
                self.row = (self.row + dy) % ROWS;
                self.col = self.at(self.row, self.memo).col;
            }
            Dir::Left | Dir::Right => {
                let row = &keys(self.page)[self.row];
                let i = row.iter().position(|k| k.covers(self.col)).unwrap_or(0);
                let n = row.len();
                let k = row[if d == Dir::Left {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                }];
                self.col = k.col;
                self.memo = k.col;
            }
        }
    }

    /// What a key types now, by page, shift and the Polish modifier; `None` for keys that type
    /// nothing.
    pub fn character(&self, k: &Key) -> Option<char> {
        let mut c = match k.kind {
            KeyKind::Space => return Some(' '),
            KeyKind::Char(c) => c,
            _ => return None,
        };
        if self.polish && self.page == Page::Letters {
            c = polish(c);
        }
        if self.shift != Shift::Off && c.is_alphabetic() {
            c = upper(c);
        }
        Some(c)
    }

    /// A (or a click on the key): the focused key's action. Shift and the page key change only
    /// the keyboard (`None`).
    pub fn press(&mut self) -> Option<Op> {
        let k = self.focused();
        match k.kind {
            KeyKind::Shift => self.toggle_shift(),
            KeyKind::Page => self.toggle_page(),
            KeyKind::Backspace => Some(Op::Backspace),
            KeyKind::Enter => Some(Op::Enter),
            KeyKind::Char(_) | KeyKind::Space => {
                let c = self.character(&k)?;
                if self.shift == Shift::Once && c.is_alphabetic() {
                    self.shift = Shift::Off;
                }
                Some(Op::Type(c))
            }
        }
    }

    /// Y (or the shift key): off, then one letter, then caps lock, then off.
    pub fn toggle_shift(&mut self) -> Option<Op> {
        self.shift = match self.shift {
            Shift::Off => Shift::Once,
            Shift::Once => Shift::Lock,
            Shift::Lock => Shift::Off,
        };
        None
    }

    /// LT (or the page key): letters and symbols swap; the focus keeps its cell.
    pub fn toggle_page(&mut self) -> Option<Op> {
        self.page = match self.page {
            Page::Letters => Page::Symbols,
            Page::Symbols => Page::Letters,
        };
        self.col = self.at(self.row, self.memo).col;
        None
    }

    /// RT held: letters with a Polish form type it.
    pub fn set_polish(&mut self, held: bool) {
        self.polish = held;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(k: &mut Keyboard) -> Option<char> {
        match k.press() {
            Some(Op::Type(c)) => Some(c),
            _ => None,
        }
    }

    #[test]
    fn the_focus_starts_on_q_and_every_edge_wraps() {
        let mut k = Keyboard::default();
        assert_eq!(typed(&mut k), Some('q'));
        k.step(Dir::Left);
        assert_eq!(typed(&mut k), Some('p'));
        k.step(Dir::Right);
        assert_eq!(typed(&mut k), Some('q'));
        k.step(Dir::Up);
        k.step(Dir::Up);
        assert_eq!(
            k.focused().kind,
            KeyKind::Shift,
            "up from the digits wraps to the function row"
        );
        k.step(Dir::Down);
        assert_eq!(typed(&mut k), Some('1'));
    }

    #[test]
    fn the_function_row_keeps_the_column_of_a_vertical_move() {
        let mut k = Keyboard::default();
        k.focus(4, 5);
        assert_eq!(typed(&mut k), Some('ó'));
        k.step(Dir::Down);
        assert_eq!(
            k.focused().kind,
            KeyKind::Space,
            "column 5 is under the space bar"
        );
        k.step(Dir::Down);
        assert_eq!(
            typed(&mut k),
            Some('6'),
            "and wraps to the digits in the same column"
        );
        k.focus(5, 9);
        assert_eq!(k.focused().kind, KeyKind::Enter);
        k.step(Dir::Right);
        assert_eq!(
            k.focused().kind,
            KeyKind::Shift,
            "the row wraps by key, not by cell"
        );
        k.step(Dir::Up);
        assert_eq!(
            typed(&mut k),
            Some('ą'),
            "a sideways move resets the column"
        );
    }

    #[test]
    fn the_grid_is_ten_columns_and_six_rows_on_both_pages() {
        for p in [Page::Letters, Page::Symbols] {
            let rows = keys(p);
            assert_eq!(rows.len(), ROWS);
            for (r, row) in rows.iter().enumerate() {
                let mut cells = 0;
                for key in row {
                    assert_eq!(key.col, cells, "{p:?} row {r}");
                    assert_eq!(key.row, r);
                    cells += key.span;
                }
                assert_eq!(cells, COLUMNS, "{p:?} row {r}");
            }
        }
        assert!(
            !keys(Page::Symbols)
                .iter()
                .flatten()
                .any(|k| k.kind == KeyKind::Char('§')),
            "§ is left out on purpose"
        );
    }

    #[test]
    fn shift_is_one_letter_then_caps_lock_then_off() {
        let mut k = Keyboard::default();
        assert_eq!(k.toggle_shift(), None);
        assert_eq!(typed(&mut k), Some('Q'));
        assert_eq!(typed(&mut k), Some('q'), "one letter only");
        k.toggle_shift();
        k.toggle_shift();
        assert_eq!(k.shift(), Shift::Lock);
        assert_eq!(typed(&mut k), Some('Q'));
        assert_eq!(typed(&mut k), Some('Q'), "caps lock holds");
        k.toggle_shift();
        assert_eq!(k.shift(), Shift::Off);
    }

    #[test]
    fn a_digit_does_not_end_one_letter_shift() {
        let mut k = Keyboard::default();
        k.toggle_shift();
        k.focus(0, 0);
        assert_eq!(typed(&mut k), Some('1'));
        assert_eq!(k.shift(), Shift::Once);
    }

    #[test]
    fn polish_letters_from_their_row_with_shift_and_from_rt_held() {
        let mut k = Keyboard::default();
        let row: String = (0..9)
            .map(|c| {
                k.focus(4, c);
                typed(&mut k).unwrap()
            })
            .collect();
        assert_eq!(row, POLISH_LETTERS);
        k.focus(4, 8);
        k.toggle_shift();
        assert_eq!(typed(&mut k), Some('Ż'));
        k.set_polish(true);
        k.focus(2, 0);
        assert_eq!(typed(&mut k), Some('ą'));
        k.focus(3, 1);
        assert_eq!(typed(&mut k), Some('ź'), "x is ź, as AltGr+x");
        k.focus(1, 0);
        assert_eq!(typed(&mut k), Some('q'), "no Polish form: itself");
        k.set_polish(false);
        k.focus(2, 0);
        assert_eq!(typed(&mut k), Some('a'));
        assert_eq!(polish('E'), 'Ę');
        assert_eq!(polish('b'), 'b');
        assert!(composes('Z') && !composes('q'));
    }

    #[test]
    fn rt_changes_nothing_on_the_symbols_page() {
        let mut k = Keyboard::default();
        k.toggle_page();
        k.set_polish(true);
        k.focus(1, 0);
        assert_eq!(typed(&mut k), Some('@'));
    }

    #[test]
    fn the_page_key_and_lt_swap_pages_keeping_the_cell() {
        let mut k = Keyboard::default();
        k.focus(1, 0);
        assert_eq!(k.toggle_page(), None);
        assert_eq!(k.page(), Page::Symbols);
        assert_eq!(typed(&mut k), Some('@'));
        k.focus(5, 2);
        assert_eq!(k.press(), None);
        assert_eq!(k.page(), Page::Letters, "the page key swaps back");
        k.focus(5, 3);
        assert_eq!(k.focused().row, 5);
    }

    #[test]
    fn the_function_keys_give_their_ops() {
        let mut k = Keyboard::default();
        k.focus(5, 7);
        assert_eq!(k.press(), Some(Op::Backspace));
        k.focus(5, 9);
        assert_eq!(k.press(), Some(Op::Enter));
        k.focus(5, 5);
        assert_eq!(k.press(), Some(Op::Type(' ')));
    }
}
