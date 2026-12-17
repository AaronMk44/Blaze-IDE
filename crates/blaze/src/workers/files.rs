//! Lists folders, reads files and watches project folders for the files panel.
//! Coloring runs on a second thread, so a big file doesn't hold up the tree.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{RecursiveMode, Watcher};

use crate::files::changes::ChangeKind;
use crate::files::edit_text::{
    CantEdit, EDIT_LIMIT, Expect, ForEdit, READ_RETRY, SaveError, raw_text_file, read_for_edit,
    retry_read, save_file,
};
use crate::files::highlight::{Highlighter, Span};
use crate::files::ignore_rules::IgnoreRules;
use crate::files::listing::{AllFiles, Entry, list_all, list_dir};
use crate::files::load::{Content, load};

pub enum Cmd {
    /// List one folder of the project at `root` (whose ignore rules mark the entries).
    List { root: PathBuf, dir: PathBuf },
    /// Read a file (again). `version` grows each time the same file is asked for.
    Load { path: PathBuf, version: u64 },
    /// Watch these project folders (replaces the previous set).
    Watch(Vec<PathBuf>),
    /// Where git keeps its state for a project, when it may be outside `<root>/.git` (a
    /// project inside a bigger repo, a worktree, a submodule). Watched with the project.
    WatchGit { root: PathBuf, dirs: Vec<PathBuf> },
    /// List every file in a project, for quick-open.
    ListAll(PathBuf),
    /// Read a file for editing (not the viewer's copy: tabs and line endings as they are).
    ReadForEdit { path: PathBuf },
    /// Save a file being edited, if the disk holds what `expect` says.
    Save {
        path: PathBuf,
        bytes: Vec<u8>,
        expect: Expect,
    },
    /// Color the text of a file being edited.
    ColorEdit {
        path: PathBuf,
        generation: u64,
        text: String,
    },
}

#[derive(Debug)]
pub struct Change {
    pub path: PathBuf,
    pub kind: ChangeKind,
    /// Known to be a folder (removed paths never are, they can't be checked).
    pub is_dir: bool,
}

#[derive(Debug)]
pub enum Event {
    Listed {
        dir: PathBuf,
        result: Result<Vec<Entry>, String>,
    },
    Loaded {
        path: PathBuf,
        version: u64,
        content: Arc<Content>,
    },
    Highlighted {
        path: PathBuf,
        version: u64,
        spans: Arc<Vec<Vec<Span>>>,
    },
    /// Things changed under a watched project folder (ignored paths left out: see
    /// `IgnoredChanged`).
    Changed {
        root: PathBuf,
        changes: Vec<Change>,
    },
    AllFiles {
        root: PathBuf,
        all: Arc<AllFiles>,
    },
    /// Files git ignores changed in these folders (each once), e.g. a build writing to
    /// `target/`. Sent at most once per project per batch; never for `.git`.
    IgnoredChanged {
        root: PathBuf,
        dirs: Vec<PathBuf>,
    },
    /// git's own state changed under a watched project (a commit, a branch switch, staging),
    /// e.g. from git run in a terminal. Sent at most once per project per batch.
    GitChanged {
        root: PathBuf,
    },
    EditRead {
        path: PathBuf,
        result: Result<ForEdit, CantEdit>,
    },
    /// A save finished: Ok holds the bytes written.
    Saved {
        path: PathBuf,
        result: Result<Vec<u8>, SaveError>,
    },
    EditColored {
        path: PathBuf,
        generation: u64,
        spans: Arc<Vec<Vec<Span>>>,
    },
}

pub struct FilesWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

/// Report changes once the folder has been quiet this long...
const DEBOUNCE: Duration = Duration::from_millis(200);
/// ...or at least this often while it keeps changing.
const MAX_DELAY: Duration = Duration::from_secs(1);
/// How long a file Blaze saved counts as Blaze's own change (see [`Worker::own_writes`]).
const OWN_WRITE_WINDOW: Duration = Duration::from_secs(5);
/// Quick-open lists at most this many files.
pub(crate) const ALL_FILES_CAP: usize = 20_000;

