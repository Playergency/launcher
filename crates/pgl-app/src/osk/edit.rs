//! The editing operations the keyboard asks of its host and their meaning on a text with a caret
//! (`docs/on-screen-keyboard.md`, "Operations"). The launcher's text fields are this: the
//! on-screen keyboard and a physical keyboard both edit a [`TextEdit`].

/// One editing operation the on-screen keyboard asks of its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Type the character at the caret (replacing a selection).
    Type(char),
    /// Delete the selection, or the character before the caret.
    Backspace,
    /// Caret one character left (a selection collapses to its left end).
    Left,
    /// Caret one character right (a selection collapses to its right end).
    Right,
    /// The field's own Enter (a line break only in a multi-line field).
    Enter,
    /// Start: the host finishes the field and the keyboard closes.
    Done,
    /// Select: the keyboard hides; the text stays, the field keeps its focus.
    Hide,
}

/// Where Shift with an arrow, Home or End moves the caret while the selection's other end stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extend {
    Left,
    Right,
    Home,
    End,
}

/// A text with a caret and a selection. Positions are byte offsets on character boundaries; the
/// length limit counts characters (Unicode scalar values), not UTF-16 units as the Java model
/// does: no launcher field cares about the difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    multi_line: bool,
    max_chars: usize,
    text: String,
    caret: usize,
    anchor: usize,
}

impl TextEdit {
    /// An empty one-line field of at most `max_chars` characters.
    pub fn line(max_chars: usize) -> Self {
        Self {
            multi_line: false,
            max_chars,
            text: String::new(),
            caret: 0,
            anchor: 0,
        }
    }

    /// A field whose Enter is a line break.
    pub fn multi_line(max_chars: usize) -> Self {
        Self {
            multi_line: true,
            ..Self::line(max_chars)
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selection's other end (the caret when nothing is selected).
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// The text before and after the caret (as a field draws it around its caret).
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.caret)
    }

    /// Replaces the text (cut to the limit); caret and anchor are put on the nearest character
    /// boundary at or before the given offsets.
    pub fn set(&mut self, value: &str, caret: usize, anchor: usize) {
        self.text = value.chars().take(self.max_chars).collect();
        self.caret = self.floor(caret);
        self.anchor = self.floor(anchor);
    }

    /// The text replaced and the caret at its end (a field filled from data).
    pub fn set_text(&mut self, value: &str) {
        self.set(value, usize::MAX, usize::MAX);
    }

