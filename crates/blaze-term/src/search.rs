//! Finding text in a terminal's scrollback, with alacritty's own search (wrapped rows and
//! wide characters included).

use std::time::{Duration, Instant};

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// At most this many matches are found (and highlighted).
pub(crate) const MATCH_CAP: usize = 10_000;
/// While the program keeps printing, matches are found again at most this often.
pub(crate) const REFIND_EVERY: Duration = Duration::from_millis(300);
/// History rows remembered at each find, to tell how far the lines moved by the next one:
/// the last few, and one every so often above them.
const PROBE_LAST: usize = 32;
const PROBE_EVERY: usize = 256;
/// Past this many lines scrolled between two finds, everything is searched again.
const MAX_SHIFT: usize = 5_000;

/// Where a terminal's search is: the match it's on (0-based) and how many there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchStatus {
    pub current: Option<usize>,
    pub total: usize,
    /// The count stopped at its cap.
    pub capped: bool,
}

/// Every match of `regex` in the scrollback and screen, top to bottom, at most `cap`. True
/// if there were more.
pub(crate) fn all_matches<T>(
    term: &Term<T>,
    regex: &mut RegexSearch,
    cap: usize,
) -> (Vec<Match>, bool) {
    let start = Point::new(term.topmost_line(), Column(0));
    matches_between(term, regex, start, bottom_right(term), cap)
}

/// Every match from `start` to `end`, at most `cap`. True if there were more.
fn matches_between<T>(
    term: &Term<T>,
    regex: &mut RegexSearch,
    start: Point,
    end: Point,
    cap: usize,
) -> (Vec<Match>, bool) {
    let mut matches: Vec<Match> = RegexIter::new(start, end, Direction::Right, term, regex)
        .take(cap + 1)
        .collect();
    let capped = matches.len() > cap;
    matches.truncate(cap);
    (matches, capped)
}

fn bottom_right<T>(term: &Term<T>) -> Point {
    Point::new(term.bottommost_line(), term.last_column())
}

/// A match moved up `lines` lines.
fn moved_up(m: &Match, lines: i32) -> Match {
    let up = |p: &Point| Point::new(Line(p.line.0 - lines), p.column);
    up(m.start())..=up(m.end())
}

/// A hash of a row's text (and whether it wraps onto the next).
fn row_hash<T>(term: &Term<T>, line: Line) -> u64 {
    let row = &term.grid()[line];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for cell in &row[..] {
        hash = (hash ^ u64::from(u32::from(cell.c))).wrapping_mul(0x0100_0000_01b3);
    }
    hash ^ u64::from(row[term.last_column()].flags.contains(Flags::WRAPLINE))
}

/// What the scrollback looked like at a find: enough to tell, at the next one, how many
/// lines scrolled into the history in between. Rows already in the history never change,
/// so their matches can be kept.
#[derive(Default)]
struct Seen {
    cols: usize,
    screen: usize,
    /// Lines in the history.
    history: usize,
    /// (distance from the top, [`row_hash`]) of some history rows.
    probe: Vec<(usize, u64)>,
}

impl Seen {
    fn now<T>(term: &Term<T>) -> Self {
        let history = term.history_size();
        let mut rows: Vec<usize> = (0..history)
            .step_by(PROBE_EVERY)
            .chain(history.saturating_sub(PROBE_LAST)..history)
            .collect();
        rows.sort_unstable();
        rows.dedup();
        let top = term.topmost_line().0;
        let probe = rows
            .into_iter()
            .map(|d| (d, row_hash(term, Line(top + d as i32))))
            .collect();
        Self {
            cols: term.columns(),
            screen: term.screen_lines(),
            history,
            probe,
        }
    }

    /// Lines scrolled into the history since this was seen. None when that can't be told:
    /// resized, history cleared, or more than [`MAX_SHIFT`] lines.
    fn scrolled<T>(&self, term: &Term<T>) -> Option<i32> {
        if self.probe.is_empty()
            || self.cols != term.columns()
            || self.screen != term.screen_lines()
        {
            return None;
        }
        let history = term.history_size();
        let top = term.topmost_line().0;
        // `dropped`: rows that fell off the top of a full history since.
        for dropped in 0..=self.history.min(MAX_SHIFT) {
            let mut alive = self
                .probe
                .iter()
                .rev()
                .take_while(|(d, _)| *d >= dropped)
                .peekable();
            alive.peek()?;
            let same = alive.all(|&(d, hash)| {
                let at = d - dropped;
                at < history && row_hash(term, Line(top + at as i32)) == hash
            });
            if same {
                return (history + dropped)
                    .checked_sub(self.history)
                    .map(|lines| lines as i32);
            }
        }
        None
    }
}

/// A search in one terminal.
pub(crate) struct Search {
    regex: RegexSearch,
    pub(crate) matches: Vec<Match>,
    capped: bool,
    current: Option<usize>,
    /// The scrollback when the matches were found.
    seen: Seen,
    /// When the matches were found, and the program's last output then.
    pub(crate) found_at: Instant,
    pub(crate) output_seen: Instant,
    /// Rows searched by the last find.
    pub(crate) scanned: usize,
}