pub fn spawn(ctx: egui::Context) -> FilesWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let (fs_tx, fs_rx) = crossbeam_channel::unbounded();
    let (job_tx, job_rx) = crossbeam_channel::unbounded();
    let latest = Arc::new(Mutex::new(HashMap::new()));

    let colors = Colorer {
        ctx: ctx.clone(),
        tx: event_tx.clone(),
        latest: latest.clone(),
    };
    std::thread::Builder::new()
        .name("blaze-highlight".into())
        .spawn(move || colors.run(job_rx))
        .expect("start the highlight thread");

    let worker = Worker {
        ctx,
        tx: event_tx,
        jobs: job_tx,
        latest,
        fs_tx,
        watched: HashMap::new(),
        rules: HashMap::new(),
        git_dirs: HashMap::new(),
        pending: Vec::new(),
        ignored_dirs: BTreeSet::new(),
        git_changed: Vec::new(),
        first_change: None,
        last_change: None,
        own_writes: HashMap::new(),
    };
    std::thread::Builder::new()
        .name("blaze-files".into())
        .spawn(move || worker.run(cmd_rx, fs_rx))
        .expect("start the files thread");
    FilesWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

struct Job {
    path: PathBuf,
    version: u64,
    content: Arc<Content>,
    /// The text of a file being edited (`version` is its generation), not the viewer's.
    edit: bool,
}

/// The newest version asked for, per file and kind (viewer or editor). A coloring job for an
/// older one stops early.
type Latest = Arc<Mutex<HashMap<(PathBuf, bool), u64>>>;

struct Watched {
    _watcher: notify::RecommendedWatcher,
    /// git's folders for this project other than `<root>/.git` (see [`Cmd::WatchGit`]).
    git_dirs: Vec<PathBuf>,
    /// For those of them outside the project folder.
    _git_watchers: Vec<notify::RecommendedWatcher>,
}

struct Worker {
    ctx: egui::Context,
    tx: Sender<Event>,
    jobs: Sender<Job>,
    latest: Latest,
    fs_tx: Sender<(PathBuf, notify::Event)>,
    watched: HashMap<PathBuf, Watched>,
    /// Each project's ignore rules, for listing and for the watcher.
    rules: HashMap<PathBuf, IgnoreRules>,
    /// git's folders per project, kept while the project isn't watched.
    git_dirs: HashMap<PathBuf, Vec<PathBuf>>,
    pending: Vec<(PathBuf, Change)>,
    /// (project, folder) where ignored files changed since the last flush.
    ignored_dirs: BTreeSet<(PathBuf, PathBuf)>,
    /// Projects whose git state changed since the last flush.
    git_changed: Vec<PathBuf>,
    first_change: Option<Instant>,
    last_change: Option<Instant>,
    /// Files this worker saved, with the bytes and when: a watcher change to one that still
    /// holds exactly those bytes is Blaze's own save, so it isn't reported (it would count as
    /// "changed by Claude").
    own_writes: HashMap<PathBuf, (Vec<u8>, Instant)>,
}

