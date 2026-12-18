//! Showing other words than the program printed.
//!
//! A [`Rewording`] swaps phrases on the rows the view draws. Only the picture changes: the
//! terminal's own text (what is copied, searched, linked or read by the host) stays as the
//! program wrote it. A row keeps its width: a longer phrase takes its extra cells from
//! blank space to its right, a shorter one gives them back there.

/// One phrase to show differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reword {
    /// The text to look for. A phrase that starts or ends with a letter or digit only
    /// matches whole words, and never inside a path, an address or a dashed name.
    pub find: String,
    /// What to show in its place.
    pub put: String,
    /// The match runs on to the next space (`Tool v` also takes the `1.2.3` after it).
    pub rest_of_word: bool,
    /// Shown instead of `put` when the row has no blank space for a longer phrase. Must
    /// not be longer than `find`; empty leaves the original text.
    pub short: String,
}

impl Reword {
    pub fn new(find: impl Into<String>, put: impl Into<String>) -> Self {
        Self {
            find: find.into(),
            put: put.into(),
            rest_of_word: false,
            short: String::new(),
        }
    }

    pub fn rest_of_word(mut self) -> Self {
        self.rest_of_word = true;
        self
    }

    pub fn or_short(mut self, short: impl Into<String>) -> Self {
        self.short = short.into();
        self
    }
}

/// Phrases to swap, and the rows to leave alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rewording {
    /// Applied in order; a later rule sees what the earlier ones put.
    pub rules: Vec<Reword>,
    /// A row with one of these in its first column starts a block that is shown exactly as
    /// printed (a message, as opposed to the program's own labels). The block runs until
    /// the next row that starts in the first two columns with anything else. Rows at the
    /// top of the screen count as inside a block until such a row is seen.
    pub keep: Vec<char>,
}

/// What one cell of a reworded row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The cell that was in this column of the original row.
    Keep(usize),
    /// A new character, styled like the cell in this column of the original row.
    Put(char, usize),
}

impl Slot {
    fn source(self) -> usize {
        match self {
            Slot::Keep(col) | Slot::Put(_, col) => col,
        }
    }
}

impl Rewording {
    /// A screen of text (rows separated by `\n`, one character per cell) as the view shows
    /// it. For hosts that want the shown words outside the view, and for tests of rules.
    pub fn shown(&self, screen: &str) -> String {
        let rows: Vec<Vec<char>> = screen.lines().map(|row| row.chars().collect()).collect();
        let heads = rows.iter().map(|row| {
            let at = |i: usize| row.get(i).copied().unwrap_or(' ');
            (at(0), at(1), row.iter().all(|&c| c == ' '))
        });
        let alone = self.left_alone(heads);
        let shown: Vec<String> = rows
            .iter()
            .zip(alone)
            .map(|(row, alone)| match self.row(row) {
                Some(slots) if !alone => slots
                    .iter()
                    .map(|slot| match *slot {
                        Slot::Keep(col) => row[col],
                        Slot::Put(c, _) => c,
                    })
                    .collect(),
                _ => row.iter().collect(),
            })
            .collect();
        shown.join("\n")
    }

    /// For each row (given as its first two characters and whether it is blank), whether
    /// it is shown exactly as printed.
    pub(crate) fn left_alone(&self, rows: impl Iterator<Item = (char, char, bool)>) -> Vec<bool> {
        let mut inside = true;
        rows.map(|(first, second, blank)| {
            if self.keep.contains(&first) {
                inside = true;
            } else if !blank && (first != ' ' || second != ' ') {
                inside = false;
            }
            inside
        })
        .collect()
    }

    /// The row to show for `text` (one character per cell), or `None` when no rule
    /// matches. The answer is as long as `text`.
    pub(crate) fn row(&self, text: &[char]) -> Option<Vec<Slot>> {
        let mut chars = text.to_vec();
        let mut line: Vec<Slot> = (0..text.len()).map(Slot::Keep).collect();
        let mut changed = false;
        for rule in &self.rules {
            let find: Vec<char> = rule.find.chars().collect();
            let Some((&first, &last)) = find.first().zip(find.last()) else {
                continue;
            };
            let put: Vec<char> = rule.put.chars().collect();
            let short: Vec<char> = rule.short.chars().collect();
            let mut at = 0;
            while at + find.len() <= chars.len() {
                let mut end = at + find.len();
                let here = chars[at..end] == find[..]
                    && !(first.is_alphanumeric() && at > 0 && in_a_name(chars[at - 1], true));
                if !here {
                    at += 1;
                    continue;
                }
                if rule.rest_of_word {
                    while end < chars.len() && chars[end] != ' ' {
                        end += 1;
                    }
                } else if last.is_alphanumeric() && runs_on(&chars, end) {
                    at += 1;
                    continue;
                }
                let style = line[at].source();
                if splice(&mut chars, &mut line, at, end, &put, style) {
                    at += put.len();
                    changed = true;
                } else if !short.is_empty()
                    && short.len() <= end - at
                    && splice(&mut chars, &mut line, at, end, &short, style)
                {
                    at += short.len();
                    changed = true;
                } else {
                    at = end;
                }
            }
        }
        changed.then_some(line)
    }
}

