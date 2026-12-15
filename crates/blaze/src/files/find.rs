//! Matching text for every search: find in files, and the find bars in code tabs and
//! terminals. The search box and its toggles become one `regex` pattern.

use std::ops::Range;

use regex::{Regex, RegexBuilder};

use super::load::TextFile;

/// The find bars count (and highlight) at most this many matches.
pub const FIND_CAP: usize = 10_000;
/// Characters of context kept before the first match when a long line is cut.
const BEFORE_MATCH: usize = 40;

/// The toggles next to a search box. All off: plain text, any case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
    /// The query is a regular expression, not plain text.
    pub regex: bool,
}

/// The query and toggles as a regular expression. Case is set with an inline flag, so the
/// terminal's search (which guesses case from the text otherwise) follows the toggle too.
pub fn pattern(query: &str, opts: FindOptions) -> String {
    let case = if opts.match_case { "(?-i)" } else { "(?i)" };
    let body = if opts.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    if opts.whole_word {
        format!(r"{case}\b(?:{body})\b")
    } else {
        format!("{case}{body}")
    }
}

/// The query as a regex. A bad one gives its error in one line ("unclosed group").
pub fn compile(query: &str, opts: FindOptions) -> Result<Regex, String> {
    RegexBuilder::new(&pattern(query, opts))
        .size_limit(1 << 20)
        .build()
        .map_err(|e| {
            let text = e.to_string();
            let last = text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim();
            last.strip_prefix("error: ").unwrap_or(last).to_owned()
        })
}

/// Every match in a file, as (line, byte range in that line), skipping empty ones. A match
/// that runs past its line is cut at the line's end. Stops at `cap`; true if it did.
pub fn find_in_text(
    text: &TextFile,
    regex: &Regex,
    cap: usize,
) -> (Vec<(usize, Range<usize>)>, bool) {
    let mut hits = Vec::new();
    for m in regex.find_iter(&text.text) {
        let (line, start) = text.position(m.start());
        let Some(bounds) = text.lines.get(line) else {
            continue;
        };
        let end = m.end().min(bounds.end) - bounds.start;
        if start >= end {
            continue;
        }
        if hits.len() == cap {
            return (hits, true);
        }
        hits.push((line, start..end));
    }
    (hits, false)
}

/// A line to show in a list of results: tabs as spaces, no leading space, and cut to about
/// `max_chars` around the first match (with `…` where cut). `ranges` (byte ranges in `line`)
/// come back moved to match the new text.
pub fn excerpt(
    line: &str,
    ranges: &[Range<usize>],
    max_chars: usize,
) -> (String, Vec<Range<usize>>) {
    // Same length in bytes, so the ranges still fit.
    let spaced = line.replace('\t', " ");
    // Leading space is dropped, but not where a match starts in it.
    let first = ranges.first().map_or(usize::MAX, |r| r.start);
    let lead = (spaced.len() - spaced.trim_start().len()).min(first);
    let rest = &spaced[lead..];
    let total = rest.chars().count();
    let (start, end) = if total <= max_chars {
        (0, rest.len())
    } else {
        let first = ranges
            .first()
            .map_or(0, |r| r.start.saturating_sub(lead).min(rest.len()));
        let first = (0..=first)
            .rev()
            .find(|&i| rest.is_char_boundary(i))
            .unwrap_or(0);
        let before = rest[..first].chars().count();
        let from = before.saturating_sub(BEFORE_MATCH).min(total - max_chars);
        let byte_at = |n: usize| rest.char_indices().nth(n).map_or(rest.len(), |(b, _)| b);
        (byte_at(from), byte_at(from + max_chars))
    };
    let mut text = String::with_capacity(end - start + 6);
    if start > 0 {
        text.push('…');
    }
    let shift = text.len();
    text.push_str(&rest[start..end]);
    if end < rest.len() {
        text.push('…');
    }
    let moved = ranges
        .iter()
        .filter_map(|r| {
            let a = r.start.saturating_sub(lead).clamp(start, end);
            let b = r.end.saturating_sub(lead).clamp(start, end);
            (a < b).then(|| a - start + shift..b - start + shift)
        })
        .collect();
    (text, moved)
}