impl Worker {
    fn run(mut self, cmds: Receiver<Cmd>, fs: Receiver<(PathBuf, notify::Event)>) {
        loop {
            let timeout = match (self.first_change, self.last_change) {
                (Some(first), Some(last)) => {
                    let due = (last + DEBOUNCE).min(first + MAX_DELAY);
                    due.saturating_duration_since(Instant::now())
                }
                _ => Duration::from_secs(3600),
            };
            crossbeam_channel::select! {
                recv(cmds) -> cmd => match cmd {
                    Ok(cmd) => self.handle(cmd),
                    Err(_) => return,
                },
                recv(fs) -> msg => if let Ok((root, event)) = msg {
                    self.on_fs(root, event);
                },
                default(timeout) => self.flush(),
            }
        }
    }

    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::List { root, dir } => {
                let rules = self
                    .rules
                    .entry(root)
                    .or_insert_with_key(|root| IgnoreRules::new(root));
                let result = list_dir(&dir, rules).map_err(|e| e.to_string());
                self.send(Event::Listed { dir, result });
            }
            Cmd::Load { path, version } => {
                let content = Arc::new(load(&path));
                if content.text().is_some_and(|f| f.highlight) {
                    self.latest
                        .lock()
                        .unwrap()
                        .insert((path.clone(), false), version);
                    let _ = self.jobs.send(Job {
                        path: path.clone(),
                        version,
                        content: content.clone(),
                        edit: false,
                    });
                }
                self.send(Event::Loaded {
                    path,
                    version,
                    content,
                });
            }
            Cmd::ReadForEdit { path } => {
                let result = retry_read(|| read_for_edit(&path, EDIT_LIMIT), &READ_RETRY);
                self.send(Event::EditRead { path, result });
            }
            Cmd::Save {
                path,
                bytes,
                expect,
            } => {
                let result = save_file(&path, &bytes, &expect).map(|()| {
                    self.own_writes
                        .insert(path.clone(), (bytes.clone(), Instant::now()));
                    bytes
                });
                self.send(Event::Saved { path, result });
            }
            Cmd::ColorEdit {
                path,
                generation,
                text,
            } => {
                self.latest
                    .lock()
                    .unwrap()
                    .insert((path.clone(), true), generation);
                let _ = self.jobs.send(Job {
                    path,
                    version: generation,
                    content: Arc::new(Content::Text(raw_text_file(&text))),
                    edit: true,
                });
            }
            Cmd::ListAll(root) => {
                let all = Arc::new(list_all(&root, ALL_FILES_CAP));
                self.send(Event::AllFiles { root, all });
            }
            Cmd::WatchGit { root, dirs } => {
                // The same form as the paths the OS reports.
                let dirs = dirs
                    .iter()
                    .filter_map(|d| crate::project_info::canonical(d).ok())
                    .filter(|d| *d != root.join(".git"))
                    .collect();
                // Both of a project's git threads report them.
                if self.git_dirs.get(&root) == Some(&dirs) {
                    return;
                }
                self.git_dirs.insert(root.clone(), dirs);
                self.watch_git(&root);
            }
            Cmd::Watch(roots) => {
                self.watched.retain(|root, _| roots.contains(root));
                for root in roots {
                    if !self.watched.contains_key(&root)
                        && let Some(watcher) = watch(&root, &root, self.fs_tx.clone())
                    {
                        // Fresh rules: a .gitignore may have changed while unwatched.
                        self.rules.insert(root.clone(), IgnoreRules::new(&root));
                        self.watched.insert(
                            root.clone(),
                            Watched {
                                _watcher: watcher,
                                git_dirs: Vec::new(),
                                _git_watchers: Vec::new(),
                            },
                        );
                        self.watch_git(&root);
                    }
                }
            }
        }
    }

    /// Watch the project's git folders that lie outside it (one watcher covers a folder
    /// inside another: a worktree's own folder sits inside the shared one).
    fn watch_git(&mut self, root: &Path) {
        let (Some(watched), Some(dirs)) = (self.watched.get_mut(root), self.git_dirs.get(root))
        else {
            return;
        };
        watched.git_dirs = dirs.clone();
        watched._git_watchers = dirs
            .iter()
            .filter(|d| !d.starts_with(root))
            .filter(|d| !dirs.iter().any(|o| o != *d && d.starts_with(o)))
            .filter_map(|d| watch(d, root, self.fs_tx.clone()))
            .collect();
    }

    fn on_fs(&mut self, root: PathBuf, event: notify::Event) {
        let Some(watched) = self.watched.get(&root) else {
            return; // no longer watched
        };
        let rules = self
            .rules
            .entry(root.clone())
            .or_insert_with_key(|root| IgnoreRules::new(root));
        let mut kept = false;
        for (path, kind) in classify(&event) {
            if path.file_name().is_some_and(|n| n == ".gitignore")
                && let Some(dir) = path.parent()
            {
                rules.forget(dir);
            }
            let git_state = is_git_state(&root.join(".git"), &path)
                || watched.git_dirs.iter().any(|d| is_git_state(d, &path));
            if git_state {
                if !self.git_changed.contains(&root) {
                    self.git_changed.push(root.clone());
                }
                kept = true;
                continue;
            }
            if !path.starts_with(&root) {
                continue; // the rest of a git folder outside the project
            }
            let is_dir = kind != ChangeKind::Removed && path.is_dir();
            if rules.is_ignored(&path, is_dir) {
                let in_git = path
                    .strip_prefix(&root)
                    .is_ok_and(|rel| rel.components().any(|c| c.as_os_str() == ".git"));
                if !in_git && let Some(dir) = path.parent() {
                    self.ignored_dirs.insert((root.clone(), dir.to_path_buf()));
                    kept = true;
                }
                continue;
            }
            let change = Change { path, kind, is_dir };
            let same_as_last = self
                .pending
                .last()
                .is_some_and(|(r, c)| *r == root && c.path == change.path && c.kind == change.kind);
            if !same_as_last {
                self.pending.push((root.clone(), change));
            }
            kept = true;
        }
        if kept {
            let now = Instant::now();
            self.first_change.get_or_insert(now);
            self.last_change = Some(now);
        }
    }

    /// Send what piled up, one event per project folder.
    fn flush(&mut self) {
        self.first_change = None;
        self.last_change = None;
        self.drop_own_writes();
        let mut by_root: Vec<(PathBuf, Vec<Change>)> = Vec::new();
        for (root, change) in self.pending.drain(..) {
            match by_root.iter_mut().find(|(r, _)| *r == root) {
                Some((_, changes)) => changes.push(change),
                None => by_root.push((root, vec![change])),
            }
        }
        for (root, changes) in by_root {
            self.send(Event::Changed { root, changes });
        }
        let mut ignored: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for (root, dir) in std::mem::take(&mut self.ignored_dirs) {
            match ignored.last_mut() {
                Some((r, dirs)) if *r == root => dirs.push(dir),
                _ => ignored.push((root, vec![dir])),
            }
        }
        for (root, dirs) in ignored {
            self.send(Event::IgnoredChanged { root, dirs });
        }
        for root in std::mem::take(&mut self.git_changed) {
            self.send(Event::GitChanged { root });
        }
    }
}

