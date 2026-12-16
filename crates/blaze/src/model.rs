//! What the session list shows, worked out from the session files and the live terminals.

use std::collections::HashMap;
use std::ops::Range;
use std::time::SystemTime;

use blaze_sessions::SessionMeta;
use blaze_sessions::messages::FileMatches;

use blaze_sessions::paths::same_path;

use crate::files::find::excerpt;
use crate::git::worktree::BranchFolder;

/// Characters kept before a snippet's match, so it shows in a narrow sidebar.
const SNIPPET_LEAD: usize = 15;
/// A snippet is cut to about this many characters.
pub const SNIPPET_CHARS: usize = 120;

/// A live terminal, as far as the session list cares.
#[derive(Clone, Copy, Debug)]
pub struct LiveRef<'a> {
    pub id: &'a str,
    pub running: bool,
    /// Waiting on a choice from the user.
    pub needs_you: bool,
    /// Finished its work while the user wasn't looking.
    pub finished: bool,
    pub started: SystemTime,
    /// Shown until the session file has a title ("New session", "Fork of …").
    pub title: &'a str,
    /// The branch of the branch folder it runs in (None: the project folder).
    pub folder_branch: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum When {
    /// A running session's start time.
    Started(SystemTime),
    /// Last activity (file modification time).
    LastActive(SystemTime),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    /// First prompt, shown for running sessions.
    pub preview: Option<String>,
    pub branch: Option<String>,
    pub when: When,
    pub running: bool,
    pub needs_you: bool,
    /// Running, and finished its work while the user wasn't looking (a green check).
    pub finished: bool,
    /// Messages matching the search (0 when not found by a message search).
    pub matches: usize,
    /// The first matching message, cut to one line, with where the matches are.
    pub snippet: Option<(String, Vec<Range<usize>>)>,
    /// The branch of the branch folder the session works in (None: the project folder).
    pub folder_branch: Option<String>,
}

#[derive(Debug, Default)]
pub struct Rows {
    pub running: Vec<Row>,
    pub earlier: Vec<Row>,
    /// Sessions whose title and first prompt don't match but some message does.
    pub in_messages: Vec<Row>,
}

