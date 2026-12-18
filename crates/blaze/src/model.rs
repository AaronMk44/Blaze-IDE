//! What the session list shows, worked out from the session files and the live terminals.

use std::time::SystemTime;

use blaze_sessions::SessionMeta;

use crate::engine::{LastRun, last_run};

/// A live terminal, as far as the session list cares.
#[derive(Clone, Copy, Debug)]
pub struct LiveRef<'a> {
    pub id: &'a str,
    pub running: bool,
    /// Waiting on a choice from the user.
    pub needs_you: bool,
    pub started: SystemTime,
    /// Shown until the session file has a title ("New session", "Fork of …").
    pub title: &'a str,
    /// The local model it runs on; none when it runs on Claude.
    pub local: Option<&'a str>,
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
    /// The local model it runs on (running) or last ran on (earlier); none for Claude.
    pub local: Option<String>,
}

#[derive(Debug, Default)]
pub struct Rows {
    pub running: Vec<Row>,
    pub earlier: Vec<Row>,
}

/// RUNNING (newest start first) and EARLIER (newest activity first), filtered by `query`.
///
/// A running terminal whose session file doesn't exist yet (a new session before its
/// first prompt) still gets a row, titled from `LiveRef::title`.
pub fn session_rows(
    sessions: &[SessionMeta],
    live: &[LiveRef<'_>],
    query: &str,
    project_branch: Option<&str>,
) -> Rows {
    let q = query.trim().to_lowercase();
    let branch = project_branch.map(str::to_owned);

    let mut running: Vec<Row> = Vec::new();
    for l in live.iter().filter(|l| l.running) {
        let row = match sessions.iter().find(|s| s.id == l.id) {
            Some(s) if s.matches(query) => Row {
                id: s.id.clone(),
                title: s.title.clone(),
                preview: Some(s.first_message.clone()),
                branch: s.git_branch.clone().or_else(|| branch.clone()),
                when: When::Started(l.started),
                running: true,
                needs_you: l.needs_you,
                local: l.local.map(str::to_owned),
            },
            Some(_) => continue,
            None if q.is_empty() || l.title.to_lowercase().contains(&q) => Row {
                id: l.id.to_owned(),
                title: l.title.to_owned(),
                preview: None,
                branch: branch.clone(),
                when: When::Started(l.started),
                running: true,
                needs_you: l.needs_you,
                local: l.local.map(str::to_owned),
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
            branch: s.git_branch.clone(),
            when: When::LastActive(s.last_activity),
            running: false,
            needs_you: false,
            local: match last_run(s.model.as_deref()) {
                LastRun::Other(model) => Some(model),
                LastRun::Claude | LastRun::Unknown => None,
            },
        })
        .collect();

    let newest_first = |a: &Row, b: &Row| {
        b.when
            .time()
            .cmp(&a.when.time())
            .then_with(|| a.id.cmp(&b.id))
    };
    running.sort_by(newest_first);
    earlier.sort_by(newest_first);
    Rows { running, earlier }
}

impl When {
    pub fn time(&self) -> SystemTime {
        match self {
            When::Started(t) | When::LastActive(t) => *t,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            model: None,
        }
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn earlier_is_newest_activity_first() {
        let s = [
            meta("a", "A", "a", 30),
            meta("b", "B", "b", 5),
            meta("c", "C", "c", 60),
        ];
        let rows = session_rows(&s, &[], "", None);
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
            started,
            title: "ignored",
            local: None,
        }];
        let rows = session_rows(&s, &live, "", None);
        assert_eq!(ids(&rows.running), ["a"]);
        assert_eq!(ids(&rows.earlier), ["b"]);
        let r = &rows.running[0];
        assert_eq!(r.title, "Fix retries");
        assert_eq!(r.preview.as_deref(), Some("retries hammer the provider"));
        assert_eq!(r.when, When::Started(started));
        assert!(r.running);
    }

    #[test]
    fn a_session_waiting_on_you_is_marked() {
        let s = [meta("a", "A", "a", 1)];
        let live = [
            LiveRef {
                id: "a",
                running: true,
                needs_you: true,
                started: ago(3),
                title: "",
                local: None,
            },
            LiveRef {
                id: "n",
                running: true,
                needs_you: true,
                started: ago(0),
                title: "New session",
                local: None,
            },
        ];
        let rows = session_rows(&s, &live, "", None);
        assert!(rows.running.iter().all(|r| r.needs_you), "{rows:?}");
    }

    #[test]
    fn new_session_without_a_file_gets_a_placeholder_row() {
        let live = [LiveRef {
            id: "n",
            running: true,
            needs_you: false,
            started: ago(0),
            title: "New session",
            local: None,
        }];
        let rows = session_rows(&[], &live, "", Some("dev"));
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
                started: ago(5),
                title: "x",
                local: None,
            },
            LiveRef {
                id: "gone",
                running: false,
                needs_you: false,
                started: ago(5),
                title: "New session",
                local: None,
            },
        ];
        let rows = session_rows(&s, &live, "", None);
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
                started: ago(30),
                title: "Old",
                local: None,
            },
            LiveRef {
                id: "new",
                running: true,
                needs_you: false,
                started: ago(1),
                title: "New",
                local: None,
            },
        ];
        let rows = session_rows(&[], &live, "", None);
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
                started: ago(1),
                title: "",
                local: None,
            },
            LiveRef {
                id: "n",
                running: true,
                needs_you: false,
                started: ago(0),
                title: "New session",
                local: None,
            },
        ];
        let rows = session_rows(&s, &live, "SQLX", None);
        assert_eq!(ids(&rows.running), ["a"]);
        assert!(rows.earlier.is_empty());
        let rows = session_rows(&s, &live, "refunds", None);
        assert!(rows.running.is_empty());
        assert_eq!(ids(&rows.earlier), ["b"]);
        let rows = session_rows(&s, &live, "new sess", None);
        assert_eq!(ids(&rows.running), ["n"]);
    }

    #[test]
    fn rows_name_the_local_model() {
        let mut ran_local = meta("a", "A", "a", 5);
        ran_local.model = Some("flint-1.1".into());
        let mut ran_claude = meta("b", "B", "b", 6);
        ran_claude.model = Some("claude-opus-5-5".into());
        let s = [ran_local, ran_claude, meta("c", "C", "c", 7)];
        // "c" runs on a local model now; its file has no reply yet.
        let live = [LiveRef {
            id: "c",
            running: true,
            needs_you: false,
            started: ago(1),
            title: "ignored",
            local: Some("qwen3-coder"),
        }];
        let rows = session_rows(&s, &live, "", None);
        assert_eq!(rows.running[0].local.as_deref(), Some("qwen3-coder"));
        assert_eq!(ids(&rows.earlier), ["a", "b"]);
        assert_eq!(rows.earlier[0].local.as_deref(), Some("flint-1.1"));
        assert_eq!(rows.earlier[1].local, None);
    }
}