impl Search {
    /// A search for `pattern` (regex syntax), with nothing found yet.
    pub(crate) fn new(pattern: &str) -> Result<Self, String> {
        let regex = RegexSearch::new(pattern).map_err(|e| e.to_string())?;
        let now = Instant::now();
        Ok(Self {
            regex,
            matches: Vec::new(),
            capped: false,
            current: None,
            seen: Seen::default(),
            found_at: now,
            output_seen: now,
            scanned: 0,
        })
    }

    /// Find every match again. The current one stays the same match, even as the program
    /// prints and lines scroll up; with none yet, the newest match becomes current. Rows
    /// that were already in the history keep their matches: only the rest is searched.
    pub(crate) fn refind<T>(&mut self, term: &Term<T>) {
        let current = self
            .current
            .and_then(|i| self.matches.get(i))
            .map(|m| *m.start());
        let top = term.topmost_line();
        let end = bottom_right(term);
        let scrolled = if self.capped {
            None
        } else {
            self.seen.scrolled(term)
        };
        let spot = match scrolled {
            Some(lines) => {
                // Search again from the start of the line that was the screen's first.
                let first = Point::new(Line(-lines).max(top), Column(0));
                let from = term.line_search_left(first);
                let kept: Vec<Match> = self
                    .matches
                    .iter()
                    .map(|m| moved_up(m, lines))
                    .filter(|m| m.start().line >= top && *m.end() < from)
                    .collect();
                let room = MATCH_CAP - kept.len();
                let (more, capped) = matches_between(term, &mut self.regex, from, end, room);
                self.matches = kept;
                self.matches.extend(more);
                self.capped = capped;
                self.scanned = (end.line.0 - from.line.0 + 1) as usize;
                current.map(|p| Point::new(Line(p.line.0 - lines), p.column))
            }
            None => {
                // The lines can't be followed: keep the distance from the top.
                let old_top = -(self.seen.history as i32);
                let spot = current.map(|p| Point::new(Line(top.0 + p.line.0 - old_top), p.column));
                (self.matches, self.capped) = all_matches(term, &mut self.regex, MATCH_CAP);
                self.scanned = (end.line.0 - top.0 + 1) as usize;
                spot
            }
        };
        self.current = match spot {
            Some(spot) => self
                .matches
                .iter()
                .position(|m| *m.start() >= spot)
                .or(self.matches.len().checked_sub(1)),
            None => self.matches.len().checked_sub(1),
        };
        self.seen = Seen::now(term);
        self.found_at = Instant::now();
    }

    /// Go to the next (down, newer) or previous match, wrapping, and scroll it into view.
    pub(crate) fn step<T: EventListener>(&mut self, term: &mut Term<T>, forward: bool) {
        let len = self.matches.len();
        if len == 0 {
            return;
        }
        let i = match (self.current, forward) {
            (Some(i), true) => (i + 1) % len,
            (Some(i), false) => (i + len - 1) % len,
            (None, true) => 0,
            (None, false) => len - 1,
        };
        self.current = Some(i);
        term.scroll_to_point(*self.matches[i].start());
    }

    /// Scroll the current match into view, if there is one.
    pub(crate) fn show_current<T: EventListener>(&self, term: &mut Term<T>) {
        if let Some(m) = self.current.and_then(|i| self.matches.get(i)) {
            term.scroll_to_point(*m.start());
        }
    }

    pub(crate) fn status(&self) -> SearchStatus {
        SearchStatus {
            current: self.current,
            total: self.matches.len(),
            capped: self.capped,
        }
    }