/// A find bar's state: open or not, its text and its Aa toggle.
#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    pub query: String,
    pub match_case: bool,
    /// Give the box the keyboard, with its text selected, when next drawn.
    focus: bool,
    /// The box's id, when it had the keyboard at the end of the last frame it was drawn.
    pub keys: Option<egui::Id>,
    /// Terminals: when the text last changed (egui time, seconds). The search runs once
    /// typing pauses.
    pub pending: Option<f64>,
}

impl FindBar {
    /// Show the bar (or keep it shown) and put the keyboard in its box, text selected.
    pub fn open_now(&mut self) {
        self.open = true;
        self.focus = true;
    }

    /// Plain text, by the bar's Aa toggle.
    pub fn options(&self) -> FindOptions {
        FindOptions {
            match_case: self.match_case,
            ..Default::default()
        }
    }

    /// True once after [`Self::open_now`]: the box should take the keyboard.
    pub fn take_focus(&mut self) -> bool {
        std::mem::take(&mut self.focus)
    }
}

/// What a code tab's find bar found in the file shown.
#[derive(Default)]
pub struct Found {
    /// (line, byte range in that line), in order.
    pub hits: Vec<(usize, Range<usize>)>,
    /// Index into `hits` of the match the bar is on.
    pub current: Option<usize>,
    /// Stopped at [`FIND_CAP`].
    pub capped: bool,
    /// The first line in view (written by the code view each frame).
    pub top: usize,
    /// What `hits` were found for: the text's address and line count, the query and Aa.
    key: Option<(usize, usize, String, bool)>,
}

impl Found {
    /// Find again if the text, the query or Aa changed. The current match is then the first
    /// at or below the top line in view. True if it found again.
    pub fn refresh(&mut self, text: &TextFile, bar: &FindBar) -> bool {
        let key = (
            text as *const TextFile as usize,
            text.lines.len(),
            bar.query.clone(),
            bar.match_case,
        );
        if self.key.as_ref() == Some(&key) {
            return false;
        }
        self.key = Some(key);
        (self.hits, self.capped) = match compile(&bar.query, bar.options()) {
            Ok(regex) if !bar.query.is_empty() => find_in_text(text, &regex, FIND_CAP),
            _ => (Vec::new(), false),
        };
        self.current = self
            .hits
            .iter()
            .position(|(line, _)| *line >= self.top)
            .or((!self.hits.is_empty()).then_some(0));
        true
    }

    /// The next (or previous) match, wrapping around.
    pub fn step(&mut self, forward: bool) {
        self.current = crate::shortcuts::cycle(self.hits.len(), self.current, forward);
    }

    /// The current match's line, 1-based.
    pub fn current_line(&self) -> Option<u32> {
        let (line, _) = self.hits.get(self.current?)?;
        Some(*line as u32 + 1)
    }
}