impl Worker {
    /// Leave out pending changes that are only Blaze's own saves: the file still holds
    /// exactly what was written. Only `Modified`: a save that brings back a deleted file is
    /// reported, so the tree lists it.
    fn drop_own_writes(&mut self) {
        let now = Instant::now();
        self.own_writes
            .retain(|_, (_, at)| now.duration_since(*at) < OWN_WRITE_WINDOW);
        if self.own_writes.is_empty() {
            return;
        }
        let own = &self.own_writes;
        self.pending.retain(|(_, change)| {
            let ours = change.kind == ChangeKind::Modified
                && own.get(&change.path).is_some_and(|(bytes, _)| {
                    std::fs::read(&change.path).is_ok_and(|now| now == *bytes)
                });
            !ours
        });
    }
}

/// A change to git's own state in `git_dir`: HEAD, the index, refs, or a merge or rebase in
/// progress. Not lock files, objects or logs (they change along with these).
pub(crate) fn is_git_state(git_dir: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(git_dir) else {
        return false;
    };
    if path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(".lock"))
    {
        return false;
    }
    rel.components().next().is_some_and(|first| {
        matches!(
            first.as_os_str().to_str(),
            Some(
                "HEAD"
                    | "index"
                    | "MERGE_HEAD"
                    | "packed-refs"
                    | "refs"
                    | "rebase-merge"
                    | "rebase-apply"
            )
        )
    })
}

