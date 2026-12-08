//! Runs git for the Git tab, on background threads: two per project, so a slow push in one
//! repo never holds up another. Each project's network commands (fetch, pull, push) run in
//! order on one thread, and everything else in order on the other: a fetch that waits on a
//! slow remote doesn't hold up the file list or a diff. The panel never starts a local
//! change while a pull or push runs.
//!
//! git waits as long as it needs: a login or signing window may be waiting for the owner.
//! Blaze's log gets the git command's name and exit code only, never git's output (it can
//! hold remote addresses with tokens).

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender};

use crate::git::command::{
    DiffOf, Op, branches_args, commit_files_args, diff_args, git_command, log_args, op_args,
    op_stdin, remotes_args, repo_args, status_args, unpushed_args,
};
use crate::git::parse::{
    Branch, Commit, Diff, FileChange, Status, new_file_diff, parse_branches, parse_diff, parse_log,
    parse_name_status, parse_status,
};

/// `root` is always the project folder as Blaze stores it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    Status(PathBuf),
    Log {
        root: PathBuf,
        skip: usize,
    },
    Branches(PathBuf),
    CommitFiles {
        root: PathBuf,
        id: String,
    },
    Diff {
        root: PathBuf,
        of: DiffOf,
        ticket: u64,
    },
    Run {
        root: PathBuf,
        op: Op,
    },
}

impl Cmd {
    /// Whether it talks to a remote, and so runs on the project's network thread.
    fn is_network(&self) -> bool {
        matches!(
            self,
            Cmd::Run {
                op: Op::Fetch | Op::Pull | Op::Push { .. },
                ..
            }
        )
    }

    fn root(&self) -> &Path {
        match self {
            Cmd::Status(root) | Cmd::Branches(root) => root,
            Cmd::Log { root, .. }
            | Cmd::CommitFiles { root, .. }
            | Cmd::Diff { root, .. }
            | Cmd::Run { root, .. } => root,
        }
    }
}

/// Why there's no repo to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRepo {
    NotARepo,
    NoGit,
}

/// A merge or rebase that stopped part-way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    #[default]
    None,
    Merge,
    Rebase,
}

#[derive(Debug)]
pub enum Event {
    NoRepo {
        root: PathBuf,
        why: NoRepo,
    },
    /// The repo was found: where git keeps its state for this project (its own folder, and
    /// the folder it shares with other worktrees). Often just `<top>/.git`.
    Found {
        root: PathBuf,
        git_dirs: Vec<PathBuf>,
    },
    Status {
        root: PathBuf,
        /// The repo's top folder: status paths are relative to it.
        top: PathBuf,
        status: Status,
        remotes: Vec<String>,
        progress: Progress,
    },
    Log {
        root: PathBuf,
        skip: usize,
        commits: Vec<Commit>,
        /// Ids of commits the remote branch doesn't have (first page only).
        unpushed: HashSet<String>,
    },
    Branches {
        root: PathBuf,
        branches: Vec<Branch>,
    },
    CommitFiles {
        root: PathBuf,
        id: String,
        files: Vec<FileChange>,
    },
    Diff {
        root: PathBuf,
        ticket: u64,
        diff: Result<Diff, String>,
    },
    Done {
        root: PathBuf,
        op: Op,
        result: Result<(), String>,
    },
}

impl Event {
    pub fn root(&self) -> &Path {
        match self {
            Event::NoRepo { root, .. }
            | Event::Found { root, .. }
            | Event::Status { root, .. }
            | Event::Log { root, .. }
            | Event::Branches { root, .. }
            | Event::CommitFiles { root, .. }
            | Event::Diff { root, .. }
            | Event::Done { root, .. } => root,
        }
    }
}

pub struct GitWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

pub fn spawn(ctx: egui::Context) -> GitWorker {
    spawn_with(ctx, Vec::new())
}

