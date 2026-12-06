//! Listing sessions per project and finding folders with Claude history.

mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::SessionIndex;
use blaze_sessions::paths::encode_project_path;
use common::*;

/// A fake `~/.claude/projects` plus real project folders, all in one temp dir.
struct Setup {
    tmp: TempDir,
}

impl Setup {
    fn new(tag: &str) -> Self {
        let s = Self {
            tmp: TempDir::new(tag),
        };
        fs::create_dir_all(s.root()).unwrap();
        s
    }

    fn root(&self) -> PathBuf {
        self.tmp.path().join("claude-projects")
    }

    /// A project folder (created on disk unless `exists` is false).
    fn project(&self, name: &str, exists: bool) -> PathBuf {
        let p = self.tmp.path().join("code").join(name);
        if exists {
            fs::create_dir_all(&p).unwrap();
        }
        p
    }

    /// Write a session for `cwd` into `<root>/<dir_name>/<id>.jsonl`, with mtime `age` ago.
    fn session_in(
        &self,
        dir_name: &str,
        id: &str,
        cwd: &Path,
        prompt: &str,
        age: Duration,
    ) -> PathBuf {
        let dir = self.root().join(dir_name);
        fs::create_dir_all(&dir).unwrap();
        let cwd = cwd.to_string_lossy();
        let body = attachment(&cwd, "main", "2026-12-05T09:00:00.000Z")
            + &user(&cwd, "main", "2026-12-05T09:00:01.000Z", prompt);
        let file = dir.join(format!("{id}.jsonl"));
        fs::write(&file, body).unwrap();
        set_age(&file, age);
        file
    }

    fn session(&self, id: &str, cwd: &Path, prompt: &str, age: Duration) -> PathBuf {
        self.session_in(&encode_project_path(cwd), id, cwd, prompt, age)
    }
}

fn set_age(file: &Path, age: Duration) {
    let f = File::options().write(true).open(file).unwrap();
    f.set_modified(SystemTime::now() - age).unwrap();
}

const MIN: Duration = Duration::from_secs(60);

fn ids(list: &[blaze_sessions::SessionMeta]) -> Vec<&str> {
    list.iter().map(|s| s.id.as_str()).collect()
}

#[test]
fn lists_a_projects_sessions_newest_first() {
    let s = Setup::new("list");
    let app = s.project("app", true);
    s.session("old", &app, "first try", 30 * MIN);
    s.session("new", &app, "second try", MIN);
    s.session("mid", &app, "in between", 10 * MIN);

    let mut index = SessionIndex::new(s.root());
    let list = index.list_sessions(&app);
    assert_eq!(ids(&list), ["new", "mid", "old"]);
    assert_eq!(list[0].title, "second try");
}

#[test]
fn skips_sessions_without_a_typed_prompt() {
    let s = Setup::new("empty");
    let app = s.project("app", true);
    s.session("real", &app, "do the thing", MIN);
    let dir = s.root().join(encode_project_path(&app));
    fs::copy(fixture("no_real_message.jsonl"), dir.join("empty.jsonl")).unwrap();

    let list = SessionIndex::new(s.root()).list_sessions(&app);
    assert_eq!(ids(&list), ["real"]);
}

#[test]
fn folder_name_collisions_are_split_by_cwd() {
    // "a b" and "a-b" both encode to "...-a-b".
    let s = Setup::new("collide");
    let spaced = s.project("a b", true);
    let dashed = s.project("a-b", true);
    assert_eq!(encode_project_path(&spaced), encode_project_path(&dashed));
    s.session("one", &spaced, "spaced project", MIN);
    s.session("two", &dashed, "dashed project", MIN);

    let mut index = SessionIndex::new(s.root());
    assert_eq!(ids(&index.list_sessions(&spaced)), ["one"]);
    assert_eq!(ids(&index.list_sessions(&dashed)), ["two"]);
}

#[test]
fn falls_back_to_matching_cwd_when_the_folder_name_differs() {
    // E.g. Claude Code shortened a very long folder name.
    let s = Setup::new("fallback");
    let app = s.project("app", true);
    s.session_in("shortened-name-1a2b3c", "x", &app, "hello", MIN);

    let list = SessionIndex::new(s.root()).list_sessions(&app);
    assert_eq!(ids(&list), ["x"]);
}