/// What an OS event means for files: created, changed or removed paths.
fn classify(event: &notify::Event) -> Vec<(PathBuf, ChangeKind)> {
    let all = |kind| event.paths.iter().map(|p| (p.clone(), kind)).collect();
    match event.kind {
        EventKind::Create(_) => all(ChangeKind::Created),
        EventKind::Remove(_) => all(ChangeKind::Removed),
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => all(ChangeKind::Removed),
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => all(ChangeKind::Created),
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if event.paths.len() == 2 => vec![
            (event.paths[0].clone(), ChangeKind::Removed),
            (event.paths[1].clone(), ChangeKind::Created),
        ],
        EventKind::Modify(ModifyKind::Name(_)) => event
            .paths
            .iter()
            .map(|p| {
                let kind = if p.exists() {
                    ChangeKind::Created
                } else {
                    ChangeKind::Removed
                };
                (p.clone(), kind)
            })
            .collect(),
        EventKind::Modify(ModifyKind::Metadata(_)) | EventKind::Access(_) => Vec::new(),
        EventKind::Modify(_) | EventKind::Any | EventKind::Other => all(ChangeKind::Modified),
    }
}

/// Watches `dir` and everything in it; its events are passed on as the project `root`'s.
fn watch(
    dir: &Path,
    root: &Path,
    tx: Sender<(PathBuf, notify::Event)>,
) -> Option<notify::RecommendedWatcher> {
    let root = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(event) = res {
            let _ = tx.send((root.clone(), event));
        }
    })
    .map_err(|e| log::warn!("can't watch {}: {e}", dir.display()))
    .ok()?;
    watcher
        .watch(dir, RecursiveMode::Recursive)
        .map_err(|e| log::warn!("can't watch {}: {e}", dir.display()))
        .ok()?;
    Some(watcher)
}

/// The highlight thread.
struct Colorer {
    ctx: egui::Context,
    tx: Sender<Event>,
    latest: Latest,
}

impl Colorer {
    fn run(self, jobs: Receiver<Job>) {
        // Loaded on the first job, so starting Blaze doesn't pay for it.
        let mut highlighter: Option<Highlighter> = None;
        while let Ok(job) = jobs.recv() {
            let key = (job.path.clone(), job.edit);
            let current = || self.latest.lock().unwrap().get(&key) == Some(&job.version);
            if !current() {
                continue;
            }
            let Some(file) = job.content.text() else {
                continue;
            };
            let h = highlighter.get_or_insert_with(Highlighter::new);
            let Some(spans) = h.highlight(&job.path, file, &|| !current()) else {
                continue;
            };
            let spans = Arc::new(spans);
            let event = if job.edit {
                Event::EditColored {
                    path: job.path,
                    generation: job.version,
                    spans,
                }
            } else {
                Event::Highlighted {
                    path: job.path,
                    version: job.version,
                    spans,
                }
            };
            if self.tx.send(event).is_ok() {
                self.ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::edit_text::{Expect, SaveError};
    use crate::files::highlight::Token;
    use crate::testutil::TempDir;
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(5);

    fn next<T>(w: &FilesWorker, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = w.rx.recv_timeout(WAIT).expect("an event in time");
            if let Some(t) = pick(event) {
                return t;
            }
        }
    }

    #[test]
    fn lists_a_folder() {
        let t = TempDir::new("fw-list");
        fs::write(t.path().join("a.rs"), "").unwrap();
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::List {
            root: t.path().to_path_buf(),
            dir: t.path().to_path_buf(),
        })
        .unwrap();
        let (dir, result) = next(&w, |e| match e {
            Event::Listed { dir, result } => Some((dir, result)),
            _ => None,
        });
        assert_eq!(dir, t.path());
        assert_eq!(result.unwrap()[0].name, "a.rs");
    }

    #[test]
    fn lists_every_file_for_quick_open() {
        let t = TempDir::new("fw-all");
        fs::create_dir_all(t.path().join("src")).unwrap();
        fs::write(t.path().join("src").join("main.rs"), "").unwrap();
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::ListAll(t.path().to_path_buf())).unwrap();
        let (root, all) = next(&w, |e| match e {
            Event::AllFiles { root, all } => Some((root, all)),
            _ => None,
        });
        assert_eq!(root, t.path());
        assert_eq!(all.files, ["src/main.rs"]);
    }

