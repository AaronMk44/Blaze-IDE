//! Lists sessions for the added projects, watches `~/.claude/projects` so new sessions and
//! new titles show up by themselves, and checks folders for the Add Project dialog.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::{HistoryFolder, SessionIndex, SessionMeta};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use notify::{RecursiveMode, Watcher};

use crate::git::worktree::{BranchFolder, CantBranch, branch_folders, can_branch};
use crate::project_info;

pub enum Cmd {
    /// Keep these project folders listed. Sent whenever the project list changes.
    Track(Vec<PathBuf>),
    /// The Add Project dialog opened (true) or closed (false).
    WatchHistory(bool),
    /// Check the folder typed in the Add Project dialog.
    Detect(String),
    /// Something changed under `~/.claude/projects` (sent by the watcher).
    Changed,
}

#[derive(Debug)]
pub enum Event {
    Sessions {
        project: PathBuf,
        sessions: Vec<SessionMeta>,
        branch: Option<String>,
        /// False when the folder was deleted or moved.
        exists: bool,
        /// Its branch folders (not the ones that are projects of their own).
        folders: Vec<BranchFolder>,
        /// Whether it can have branch folders.
        can_branch: Result<(), CantBranch>,
    },
    History(Vec<HistoryFolder>),
    Detected(Detection),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detection {
    /// The text this result is for.
    pub input: String,
    pub result: Detected,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Detected {
    Empty,
    Missing,
    NotAFolder,
    Folder(FolderInfo),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FolderInfo {
    /// Canonical path, as it will be stored.
    pub path: PathBuf,
    pub sessions: usize,
    pub last_activity: Option<SystemTime>,
    pub git_branch: Option<String>,
    pub claude_md: bool,
}

pub struct SessionWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

/// Start the worker. `projects_dir` is `~/.claude/projects` (None if there's no home folder).
pub fn spawn(ctx: egui::Context, projects_dir: Option<PathBuf>) -> SessionWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let watcher_tx = cmd_tx.clone();
    std::thread::Builder::new()
        .name("blaze-sessions".into())
        .spawn(move || Worker::new(ctx, projects_dir, event_tx).run(cmd_rx, watcher_tx))
        .expect("start the sessions thread");
    SessionWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

/// After a change, wait this long for the burst of writes to settle before re-listing.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// Re-list everything this often anyway, in case the watcher missed something.
const SAFETY_REFRESH: Duration = Duration::from_secs(30);

/// What one project's list held: sessions, branch, folder exists, branch folders, can branch.
type Listed = (
    Vec<SessionMeta>,
    Option<String>,
    bool,
    Vec<BranchFolder>,
    Result<(), CantBranch>,
);

/// A project's branch folders, without the ones that are tracked projects of their own.
fn folders_of(project: &Path, tracked: &[PathBuf]) -> Vec<BranchFolder> {
    branch_folders(project)
        .into_iter()
        .filter(|f| {
            !tracked
                .iter()
                .any(|t| blaze_sessions::paths::same_path(t, &f.path))
        })
        .collect()
}

/// A project's sessions, its own and its branch folders', newest first, and the folders.
fn listing(
    index: &mut SessionIndex,
    project: &Path,
    tracked: &[PathBuf],
) -> (Vec<SessionMeta>, Vec<BranchFolder>) {
    let folders = folders_of(project, tracked);
    let mut sessions = index.list_sessions(project);
    for folder in folders.iter().filter(|f| !f.gone) {
        sessions.extend(index.list_sessions(&folder.path));
    }
    sessions.sort_by(|a, b| {
        b.last_activity
            .cmp(&a.last_activity)
            .then_with(|| a.id.cmp(&b.id))
    });
    (sessions, folders)
}

struct Worker {
    ctx: egui::Context,
    root: Option<PathBuf>,
    index: Option<SessionIndex>,
    tx: Sender<Event>,
    tracked: Vec<PathBuf>,
    /// What the UI last got per project, so unchanged lists aren't sent again.
    sent: HashMap<PathBuf, Listed>,
    history_open: bool,
}

impl Worker {
    fn new(ctx: egui::Context, root: Option<PathBuf>, tx: Sender<Event>) -> Self {
        let index = root.as_ref().map(SessionIndex::new);
        Self {
            ctx,
            root,
            index,
            tx,
            tracked: Vec::new(),
            sent: HashMap::new(),
            history_open: false,
        }
    }

    fn run(mut self, rx: Receiver<Cmd>, watcher_tx: Sender<Cmd>) {
        // Kept alive for as long as the thread runs.
        let _watcher = self
            .root
            .as_deref()
            .and_then(|root| watch(root, watcher_tx));
        let mut dirty_since: Option<Instant> = None;
        let mut last_refresh = Instant::now();
        loop {
            let wait = match dirty_since {
                Some(t) => (t + DEBOUNCE).saturating_duration_since(Instant::now()),
                None => SAFETY_REFRESH.saturating_sub(last_refresh.elapsed()),
            };
            match rx.recv_timeout(wait) {
                Ok(Cmd::Track(paths)) => {
                    self.sent.retain(|p, _| paths.contains(p));
                    self.tracked = paths;
                    self.refresh();
                }
                Ok(Cmd::WatchHistory(open)) => {
                    self.history_open = open;
                    if open {
                        self.send_history();
                    }
                }
                Ok(Cmd::Detect(input)) => {
                    let detection = self.detect(&input);
                    self.send(Event::Detected(detection));
                }
                Ok(Cmd::Changed) => {
                    dirty_since.get_or_insert_with(Instant::now);
                }
                Err(RecvTimeoutError::Timeout) => {
                    dirty_since = None;
                    last_refresh = Instant::now();
                    self.refresh();
                    if self.history_open {
                        self.send_history();
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }

    /// Re-list every tracked project; send the ones that changed.
    fn refresh(&mut self) {
        for project in self.tracked.clone() {
            let (sessions, folders) = match self.index.as_mut() {
                Some(index) => listing(index, &project, &self.tracked),
                None => (Vec::new(), folders_of(&project, &self.tracked)),
            };
            let branch = project_info::git_branch(&project);
            let now: Listed = (
                sessions,
                branch,
                project.is_dir(),
                folders,
                can_branch(&project),
            );
            if self.sent.get(&project) != Some(&now) {
                self.send(Event::Sessions {
                    project: project.clone(),
                    sessions: now.0.clone(),
                    branch: now.1.clone(),
                    exists: now.2,
                    folders: now.3.clone(),
                    can_branch: now.4,
                });
                self.sent.insert(project, now);
            }
        }
    }

    fn send_history(&mut self) {
        let history = self
            .index
            .as_mut()
            .map(|i| i.list_projects_with_history())
            .unwrap_or_default();
        self.send(Event::History(history));
    }

    fn detect(&mut self, input: &str) -> Detection {
        let home = dirs::home_dir();
        // Relative paths are taken from the home folder: a GUI app has no useful cwd.
        let base = home
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let result = match project_info::expand_input(input, home.as_deref(), &base) {
            None => Detected::Empty,
            Some(p) if !p.exists() => Detected::Missing,
            Some(p) if !p.is_dir() => Detected::NotAFolder,
            Some(p) => {
                let path = project_info::canonical(&p).unwrap_or(p);
                let sessions = self
                    .index
                    .as_mut()
                    .map(|i| i.list_sessions(&path))
                    .unwrap_or_default();
                Detected::Folder(FolderInfo {
                    sessions: sessions.len(),
                    last_activity: sessions.first().map(|s| s.last_activity),
                    git_branch: project_info::git_branch(&path),
                    claude_md: project_info::has_claude_md(&path),
                    path,
                })
            }
        };
        Detection {
            input: input.to_owned(),
            result,
        }
    }
}

/// Watch `root` for session files (`<root>/<folder>/<id>.jsonl`) being added or changed.
fn watch(root: &Path, tx: Sender<Cmd>) -> Option<notify::RecommendedWatcher> {
    let root_owned = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res
            && event.paths.iter().any(|p| is_session_file(&root_owned, p))
        {
            let _ = tx.send(Cmd::Changed);
        }
    })
    .map_err(|e| log::warn!("can't watch {}: {e}", root.display()))
    .ok()?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(|e| log::warn!("can't watch {}: {e}", root.display()))
        .ok()?;
    Some(watcher)
}

fn is_session_file(root: &Path, path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
        && path.parent().and_then(Path::parent) == Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    fn write_session(root: &Path, project: &Path, id: &str, prompt: &str) {
        let dir = root.join(blaze_sessions::paths::encode_project_path(project));
        fs::create_dir_all(&dir).unwrap();
        let cwd = project.to_string_lossy();
        let lines = [
            serde_json::json!({"type": "attachment", "cwd": cwd, "sessionId": id, "timestamp": "2026-12-06T10:00:00.000Z"}),
            serde_json::json!({"type": "user", "cwd": cwd, "sessionId": id, "timestamp": "2026-12-06T10:00:01.000Z",
                               "message": {"role": "user", "content": prompt}}),
        ];
        let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
        fs::write(dir.join(format!("{id}.jsonl")), body).unwrap();
    }

    fn next_sessions(w: &SessionWorker) -> (PathBuf, Vec<SessionMeta>) {
        loop {
            match w.rx.recv_timeout(WAIT).expect("an event") {
                Event::Sessions {
                    project, sessions, ..
                } => return (project, sessions),
                _ => continue,
            }
        }
    }

    /// The next list for `project`: its sessions and branch folders.
    fn next_listing(
        w: &SessionWorker,
        project: &Path,
    ) -> (Vec<SessionMeta>, Vec<crate::git::worktree::BranchFolder>) {
        loop {
            if let Event::Sessions {
                project: p,
                sessions,
                folders,
                ..
            } = w.rx.recv_timeout(WAIT).expect("an event")
                && p == project
            {
                return (sessions, folders);
            }
        }
    }

    /// `app` as a main checkout with one branch folder `f` on `fix-login`, laid out the way git
    /// lays it out (forward slashes in `gitdir`, as git writes them on Windows too).
    fn with_branch_folder(app: &Path, f: &Path) {
        let record = app.join(".git").join("worktrees").join("fix");
        fs::create_dir_all(&record).unwrap();
        let gitdir = f.join(".git").to_string_lossy().replace('\\', "/");
        fs::write(record.join("gitdir"), format!("{gitdir}\n")).unwrap();
        fs::write(record.join("HEAD"), "ref: refs/heads/fix-login\n").unwrap();
        fs::write(f.join(".git"), format!("gitdir: {}\n", record.display())).unwrap();
    }

    /// Canonical `app` and `app.worktrees/fix-login` under `t`, both made.
    fn app_and_folder(t: &TempDir) -> (PathBuf, PathBuf) {
        let app = t.path().join("app");
        let f = t.path().join("app.worktrees").join("fix-login");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&f).unwrap();
        let app = project_info::canonical(&app).unwrap();
        let f = project_info::canonical(&f).unwrap();
        with_branch_folder(&app, &f);
        (app, f)
    }

    #[test]
    fn a_projects_branch_folder_sessions_are_listed_with_it() {
        let t = TempDir::new("worker-branches");
        let root = t.path().join("projects");
        let (app, f) = app_and_folder(&t);
        write_session(&root, &app, "s1", "main work");
        write_session(&root, &f, "s2", "branch work");
        let w = spawn(egui::Context::default(), Some(root));
        w.tx.send(Cmd::Track(vec![app.clone()])).unwrap();
        let (sessions, folders) = next_listing(&w, &app);
        let mut ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, ["s1", "s2"]);
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].branch.as_deref(), Some("fix-login"));
    }

    #[test]
    fn a_branch_folder_that_is_its_own_project_is_not_listed_twice() {
        let t = TempDir::new("worker-branch-project");
        let root = t.path().join("projects");
        let (app, f) = app_and_folder(&t);
        write_session(&root, &app, "s1", "main work");
        write_session(&root, &f, "s2", "branch work");
        let w = spawn(egui::Context::default(), Some(root));
        w.tx.send(Cmd::Track(vec![app.clone(), f.clone()])).unwrap();
        let (sessions, folders) = next_listing(&w, &app);
        assert!(folders.is_empty(), "{folders:?}");
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s1"]);
    }

    fn next_detection(w: &SessionWorker) -> Detection {
        loop {
            if let Event::Detected(d) = w.rx.recv_timeout(WAIT).expect("an event") {
                return d;
            }
        }
    }

    #[test]
    fn tracked_projects_are_listed() {
        let t = TempDir::new("worker-list");
        let root = t.path().join("projects");
        let app = t.path().join("app");
        fs::create_dir_all(&app).unwrap();
        write_session(&root, &app, "s1", "first prompt");

        let w = spawn(egui::Context::default(), Some(root));
        w.tx.send(Cmd::Track(vec![app.clone()])).unwrap();
        let (project, sessions) = next_sessions(&w);
        assert_eq!(project, app);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "first prompt");
    }