/// RUNNING (newest start first) and EARLIER (newest activity first), filtered by `query`,
/// then IN MESSAGES (newest activity first): the sessions not shown above that the message
/// search `found`.
///
/// A running terminal whose session file doesn't exist yet (a new session before its
/// first prompt) still gets a row, titled from `LiveRef::title`.
pub fn session_rows(
    sessions: &[SessionMeta],
    live: &[LiveRef<'_>],
    query: &str,
    project_branch: Option<&str>,
    found: &HashMap<String, FileMatches>,
    folders: &[BranchFolder],
) -> Rows {
    let folder_branch = |s: &SessionMeta| {
        folders
            .iter()
            .find(|f| same_path(&f.path, &s.cwd))
            .map(|f| f.label().to_owned())
    };
    let q = query.trim().to_lowercase();
    let branch = project_branch.map(str::to_owned);

    let mut running: Vec<Row> = Vec::new();
    for l in live.iter().filter(|l| l.running) {
        let row = match sessions.iter().find(|s| s.id == l.id) {
            Some(s) if s.matches(query) => Row {
                id: s.id.clone(),
                title: s.title.clone(),
                preview: Some(s.first_message.clone()),
                branch: folder_branch(s)
                    .or_else(|| s.git_branch.clone())
                    .or_else(|| branch.clone()),
                when: When::Started(l.started),
                running: true,
                needs_you: l.needs_you,
                finished: l.finished,
                matches: 0,
                snippet: None,
                folder_branch: folder_branch(s),
            },
            Some(_) => continue,
            None if q.is_empty() || l.title.to_lowercase().contains(&q) => Row {
                id: l.id.to_owned(),
                title: l.title.to_owned(),
                preview: None,
                branch: l
                    .folder_branch
                    .map(str::to_owned)
                    .or_else(|| branch.clone()),
                when: When::Started(l.started),
                running: true,
                needs_you: l.needs_you,
                finished: l.finished,
                matches: 0,
                snippet: None,
                folder_branch: l.folder_branch.map(str::to_owned),
            },
            None => continue,
        };
        running.push(row);
    }

    let is_running = |id: &str| live.iter().any(|l| l.running && l.id == id);
    let mut earlier: Vec<Row> = sessions
        .iter()
        .filter(|s| !is_running(&s.id) && s.matches(query))
        .map(|s| Row {
            id: s.id.clone(),
            title: s.title.clone(),
            preview: None,
            branch: folder_branch(s).or_else(|| s.git_branch.clone()),
            when: When::LastActive(s.last_activity),
            running: false,
            needs_you: false,
            finished: false,
            matches: 0,
            snippet: None,
            folder_branch: folder_branch(s),
        })
        .collect();

    let shown = |id: &str| running.iter().any(|r| r.id == id) || earlier.iter().any(|r| r.id == id);
    let mut in_messages: Vec<Row> = Vec::new();
    if !query.trim().is_empty() {
        for s in sessions {
            let Some(m) = found.get(&s.id).filter(|m| m.total > 0) else {
                continue;
            };
            if shown(&s.id) {
                continue;
            }
            in_messages.push(Row {
                id: s.id.clone(),
                title: s.title.clone(),
                preview: None,
                branch: folder_branch(s).or_else(|| s.git_branch.clone()),
                when: When::LastActive(s.last_activity),
                running: is_running(&s.id),
                needs_you: false,
                finished: false,
                matches: m.total,
                snippet: m
                    .hits
                    .first()
                    .map(|h| snippet(&h.text, &h.ranges, SNIPPET_CHARS)),
                folder_branch: folder_branch(s),
            });
        }
    }

    let newest_first = |a: &Row, b: &Row| {
        b.when
            .time()
            .cmp(&a.when.time())
            .then_with(|| a.id.cmp(&b.id))
    };
    running.sort_by(newest_first);
    earlier.sort_by(newest_first);
    in_messages.sort_by(newest_first);
    Rows {
        running,
        earlier,
        in_messages,
    }
}

/// A message cut to one line for a list: newlines become spaces, and the text starts a
/// little before the first match (with "…" where cut). Only the text near the match is
/// looked at, so a long message costs no more than a short one. `ranges` (byte ranges in
/// `text`) come back moved to match.
pub fn snippet(
    text: &str,
    ranges: &[Range<usize>],
    max_chars: usize,
) -> (String, Vec<Range<usize>>) {
    let first = ranges.first().map_or(0, |r| r.start.min(text.len()));
    let first = (0..=first)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    // SNIPPET_LEAD characters before the match, and one more than fits after it (so the cut
    // end gets its "…").
    let from = text[..first]
        .char_indices()
        .rev()
        .nth(SNIPPET_LEAD - 1)
        .map_or(0, |(i, _)| i);
    let end = text[first..]
        .char_indices()
        .nth(max_chars + 1)
        .map_or(text.len(), |(i, _)| first + i);
    let lead = if from > 0 { "…" } else { "" };
    // Same length in bytes, so the ranges still fit.
    let flat: String = text[from..end]
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let shown = format!("{lead}{flat}");
    let moved: Vec<Range<usize>> = ranges
        .iter()
        .filter(|r| r.start >= from && r.end <= end)
        .map(|r| r.start - from + lead.len()..r.end - from + lead.len())
        .collect();
    excerpt(&shown, &moved, max_chars)
}

impl When {
    pub fn time(&self) -> SystemTime {
        match self {
            When::Started(t) | When::LastActive(t) => *t,
        }
    }
}

#[cfg(test)]
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::time::Duration;

    fn ago(mins: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(mins * 60)
    }

    fn meta(id: &str, title: &str, first: &str, mins_ago: u64) -> SessionMeta {
        SessionMeta {
            id: id.into(),
            file: PathBuf::from(format!("{id}.jsonl")),
            cwd: PathBuf::from("/code/app"),
            title: title.into(),
            first_message: first.into(),
            git_branch: Some("main".into()),
            started_ms: None,
            last_activity: ago(mins_ago),
            size: 100,
        }
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn a_new_session_in_a_branch_folder_is_marked_before_its_first_prompt() {
        let live = [LiveRef {
            id: "n",
            running: true,
            needs_you: false,
            finished: false,
            started: ago(1),
            title: "New session",
            folder_branch: Some("fix-login"),
        }];
        let rows = session_rows(&[], &live, "", Some("main"), &HashMap::new(), &[]);
        assert_eq!(rows.running[0].folder_branch.as_deref(), Some("fix-login"));
        assert_eq!(rows.running[0].branch.as_deref(), Some("fix-login"));
    }

    #[test]
    fn rows_mark_sessions_in_a_branch_folder() {
        let mut b = meta("b", "B", "b", 5);
        b.cwd = PathBuf::from("/code/app.worktrees/fix-login");
        let s = [meta("a", "A", "a", 30), b];
        let folders = [crate::git::worktree::BranchFolder {
            path: PathBuf::from("/code/app.worktrees/fix-login"),
            branch: Some("fix-login".into()),
            locked: false,
            gone: false,
        }];
        let rows = session_rows(&s, &[], "", None, &HashMap::new(), &folders);
        let row = |id: &str| rows.earlier.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row("b").folder_branch.as_deref(), Some("fix-login"));
        assert_eq!(row("a").folder_branch, None);
    }

    #[test]
    fn earlier_is_newest_activity_first() {
        let s = [
            meta("a", "A", "a", 30),
            meta("b", "B", "b", 5),
            meta("c", "C", "c", 60),
        ];
        let rows = session_rows(&s, &[], "", None, &HashMap::new(), &[]);
        assert!(rows.running.is_empty());
        assert_eq!(ids(&rows.earlier), ["b", "a", "c"]);
        assert_eq!(rows.earlier[0].when, When::LastActive(s[1].last_activity));
        assert_eq!(rows.earlier[0].preview, None);
    }

    #[test]
    fn running_sessions_move_to_running_with_preview_and_start_time() {
        let s = [
            meta("a", "Fix retries", "retries hammer the provider", 1),
            meta("b", "B", "b", 5),
        ];
        let started = ago(10);
        let live = [LiveRef {
            id: "a",
            running: true,
            needs_you: false,
            finished: false,
            started,
            title: "ignored",
            folder_branch: None,
        }];
        let rows = session_rows(&s, &live, "", None, &HashMap::new(), &[]);
        assert_eq!(ids(&rows.running), ["a"]);
        assert_eq!(ids(&rows.earlier), ["b"]);
        let r = &rows.running[0];
        assert_eq!(r.title, "Fix retries");
        assert_eq!(r.preview.as_deref(), Some("retries hammer the provider"));
        assert_eq!(r.when, When::Started(started));
        assert!(r.running);
    }

    #[test]
    fn a_finished_running_session_is_marked() {
        let s = [meta("a", "A", "a", 1), meta("b", "B", "b", 5)];
        let live = [
            LiveRef {
                id: "a",
                running: true,
                needs_you: false,
                finished: true,
                started: ago(3),
                title: "",
                folder_branch: None,
            },
            LiveRef {
                id: "b",
                running: false,
                needs_you: false,
                finished: true,
                started: ago(9),
                title: "",
                folder_branch: None,
            },
        ];
        let rows = session_rows(&s, &live, "", None, &HashMap::new(), &[]);
        assert!(rows.running[0].finished);
        assert_eq!(ids(&rows.earlier), ["b"]);
        assert!(rows.earlier.iter().all(|r| !r.finished));
    }

    #[test]
    fn a_session_waiting_on_you_is_marked() {
        let s = [meta("a", "A", "a", 1)];
        let live = [
            LiveRef {
                id: "a",
                running: true,
                needs_you: true,
                finished: false,
                started: ago(3),
                title: "",
                folder_branch: None,
            },
            LiveRef {
                id: "n",
                running: true,
                needs_you: true,
                finished: false,
                started: ago(0),
                title: "New session",
                folder_branch: None,
            },
        ];
        let rows = session_rows(&s, &live, "", None, &HashMap::new(), &[]);
        assert!(rows.running.iter().all(|r| r.needs_you), "{rows:?}");
    }

    #[test]
    fn new_session_without_a_file_gets_a_placeholder_row() {
        let live = [LiveRef {
            id: "n",
            running: true,
            needs_you: false,
            finished: false,
            started: ago(0),
            title: "New session",
            folder_branch: None,
        }];
        let rows = session_rows(&[], &live, "", Some("dev"), &HashMap::new(), &[]);
        assert_eq!(rows.running[0].title, "New session");
        assert_eq!(rows.running[0].branch.as_deref(), Some("dev"));
        assert_eq!(rows.running[0].preview, None);
    }

    #[test]
    fn ended_terminals_fall_back_to_their_file_or_disappear() {
        let s = [meta("a", "A", "a", 1)];
        let live = [
            LiveRef {
                id: "a",
                running: false,
                needs_you: false,
                finished: false,
                started: ago(5),
                title: "x",
                folder_branch: None,
            },
            LiveRef {
                id: "gone",
                running: false,
                needs_you: false,
                finished: false,
                started: ago(5),
                title: "New session",
                folder_branch: None,
            },
        ];
        let rows = session_rows(&s, &live, "", None, &HashMap::new(), &[]);
        assert!(rows.running.is_empty());
        assert_eq!(ids(&rows.earlier), ["a"]);
        assert!(!rows.earlier[0].running);
    }

    #[test]
    fn running_is_newest_start_first() {
        let live = [
            LiveRef {
                id: "old",
                running: true,
                needs_you: false,
                finished: false,
                started: ago(30),
                title: "Old",
                folder_branch: None,
            },
            LiveRef {
                id: "new",
                running: true,
                needs_you: false,
                finished: false,
                started: ago(1),
                title: "New",
                folder_branch: None,
            },
        ];
        let rows = session_rows(&[], &live, "", None, &HashMap::new(), &[]);
        assert_eq!(ids(&rows.running), ["new", "old"]);
    }

    #[test]
    fn search_filters_both_groups() {
        let s = [
            meta("a", "Migrate to sqlx", "move db layer", 1),
            meta("b", "Write tests", "refunds", 2),
        ];
        let live = [
            LiveRef {
                id: "a",
                running: true,
                needs_you: false,
                finished: false,
                started: ago(1),
                title: "",
                folder_branch: None,
            },
            LiveRef {
                id: "n",
                running: true,
                needs_you: false,
                finished: false,
                started: ago(0),
                title: "New session",
                folder_branch: None,
            },
        ];
        let rows = session_rows(&s, &live, "SQLX", None, &HashMap::new(), &[]);
        assert_eq!(ids(&rows.running), ["a"]);
        assert!(rows.earlier.is_empty());
        let rows = session_rows(&s, &live, "refunds", None, &HashMap::new(), &[]);
        assert!(rows.running.is_empty());
        assert_eq!(ids(&rows.earlier), ["b"]);
        let rows = session_rows(&s, &live, "new sess", None, &HashMap::new(), &[]);
        assert_eq!(ids(&rows.running), ["n"]);
    }

    fn found(entries: &[(&str, usize, &str)]) -> HashMap<String, FileMatches> {
        use blaze_sessions::messages::{MessageHit, Who};
        entries
            .iter()
            .map(|(id, total, text)| {
                let at = text.find("bug").unwrap_or(0);
                let hit = MessageHit {
                    who: Who::You,
                    at_ms: None,
                    text: (*text).to_owned(),
                    ranges: vec![at..at + 3],
                };
                let m = FileMatches {
                    hits: vec![hit],
                    total: *total,
                };
                ((*id).to_owned(), m)
            })
            .collect()
    }

    #[test]
    fn sessions_found_only_in_messages_get_their_own_group() {
        let s = [
            meta("a", "Login page", "a", 30),
            meta("b", "Tidy CSS", "b", 5),
        ];
        let f = found(&[("b", 3, "there is a bug in the footer")]);
        let rows = session_rows(&s, &[], "bug", None, &f, &[]);
        assert!(rows.earlier.is_empty());
        assert_eq!(ids(&rows.in_messages), ["b"]);
        let b = &rows.in_messages[0];
        assert_eq!(b.matches, 3);
        let (text, ranges) = b.snippet.clone().expect("a snippet");
        assert!(text.contains("bug"), "{text}");
        assert_eq!(&text[ranges[0].clone()], "bug");
    }

    #[test]
    fn a_title_match_stays_in_its_group_even_with_message_hits() {
        let s = [meta("a", "Login page", "a", 30)];
        let f = found(&[("a", 2, "the login bug")]);
        let rows = session_rows(&s, &[], "login", None, &f, &[]);
        assert_eq!(ids(&rows.earlier), ["a"]);
        assert!(rows.in_messages.is_empty());
    }

    #[test]
    fn the_message_group_is_newest_first() {
        let s = [
            meta("a", "A", "a", 30),
            meta("b", "B", "b", 1),
            meta("c", "C", "c", 5),
        ];
        let f = found(&[("a", 1, "bug"), ("c", 1, "bug")]);
        let rows = session_rows(&s, &[], "bug", None, &f, &[]);
        assert_eq!(ids(&rows.in_messages), ["c", "a"]);
    }

    #[test]
    fn snippet_of_accented_text_keeps_whole_characters() {
        let text = format!("{} bug", "é".repeat(400));
        let at = text.find("bug").unwrap();
        let (cut, ranges) = snippet(&text, &[at..at + 3], 200);
        assert!(cut.contains("bug"), "{cut}");
        for r in &ranges {
            assert!(cut.is_char_boundary(r.start) && cut.is_char_boundary(r.end));
        }
        assert_eq!(&cut[ranges[0].clone()], "bug");
    }

    #[test]
    fn a_snippet_is_one_line_with_its_match_near_the_start() {
        let text = format!("first line\n{}needle and more", "word ".repeat(30));
        let at = text.find("needle").unwrap();
        let (cut, ranges) = snippet(&text, &[at..at + 6], 120);
        assert!(!cut.contains('\n'), "{cut:?}");
        assert_eq!(&cut[ranges[0].clone()], "needle");
        assert!(cut[..ranges[0].start].chars().count() <= 20, "{cut:?}");
    }

    #[test]
    fn many_long_message_matches_are_cheap_to_list() {
        use blaze_sessions::messages::{MessageHit, Who};
        // 1,500 sessions found only in their messages, each first match 20,000 characters
        // long with the match in the middle. This runs every frame.
        let s: Vec<SessionMeta> = (0..1_500)
            .map(|i| meta(&format!("s{i:04}"), "Untitled", "x", i % 900))
            .collect();
        let text = format!("{}bug{}", "é".repeat(10_000), "a".repeat(10_000));
        let at = text.find("bug").unwrap();
        let f: HashMap<String, FileMatches> = s
            .iter()
            .map(|m| {
                let hit = MessageHit {
                    who: Who::Claude,
                    at_ms: None,
                    text: text.clone(),
                    ranges: vec![at..at + 3],
                };
                let found = FileMatches {
                    hits: vec![hit],
                    total: 1,
                };
                (m.id.clone(), found)
            })
            .collect();
        // The fastest of three runs: other tests running at the same time (git, shells)
        // can slow any one run down.
        let mut took = std::time::Duration::MAX;
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let rows = session_rows(&s, &[], "bug", None, &f, &[]);
            took = took.min(start.elapsed());
            assert_eq!(rows.in_messages.len(), 1_500);
        }
        assert!(
            took < std::time::Duration::from_millis(150),
            "listing took {took:?}"
        );
    }
}