    #[test]
    fn loads_then_colors_a_file() {
        let t = TempDir::new("fw-load");
        let path = t.path().join("main.rs");
        fs::write(&path, "fn main() {}\n").unwrap();
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::Load {
            path: path.clone(),
            version: 3,
        })
        .unwrap();
        let (version, content) = next(&w, |e| match e {
            Event::Loaded {
                version, content, ..
            } => Some((version, content)),
            _ => None,
        });
        assert_eq!(version, 3);
        assert!(matches!(*content, Content::Text(_)));
        let (p, version, spans) = next(&w, |e| match e {
            Event::Highlighted {
                path,
                version,
                spans,
            } => Some((path, version, spans)),
            _ => None,
        });
        assert_eq!((p, version), (path, 3));
        assert_eq!(spans[0][0].token, Token::Keyword);
    }

    fn has(changes: &[Change], path: &Path) -> bool {
        changes.iter().any(|c| c.path == path)
    }

    /// Start watching `root` and wait until the OS watcher is really live: keep touching a
    /// probe file until its change comes back. (Writes right after `watch()` can be missed.)
    fn watching(w: &FilesWorker, root: &Path) {
        w.tx.send(Cmd::Watch(vec![root.to_path_buf()])).unwrap();
        let probe = root.join("probe.txt");
        for i in 0..50 {
            fs::write(&probe, i.to_string()).unwrap();
            if let Ok(Event::Changed { changes, .. }) =
                w.rx.recv_timeout(Duration::from_millis(300))
                && has(&changes, &probe)
            {
                return;
            }
        }
        panic!("the watcher never started");
    }

    /// Collect changes until one for `path` shows up.
    fn changes_until(w: &FilesWorker, path: &Path) -> Vec<Change> {
        let mut all = Vec::new();
        while !has(&all, path) {
            if let Event::Changed { changes, .. } =
                w.rx.recv_timeout(WAIT).expect("a change in time")
            {
                all.extend(changes);
            }
        }
        all
    }

    #[test]
    fn reports_changed_files_but_not_ignored_ones() {
        let t = TempDir::new("fw-watch");
        let root = crate::project_info::canonical(t.path()).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(
            root.join(".gitignore"),
            "target/
",
        )
        .unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);

        fs::write(root.join("target").join("build.log"), "noise").unwrap();
        fs::write(root.join(".git").join("index"), "noise").unwrap();
        let file = root.join("lib.rs");
        fs::write(
            &file,
            "pub fn x() {}
",
        )
        .unwrap();

        let got = changes_until(&w, &file);
        assert!(
            !has(&got, &root.join("target").join("build.log")),
            "{got:?}"
        );
        assert!(!has(&got, &root.join(".git").join("index")), "{got:?}");
        assert!(got.iter().all(|c| !c.is_dir), "{got:?}");
    }

    #[test]
    fn new_folders_are_reported_as_folders() {
        let t = TempDir::new("fw-watch-dir");
        let root = crate::project_info::canonical(t.path()).unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        let docs = root.join("docs");
        fs::create_dir(&docs).unwrap();
        let got = changes_until(&w, &docs);
        let c = got.iter().find(|c| c.path == docs).unwrap();
        assert!(c.is_dir);
        assert_eq!(c.kind, ChangeKind::Created);
    }

    #[test]
    fn git_state_files_are_told_apart() {
        let root = Path::new("/p");
        for yes in [
            ".git/HEAD",
            ".git/index",
            ".git/refs/heads/main",
            ".git/MERGE_HEAD",
            ".git/rebase-merge/done",
            ".git/packed-refs",
        ] {
            assert!(is_git_state(&root.join(".git"), &root.join(yes)), "{yes}");
        }
        for no in [
            ".git/index.lock",
            ".git/objects/ab/cdef",
            ".git/logs/HEAD",
            ".git/FETCH_HEAD",
            "src/HEAD",
            ".gitignore",
        ] {
            assert!(!is_git_state(&root.join(".git"), &root.join(no)), "{no}");
        }
    }

    /// A project inside a bigger repo: git's folder is above the project folder.
    #[test]
    fn a_commit_in_a_git_folder_outside_the_project_is_passed_on() {
        let t = TempDir::new("fw-git-out");
        let top = crate::project_info::canonical(t.path()).unwrap();
        let git = top.join(".git");
        fs::create_dir_all(git.join("refs").join("heads")).unwrap();
        let root = top.join("sub");
        fs::create_dir_all(&root).unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        w.tx.send(Cmd::WatchGit {
            root: root.clone(),
            dirs: vec![git.clone()],
        })
        .unwrap();
        // Writes right after the watch starts can be missed: keep writing.
        for i in 0..50 {
            fs::write(git.join("FETCH_HEAD"), i.to_string()).unwrap();
            fs::write(git.join("index"), i.to_string()).unwrap();
            let until = Instant::now() + Duration::from_millis(300);
            while let Ok(event) = w.rx.recv_deadline(until) {
                match event {
                    Event::GitChanged { root: got } => return assert_eq!(got, root),
                    Event::Changed { changes, .. } => assert!(
                        changes.iter().all(|c| c.path.starts_with(&root)),
                        "{changes:?}"
                    ),
                    _ => {}
                }
            }
        }
        panic!("the commit was never passed on");
    }

    #[test]
    fn a_commit_in_the_terminal_is_passed_on() {
        let t = TempDir::new("fw-git");
        let root = crate::project_info::canonical(t.path()).unwrap();
        fs::create_dir_all(root.join(".git").join("refs").join("heads")).unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        fs::write(root.join(".git").join("index"), "new index").unwrap();
        let got = loop {
            match w.rx.recv_timeout(WAIT).expect("an event in time") {
                Event::GitChanged { root } => break root,
                Event::Changed { changes, .. } => assert!(
                    changes
                        .iter()
                        .all(|c| !c.path.starts_with(root.join(".git"))),
                    "{changes:?}"
                ),
                _ => {}
            }
        };
        assert_eq!(got, root);
    }

    /// The listing of `root` itself.
    fn listing(w: &FilesWorker, root: &Path) -> Vec<Entry> {
        w.tx.send(Cmd::List {
            root: root.to_path_buf(),
            dir: root.to_path_buf(),
        })
        .unwrap();
        next(w, |e| match e {
            Event::Listed { result, .. } => Some(result.unwrap()),
            _ => None,
        })
    }

    #[test]
    fn an_edited_gitignore_changes_the_next_listing() {
        let t = TempDir::new("fw-list-ignore");
        let root = crate::project_info::canonical(t.path()).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("notes.md"), "").unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        let is_ignored = |entries: &[Entry]| {
            entries
                .iter()
                .find(|e| e.name == "notes.md")
                .expect("notes.md is listed")
                .ignored
        };
        assert!(!is_ignored(&listing(&w, &root)));
        let gitignore = root.join(".gitignore");
        fs::write(&gitignore, "notes.md\n").unwrap();
        changes_until(&w, &gitignore);
        assert!(is_ignored(&listing(&w, &root)));
    }

    #[test]
    fn a_build_in_an_ignored_folder_is_a_few_folder_events() {
        let t = TempDir::new("fw-ignored-build");
        let root = crate::project_info::canonical(t.path()).unwrap();
        let git = root.join(".git");
        let target = root.join("target");
        fs::create_dir_all(&git).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);

        for i in 0..500 {
            fs::write(target.join(format!("out{i}.o")), "x").unwrap();
        }
        fs::write(git.join("index"), "noise").unwrap();
        let file = root.join("lib.rs");
        fs::write(&file, "pub fn x() {}").unwrap();

        let (mut saw_file, mut saw_target, mut folder_events) = (false, false, 0);
        while !(saw_file && saw_target) {
            match w.rx.recv_timeout(WAIT).expect("an event in time") {
                Event::Changed { changes, .. } => {
                    assert!(
                        changes
                            .iter()
                            .all(|c| !c.path.starts_with(&target) && !c.path.starts_with(&git)),
                        "{changes:?}"
                    );
                    saw_file |= has(&changes, &file);
                }
                Event::IgnoredChanged { root: got, dirs } => {
                    assert_eq!(got, root);
                    let target_times = dirs.iter().filter(|d| **d == target).count();
                    assert!(target_times <= 1, "{dirs:?}");
                    assert!(dirs.iter().all(|d| !d.starts_with(&git)), "{dirs:?}");
                    saw_target |= target_times == 1;
                    folder_events += 1;
                }
                _ => {}
            }
        }
        assert!(folder_events <= 10, "{folder_events} folder events");
    }

    #[test]
    fn reads_a_file_for_editing() {
        let t = TempDir::new("fw-edit-read");
        let path = t.path().join("main.rs");
        fs::write(&path, "a\r\nb").unwrap();
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::ReadForEdit { path: path.clone() }).unwrap();
        let (p, result) = next(&w, |e| match e {
            Event::EditRead { path, result } => Some((path, result)),
            _ => None,
        });
        assert_eq!(p, path);
        assert_eq!(result.unwrap().raw.text, "a\nb");
    }

    #[test]
    fn a_save_is_refused_when_the_file_changed() {
        let t = TempDir::new("fw-save-refused");
        let path = t.path().join("a.txt");
        fs::write(&path, "theirs").unwrap();
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::Save {
            path: path.clone(),
            bytes: b"mine".to_vec(),
            expect: Expect::Same(b"old".to_vec()),
        })
        .unwrap();
        let result = next(&w, |e| match e {
            Event::Saved { result, .. } => Some(result),
            _ => None,
        });
        assert_eq!(result, Err(SaveError::Changed(Some(b"theirs".to_vec()))));
    }

    /// Save `text` to `path` through the worker and wait until it's done.
    fn save(w: &FilesWorker, path: &Path, text: &str) {
        w.tx.send(Cmd::Save {
            path: path.to_path_buf(),
            bytes: text.as_bytes().to_vec(),
            expect: Expect::Anything,
        })
        .unwrap();
        let result = next(w, |e| match e {
            Event::Saved { result, .. } => Some(result),
            _ => None,
        });
        assert_eq!(result, Ok(text.as_bytes().to_vec()));
    }

    #[test]
    fn our_own_save_is_not_reported_as_a_change() {
        let t = TempDir::new("fw-own-save");
        let root = crate::project_info::canonical(t.path()).unwrap();
        let mine = root.join("a.txt");
        let other = root.join("b.txt");
        fs::write(&mine, "old").unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        save(&w, &mine, "mine");
        fs::write(&other, "x").unwrap();
        let all = changes_until(&w, &other);
        assert!(!has(&all, &mine), "{all:?}");
    }

    #[test]
    fn a_different_write_after_our_save_is_reported() {
        let t = TempDir::new("fw-save-then-theirs");
        let root = crate::project_info::canonical(t.path()).unwrap();
        let file = root.join("a.txt");
        fs::write(&file, "old").unwrap();
        let w = spawn(egui::Context::default());
        watching(&w, &root);
        save(&w, &file, "mine");
        fs::write(&file, "theirs").unwrap();
        changes_until(&w, &file);
    }

    #[test]
    fn colors_text_being_edited() {
        let t = TempDir::new("fw-edit-color");
        let w = spawn(egui::Context::default());
        w.tx.send(Cmd::ColorEdit {
            path: t.path().join("main.rs"),
            generation: 3,
            text: "fn main() {}\n".into(),
        })
        .unwrap();
        let (generation, spans) = next(&w, |e| match e {
            Event::EditColored {
                generation, spans, ..
            } => Some((generation, spans)),
            _ => None,
        });
        assert_eq!(generation, 3);
        assert!(!spans[0].is_empty());
    }
}