    #[test]
    fn a_project_folder_that_is_gone_is_reported() {
        let t = TempDir::new("worker-gone");
        let app = t.path().join("app");
        fs::create_dir_all(&app).unwrap();
        let gone = t.path().join("gone");
        let w = spawn(egui::Context::default(), None);
        w.tx.send(Cmd::Track(vec![app.clone(), gone.clone()]))
            .unwrap();
        let mut seen = HashMap::new();
        while seen.len() < 2 {
            if let Event::Sessions {
                project, exists, ..
            } = w.rx.recv_timeout(WAIT).expect("an event")
            {
                seen.insert(project, exists);
            }
        }
        assert!(seen[&app]);
        assert!(!seen[&gone]);
    }

    #[test]
    fn new_sessions_show_up_without_asking() {
        let t = TempDir::new("worker-watch");
        let root = t.path().join("projects");
        let app = t.path().join("app");
        fs::create_dir_all(&app).unwrap();
        write_session(&root, &app, "s1", "first");

        let w = spawn(egui::Context::default(), Some(root.clone()));
        w.tx.send(Cmd::Track(vec![app.clone()])).unwrap();
        assert_eq!(next_sessions(&w).1.len(), 1);

        write_session(&root, &app, "s2", "second");
        let (_, sessions) = next_sessions(&w);
        assert_eq!(sessions.len(), 2);
    }

