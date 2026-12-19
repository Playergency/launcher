//! Keeps a game's log (`logs/<instance>-<time>.log`) small when the game repeats itself (TV PC: a pad
//! dropped and Alpha's JInput logged "Failed to poll device" 800 000 times, 111 MB in 1.5 h).
//!
//! Two rules, applied in this order to the redacted lines on their way to the file:
//!
//! 1. **Repeats.** A line, or a block of up to [`MAX_PERIOD`] lines, that comes again right after itself is not
//!    written again; when something else comes (or the run ends) one line says how often it came:
//!    `(repeated 41 times)` or `(previous 4 lines repeated 41 times)`. Blocks matter: JInput's message is four
//!    lines (a date line, the message, two empty ones), so no two neighbours are equal. Fewer than
//!    [`MIN_COLLAPSED`] repeated lines are written as they are (two empty lines stay two empty lines).
//! 2. **Size.** After [`SIZE_CAP`] bytes one marker line is written and the body stops. Only the last
//!    [`TAIL_LINES`] lines (at most [`TAIL_BYTES`]) are kept in memory and written when the run ends, with the
//!    number of lines dropped before them – a crash's stack trace is at the end of a run, so it is kept without
//!    guessing what an exception looks like. A launcher killed before the game ends loses that tail.

use std::collections::VecDeque;

/// The longest block of lines recognised as repeating.
const MAX_PERIOD: usize = 8;
/// Fewer repeated lines than this are written out instead of counted.
const MIN_COLLAPSED: u64 = 3;
/// A game log's body ends here.
pub(crate) const SIZE_CAP: u64 = 32 * 1024 * 1024;
/// The lines kept after the cap, for the end of the log.
const TAIL_LINES: usize = 200;
/// The most memory those lines may take.
const TAIL_BYTES: usize = 256 * 1024;

/// Collapses a line or a short block of lines that repeats without a break.
struct Repeats {
    /// The last lines written, newest last (at most [`MAX_PERIOD`]).
    recent: VecDeque<String>,
    /// The length of the block being matched; 0 = nothing repeats right now.
    period: usize,
    /// Lines of the current, unfinished repeat that matched so far.
    held: Vec<String>,
    /// Whole repeats of the block swallowed.
    count: u64,
}

impl Repeats {
    fn new() -> Self {
        Self {
            recent: VecDeque::with_capacity(MAX_PERIOD),
            period: 0,
            held: Vec::new(),
            count: 0,
        }
    }

    fn remember(&mut self, line: &str) {
        if self.recent.len() == MAX_PERIOD {
            self.recent.pop_front();
        }
        self.recent.push_back(line.to_string());
    }

    /// Ends the running repeat: its count (or, for a short one, the lines themselves), then the lines of an
    /// unfinished repeat.
    fn flush(&mut self, out: &mut Vec<String>) {
        let period = std::mem::take(&mut self.period);
        let count = std::mem::take(&mut self.count);
        if count > 0 {
            if count * period as u64 >= MIN_COLLAPSED {
                out.push(marker(period, count));
                // The count stands between what was written and what comes: nothing repeats across it.
                self.recent.clear();
            } else {
                let start = self.recent.len() - period;
                let block: Vec<String> = self.recent.iter().skip(start).cloned().collect();
                for line in std::iter::repeat_n(block, count as usize).flatten() {
                    self.remember(&line);
                    out.push(line);
                }
            }
        }
        for line in std::mem::take(&mut self.held) {
            self.remember(&line);
            out.push(line);
        }
    }

    /// One piece of output (a whole line ends with `\n`); what is ready for the file goes to `out`.
    fn push(&mut self, piece: String, out: &mut Vec<String>) {
        if !piece.ends_with('\n') {
            // A piece of an over-long line: never compared, and nothing repeats across it.
            self.flush(out);
            self.recent.clear();
            out.push(piece);
            return;
        }
        if self.period > 0 {
            let expected = &self.recent[self.recent.len() - self.period + self.held.len()];
            if *expected == piece {
                self.held.push(piece);
                if self.held.len() == self.period {
                    self.held.clear();
                    self.count += 1;
                }
                return;
            }
            self.flush(out);
        }
        // The nearest earlier copy of this line decides the block's length.
        let len = self.recent.len();
        if let Some(period) = (1..=len).find(|p| self.recent[len - p] == piece) {
            self.period = period;
            if period == 1 {
                self.count = 1;
            } else {
                self.held.push(piece);
            }
            return;
        }
        self.remember(&piece);
        out.push(piece);
    }
}