/// Like [`spawn`], with extra environment for every git it runs (tests use it to keep git
/// away from the owner's settings).
pub(crate) fn spawn_with(ctx: egui::Context, extra_env: Vec<(OsString, OsString)>) -> GitWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<Cmd>();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let env = Arc::new(extra_env);
    std::thread::Builder::new()
        .name("blaze-git".into())
        .spawn(move || {
            let mut repos: HashMap<(PathBuf, bool), Sender<Cmd>> = HashMap::new();
            for cmd in cmd_rx {
                let root = cmd.root().to_path_buf();
                let key = (root.clone(), cmd.is_network());
                let tx = repos.entry(key).or_insert_with(|| {
                    let (tx, rx) = crossbeam_channel::unbounded();
                    let repo = RepoThread {
                        root,
                        found: None,
                        ctx: ctx.clone(),
                        tx: event_tx.clone(),
                        env: env.clone(),
                    };
                    std::thread::Builder::new()
                        .name("blaze-git-repo".into())
                        .spawn(move || repo.run(rx))
                        .expect("start a git thread");
                    tx
                });
                let _ = tx.send(cmd);
            }
        })
        .expect("start the git thread");
    GitWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

/// Where a project's repo is.
struct Found {
    top: PathBuf,
    git_dir: PathBuf,
}

enum Fail {
    NoGit,
    Exit(String),
}

impl Fail {
    fn message(self) -> String {
        match self {
            Fail::NoGit => "git isn't installed.".into(),
            Fail::Exit(message) => message,
        }
    }
}

/// One project's thread.
struct RepoThread {
    root: PathBuf,
    found: Option<Found>,
    ctx: egui::Context,
    tx: Sender<Event>,
    env: Arc<Vec<(OsString, OsString)>>,
}