    #[test]
    fn detect_reports_sessions_git_and_claude_md() {
        let t = TempDir::new("worker-detect");
        let root = t.path().join("projects");
        let app = crate::project_info::canonical(&{
            let p = t.path().join("app");
            fs::create_dir_all(p.join(".git")).unwrap();
            p
        })
        .unwrap();
        fs::write(app.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(app.join("CLAUDE.md"), "# notes").unwrap();
        write_session(&root, &app, "s1", "hello");

        let w = spawn(egui::Context::default(), Some(root));
        let input = app.to_string_lossy().into_owned();
        w.tx.send(Cmd::Detect(input.clone())).unwrap();
        let d = next_detection(&w);
        assert_eq!(d.input, input);
        let Detected::Folder(info) = d.result else {
            panic!("{:?}", d.result)
        };
        assert_eq!(info.path, app);
        assert_eq!(info.sessions, 1);
        assert!(info.last_activity.is_some());
        assert_eq!(info.git_branch.as_deref(), Some("main"));
        assert!(info.claude_md);
    }

    #[test]
    fn detect_empty_missing_and_file() {
        let t = TempDir::new("worker-detect-bad");
        let file = t.path().join("a.txt");
        fs::write(&file, "x").unwrap();
        let w = spawn(egui::Context::default(), Some(t.path().join("projects")));
        let cases = [
            ("   ".to_owned(), Detected::Empty),
            (
                t.path().join("nope").to_string_lossy().into_owned(),
                Detected::Missing,
            ),
            (file.to_string_lossy().into_owned(), Detected::NotAFolder),
        ];
        for (input, want) in cases {
            w.tx.send(Cmd::Detect(input)).unwrap();
            assert_eq!(next_detection(&w).result, want);
        }
    }

    #[test]
    fn history_is_sent_when_the_dialog_opens() {
        let t = TempDir::new("worker-history");
        let root = t.path().join("projects");
        let app = t.path().join("app");
        fs::create_dir_all(&app).unwrap();
        write_session(&root, &app, "s1", "hello");

        let w = spawn(egui::Context::default(), Some(root));
        w.tx.send(Cmd::WatchHistory(true)).unwrap();
        loop {
            if let Event::History(h) = w.rx.recv_timeout(WAIT).unwrap() {
                assert_eq!(h.len(), 1);
                assert_eq!(h[0].session_count, 1);
                break;
            }
        }
    }
}
