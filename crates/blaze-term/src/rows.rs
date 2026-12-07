//! Reading a line of the terminal as text, for finding links: rows the terminal wrapped are
//! joined, and every character remembers the cells it was drawn in.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::Flags;

use crate::links::Found;

/// The line through one row of the view, rows the terminal wrapped joined together.
pub(crate) struct LineText {
    /// Trailing blanks dropped.
    pub text: String,
    /// For char `i` of `text`: (row in the view, first column, width in cells). Joined rows
    /// can lie outside the view: above it they are negative, below it past the last row.
    pub cells: Vec<(i32, usize, usize)>,
}

impl LineText {
    /// The char drawn in cell (`row`, `col`), counting both halves of a wide character.
    pub fn char_at(&self, row: i32, col: usize) -> Option<usize> {
        self.cells
            .iter()
            .position(|&(r, c, w)| r == row && (c..c + w).contains(&col))
    }
}

/// The text through `row` of the view (honours scrolling back).
pub(crate) fn line_through<T: EventListener>(term: &Term<T>, row: usize) -> LineText {
    let grid = term.grid();
    let offset = grid.display_offset() as i32;
    let cols = grid.columns();
    let (top, bottom) = (term.topmost_line().0, term.bottommost_line().0);
    let mut line = LineText {
        text: String::new(),
        cells: Vec::new(),
    };
    let here = row as i32 - offset;
    if !(top..=bottom).contains(&here) {
        return line;
    }
    let wraps = |l: i32| {
        grid[Line(l)][Column(cols - 1)]
            .flags
            .contains(Flags::WRAPLINE)
    };
    let mut first = here;
    while first > top && wraps(first - 1) {
        first -= 1;
    }
    let mut last = here;
    while last < bottom && wraps(last) {
        last += 1;
    }
    for l in first..=last {
        let cells = &grid[Line(l)];
        for col in 0..cols {
            let cell = &cells[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            line.text.push(cell.c);
            line.cells.push((l + offset, col, width));
        }
    }
    while line.text.ends_with(' ') {
        line.text.pop();
        line.cells.pop();
    }
    line
}

/// The cells `found` covers, one (row, first column, end column) per row it is on.
pub(crate) fn link_cells(line: &LineText, found: &Found) -> Vec<(i32, usize, usize)> {
    let mut spans: Vec<(i32, usize, usize)> = Vec::new();
    for &(row, col, width) in line.cells.get(found.start..found.end).unwrap_or(&[]) {
        match spans.last_mut() {
            Some((r, _, end)) if *r == row && *end == col => *end = col + width,
            _ => spans.push((row, col, col + width)),
        }
    }
    spans
}

/// The link a program marked on purpose (OSC 8) at char `at`: its address and the chars
/// `start..end` that carry the same link.
pub(crate) fn hyperlink_span<T: EventListener>(
    term: &Term<T>,
    line: &LineText,
    at: usize,
) -> Option<(String, usize, usize)> {
    let grid = term.grid();
    let offset = grid.display_offset() as i32;
    let link_of = |i: usize| {
        let (row, col, _) = line.cells[i];
        grid[Line(row - offset)][Column(col)].hyperlink()
    };
    let link = link_of(at)?;
    let mut start = at;
    while start > 0 && link_of(start - 1).as_ref() == Some(&link) {
        start -= 1;
    }
    let mut end = at + 1;
    while end < line.cells.len() && link_of(end).as_ref() == Some(&link) {
        end += 1;
    }
    Some((link.uri().to_owned(), start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::link_at;
    use crate::terminal::GridSize;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::grid::Scroll;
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

    #[test]
    fn wrapped_rows_read_as_one_line() {
        let term = term_with("ab https://x.org/abc");
        let line = line_through(&term, 1);
        assert_eq!(line.text, "ab https://x.org/abc");
        assert_eq!(line_through(&term, 0).text, line.text);
        let found = link_at(&line.text, 5, None).expect("link");
        assert_eq!(link_cells(&line, &found), vec![(0, 3, 10), (1, 0, 10)]);
    }

    #[test]
    fn wide_characters_map_to_their_first_cell() {
        let term = term_with("日本 a.rs");
        let line = line_through(&term, 0);
        assert_eq!(line.text, "日本 a.rs");
        assert_eq!(line.cells[0], (0, 0, 2));
        assert_eq!(line.cells[3], (0, 5, 1));
        // The second half of a wide character belongs to it.
        assert_eq!(line.char_at(0, 1), Some(0));
        assert_eq!(line.char_at(0, 5), Some(3));
        assert_eq!(line.char_at(1, 0), None);
        let both = crate::links::Found {
            start: 0,
            end: 2,
            target: crate::links::LinkTarget::Web(String::new()),
        };
        assert_eq!(link_cells(&line, &both), vec![(0, 0, 4)]);
    }

    #[test]
    fn rows_scrolled_back_are_read() {
        let mut term = term_with("line 1\r\nline 2\r\nline 3\r\nline 4\r\nline 5\r\nline 6");
        assert_eq!(line_through(&term, 0).text, "line 3");
        term.scroll_display(Scroll::Delta(2));
        let line = line_through(&term, 0);
        assert_eq!(line.text, "line 1");
        assert_eq!(line.cells[0], (0, 0, 1));
    }
}