impl RepoThread {
    fn run(mut self, cmds: Receiver<Cmd>) {
        for cmd in cmds {
            self.handle(cmd);
        }
    }

    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }

    /// Runs git in `cwd` and returns its output, or why it failed.
    fn git(
        &self,
        cwd: &Path,
        args: &[String],
        stdin: Option<&str>,
        more_env: &[(OsString, OsString)],
    ) -> Result<Vec<u8>, Fail> {
        let mut env: Vec<(OsString, OsString)> = more_env.to_vec();
        env.extend(self.env.iter().cloned());
        let mut cmd = git_command(cwd, args, &env);
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let name = args
            .iter()
            .find(|a| *a != "--no-optional-locks")
            .map_or("", String::as_str);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Fail::NoGit
            } else {
                log::warn!("couldn't start git {name}: {e}");
                Fail::Exit(format!("Couldn't start git: {e}"))
            }
        })?;
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let _ = pipe.write_all(text.as_bytes());
        }
        let out = child
            .wait_with_output()
            .map_err(|e| Fail::Exit(format!("git didn't finish: {e}")))?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let code = out.status.code().unwrap_or(-1);
        log::info!("git {name} exited with {code}");
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Err(Fail::Exit(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("git exited with code {code}")
        }))
    }

    /// Finds the repo (once found, it's kept). Sends NoRepo and returns None if there's none.
    fn repo(&mut self) -> Option<(PathBuf, PathBuf)> {
        if self.found.is_none() {
            // Blaze stores folders with `\\?\` on Windows; git is happier without it.
            let cwd = PathBuf::from(crate::files::project::root_text(&self.root));
            match self.git(&cwd, &repo_args(), None, &[]) {
                Ok(out) => {
                    let out = String::from_utf8_lossy(&out).into_owned();
                    let mut lines = out.lines().map(|l| PathBuf::from(l.trim()));
                    if let (Some(top), Some(git_dir), Some(common)) =
                        (lines.next(), lines.next(), lines.next())
                    {
                        let mut git_dirs = vec![git_dir.clone()];
                        if common != git_dir {
                            git_dirs.push(common);
                        }
                        self.send(Event::Found {
                            root: self.root.clone(),
                            git_dirs,
                        });
                        self.found = Some(Found { top, git_dir });
                    }
                }
                Err(fail) => {
                    let why = match fail {
                        Fail::NoGit => NoRepo::NoGit,
                        Fail::Exit(_) => NoRepo::NotARepo,
                    };
                    self.send(Event::NoRepo {
                        root: self.root.clone(),
                        why,
                    });
                    return None;
                }
            }
        }
        self.found
            .as_ref()
            .map(|f| (f.top.clone(), f.git_dir.clone()))
    }

    fn handle(&mut self, cmd: Cmd) {
        let root = self.root.clone();
        let Some((top, git_dir)) = self.repo() else {
            if let Cmd::Run { op, .. } = cmd {
                let result = Err("This project isn't in a git repository.".into());
                self.send(Event::Done { root, op, result });
            }
            return;
        };
        match cmd {
            Cmd::Status(_) => {
                let status = match self.git(&top, &status_args(), None, &[]) {
                    Ok(out) => parse_status(&out),
                    Err(_) => {
                        // The repo went away (folder deleted, `.git` removed): look again.
                        self.found = None;
                        if self.repo().is_none() {
                            return;
                        }
                        Status::default()
                    }
                };
                let remotes = self
                    .git(&top, &remotes_args(), None, &[])
                    .map(|out| {
                        String::from_utf8_lossy(&out)
                            .lines()
                            .map(|l| l.trim().to_owned())
                            .filter(|l| !l.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let progress = if git_dir.join("rebase-merge").exists()
                    || git_dir.join("rebase-apply").exists()
                {
                    Progress::Rebase
                } else if git_dir.join("MERGE_HEAD").exists() {
                    Progress::Merge
                } else {
                    Progress::None
                };
                self.send(Event::Status {
                    root,
                    top,
                    status,
                    remotes,
                    progress,
                });
            }
            Cmd::Log { skip, .. } => {
                // A branch with no commits yet has no log: that's an empty list.
                let commits = self
                    .git(&top, &log_args(skip), None, &[])
                    .map(|out| parse_log(&out))
                    .unwrap_or_default();
                let unpushed = if skip == 0 {
                    self.git(&top, &unpushed_args(), None, &[])
                        .map(|out| {
                            String::from_utf8_lossy(&out)
                                .lines()
                                .map(|l| l.trim().to_owned())
                                .filter(|l| !l.is_empty())
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    HashSet::new()
                };
                self.send(Event::Log {
                    root,
                    skip,
                    commits,
                    unpushed,
                });
            }
            Cmd::Branches(_) => {
                let english = [("LC_ALL".into(), "C".into())];
                let branches = self
                    .git(&top, &branches_args(), None, &english)
                    .map(|out| parse_branches(&out))
                    .unwrap_or_default();
                self.send(Event::Branches { root, branches });
            }
            Cmd::CommitFiles { id, .. } => {
                let files = self
                    .git(&top, &commit_files_args(&id), None, &[])
                    .map(|out| parse_name_status(&out))
                    .unwrap_or_default();
                self.send(Event::CommitFiles { root, id, files });
            }
            Cmd::Diff { of, ticket, .. } => {
                let diff = match (&of, diff_args(&of)) {
                    (DiffOf::Untracked(path), _) => match inside(path) {
                        Ok(()) => std::fs::read(top.join(path))
                            .map(|bytes| new_file_diff(&bytes))
                            .map_err(|e| format!("Couldn't read {path}: {e}")),
                        Err(e) => Err(e),
                    },
                    (_, Some(args)) => self
                        .git(&top, &args, None, &[])
                        .map(|out| parse_diff(&out))
                        .map_err(Fail::message),
                    (_, None) => Err("No diff for this file.".into()),
                };
                self.send(Event::Diff { root, ticket, diff });
            }
            Cmd::Run { op, .. } => {
                let result = self.run_op(&top, &op);
                self.send(Event::Done { root, op, result });
            }
        }
    }

    fn run_op(&self, top: &Path, op: &Op) -> Result<(), String> {
        let args = op_args(op)?;
        let stdin = op_stdin(op);
        match op {
            Op::Discard { tracked, untracked } => {
                // Check every path first, so a bad one means nothing is touched.
                for path in untracked {
                    inside(path)?;
                }
                if !tracked.is_empty() {
                    self.git(top, &args, stdin.as_deref(), &[])
                        .map_err(Fail::message)?;
                }
                for path in untracked {
                    std::fs::remove_file(top.join(path))
                        .map_err(|e| format!("Couldn't delete {path}: {e}"))?;
                }
                Ok(())
            }
            _ => self
                .git(top, &args, stdin.as_deref(), &[])
                .map(drop)
                .map_err(Fail::message),
        }
    }
}

/// Refuses a path that could point outside the repo: empty, absolute, or with `..`.
fn inside(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let plain = !path.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if plain {
        Ok(())
    } else {
        Err(format!("Blaze won't touch a file outside the repo: {path}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::command::Abort;
    use crate::git::parse::{Kind, LineKind};
    use crate::testutil::TempDir;
    use std::fs;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// A temp folder plus env that keeps git away from the owner's settings: its own global
    /// config file, no system config, and no repo search above the folder.
    struct Scratch {
        dir: TempDir,
        env: Vec<(OsString, OsString)>,
    }

    impl Scratch {
        /// None when git isn't installed.
        fn new(tag: &str) -> Option<Self> {
            Command::new("git").arg("--version").output().ok()?;
            let dir = TempDir::new(tag);
            let config = dir.path().join("gitconfig");
            fs::write(
                &config,
                "[user]\n\tname = Test\n\temail = test@example.com\n[init]\n\tdefaultBranch = main\n\
                 [commit]\n\tgpgsign = false\n[core]\n\tautocrlf = false\n[pull]\n\trebase = false\n",
            )
            .unwrap();
            let env = vec![
                ("GIT_CONFIG_GLOBAL".into(), config.into_os_string()),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                (
                    "GIT_CEILING_DIRECTORIES".into(),
                    dir.path().as_os_str().to_owned(),
                ),
            ];
            Some(Self { dir, env })
        }

        /// Runs real git; panics with git's message if it fails.
        fn git(&self, cwd: &Path, args: &[&str]) -> String {
            let out = Command::new("git")
                .args(args)
                .current_dir(cwd)
                .envs(self.env.iter().map(|(k, v)| (k, v)))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).into_owned()
        }

        /// A new repo in the scratch folder, as Blaze stores project folders.
        fn repo(&self, name: &str) -> PathBuf {
            let path = self.dir.path().join(name);
            fs::create_dir_all(&path).unwrap();
            self.git(&path, &["init", "-q"]);
            crate::project_info::canonical(&path).unwrap()
        }

        fn commit_file(&self, repo: &Path, file: &str, text: &str, message: &str) {
            fs::write(repo.join(file), text).unwrap();
            self.git(repo, &["add", "--", file]);
            self.git(repo, &["commit", "-q", "-m", message]);
        }

        fn worker(&self) -> GitWorker {
            spawn_with(egui::Context::default(), self.env.clone())
        }
    }

    macro_rules! scratch {
        ($tag:expr) => {
            match Scratch::new($tag) {
                Some(s) => s,
                None => return eprintln!("git isn't installed; skipped"),
            }
        };
    }

    /// The first event `pick` takes, within 20 s.
    fn wait<T>(w: &GitWorker, pick: impl Fn(Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let event = w.rx.recv_timeout(left).expect("an event in time");
            if let Some(t) = pick(event) {
                return t;
            }
        }
    }

    fn status(w: &GitWorker, root: &Path) -> (Status, Vec<String>, Progress) {
        w.tx.send(Cmd::Status(root.to_path_buf())).unwrap();
        wait(w, |e| match e {
            Event::Status {
                status,
                remotes,
                progress,
                ..
            } => Some((status, remotes, progress)),
            Event::NoRepo { why, .. } => panic!("no repo: {why:?}"),
            _ => None,
        })
    }

    fn run(w: &GitWorker, root: &Path, op: Op) -> Result<(), String> {
        w.tx.send(Cmd::Run {
            root: root.to_path_buf(),
            op,
        })
        .unwrap();
        wait(w, |e| match e {
            Event::Done { result, .. } => Some(result),
            _ => None,
        })
    }

    fn log(w: &GitWorker, root: &Path) -> Vec<Commit> {
        w.tx.send(Cmd::Log {
            root: root.to_path_buf(),
            skip: 0,
        })
        .unwrap();
        wait(w, |e| match e {
            Event::Log { commits, .. } => Some(commits),
            _ => None,
        })
    }

    fn diff(w: &GitWorker, root: &Path, of: DiffOf) -> Diff {
        w.tx.send(Cmd::Diff {
            root: root.to_path_buf(),
            of,
            ticket: 7,
        })
        .unwrap();
        wait(w, |e| match e {
            Event::Diff {
                ticket: 7, diff, ..
            } => Some(diff.expect("a diff")),
            _ => None,
        })
    }

    fn texts(d: &Diff, kind: LineKind) -> Vec<String> {
        d.lines
            .iter()
            .filter(|l| l.kind == kind)
            .map(|l| l.text.clone())
            .collect()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_folder_outside_any_repo_says_so() {
        let sc = scratch!("git-norepo");
        let plain = sc.dir.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let w = sc.worker();
        w.tx.send(Cmd::Status(plain.clone())).unwrap();
        let (root, why) = wait(&w, |e| match e {
            Event::NoRepo { root, why } => Some((root, why)),
            _ => None,
        });
        assert_eq!((root, why), (plain, NoRepo::NotARepo));
    }

    #[test]
    fn a_new_repo_lists_its_untracked_files() {
        let sc = scratch!("git-new");
        let repo = sc.repo("r");
        fs::write(repo.join("a b é.txt"), "hi\n").unwrap();
        let w = sc.worker();
        let (s, remotes, progress) = status(&w, &repo);
        assert_eq!(s.head, None);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.unstaged.len(), 1);
        assert_eq!(
            (s.unstaged[0].kind, s.unstaged[0].path.as_str()),
            (Kind::Untracked, "a b é.txt")
        );
        assert!(remotes.is_empty());
        assert_eq!(progress, Progress::None);
    }

    #[test]
    fn stage_unstage_and_commit_in_a_new_repo() {
        let sc = scratch!("git-commit");
        let repo = sc.repo("r");
        fs::write(repo.join("a.txt"), "one\n").unwrap();
        let w = sc.worker();
        run(&w, &repo, Op::Stage(strings(&["a.txt"]))).unwrap();
        let (s, ..) = status(&w, &repo);
        assert_eq!(
            (s.staged[0].kind, s.staged[0].path.as_str()),
            (Kind::Added, "a.txt")
        );
        let unstage = Op::Unstage {
            paths: strings(&["a.txt"]),
            unborn: true,
        };
        run(&w, &repo, unstage).unwrap();
        let (s, ..) = status(&w, &repo);
        assert!(s.staged.is_empty());
        assert_eq!(s.unstaged[0].kind, Kind::Untracked);

        run(&w, &repo, Op::Stage(strings(&["a.txt"]))).unwrap();
        run(&w, &repo, Op::Commit("Fix \"it\"\n\nline 2".into())).unwrap();
        let commits = log(&w, &repo);
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "Fix \"it\"");
        assert_eq!(commits[0].body, "line 2");
        assert_eq!(commits[0].author, "Test");
    }

    /// More path text than fits on a Windows command line (about 32,000 characters).
    #[test]
    fn hundreds_of_files_stage_and_unstage_at_once() {
        let sc = scratch!("git-many");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        let names: Vec<String> = (0..400)
            .map(|i| format!("{i:03}-{}.txt", "x".repeat(96)))
            .collect();
        for name in &names {
            fs::write(repo.join(name), "x\n").unwrap();
        }
        let w = sc.worker();
        run(&w, &repo, Op::Stage(names.clone())).unwrap();
        assert_eq!(status(&w, &repo).0.staged.len(), 400);
        let unstage = Op::Unstage {
            paths: names,
            unborn: false,
        };
        run(&w, &repo, unstage).unwrap();
        assert_eq!(status(&w, &repo).0.staged.len(), 0);
    }

    #[test]
    fn discard_restores_tracked_and_deletes_untracked() {
        let sc = scratch!("git-discard");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        fs::write(repo.join("a.txt"), "two\n").unwrap();
        fs::write(repo.join("new.txt"), "new\n").unwrap();
        let w = sc.worker();
        let op = Op::Discard {
            tracked: strings(&["a.txt"]),
            untracked: strings(&["new.txt"]),
        };
        run(&w, &repo, op).unwrap();
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "one\n");
        assert!(!repo.join("new.txt").exists());
    }

    #[test]
    fn a_path_with_brackets_is_a_name_not_a_pattern() {
        let sc = scratch!("git-literal");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a[1].txt", "one\n", "First");
        sc.commit_file(&repo, "a1.txt", "one\n", "Second");
        fs::write(repo.join("a[1].txt"), "two\n").unwrap();
        fs::write(repo.join("a1.txt"), "two\n").unwrap();
        let w = sc.worker();
        let op = Op::Discard {
            tracked: strings(&["a[1].txt"]),
            untracked: Vec::new(),
        };
        run(&w, &repo, op).unwrap();
        assert_eq!(fs::read_to_string(repo.join("a[1].txt")).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(repo.join("a1.txt")).unwrap(), "two\n");
    }

    #[test]
    fn discard_refuses_paths_outside_the_repo() {
        let sc = scratch!("git-discard-out");
        let repo = sc.repo("r");
        let outside = sc.dir.path().join("outside.txt");
        fs::write(&outside, "keep me\n").unwrap();
        let w = sc.worker();
        let op = Op::Discard {
            tracked: Vec::new(),
            untracked: strings(&["../outside.txt"]),
        };
        assert!(run(&w, &repo, op).is_err());
        assert!(outside.exists());
    }

    #[test]
    fn a_project_inside_a_bigger_repo_uses_paths_from_the_top() {
        let sc = scratch!("git-sub");
        let repo = sc.repo("r");
        fs::create_dir_all(repo.join("sub")).unwrap();
        fs::write(repo.join("sub").join("x.txt"), "x\n").unwrap();
        let root = crate::project_info::canonical(&repo.join("sub")).unwrap();
        let w = sc.worker();
        let (s, ..) = status(&w, &root);
        assert_eq!(s.unstaged[0].path, "sub/x.txt");
        run(&w, &root, Op::Stage(strings(&["sub/x.txt"]))).unwrap();
        let (s, ..) = status(&w, &root);
        assert_eq!(s.staged[0].path, "sub/x.txt");
    }

    #[test]
    fn says_where_git_keeps_its_state() {
        let sc = scratch!("git-found");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        fs::create_dir_all(repo.join("sub")).unwrap();
        sc.git(&repo, &["worktree", "add", "-q", "-b", "wt", "../wt"]);
        let canonical = |p: &Path| crate::project_info::canonical(p).unwrap();
        let w = sc.worker();
        let found = |root: &Path| -> Vec<PathBuf> {
            w.tx.send(Cmd::Status(root.to_path_buf())).unwrap();
            let dirs = wait(&w, |e| match e {
                Event::Found { git_dirs, .. } => Some(git_dirs),
                _ => None,
            });
            dirs.iter().map(|d| canonical(d)).collect()
        };
        let git = canonical(&repo.join(".git"));
        assert_eq!(
            found(&canonical(&repo.join("sub"))),
            std::slice::from_ref(&git)
        );
        let worktree = found(&canonical(&sc.dir.path().join("wt")));
        let own = canonical(&repo.join(".git").join("worktrees").join("wt"));
        assert_eq!(worktree, [own, git]);
    }

    #[test]
    fn branches_are_made_switched_and_listed() {
        let sc = scratch!("git-branches");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        let w = sc.worker();
        run(&w, &repo, Op::Create("feature".into())).unwrap();
        assert_eq!(status(&w, &repo).0.branch.as_deref(), Some("feature"));
        run(&w, &repo, Op::Switch("main".into())).unwrap();
        assert_eq!(status(&w, &repo).0.branch.as_deref(), Some("main"));
        w.tx.send(Cmd::Branches(repo.clone())).unwrap();
        let branches = wait(&w, |e| match e {
            Event::Branches { branches, .. } => Some(branches),
            _ => None,
        });
        let names: Vec<_> = branches
            .iter()
            .map(|b| (b.name.as_str(), b.current))
            .collect();
        assert_eq!(names, [("feature", false), ("main", true)]);
    }

    #[test]
    fn a_refused_switch_changes_nothing() {
        let sc = scratch!("git-refused");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        sc.git(&repo, &["switch", "-q", "-c", "feature"]);
        sc.commit_file(&repo, "a.txt", "f\n", "On feature");
        sc.git(&repo, &["switch", "-q", "main"]);
        fs::write(repo.join("a.txt"), "local\n").unwrap();
        let w = sc.worker();
        let refused = run(&w, &repo, Op::Switch("feature".into()));
        assert!(refused.is_err_and(|e| !e.is_empty()));
        assert_eq!(status(&w, &repo).0.branch.as_deref(), Some("main"));
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "local\n");
    }

    /// A bare repo as the remote, and a clone of it.
    fn remote_and_clone(sc: &Scratch, name: &str) -> (PathBuf, PathBuf) {
        let remote = sc.dir.path().join("remote.git");
        if !remote.exists() {
            sc.git(sc.dir.path(), &["init", "-q", "--bare", "remote.git"]);
        }
        sc.git(
            sc.dir.path(),
            &["clone", "-q", remote.to_str().unwrap(), name],
        );
        let clone = crate::project_info::canonical(&sc.dir.path().join(name)).unwrap();
        (remote, clone)
    }

    #[test]
    fn push_fetch_and_pull_with_a_local_remote() {
        let sc = scratch!("git-remote");
        let (_, a) = remote_and_clone(&sc, "a");
        sc.commit_file(&a, "a.txt", "one\n", "First");
        let w = sc.worker();
        let first_push = Op::Push {
            new_upstream: Some(("origin".into(), "main".into())),
        };
        run(&w, &a, first_push).unwrap();
        let (s, remotes, _) = status(&w, &a);
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!(remotes, ["origin"]);

        let (_, b) = remote_and_clone(&sc, "b");
        sc.commit_file(&b, "b.txt", "b\n", "From B");
        sc.git(&b, &["push", "-q"]);

        run(&w, &a, Op::Fetch).unwrap();
        assert_eq!(status(&w, &a).0.behind, 1);
        run(&w, &a, Op::Pull).unwrap();
        assert!(log(&w, &a).iter().any(|c| c.subject == "From B"));
    }

    #[test]
    fn a_slow_fetch_doesnt_hold_up_reads() {
        let sc = scratch!("git-slow-fetch");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        sc.git(
            &repo,
            &["remote", "add", "origin", "ssh://slow.invalid/x.git"],
        );
        // The "ssh" waits 5 s, then fails.
        let mut env = sc.env.clone();
        env.push(("GIT_SSH_COMMAND".into(), "sleep 5; false".into()));
        let w = spawn_with(egui::Context::default(), env);
        let start = Instant::now();
        w.tx.send(Cmd::Run {
            root: repo.clone(),
            op: Op::Fetch,
        })
        .unwrap();
        status(&w, &repo);
        let waited = start.elapsed();
        assert!(waited < Duration::from_secs(3), "status waited {waited:?}");
        let fetched = wait(&w, |e| match e {
            Event::Done {
                op: Op::Fetch,
                result,
                ..
            } => Some(result),
            _ => None,
        });
        assert!(fetched.is_err());
        assert!(start.elapsed() >= Duration::from_secs(5), "the fetch ran");
    }

    #[test]
    fn a_pull_with_conflicts_can_be_aborted() {
        let sc = scratch!("git-conflict");
        let (_, a) = remote_and_clone(&sc, "a");
        sc.commit_file(&a, "a.txt", "one\n", "First");
        sc.git(&a, &["push", "-q", "-u", "origin", "main"]);
        let (_, b) = remote_and_clone(&sc, "b");
        sc.commit_file(&b, "a.txt", "two-b\n", "B's change");
        sc.git(&b, &["push", "-q"]);
        sc.commit_file(&a, "a.txt", "two-a\n", "A's change");

        let w = sc.worker();
        assert!(run(&w, &a, Op::Pull).is_err());
        let (s, _, progress) = status(&w, &a);
        assert_eq!(progress, Progress::Merge);
        assert!(
            s.unstaged
                .iter()
                .any(|c| c.kind == Kind::Conflict && c.path == "a.txt")
        );
        run(&w, &a, Op::Abort(Abort::Merge)).unwrap();
        let (s, _, progress) = status(&w, &a);
        assert_eq!(progress, Progress::None);
        assert!(s.unstaged.iter().all(|c| c.kind != Kind::Conflict));
        assert_eq!(fs::read_to_string(a.join("a.txt")).unwrap(), "two-a\n");
    }

    #[test]
    fn a_conflicted_files_diff_shows_the_markers() {
        let sc = scratch!("git-conflict-diff");
        let (_, a) = remote_and_clone(&sc, "a");
        sc.commit_file(&a, "a.txt", "one\n", "First");
        sc.git(&a, &["push", "-q", "-u", "origin", "main"]);
        let (_, b) = remote_and_clone(&sc, "b");
        sc.commit_file(&b, "a.txt", "two-b\n", "B's change");
        sc.git(&b, &["push", "-q"]);
        sc.commit_file(&a, "a.txt", "two-a\n", "A's change");
        let w = sc.worker();
        assert!(run(&w, &a, Op::Pull).is_err());

        let d = diff(&w, &a, DiffOf::Conflict("a.txt".into()));
        let added = texts(&d, LineKind::Added);
        assert!(added.iter().any(|l| l.starts_with("<<<<<<<")), "{added:?}");
        assert!(added.contains(&"two-b".to_owned()), "{added:?}");
    }

    #[test]
    fn diffs_of_each_kind() {
        let sc = scratch!("git-diffs");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        fs::write(repo.join("a.txt"), "two\n").unwrap();
        sc.git(&repo, &["add", "--", "a.txt"]);
        fs::write(repo.join("a.txt"), "three\n").unwrap();
        fs::write(repo.join("n.txt"), "new\n").unwrap();
        let w = sc.worker();

        let staged = diff(
            &w,
            &repo,
            DiffOf::Staged {
                path: "a.txt".into(),
                old_path: None,
            },
        );
        assert_eq!(texts(&staged, LineKind::Removed), ["one"]);
        assert_eq!(texts(&staged, LineKind::Added), ["two"]);
        let unstaged = diff(&w, &repo, DiffOf::Unstaged("a.txt".into()));
        assert_eq!(texts(&unstaged, LineKind::Removed), ["two"]);
        assert_eq!(texts(&unstaged, LineKind::Added), ["three"]);
        let new = diff(&w, &repo, DiffOf::Untracked("n.txt".into()));
        assert_eq!(texts(&new, LineKind::Added), ["new"]);

        let id = log(&w, &repo)[0].id.clone();
        let in_commit = diff(
            &w,
            &repo,
            DiffOf::InCommit {
                id,
                path: "a.txt".into(),
                old_path: None,
            },
        );
        assert_eq!(texts(&in_commit, LineKind::Added), ["one"]);
    }

    #[test]
    fn a_staged_rename_diffs_against_the_old_name() {
        let sc = scratch!("git-rename");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\ntwo\nthree\nfour\nfive\n", "First");
        sc.git(&repo, &["mv", "a.txt", "b.txt"]);
        fs::write(repo.join("b.txt"), "one\ntwo\nTHREE\nfour\nfive\n").unwrap();
        sc.git(&repo, &["add", "--", "b.txt"]);
        let w = sc.worker();
        let (s, ..) = status(&w, &repo);
        assert_eq!(s.staged[0].old_path.as_deref(), Some("a.txt"));
        let renamed = DiffOf::Staged {
            path: "b.txt".into(),
            old_path: Some("a.txt".into()),
        };
        let d = diff(&w, &repo, renamed);
        assert_eq!(texts(&d, LineKind::Removed), ["three"]);
        assert_eq!(texts(&d, LineKind::Added), ["THREE"]);

        let both = Op::Unstage {
            paths: strings(&["b.txt", "a.txt"]),
            unborn: false,
        };
        run(&w, &repo, both).unwrap();
        assert_eq!(status(&w, &repo).0.staged, []);
    }

    #[test]
    fn a_commits_files_are_listed() {
        let sc = scratch!("git-commit-files");
        let repo = sc.repo("r");
        sc.commit_file(&repo, "a.txt", "one\n", "First");
        let w = sc.worker();
        let id = log(&w, &repo)[0].id.clone();
        w.tx.send(Cmd::CommitFiles {
            root: repo.clone(),
            id: id.clone(),
        })
        .unwrap();
        let (got_id, files) = wait(&w, |e| match e {
            Event::CommitFiles { id, files, .. } => Some((id, files)),
            _ => None,
        });
        assert_eq!(got_id, id);
        let got: Vec<_> = files.iter().map(|f| (f.kind, f.path.as_str())).collect();
        assert_eq!(got, [(Kind::Added, "a.txt")]);
    }
}