fn marker(period: usize, count: u64) -> String {
    let times = if count == 1 { "time" } else { "times" };
    if period == 1 {
        format!("(repeated {count} {times})\n")
    } else {
        format!("(previous {period} lines repeated {count} {times})\n")
    }
}

/// What a game's output goes through before its log file: repeats collapsed, then the size cap (module docs).
pub(crate) struct LogCap {
    repeats: Repeats,
    cap: u64,
    written: u64,
    capped: bool,
    tail: VecDeque<String>,
    tail_bytes: usize,
    dropped: u64,
}

impl LogCap {
    pub(crate) fn new(cap: u64) -> Self {
        Self {
            repeats: Repeats::new(),
            cap,
            written: 0,
            capped: false,
            tail: VecDeque::new(),
            tail_bytes: 0,
            dropped: 0,
        }
    }

    /// Feeds one piece of redacted output (as `LineRedactor` gives them); returns what to write to the file now.
    pub(crate) fn push(&mut self, piece: String) -> Vec<String> {
        let mut ready = Vec::new();
        self.repeats.push(piece, &mut ready);
        self.limit(ready)
    }

    /// The run is over: the open repeat's count and, after the cap, the kept end of the log.
    pub(crate) fn finish(&mut self) -> Vec<String> {
        let mut ready = Vec::new();
        self.repeats.flush(&mut ready);
        let mut out = self.limit(ready);
        if self.capped {
            if self.dropped > 0 {
                let lines = if self.dropped == 1 { "line" } else { "lines" };
                out.push(format!(
                    "(playergency-launcher: {} {lines} left out; the end of the output follows)\n",
                    self.dropped
                ));
            }
            out.extend(std::mem::take(&mut self.tail));
            self.tail_bytes = 0;
        }
        out
    }

    fn limit(&mut self, ready: Vec<String>) -> Vec<String> {
        let mut out = Vec::new();
        for piece in ready {
            if !self.capped {
                if self.written + piece.len() as u64 <= self.cap {
                    self.written += piece.len() as u64;
                    out.push(piece);
                    continue;
                }
                self.capped = true;
                out.push(format!(
                    "(playergency-launcher: this log reached {} MB; only the last {TAIL_LINES} lines of the rest \
                     are written, when the game exits)\n",
                    self.cap / (1024 * 1024)
                ));
            }
            self.keep(piece);
        }
        out
    }

