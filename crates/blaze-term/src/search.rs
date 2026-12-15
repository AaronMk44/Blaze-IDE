//! Finding text in a terminal's scrollback, with alacritty's own search (wrapped rows and
//! wide characters included).

use std::time::{Duration, Instant};

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};

/// At most this many matches are found (and highlighted).
pub(crate) const MATCH_CAP: usize = 10_000;
/// While the program keeps printing, matches are found again at most this often.
pub(crate) const REFIND_EVERY: Duration = Duration::from_millis(300);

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
    let end = Point::new(term.bottommost_line(), term.last_column());
    let mut matches: Vec<Match> = RegexIter::new(start, end, Direction::Right, term, regex)
        .take(cap + 1)
        .collect();
    let capped = matches.len() > cap;
    matches.truncate(cap);
    (matches, capped)
}

/// A search in one terminal.
pub(crate) struct Search {
    regex: RegexSearch,
    pub(crate) matches: Vec<Match>,
    capped: bool,
    current: Option<usize>,
    /// The topmost line when the matches were found: a match's place is its distance from it.
    top: i32,
    /// When the matches were found, and the program's last output then.
    pub(crate) found_at: Instant,
    pub(crate) output_seen: Instant,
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
            top: 0,
            found_at: now,
            output_seen: now,
        })
    }

    /// Find every match again. The current one stays the same match (by its distance from
    /// the top of the scrollback); with none yet, the newest match becomes current.
    pub(crate) fn refind<T>(&mut self, term: &Term<T>) {
        let old = self.current.and_then(|i| self.matches.get(i)).map(|m| {
            let at = *m.start();
            (at.line.0 - self.top, at.column)
        });
        (self.matches, self.capped) = all_matches(term, &mut self.regex, MATCH_CAP);
        self.top = term.topmost_line().0;
        self.found_at = Instant::now();
        self.current = match old {
            Some((distance, column)) => {
                let spot = Point::new(Line(self.top + distance), column);
                self.matches
                    .iter()
                    .position(|m| *m.start() >= spot)
                    .or(self.matches.len().checked_sub(1))
            }
            None => self.matches.len().checked_sub(1),
        };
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

    #[test]
    fn a_bad_pattern_is_an_error() {
        let err = Search::new("(").err().expect("an error");
        assert!(!err.is_empty());
    }
}