/// A count with commas: 5000 → "5,000".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_says_how_to_match() {
        let o = |match_case, whole_word, regex| FindOptions {
            match_case,
            whole_word,
            regex,
        };
        assert_eq!(pattern("a.b", o(false, false, false)), r"(?i)a\.b");
        assert_eq!(pattern("Foo", o(true, false, false)), "(?-i)Foo");
        assert_eq!(pattern("cat", o(false, true, false)), r"(?i)\b(?:cat)\b");
        assert_eq!(pattern(r"fn \w+", o(false, false, true)), r"(?i)fn \w+");
    }

    #[test]
    fn plain_text_ignores_case_and_special_characters() {
        let re = compile("A.b(", FindOptions::default()).unwrap();
        assert!(re.is_match("x a.B( y"));
        assert!(!re.is_match("axb("));
    }

    #[test]
    fn match_case_and_whole_word() {
        let case = FindOptions {
            match_case: true,
            ..Default::default()
        };
        assert!(!compile("Foo", case).unwrap().is_match("foo"));
        let word = FindOptions {
            whole_word: true,
            ..Default::default()
        };
        let re = compile("cat", word).unwrap();
        assert!(re.is_match("the cat sat"));
        assert!(!re.is_match("concat"));
    }

    #[test]
    fn a_bad_pattern_gives_a_one_line_error() {
        let regex = FindOptions {
            regex: true,
            ..Default::default()
        };
        assert_eq!(compile("(", regex).unwrap_err(), "unclosed group");
    }

    #[test]
    fn a_huge_pattern_is_an_error_not_a_hang() {
        let regex = FindOptions {
            regex: true,
            ..Default::default()
        };
        let err = compile(r"\w{500}{500}", regex).unwrap_err();
        assert!(!err.is_empty() && !err.contains('\n'), "{err}");
    }

    #[test]
    fn matches_in_a_file_give_lines_and_byte_ranges() {
        let file = crate::files::load::text_file("ab\nxab ab");
        let re = compile("ab", FindOptions::default()).unwrap();
        assert_eq!(
            find_in_text(&file, &re, FIND_CAP),
            (vec![(0, 0..2), (1, 1..3), (1, 4..6)], false)
        );
        assert_eq!(
            find_in_text(&file, &re, 2),
            (vec![(0, 0..2), (1, 1..3)], true)
        );
    }

    #[test]
    fn empty_matches_are_skipped() {
        let file = crate::files::load::text_file("abc\nx");
        let regex = FindOptions {
            regex: true,
            ..Default::default()
        };
        let re = compile("y*", regex).unwrap();
        assert_eq!(find_in_text(&file, &re, FIND_CAP).0, vec![]);
    }

    #[test]
    fn excerpts_drop_leading_space_and_turn_tabs_into_spaces() {
        assert_eq!(
            excerpt("    let x = 1;", &[8..9], 200),
            ("let x = 1;".into(), vec![4..5])
        );
        assert_eq!(
            excerpt("\tfoo\tbar", &[5..8], 200),
            ("foo bar".into(), vec![4..7])
        );
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let line = format!("{}needle{}", "a".repeat(300), "b".repeat(300));
        let (text, ranges) = excerpt(&line, &[300..306], 100);
        assert!(text.starts_with('…') && text.ends_with('…'), "{text}");
        assert!(text.chars().count() <= 102);
        assert_eq!(&text[ranges[0].clone()], "needle");
    }

    #[test]
    fn excerpts_cut_on_character_boundaries() {
        let line = format!("{}x{}", "é".repeat(100), "é".repeat(100));
        let (text, ranges) = excerpt(&line, &[200..201], 50);
        assert_eq!(&text[ranges[0].clone()], "x");
    }

    #[test]
    fn typing_picks_the_first_match_at_or_below_the_top_line() {
        let file = crate::files::load::text_file("needle\nx\nneedle");
        let bar = FindBar {
            query: "needle".into(),
            ..Default::default()
        };
        let mut found = Found {
            top: 1,
            ..Default::default()
        };
        assert!(found.refresh(&file, &bar));
        assert_eq!(found.hits.len(), 2);
        assert_eq!(found.current, Some(1));
        assert_eq!(found.current_line(), Some(3));
        assert!(!found.refresh(&file, &bar), "nothing changed");
    }

    #[test]
    fn next_after_the_last_match_wraps_to_the_first() {
        let file = crate::files::load::text_file("a\na\na");
        let bar = FindBar {
            query: "a".into(),
            ..Default::default()
        };
        let mut found = Found::default();
        found.refresh(&file, &bar);
        found.current = Some(2);
        found.step(true);
        assert_eq!(found.current, Some(0));
        found.step(false);
        assert_eq!(found.current, Some(2));
    }

    #[test]
    fn the_terminal_accepts_every_find_pattern() {
        use blaze_term::alacritty_terminal::term::search::RegexSearch;
        for query in ["a-b", "#x", "a.b(", "~/x", "c++", "日本", "[x]"] {
            for match_case in [false, true] {
                let opts = FindOptions {
                    match_case,
                    ..Default::default()
                };
                let pattern = pattern(query, opts);
                assert!(RegexSearch::new(&pattern).is_ok(), "{pattern}");
            }
        }
    }

    #[test]
    fn a_match_in_the_leading_space_stays_marked() {
        let (text, ranges) = excerpt("        x", &[0..4], 200);
        assert_eq!(text, "        x");
        assert_eq!(ranges, vec![0..4]);
    }

    #[test]
    fn big_numbers_get_commas() {
        assert_eq!(thousands(12), "12");
        assert_eq!(thousands(5000), "5,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