    fn floor(&self, i: usize) -> usize {
        let mut i = i.min(self.text.len());
        while !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn lo(&self) -> usize {
        self.caret.min(self.anchor)
    }

    fn hi(&self) -> usize {
        self.caret.max(self.anchor)
    }

    fn prev(&self, i: usize) -> usize {
        self.text[..i].char_indices().last().map_or(0, |(p, _)| p)
    }

    fn next(&self, i: usize) -> usize {
        self.text[i..]
            .chars()
            .next()
            .map_or(self.text.len(), |c| i + c.len_utf8())
    }

    /// Applies `op`; returns whether the text or the caret changed (Done and Hide change
    /// nothing here).
    pub fn apply(&mut self, op: Op) -> bool {
        let before = (self.text.clone(), self.caret, self.anchor);
        match op {
            Op::Type(c) => self.insert(c.encode_utf8(&mut [0; 4])),
            Op::Enter if self.multi_line => self.insert("\n"),
            Op::Backspace => {
                if self.caret != self.anchor {
                    self.cut();
                } else if self.caret > 0 {
                    let from = self.prev(self.caret);
                    self.text.replace_range(from..self.caret, "");
                    (self.caret, self.anchor) = (from, from);
                }
            }
            Op::Left => {
                let to = if self.caret != self.anchor {
                    self.lo()
                } else {
                    self.prev(self.caret)
                };
                (self.caret, self.anchor) = (to, to);
            }
            Op::Right => {
                let to = if self.caret != self.anchor {
                    self.hi()
                } else {
                    self.next(self.caret)
                };
                (self.caret, self.anchor) = (to, to);
            }
            Op::Enter | Op::Done | Op::Hide => {}
        }
        before != (self.text.clone(), self.caret, self.anchor)
    }

    /// A physical keyboard's Delete: the selection, or the character after the caret.
    pub fn delete_forward(&mut self) {
        if self.caret != self.anchor {
            self.cut();
        } else if self.caret < self.text.len() {
            let to = self.next(self.caret);
            self.text.replace_range(self.caret..to, "");
        }
    }

    /// Home (`false`) or End (`true`): the caret to the start or the end.
    pub fn to_end(&mut self, end: bool) {
        let to = if end { self.text.len() } else { 0 };
        (self.caret, self.anchor) = (to, to);
    }

    /// Ctrl+A: the whole text selected, the caret at its end.
    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    /// The selected text (empty when nothing is).
    pub fn selected(&self) -> &str {
        &self.text[self.lo()..self.hi()]
    }

    /// Shift with Left, Right, Home or End: the caret moves and the selection's other end stays.
    pub fn extend(&mut self, to: Extend) {
        self.caret = match to {
            Extend::Left => self.prev(self.caret),
            Extend::Right => self.next(self.caret),
            Extend::Home => 0,
            Extend::End => self.text.len(),
        };
    }

    /// Ctrl+X: the selection removed (the shell put it on the clipboard first).
    pub fn cut_selection(&mut self) {
        if self.caret != self.anchor {
            self.cut();
        }
    }

    /// Ctrl+V: text from the clipboard in place of the selection. A one-line field takes it without the blanks
    /// around it and with each line break or tab inside it as one space (an address copied with its newline); the
    /// whole paste is refused when it does not fit, as a typed character is.
    pub fn paste(&mut self, s: &str) {
        let s: String = if self.multi_line {
            s.chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .collect()
        } else {
            s.trim()
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        };
        self.insert(&s);
    }

    /// Text from a physical keyboard: typed character by character (control characters are
    /// dropped, a line break too in a one-line field), each refused once the field is full.
    pub fn type_str(&mut self, s: &str) {
        for c in s.chars() {
            if !c.is_control() || (c == '\n' && self.multi_line) {
                self.apply(Op::Type(c));
            }
        }
    }

    fn cut(&mut self) {
        let (lo, hi) = (self.lo(), self.hi());
        self.text.replace_range(lo..hi, "");
        (self.caret, self.anchor) = (lo, lo);
    }

    fn insert(&mut self, s: &str) {
        let kept = self.text.chars().count() - self.text[self.lo()..self.hi()].chars().count();
        if kept + s.chars().count() > self.max_chars {
            return;
        }
        self.cut();
        self.text.insert_str(self.caret, s);
        self.caret += s.len();
        self.anchor = self.caret;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_all_copy_cut_and_paste() {
        // Audit item 5: Ctrl+A, Shift+arrows, Ctrl+X, Ctrl+V.
        let mut e = TextEdit::line(20);
        e.type_str("play.example");
        e.select_all();
        assert_eq!(e.selected(), "play.example");
        e.paste("  mc.playergency.com\n");
        assert_eq!(e.text(), "mc.playergency.com");
        assert_eq!(e.selected(), "");
        e.extend(Extend::Left);
        e.extend(Extend::Left);
        e.extend(Extend::Left);
        assert_eq!(e.selected(), "com");
        e.cut_selection();
        assert_eq!(e.text(), "mc.playergency.");
        e.paste("a\tb\nc");
        assert_eq!(e.text(), "mc.playergency.a b c");
        e.paste("x");
        assert_eq!(
            e.text(),
            "mc.playergency.a b c",
            "a paste that does not fit is refused whole"
        );
        e.extend(Extend::Home);
        assert_eq!(e.selected(), "mc.playergency.a b c");
        e.apply(Op::Right);
        assert_eq!(e.selected(), "");
        assert_eq!(e.caret(), e.text().len());
    }

    fn type_in(e: &mut TextEdit, s: &str) {
        for c in s.chars() {
            e.apply(Op::Type(c));
        }
    }

    #[test]
    fn typing_inserts_at_the_caret_and_backspace_deletes_before_it() {
        let mut e = TextEdit::line(256);
        type_in(&mut e, "zażółć");
        assert_eq!(e.text(), "zażółć");
        e.apply(Op::Left);
        e.apply(Op::Left);
        type_in(&mut e, "X");
        assert_eq!(e.text(), "zażóXłć");
        e.apply(Op::Backspace);
        e.apply(Op::Backspace);
        assert_eq!(e.text(), "zażłć");
        assert_eq!(e.split(), ("zaż", "łć"));
    }

    #[test]
    fn the_caret_stops_at_both_ends() {
        let mut e = TextEdit::line(256);
        assert!(!e.apply(Op::Left));
        assert!(!e.apply(Op::Backspace));
        type_in(&mut e, "ab");
        assert!(!e.apply(Op::Right));
    }

    #[test]
    fn a_selection_is_replaced_by_typing_and_removed_by_backspace() {
        let mut e = TextEdit::line(256);
        let s = "gęślą jaźń";
        let at = |n: usize| s.char_indices().nth(n).map_or(s.len(), |(i, _)| i);
        e.set(s, 0, at(5));
        type_in(&mut e, "ok");
        assert_eq!(e.text(), "ok jaźń");
        e.set(s, at(10), at(6));
        assert!(e.apply(Op::Backspace));
        assert_eq!(e.text(), "gęślą ");
        e.set("abc", 1, 3);
        e.apply(Op::Left);
        assert_eq!(e.caret(), 1);
        e.set("abc", 1, 3);
        e.apply(Op::Right);
        assert_eq!(e.caret(), 3);
    }

    #[test]
    fn enter_breaks_a_line_only_in_a_multi_line_field_and_length_is_capped() {
        let mut one = TextEdit::line(3);
        type_in(&mut one, "abcd");
        assert_eq!(one.text(), "abc");
        assert!(!one.apply(Op::Enter));
        let mut many = TextEdit::multi_line(10);
        type_in(&mut many, "a");
        many.apply(Op::Enter);
        assert_eq!(many.text(), "a\n");
        assert!(!many.apply(Op::Done));
        assert!(!many.apply(Op::Hide));
        // The limit counts characters: three Polish letters fit a field of three.
        let mut pl = TextEdit::line(3);
        type_in(&mut pl, "ąęłż");
        assert_eq!(pl.text(), "ąęł");
    }

    #[test]
    fn characters_outside_the_basic_plane_move_as_one() {
        let mut e = TextEdit::line(10);
        type_in(&mut e, "a😀");
        e.apply(Op::Left);
        assert_eq!(e.caret(), 1);
        e.apply(Op::Right);
        e.apply(Op::Backspace);
        assert_eq!(e.text(), "a");
    }

    #[test]
    fn the_physical_keyboard_edits_the_same_text() {
        let mut e = TextEdit::line(20);
        e.type_str("ab\u{8}\ncd");
        assert_eq!(
            e.text(),
            "abcd",
            "control characters never land in a one-line field"
        );
        e.to_end(false);
        e.delete_forward();
        assert_eq!(e.text(), "bcd");
        e.to_end(true);
        e.delete_forward();
        assert_eq!((e.text(), e.caret()), ("bcd", 3));
        e.set_text("zażółć gęślą");
        assert_eq!(e.caret(), e.text().len());
        e.set("ż", 1, 1);
        assert_eq!(e.caret(), 0, "a caret inside a character goes to its start");
    }
}