#[cfg(windows)]
#[test]
fn windows_drive_letter_case_does_not_matter() {
    // Real data: folder "c--Users-..." holds sessions whose cwd is "C:\Users\...".
    let s = Setup::new("case");
    let app = s.project("app", true);
    let lower_dir = encode_project_path(&app).to_lowercase();
    s.session_in(&lower_dir, "x", &app, "hello", MIN);

    let upper = PathBuf::from(app.to_string_lossy().to_uppercase());
    let list = SessionIndex::new(s.root()).list_sessions(&upper);
    assert_eq!(ids(&list), ["x"]);
}

#[test]
fn subagent_logs_are_not_sessions() {
    let s = Setup::new("agents");
    let app = s.project("app", true);
    s.session("main", &app, "build it", MIN);
    // Old layout: agent-*.jsonl next to sessions. New layout: <id>/subagents/agent-*.jsonl.
    s.session("agent-a1b2", &app, "subagent task", MIN);
    let nested = format!("{}/main/subagents", encode_project_path(&app));
    s.session_in(&nested, "agent-c3d4", &app, "nested subagent", MIN);

    let list = SessionIndex::new(s.root()).list_sessions(&app);
    assert_eq!(ids(&list), ["main"]);
}

#[test]
fn changed_files_are_read_again() {
    let s = Setup::new("changed");
    let app = s.project("app", true);
    let file = s.session("x", &app, "first title", MIN);

    let mut index = SessionIndex::new(s.root());
    assert_eq!(index.list_sessions(&app)[0].title, "first title");

    let mut body = fs::read_to_string(&file).unwrap();
    body += &line(
        serde_json::json!({"type": "custom-title", "customTitle": "Renamed", "sessionId": "x"}),
    );
    fs::write(&file, body).unwrap();
    assert_eq!(index.list_sessions(&app)[0].title, "Renamed");
}

#[test]
fn history_folders_group_sessions_by_project() {
    let s = Setup::new("history");
    let app = s.project("app", true);
    let gone = s.project("deleted-project", false);
    let quiet = s.project("no-prompts", true);
    s.session("a1", &app, "one", 5 * MIN);
    s.session("a2", &app, "two", 2 * MIN);
    s.session("g1", &gone, "old work", 60 * MIN);
    let quiet_dir = s.root().join(encode_project_path(&quiet));
    fs::create_dir_all(&quiet_dir).unwrap();
    fs::copy(fixture("no_real_message.jsonl"), quiet_dir.join("q.jsonl")).unwrap();

    let folders = SessionIndex::new(s.root()).list_projects_with_history();
    let summary: Vec<(String, usize, bool)> = folders
        .iter()
        .map(|f| {
            (
                f.path.file_name().unwrap().to_string_lossy().into_owned(),
                f.session_count,
                f.exists,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("app".to_owned(), 2, true),
            ("deleted-project".to_owned(), 1, false)
        ]
    );
    // Last activity is the newest session's.
    let age = SystemTime::now()
        .duration_since(folders[0].last_activity)
        .unwrap();
    assert!(age < 3 * MIN, "{age:?}");
}

#[test]
fn warm_listing_of_500_sessions_is_fast() {
    let s = Setup::new("perf");
    let app = s.project("app", true);
    let dir = s.root().join(encode_project_path(&app));
    fs::create_dir_all(&dir).unwrap();
    let cwd = app.to_string_lossy().into_owned();
    let mut body = attachment(&cwd, "main", "2026-12-05T09:00:00.000Z")
        + &user(&cwd, "main", "2026-12-05T09:00:01.000Z", "a prompt");
    for _ in 0..4 {
        body += &big_assistant(&cwd, "main", 5_000);
    }
    for i in 0..500 {
        fs::write(dir.join(format!("{i:04}.jsonl")), &body).unwrap();
    }

    let mut index = SessionIndex::new(s.root());
    let t = Instant::now();
    assert_eq!(index.list_sessions(&app).len(), 500);
    let cold = t.elapsed();
    let t = Instant::now();
    assert_eq!(index.list_sessions(&app).len(), 500);
    let warm = t.elapsed();
    eprintln!("500 sessions: first read {cold:?}, cached {warm:?}");
    assert!(
        warm < Duration::from_millis(100),
        "cached listing took {warm:?}"
    );
}
