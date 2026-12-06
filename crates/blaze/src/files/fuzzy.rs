//! Fuzzy file matching for quick-open: the query's letters must appear in order.

/// A file that matched, with the characters to highlight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Index into the list that was searched.
    pub index: usize,
    pub score: i32,
    /// Character positions in the path that matched the query.
    pub positions: Vec<usize>,
}

// Points for each matched letter, and bonuses for good matches.
const MATCH: i32 = 16;
/// The letter right after the previous match.
const RUN: i32 = 15;
/// The letter starts a word: after `/ _ - .` or a space, or a capital after a small letter.
const WORD_START: i32 = 10;
/// The first letter of the query starts a word.
const FIRST_AT_WORD_START: i32 = 8;
/// The whole query matched inside the file name.
const IN_NAME: i32 = 40;
/// Most a gap between two matched letters can cost.
const MAX_GAP_COST: i32 = 8;

/// Score `path` (a relative path with `/` separators) against `query`. `None` if the
/// query's letters (ignoring case and spaces) don't all appear in order.
#[cfg(test)]
fn score(query: &str, path: &str) -> Option<(i32, Vec<usize>)> {
    score_chars(&query_chars(query), path)
}

/// The best `limit` matches, best first. An empty query keeps the list order.
pub fn rank(query: &str, paths: &[String], limit: usize) -> Vec<Hit> {
    let query = query_chars(query);
    if query.is_empty() {
        return (0..paths.len().min(limit))
            .map(|index| Hit {
                index,
                score: 0,
                positions: Vec::new(),
            })
            .collect();
    }
    let mut hits: Vec<Hit> = paths
        .iter()
        .enumerate()
        .filter_map(|(index, path)| {
            let (score, positions) = score_chars(&query, path)?;
            Some(Hit {
                index,
                score,
                positions,
            })
        })
        .collect();
    hits.sort_by(|a, b| {
        let (pa, pb) = (&paths[a.index], &paths[b.index]);
        b.score
            .cmp(&a.score)
            .then_with(|| pa.len().cmp(&pb.len()))
            .then_with(|| pa.cmp(pb))
    });
    hits.truncate(limit);
    hits
}

fn query_chars(query: &str) -> Vec<char> {
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(lower)
        .collect()
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn score_chars(query: &[char], path: &str) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let original: Vec<char> = path.chars().collect();
    let lowered: Vec<char> = original.iter().copied().map(lower).collect();
    let name_start = original
        .iter()
        .rposition(|&c| c == '/')
        .map_or(0, |i| i + 1);
    let (positions, in_name) = match find(query, &lowered[name_start..]) {
        Some(p) => (p.into_iter().map(|i| i + name_start).collect(), true),
        None => (find(query, &lowered)?, false),
    };
    let mut score = if in_name { IN_NAME } else { 0 };
    for (k, &i) in positions.iter().enumerate() {
        score += MATCH;
        if is_word_start(&original, i) {
            score += WORD_START;
            if k == 0 {
                score += FIRST_AT_WORD_START;
            }
        }
        if k > 0 {
            let gap = (i - positions[k - 1] - 1) as i32;
            score += if gap == 0 {
                RUN
            } else {
                -gap.min(MAX_GAP_COST)
            };
        }
    }
    Some((score, positions))
}

/// Where `query` matches in `text`, as tightly as possible: find the earliest place the
/// match can end, then walk back from there to the latest place it can start.
fn find(query: &[char], text: &[char]) -> Option<Vec<usize>> {
    let mut next = 0;
    let mut end = None;
    for (i, &c) in text.iter().enumerate() {
        if c == query[next] {
            next += 1;
            if next == query.len() {
                end = Some(i);
                break;
            }
        }
    }
    let end = end?;
    let mut positions = vec![0; query.len()];
    let mut left = query.len();
    for i in (0..=end).rev() {
        if text[i] == query[left - 1] {
            left -= 1;
            positions[left] = i;
            if left == 0 {
                break;
            }
        }
    }
    Some(positions)
}

fn is_word_start(text: &[char], i: usize) -> bool {
    let Some(&prev) = i.checked_sub(1).and_then(|j| text.get(j)) else {
        return true;
    };
    let cur = text[i];
    matches!(prev, '/' | '_' | '-' | '.' | ' ')
        || (prev.is_lowercase() && cur.is_uppercase())
        || (!prev.is_ascii_digit() && cur.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(query: &str, paths: &[&str]) -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        rank(query, &paths, 10)
            .into_iter()
            .map(|h| paths[h.index].clone())
            .collect()
    }

    #[test]
    fn letters_must_appear_in_order() {
        assert!(score("mn", "src/main.rs").is_some());
        assert!(score("nm", "src/main.rs").is_none());
        assert!(score("xyz", "src/main.rs").is_none());
    }

    #[test]
    fn case_and_spaces_are_ignored() {
        assert!(score("MAIN", "src/main.rs").is_some());
        assert!(score("main rs", "src/main.rs").is_some());
        assert!(score("Readme", "README.md").is_some());
    }

    #[test]
    fn positions_point_at_the_matched_characters() {
        assert_eq!(score("mr", "src/main.rs").unwrap().1, [4, 9]);
        // Prefers the file name over the same letters in a folder.
        assert_eq!(score("app", "app/src/app.rs").unwrap().1, [8, 9, 10]);
    }

    #[test]
    fn a_match_in_the_file_name_beats_one_in_a_folder() {
        assert_eq!(
            order("app", &["app/src/lib.rs", "src/app.rs"]),
            ["src/app.rs", "app/src/lib.rs"]
        );
    }

    #[test]
    fn word_starts_and_runs_beat_scattered_letters() {
        assert_eq!(
            order("fb", &["src/fooba.rs", "src/foo_bar.rs"]),
            ["src/foo_bar.rs", "src/fooba.rs"]
        );
        assert_eq!(
            order("main", &["src/m_a_i_n.rs", "src/main.rs"]),
            ["src/main.rs", "src/m_a_i_n.rs"]
        );
        assert_eq!(
            order("tv", &["src/textview.rs", "src/TermView.rs"]),
            ["src/TermView.rs", "src/textview.rs"]
        );
    }

    #[test]
    fn shorter_paths_win_ties() {
        assert_eq!(
            order("lib", &["crates/blaze/src/lib.rs", "src/lib.rs"]),
            ["src/lib.rs", "crates/blaze/src/lib.rs"]
        );
    }

    #[test]
    fn rank_limits_and_skips_misses() {
        let paths: Vec<String> = ["a.rs", "b.rs", "ab.rs", "ba.rs"]
            .iter()
            .map(|p| p.to_string())
            .collect();
        let hits = rank("a", &paths, 2);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| paths[h.index].contains('a')));
    }

    #[test]
    fn an_empty_query_keeps_the_list_order() {
        let paths: Vec<String> = ["b.rs", "a.rs", "c.rs"]
            .iter()
            .map(|p| p.to_string())
            .collect();
        let hits = rank("  ", &paths, 2);
        assert_eq!(hits.iter().map(|h| h.index).collect::<Vec<_>>(), [0, 1]);
        assert!(hits[0].positions.is_empty());
    }
}