    /// The matches on lines `top..=bottom`, each with whether it is the current one.
    pub(crate) fn in_view(&self, top: Line, bottom: Line) -> Vec<(Match, bool)> {
        let first = self.matches.partition_point(|m| m.end().line < top);
        self.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(_, m)| m.start().line <= bottom)
            .map(|(k, m)| (m.clone(), self.current == Some(first + k)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::GridSize;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::{Config, Term};
    use alacritty_terminal::vte::ansi::Processor;

    /// A 10 × 4 terminal that has been sent `bytes`.
    fn term_with(bytes: &str) -> Term<VoidListener> {
        let size = GridSize { cols: 10, rows: 4 };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, bytes.as_bytes());
        term
    }

    fn search(term: &Term<VoidListener>, pattern: &str) -> Search {
        let mut search = Search::new(pattern).expect("a good pattern");
        search.refind(term);
        search
    }

    #[test]
    fn every_match_in_the_scrollback_is_found() {
        let term = term_with("x1\r\nx2\r\nx3\r\nx4\r\nx5\r\nx6");
        let found = search(&term, "(?i)x");
        assert_eq!(
            found.status(),
            SearchStatus {
                current: Some(5),
                total: 6,
                capped: false
            }
        );
    }

    #[test]
    fn case_follows_the_pattern_flags() {
        let term = term_with("Foo foo");
        assert_eq!(search(&term, "(?-i)Foo").status().total, 1);
        assert_eq!(search(&term, "(?i)FOO").status().total, 2);
    }

    #[test]
    fn a_match_across_a_wrapped_row_is_found() {
        let term = term_with("abcdefgh needle");
        let found = search(&term, "(?i)needle");
        assert_eq!(found.status().total, 1);
        let m = &found.matches[0];
        assert_eq!(*m.start(), Point::new(Line(0), Column(9)));
        assert_eq!(*m.end(), Point::new(Line(1), Column(4)));
    }

    #[test]
    fn wide_characters_put_the_match_on_the_right_cells() {
        let term = term_with("日本 foo");
        let found = search(&term, "(?i)foo");
        assert_eq!(found.matches[0].start().column, Column(5));
    }

    #[test]
    fn stepping_wraps_and_scrolls_the_match_into_view() {
        let lines: Vec<String> = (0..10).map(|i| format!("x{i}")).collect();
        let mut term = term_with(&lines.join("\r\n"));
        let mut found = search(&term, "(?i)x");
        assert_eq!(found.status().current, Some(9));
        found.step(&mut term, true);
        assert_eq!(found.status().current, Some(0));
        assert!(term.grid().display_offset() > 0, "x0 is scrolled into view");
        found.step(&mut term, false);
        assert_eq!(found.status().current, Some(9));
        assert_eq!(term.grid().display_offset(), 0);
    }

    #[test]
    fn new_output_finds_again_and_keeps_the_current_one() {
        let mut term = term_with("x1\r\nx2\r\nx3");
        let mut found = search(&term, "(?i)x");
        assert_eq!(found.status().current, Some(2));
        found.step(&mut term, false);
        assert_eq!(found.status().current, Some(1));
        // Two more lines: "x1" scrolls into the history and every line moves up one.
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"\r\nx4\r\nx5");
        assert_eq!(term.topmost_line(), Line(-1));
        found.refind(&term);
        let status = found.status();
        assert_eq!(status.total, 5);
        assert_eq!(status.current, Some(1), "still on x2");
        assert_eq!(found.matches[1].start().line, Line(0));
    }

    /// A 10 × 4 terminal keeping `history` lines of scrollback, sent `bytes`.
    fn term_with_history(bytes: &str, history: usize) -> Term<VoidListener> {
        let size = GridSize { cols: 10, rows: 4 };
        let config = Config {
            scrolling_history: history,
            ..Default::default()
        };
        let mut term = Term::new(config, &size, VoidListener);
        print(&mut term, bytes);
        term
    }

    fn print(term: &mut Term<VoidListener>, bytes: &str) {
        let mut parser: Processor = Processor::new();
        parser.advance(term, bytes.as_bytes());
    }

    /// "x{from}" up to "x{to - 1}", one per line.
    fn lines(from: usize, to: usize) -> String {
        let all: Vec<String> = (from..to).map(|i| format!("x{i}")).collect();
        all.join("\r\n")
    }

    /// The text of the line the current match starts on.
    fn current_text(found: &Search, term: &Term<VoidListener>) -> String {
        let m = &found.matches[found.status().current.expect("a current match")];
        let row = &term.grid()[m.start().line];
        let text: String = row[..].iter().map(|c| c.c).collect();
        text.trim_end().to_owned()
    }

    #[test]
    fn the_current_match_stays_put_when_the_history_is_full() {
        // 20 lines of history: x0..x29 keeps x6..x25 there and x26..x29 on screen.
        let mut term = term_with_history(&lines(0, 30), 20);
        let mut found = search(&term, "(?i)x");
        for _ in 0..9 {
            found.step(&mut term, false);
        }
        assert_eq!(current_text(&found, &term), "x20");
        // Three more lines push x6..x8 out of the history.
        print(&mut term, "\r\nx30\r\nx31\r\nx32");
        found.refind(&term);
        assert_eq!(found.status().total, 24);
        assert_eq!(current_text(&found, &term), "x20");
    }

    #[test]
    fn new_output_is_searched_without_the_old_history() {
        let mut term = term_with_history(&lines(0, 60), 100);
        let mut found = search(&term, "(?i)x");
        print(&mut term, "\r\nx60\r\nx61");
        found.refind(&term);
        assert_eq!(found.status().total, 62);
        assert!(
            found.scanned <= 4 + 2,
            "searched {} rows again",
            found.scanned
        );
    }

    #[test]
    fn finding_again_matches_a_fresh_search() {
        let mut term = term_with_history("", 12);
        let mut found = search(&term, "(?i)needle");
        let filler = "c\r\n".repeat(15);
        let steps = [
            "needle a\r\n",
            "a long line with a needle in it\r\n",
            "b\r\nneedle\r\n",
            "x needle",
            "\rneedle redrawn",
            "\r\nwrapped needleneedle across rows\r\n",
            filler.as_str(),
            "last needle",
            "\r\nneedle\r\nneedle",
        ];
        for bytes in steps {
            print(&mut term, bytes);
            found.refind(&term);
            let fresh = search(&term, "(?i)needle");
            assert_eq!(found.matches, fresh.matches, "after {bytes:?}");
        }
    }

    #[test]
    fn a_bad_pattern_is_an_error() {
        let err = Search::new("(").err().expect("an error");
        assert!(!err.is_empty());
    }
}