    fn keep(&mut self, piece: String) {
        self.tail_bytes += piece.len();
        self.tail.push_back(piece);
        while self.tail.len() > TAIL_LINES || (self.tail_bytes > TAIL_BYTES && self.tail.len() > 1)
        {
            if let Some(gone) = self.tail.pop_front() {
                self.tail_bytes -= gone.len();
                self.dropped += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `lines` (each gets its line break) and returns the file's text.
    fn through(cap: u64, lines: &[&str]) -> String {
        let mut log = LogCap::new(cap);
        let mut text = String::new();
        for line in lines {
            text.extend(log.push(format!("{line}\n")));
        }
        text.extend(log.finish());
        text
    }

    #[test]
    fn a_repeated_line_is_written_once_with_its_count() {
        let mut lines = vec!["start"];
        lines.extend(std::iter::repeat_n("Failed to poll device (19)", 1000));
        lines.push("stop");
        assert_eq!(
            through(SIZE_CAP, &lines),
            "start\nFailed to poll device (19)\n(repeated 999 times)\nstop\n"
        );
        // The count is written when the run ends too.
        assert_eq!(
            through(SIZE_CAP, &["a", "a", "a", "a", "a"]),
            "a\n(repeated 4 times)\n"
        );
    }

    #[test]
    fn a_few_repeats_stay_as_they_are() {
        // Two empty lines after a message, a line said three times: nothing to save, so nothing changes.
        let text = "one\n\n\ntwo\ntwo\ntwo\nthree\n";
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(through(SIZE_CAP, &lines), text);
        // A line that only comes back later is not a repeat.
        assert_eq!(through(SIZE_CAP, &["a", "b", "a", "c"]), "a\nb\na\nc\n");
    }

    /// The real case: JInput's message is a block of four lines whose date line changes once a second.
    #[test]
    fn a_repeated_block_of_lines_is_counted() {
        let mut lines = vec!["[Client thread] game started"];
        for second in [53, 54] {
            for _ in 0..37 {
                lines.push(if second == 53 {
                    "Dec 01, 2026 5:03:53 PM net.java.games.input.ControllerEnvironment log"
                } else {
                    "Dec 01, 2026 5:03:54 PM net.java.games.input.ControllerEnvironment log"
                });
                lines.push("INFO: Failed to poll device: Failed to get device key states (19)");
                lines.push("");
                lines.push("");
            }
        }
        lines.push("Stopping!");
        assert_eq!(
            through(SIZE_CAP, &lines),
            "[Client thread] game started\n\
             Dec 01, 2026 5:03:53 PM net.java.games.input.ControllerEnvironment log\n\
             INFO: Failed to poll device: Failed to get device key states (19)\n\n\n\
             (previous 4 lines repeated 36 times)\n\
             Dec 01, 2026 5:03:54 PM net.java.games.input.ControllerEnvironment log\n\
             INFO: Failed to poll device: Failed to get device key states (19)\n\n\n\
             (previous 4 lines repeated 36 times)\n\
             Stopping!\n"
        );
    }

    #[test]
    fn a_repeat_that_breaks_half_way_loses_no_line() {
        assert_eq!(
            through(SIZE_CAP, &["a", "b", "c", "a", "b", "x", "a", "b", "c"]),
            "a\nb\nc\na\nb\nx\na\nb\nc\n"
        );
        // Whole repeats are counted, the unfinished one is written out.
        assert_eq!(
            through(SIZE_CAP, &["a", "b", "a", "b", "a", "b", "a", "x"]),
            "a\nb\n(previous 2 lines repeated 2 times)\na\nx\n"
        );
    }

    #[test]
    fn a_piece_of_an_over_long_line_passes_untouched() {
        let mut log = LogCap::new(SIZE_CAP);
        let mut text = String::new();
        for piece in ["same\n", "same", "same", "same\n", "same\n"] {
            text.extend(log.push(piece.to_string()));
        }
        text.extend(log.finish());
        assert_eq!(text, "same\nsamesamesame\nsame\n");
    }

    #[test]
    fn after_the_cap_only_the_end_is_kept() {
        let lines: Vec<String> = (0..1000).map(|i| format!("line {i:04}")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        // Ten bytes a line: room for 50 of them.
        let text = through(500, &lines);
        let got: Vec<&str> = text.lines().collect();
        assert_eq!(got.len(), 50 + 1 + 1 + TAIL_LINES);
        assert_eq!((got[0], got[49]), ("line 0000", "line 0049"));
        assert!(got[50].contains("this log reached"), "{}", got[50]);
        assert_eq!(
            got[51],
            "(playergency-launcher: 750 lines left out; the end of the output follows)"
        );
        assert_eq!((got[52], got[251]), ("line 0800", "line 0999"));
    }

    #[test]
    fn a_log_under_the_cap_is_unchanged_and_the_end_is_bounded() {
        let text = through(500, &["a", "b", "c"]);
        assert_eq!(text, "a\nb\nc\n");
        // Just over the cap: the marker, then everything else at the end, nothing counted as left out.
        let text = through(4, &["a", "b", "c", "d"]);
        assert!(text.starts_with("a\nb\n(playergency-launcher: this log reached 0 MB"));
        assert!(text.ends_with(")\nc\nd\n"), "{text}");
        // The kept end is bounded in bytes as well as in lines.
        let long = "x".repeat(60_000);
        let mut log = LogCap::new(0);
        let mut written = 0;
        for i in 0..50 {
            written += log.push(format!("{i}{long}\n")).concat().len();
        }
        assert!(log.tail_bytes <= TAIL_BYTES && log.tail.len() == 4);
        let end = log.finish().concat();
        assert!(end.contains("46 lines left out"), "{}", &end[..120]);
        assert!(written + end.len() < TAIL_BYTES + 400);
    }
}