/// `c` next to a word makes it part of a longer name (a path, an address, an identifier).
fn in_a_name(c: char, before: bool) -> bool {
    c.is_alphanumeric() || matches!(c, '/' | '\\' | '_' | '-' | '@') || (before && c == '.')
}

/// The word that ends at `end` goes on: `Tool-kit`, `Tool/file`, `Tool.app` (but a full
/// stop at the end of a sentence is fine).
fn runs_on(chars: &[char], end: usize) -> bool {
    match chars.get(end) {
        None => false,
        Some('.') => chars.get(end + 1).is_some_and(|c| c.is_alphanumeric()),
        Some(&c) => in_a_name(c, false),
    }
}

/// Put `put` where `chars[at..end]` was, keeping the row's length. False (and nothing
/// changed) when `put` is longer and no blank space to the right can make room.
fn splice(
    chars: &mut Vec<char>,
    line: &mut Vec<Slot>,
    at: usize,
    end: usize,
    put: &[char],
    style: usize,
) -> bool {
    let old = end - at;
    if put.len() > old {
        let need = put.len() - old;
        let Some(cut) = room(chars, end, need) else {
            return false;
        };
        chars.drain(cut..cut + need);
        line.drain(cut..cut + need);
    } else if put.len() < old {
        let gap = gap_from(chars, end);
        let like = line
            .get(gap)
            .or(line.last())
            .map_or(style, |slot| slot.source());
        for _ in 0..old - put.len() {
            chars.insert(gap, ' ');
            line.insert(gap, Slot::Put(' ', like));
        }
    }
    chars.splice(at..end, put.iter().copied());
    line.splice(at..end, put.iter().map(|&c| Slot::Put(c, style)));
    true
}

/// Where `need` blank cells can be taken out at or after `from`: the end of the first run
/// of spaces that is long enough. A run between two words keeps one space; the run at the
/// end of the row can go entirely.
fn room(chars: &[char], from: usize, need: usize) -> Option<usize> {
    let mut i = from;
    while i < chars.len() {
        if chars[i] != ' ' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        let spare = if i == chars.len() {
            i - start
        } else {
            i - start - 1
        };
        if spare >= need {
            return Some(i - need);
        }
    }
    None
}

/// Where blank cells can be added at or after `from` without splitting a sentence: the
/// first place with two spaces in a row, or the end of the row.
fn gap_from(chars: &[char], from: usize) -> usize {
    (from..chars.len())
        .find(|&i| chars[i] == ' ' && chars.get(i + 1).is_none_or(|&c| c == ' '))
        .unwrap_or(chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(rules: Vec<Reword>) -> Rewording {
        Rewording {
            rules,
            keep: vec!['>'],
        }
    }

    /// The row `text` is shown as, and the column each cell's style comes from.
    fn shown(words: &Rewording, text: &str) -> Option<(String, Vec<usize>)> {
        let chars: Vec<char> = text.chars().collect();
        let slots = words.row(&chars)?;
        assert_eq!(slots.len(), chars.len(), "the row keeps its width");
        let text = slots
            .iter()
            .map(|slot| match *slot {
                Slot::Keep(col) => chars[col],
                Slot::Put(c, _) => c,
            })
            .collect();
        Some((text, slots.iter().map(|s| s.source()).collect()))
    }

    fn text(words: &Rewording, row: &str) -> String {
        shown(words, row).map_or_else(|| row.to_owned(), |(text, _)| text)
    }

    #[test]
    fn a_row_without_the_phrase_is_not_touched() {
        let w = words(vec![Reword::new("Tool", "Thing")]);
        assert_eq!(shown(&w, "nothing here   "), None);
        assert_eq!(shown(&w, ""), None);
    }

    #[test]
    fn a_same_length_phrase_is_swapped_in_place() {
        let w = words(vec![Reword::new("Tool", "Kit!")]);
        let (text, from) = shown(&w, "a Tool b").unwrap();
        assert_eq!(text, "a Kit! b");
        // The new letters are styled like the first letter they replace.
        assert_eq!(from, [0, 1, 2, 2, 2, 2, 6, 7]);
    }

    #[test]
    fn a_longer_phrase_takes_blank_cells_from_the_right() {
        let w = words(vec![Reword::new("Tool", "Big model")]);
        // From the end of the row.
        assert_eq!(text(&w, "lets Tool run       "), "lets Big model run  ");
        // From a wide gap before a second column, which stays where it was.
        assert_eq!(text(&w, "Tool runs        | x"), "Big model runs   | x");
        // A gap keeps one space.
        assert_eq!(text(&w, "Tool a      b"), "Big model a b");
    }

    #[test]
    fn a_shorter_phrase_gives_its_cells_back_after_the_sentence() {
        let w = words(vec![Reword::new("The Tool", "It")]);
        assert_eq!(
            text(&w, "The Tool runs now   | x"),
            "It runs now         | x"
        );
        assert_eq!(text(&w, "see The Tool"), "see It      ");
    }

    #[test]
    fn with_no_room_the_short_form_is_used_or_the_text_stays() {
        let long = words(vec![Reword::new("Tool", "Big model")]);
        assert_eq!(shown(&long, "a Tool b"), None);
        let short = words(vec![Reword::new("Tool", "Big model").or_short("It")]);
        assert_eq!(text(&short, "a Tool b"), "a It b  ");
        // A short form longer than the phrase is not used.
        let bad = words(vec![Reword::new("Tool", "Big model").or_short("Tools")]);
        assert_eq!(shown(&bad, "a Tool b"), None);
    }

    #[test]
    fn only_whole_words_outside_names_match() {
        let w = words(vec![Reword::new("Tool", "Kit")]);
        for row in [
            "Toolbox  ",
            "MyTool  ",
            "my-Tool  ",
            "Tool-kit  ",
            "/apps/Tool  ",
            "Tool/bin  ",
            "Tool.app  ",
            "www.Tool  ",
            "me@Tool  ",
            "Tool_x  ",
        ] {
            assert_eq!(shown(&w, row), None, "{row}");
        }
        assert_eq!(text(&w, "Tool. Next"), "Kit. Next ");
        assert_eq!(text(&w, "(Tool)  "), "(Kit)   ");
        assert_eq!(text(&w, "Tool's x"), "Kit's x ");
        assert_eq!(text(&w, "a Tool"), "a Kit ");
    }

    #[test]
    fn a_phrase_of_symbols_needs_no_word_edges() {
        let w = words(vec![Reword::new("##", "  ")]);
        assert_eq!(text(&w, "a##b"), "a  b");
    }

    #[test]
    fn rest_of_word_takes_what_follows_up_to_the_space() {
        let w = words(vec![Reword::new("Tool v", "Kit").rest_of_word()]);
        assert_eq!(text(&w, " Tool v2.1.345 x"), " Kit x          ");
        assert_eq!(text(&w, "Tool v9"), "Kit    ");
    }

    #[test]
    fn rules_run_in_order_and_every_match_is_swapped() {
        let w = words(vec![
            Reword::new("Tool Code", "this app"),
            Reword::new("Tool", "Flint"),
        ]);
        assert_eq!(
            text(&w, "Tool Code lets Tool work. Tool checks.      "),
            "this app lets Flint work. Flint checks.     "
        );
    }

    #[test]
    fn a_rule_does_not_match_inside_what_it_just_put() {
        let w = words(vec![Reword::new("Tool", "Tool Tool")]);
        assert_eq!(text(&w, "Tool          "), "Tool Tool     ");
    }

    #[test]
    fn a_screen_is_shown_reworded_outside_its_messages() {
        let w = words(vec![Reword::new("Tool", "Kit")]);
        let screen = "* Tool is ready   \n> ask Tool   \n  Tool says hi\n* Tool is done";
        assert_eq!(
            w.shown(screen),
            "* Kit is ready    \n> ask Tool   \n  Tool says hi\n* Kit is done "
        );
    }

    #[test]
    fn rows_of_a_message_are_left_alone() {
        let w = words(vec![]);
        let rows = [
            "  the end of a message that began above the screen",
            "",
            "* a label",
            "  text under the label",
            "> a message",
            "  its second line",
            "",
            "  its second paragraph",
            " a dialog",
            "  inside the dialog",
            ">",
        ];
        let heads = rows.iter().map(|row| {
            let mut c = row.chars();
            let first = c.next().unwrap_or(' ');
            (first, c.next().unwrap_or(' '), row.trim().is_empty())
        });
        assert_eq!(
            w.left_alone(heads),
            [
                true, true, false, false, true, true, true, true, false, false, true
            ]
        );
    }
}
