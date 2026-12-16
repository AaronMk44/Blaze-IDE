//! The Git tab's state for one project: what to read from git, what to run, and what to ask
//! the owner first. No drawing and no threads here, so all of it is tested with hand-made events.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::git::command::{Abort, DiffOf, LOG_PAGE, Op, plain_name};
use crate::git::parse::{Branch, Commit, Diff, FileChange, Kind, Status};
use crate::workers::git::{Cmd, Event, NoRepo, Progress};

/// File changes come in bursts (a save, a build): git is read once they settle.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Changes,
    History,
    Branches,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoState {
    Loading,
    NotARepo,
    NoGit,
    Ready { top: PathBuf },
}

/// What the owner did in the Git tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAction {
    /// The tab was opened (or brought to the front).
    Open,
    View(View),
    Stage(Vec<String>),
    Unstage(Vec<String>),
    AskDiscard(Vec<String>),
    Commit,
    Pull,
    Push,
    Sync,
    AskAbort,
    ShowChange {
        staged: bool,
        path: String,
    },
    ToggleCommit(String),
    ShowCommitFile {
        id: String,
        path: String,
    },
    LoadMore,
    /// ↑ (-1) or ↓ (+1) in the list clicked last.
    Step(isize),
    Switch(String),
    Track(String),
    StartNewBranch,
    CreateBranch,
    CancelNewBranch,
    Confirmed,
    Cancelled,
    DismissError,
    /// Handled by the app: opens the file in a code tab.
    OpenFile(String),
    /// Handled by the app: puts the text on the clipboard.
    Copy(String),
}

/// A question to answer before a risky command runs. Cancel is the default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub title: String,
    pub text: String,
    /// The label on the button that goes ahead.
    pub risky: String,
    pub ops: Vec<Op>,
    pub focus_cancel: bool,
    /// Lines shown red after the text, each after a "!".
    pub warnings: Vec<String>,
}

/// The diff in the Diff tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownDiff {
    pub of: DiffOf,
    pub heading: String,
    pub ticket: u64,
    /// None while the first answer is on its way.
    pub diff: Option<Result<Diff, String>>,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub cmds: Vec<Cmd>,
    pub show_diff_tab: bool,
}

/// The row last clicked: ↑ and ↓ move from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Change { staged: bool, path: String },
    CommitFile { id: String, path: String },
}

/// When a read is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Due {
    No,
    Now,
    At(Instant),
}

impl Due {
    fn is_due(self, now: Instant) -> bool {
        match self {
            Due::No => false,
            Due::Now => true,
            Due::At(at) => at <= now,
        }
    }

    /// Due `SETTLE` after this mark, unless it's due at once already.
    fn bunch(self, now: Instant) -> Due {
        match self {
            Due::Now => Due::Now,
            _ => Due::At(now + SETTLE),
        }
    }
}

pub struct GitPanel {
    pub repo: RepoState,
    pub status: Status,
    pub remotes: Vec<String>,
    pub progress: Progress,
    pub view: View,
    pub log: Vec<Commit>,
    pub log_done: bool,
    pub unpushed: HashSet<String>,
    pub open_commit: Option<String>,
    pub commit_files: HashMap<String, Vec<FileChange>>,
    pub branches: Vec<Branch>,
    /// The commit box.
    pub message: String,
    /// The "+ New branch" name box, when open.
    pub new_branch: Option<String>,
    pub error: Option<String>,
    pub confirm: Option<Confirm>,
    pub shown: Option<ShownDiff>,
    pub selected: Option<Pick>,
    root: PathBuf,
    /// Commands sent and not finished yet, oldest first.
    pending: Vec<Op>,
    status_due: Due,
    /// History's first page and the branches.
    lists_due: Due,
    status_out: bool,
    log_out: bool,
    branches_out: bool,
    files_asked: HashSet<String>,
    next_ticket: u64,
    /// A Sync's pull is running: push when it ends well.
    syncing: bool,
}

impl GitPanel {
    pub fn new(root: PathBuf) -> Self {
        Self {
            repo: RepoState::Loading,
            status: Status::default(),
            remotes: Vec::new(),
            progress: Progress::None,
            view: View::Changes,
            log: Vec::new(),
            log_done: false,
            unpushed: HashSet::new(),
            open_commit: None,
            commit_files: HashMap::new(),
            branches: Vec::new(),
            message: String::new(),
            new_branch: None,
            error: None,
            confirm: None,
            shown: None,
            selected: None,
            root,
            pending: Vec::new(),
            status_due: Due::Now,
            lists_due: Due::Now,
            status_out: false,
            log_out: false,
            branches_out: false,
            files_asked: HashSet::new(),
            next_ticket: 1,
            syncing: false,
        }
    }

    pub fn act(&mut self, action: GitAction, claude_running: usize) -> Outcome {
        let mut out = Outcome::default();
        match action {
            GitAction::Open => {
                self.lists_due = Due::Now;
                let has_remote = match self.repo {
                    RepoState::Loading => true,
                    RepoState::Ready { .. } => !self.remotes.is_empty(),
                    RepoState::NotARepo | RepoState::NoGit => false,
                };
                if has_remote && !self.pending.contains(&Op::Fetch) {
                    out.cmds.push(self.run(Op::Fetch));
                }
            }
            GitAction::View(view) => self.view = view,
            GitAction::Stage(paths) => {
                if !paths.is_empty() && self.idle() {
                    out.cmds.push(self.run(Op::Stage(paths)));
                }
            }
            GitAction::Unstage(mut paths) => {
                if !paths.is_empty() && self.idle() {
                    // A staged rename is two changes to git: unstage the old name too.
                    paths.extend(self.staged_old_paths(&paths));
                    let unborn = self.status.head.is_none();
                    out.cmds.push(self.run(Op::Unstage { paths, unborn }));
                }
            }
            GitAction::AskDiscard(paths) => {
                if self.idle() {
                    self.ask_discard(&paths);
                }
            }
            GitAction::Commit => {
                if self.can_commit() {
                    out.cmds.push(self.run(Op::Commit(self.message.clone())));
                }
            }
            GitAction::Pull => {
                if self.remote_ops().is_ok() && self.idle() {
                    out.cmds.push(self.run(Op::Pull));
                }
            }
            GitAction::Push => {
                if self.remote_ops().is_ok() && self.idle() {
                    out.cmds.extend(self.push());
                }
            }
            GitAction::Sync => {
                if self.remote_ops().is_ok() && self.idle() {
                    if self.status.upstream.is_none() {
                        // Nothing to pull from yet: the first push makes the remote branch.
                        out.cmds.extend(self.push());
                    } else {
                        self.syncing = true;
                        out.cmds.push(self.run(Op::Pull));
                    }
                }
            }
            GitAction::AskAbort => {
                let abort = match self.progress {
                    Progress::None => None,
                    Progress::Merge => Some(Abort::Merge),
                    Progress::Rebase => Some(Abort::Rebase),
                };
                if let Some(abort) = abort
                    && self.idle()
                {
                    self.ask(
                        "Abort the pull",
                        "Abort the pull? Your files go back to how they were before it.".into(),
                        "Abort",
                        Op::Abort(abort),
                    );
                }
            }
            GitAction::ShowChange { staged, path } => {
                out.cmds.push(self.show_change(staged, path));
                out.show_diff_tab = true;
            }
            GitAction::ToggleCommit(id) => {
                if self.open_commit.as_ref() == Some(&id) {
                    self.open_commit = None;
                } else {
                    if !self.commit_files.contains_key(&id) && self.files_asked.insert(id.clone()) {
                        out.cmds.push(Cmd::CommitFiles {
                            root: self.root.clone(),
                            id: id.clone(),
                        });
                    }
                    self.open_commit = Some(id);
                }
            }
            GitAction::ShowCommitFile { id, path } => {
                out.cmds.push(self.show_commit_file(id, path));
                out.show_diff_tab = true;
            }
            GitAction::LoadMore => {
                if !self.log_done && !self.log_out && !self.log.is_empty() {
                    self.log_out = true;
                    out.cmds.push(Cmd::Log {
                        root: self.root.clone(),
                        skip: self.log.len(),
                    });
                }
            }
            GitAction::Step(by) => {
                if let Some(cmd) = self.step(by) {
                    out.cmds.push(cmd);
                    out.show_diff_tab = true;
                }
            }
            GitAction::Switch(name) => self.switch(Op::Switch(name), claude_running, &mut out),
            GitAction::Track(remote) => {
                let local = remote.split_once('/').map_or(remote.as_str(), |(_, b)| b);
                let has_local = self.branches.iter().any(|b| !b.remote && b.name == local);
                let op = if has_local {
                    Op::Switch(local.to_owned())
                } else {
                    Op::Track(remote)
                };
                self.switch(op, claude_running, &mut out);
            }
            GitAction::StartNewBranch => self.new_branch = Some(String::new()),
            GitAction::CreateBranch => {
                let name = self.new_branch.as_deref().unwrap_or("").trim().to_owned();
                match plain_name(&name) {
                    Err(why) => self.error = Some(why),
                    Ok(()) if self.can_switch() => {
                        self.new_branch = None;
                        self.switch(Op::Create(name), claude_running, &mut out);
                    }
                    Ok(()) => {}
                }
            }
            GitAction::CancelNewBranch => self.new_branch = None,
            GitAction::Confirmed => {
                if let Some(confirm) = self.confirm.take() {
                    for op in confirm.ops {
                        out.cmds.push(self.run(op));
                    }
                }
            }
            GitAction::Cancelled => self.confirm = None,
            GitAction::DismissError => self.error = None,
            GitAction::OpenFile(_) | GitAction::Copy(_) => {}
        }
        out
    }

    /// Takes in what git said. Returns the commands that follow from it: a Sync's push, or
    /// a fresh copy of the diff on show.
    pub fn apply(&mut self, event: Event) -> Vec<Cmd> {
        let mut cmds = Vec::new();
        match event {
            Event::NoRepo { why, .. } => {
                self.repo = match why {
                    NoRepo::NotARepo => RepoState::NotARepo,
                    NoRepo::NoGit => RepoState::NoGit,
                };
                self.status = Status::default();
                self.remotes.clear();
                self.progress = Progress::None;
                self.status_out = false;
                self.log_out = false;
                self.branches_out = false;
            }
            Event::Status {
                top,
                status,
                remotes,
                progress,
                ..
            } => {
                self.repo = RepoState::Ready { top };
                self.status = status;
                self.remotes = remotes;
                self.progress = progress;
                self.status_out = false;
                let of = self.shown.as_ref().map(|shown| shown.of.clone());
                if let Some(of) = of
                    && !matches!(of, DiffOf::InCommit { .. })
                {
                    let ticket = self.ticket();
                    if let Some(shown) = &mut self.shown {
                        shown.ticket = ticket;
                    }
                    cmds.push(self.diff_cmd(of, ticket));
                }
            }
            Event::Log {
                skip,
                commits,
                unpushed,
                ..
            } => {
                self.log_out = false;
                let full = commits.len() >= LOG_PAGE;
                if skip == 0 {
                    self.log = commits;
                    self.unpushed = unpushed;
                    self.log_done = !full;
                } else if skip == self.log.len() {
                    self.log.extend(commits);
                    self.log_done = !full;
                }
            }
            // For the file watcher; the app passes it on.
            Event::Found { .. } => {}
            Event::Branches { branches, .. } => {
                self.branches_out = false;
                self.branches = branches;
            }
            Event::CommitFiles { id, files, .. } => {
                self.files_asked.remove(&id);
                self.commit_files.insert(id, files);
            }
            Event::Diff { ticket, diff, .. } => {
                if let Some(shown) = &mut self.shown
                    && shown.ticket == ticket
                {
                    shown.diff = Some(diff);
                }
            }
            Event::Done { op, result, .. } => {
                if let Some(at) = self.pending.iter().position(|p| *p == op) {
                    self.pending.remove(at);
                }
                self.status_due = Due::Now;
                self.lists_due = Due::Now;
                let syncing = std::mem::take(&mut self.syncing);
                match result {
                    Ok(()) => match op {
                        Op::Commit(_) => self.message.clear(),
                        Op::Pull if syncing => cmds.extend(self.push()),
                        _ => {}
                    },
                    Err(why) => {
                        if op == Op::Fetch {
                            if !matches!(self.repo, RepoState::NotARepo | RepoState::NoGit) {
                                self.error = Some(format!("Couldn't reach the remote. {why}"));
                            }
                        } else {
                            self.error = Some(why);
                        }
                    }
                }
                // A fetch finishing mid-sync isn't the sync's pull.
                if syncing && op != Op::Pull {
                    self.syncing = true;
                }
            }
        }
        cmds
    }

    /// Files in the project changed: git's status is read once they settle.
    pub fn mark_stale(&mut self, now: Instant) {
        self.status_due = self.status_due.bunch(now);
    }

    /// git's own files changed (a commit, pull or switch made outside Blaze): status,
    /// history and branches are read once they settle.
    pub fn mark_git_stale(&mut self, now: Instant) {
        self.mark_stale(now);
        self.lists_due = self.lists_due.bunch(now);
    }

    /// The reads that are due now. History and branches are read only while the tab is open.
    pub fn requests(&mut self, now: Instant, tab_open: bool) -> Vec<Cmd> {
        let mut cmds = Vec::new();
        if self.status_due.is_due(now) {
            if self.status_out {
                // Asked again once the read that's out comes back.
                self.status_due = Due::Now;
            } else {
                self.status_due = Due::No;
                self.status_out = true;
                cmds.push(Cmd::Status(self.root.clone()));
            }
        }
        if self.lists_due.is_due(now) {
            let no_repo = matches!(self.repo, RepoState::NotARepo | RepoState::NoGit);
            if !tab_open || no_repo || self.log_out || self.branches_out {
                self.lists_due = Due::Now;
            } else {
                self.lists_due = Due::No;
                self.log_out = true;
                self.branches_out = true;
                cmds.push(Cmd::Log {
                    root: self.root.clone(),
                    skip: 0,
                });
                cmds.push(Cmd::Branches(self.root.clone()));
            }
        }
        cmds
    }

    /// When the next bunched read falls due, so the app can wake up for it.
    pub fn next_due(&self) -> Option<Instant> {
        [self.status_due, self.lists_due]
            .into_iter()
            .filter_map(|due| match due {
                Due::At(at) => Some(at),
                Due::No | Due::Now => None,
            })
            .min()
    }

    /// What's running, for the message line. A real command is named before a fetch.
    pub fn busy(&self) -> Option<&'static str> {
        self.pending
            .iter()
            .find(|op| **op != Op::Fetch)
            .or(self.pending.first())
            .map(Op::label)
    }

    pub fn can_commit(&self) -> bool {
        !self.status.staged.is_empty()
            && !self.message.trim().is_empty()
            && self.idle()
            && self.progress != Progress::Rebase
    }

    /// Why Pull, Push and Sync are greyed out, if they are.
    pub fn remote_ops(&self) -> Result<(), &'static str> {
        if self.remotes.is_empty() {
            Err("This repo has no remote.")
        } else if self.status.branch.is_none() {
            Err("Not on a branch.")
        } else if self.progress != Progress::None {
            Err("Finish or abort the pull first.")
        } else {
            Ok(())
        }
    }

    pub fn can_switch(&self) -> bool {
        self.progress == Progress::None && self.idle()
    }

    /// The branch, or the commit's first 7 characters when not on a branch.
    pub fn branch_label(&self) -> Option<String> {
        if !matches!(self.repo, RepoState::Ready { .. }) {
            return None;
        }
        self.status.branch.clone().or_else(|| {
            self.status
                .head
                .as_ref()
                .map(|h| h.chars().take(7).collect())
        })
    }

    /// "Diff: login.rs", or "Diff" with nothing shown.
    pub fn diff_title(&self) -> String {
        match &self.shown {
            Some(shown) => format!("Diff: {}", file_name(shown.of.path())),
            None => "Diff".to_owned(),
        }
    }

    /// No command other than a fetch is running: the buttons can be used.
    pub fn idle(&self) -> bool {
        self.pending.iter().all(|op| *op == Op::Fetch)
    }

    fn run(&mut self, op: Op) -> Cmd {
        if op != Op::Fetch {
            self.error = None;
        }
        self.pending.push(op.clone());
        Cmd::Run {
            root: self.root.clone(),
            op,
        }
    }

    /// The push for this branch; a branch's first push sets its remote branch.
    fn push(&mut self) -> Option<Cmd> {
        let new_upstream = match (&self.status.upstream, &self.status.branch) {
            (Some(_), _) => None,
            (None, Some(branch)) => {
                let remote = if self.remotes.iter().any(|r| r == "origin") {
                    Some("origin".to_owned())
                } else if let [only] = &self.remotes[..] {
                    Some(only.clone())
                } else {
                    None
                };
                let Some(remote) = remote else {
                    self.error = Some("This repo has no 'origin' remote to push to.".into());
                    return None;
                };
                Some((remote, branch.clone()))
            }
            (None, None) => return None,
        };
        Some(self.run(Op::Push { new_upstream }))
    }

    fn ask(&mut self, title: &str, text: String, risky: &str, op: Op) {
        self.confirm = Some(Confirm {
            title: title.into(),
            text,
            risky: risky.into(),
            ops: vec![op],
            focus_cancel: true,
            warnings: Vec::new(),
        });
    }

    fn ask_discard(&mut self, paths: &[String]) {
        let mut tracked = Vec::new();
        let mut untracked = Vec::new();
        for change in &self.status.unstaged {
            if !paths.contains(&change.path) {
                continue;
            }
            match change.kind {
                Kind::Conflict => {}
                Kind::Untracked => untracked.push(change.path.clone()),
                _ => tracked.push(change.path.clone()),
            }
        }
        let (title, text, risky) = match (&tracked[..], &untracked[..]) {
            ([], []) => return,
            ([one], []) => (
                "Discard changes",
                format!(
                    "Discard changes to {}? This can't be undone.",
                    file_name(one)
                ),
                "Discard",
            ),
            ([], [one]) => (
                "Delete file",
                format!(
                    "Delete {}? Git doesn't have it, so this can't be undone.",
                    file_name(one)
                ),
                "Delete",
            ),
            _ => (
                "Discard changes",
                format!(
                    "Discard all {} changes? This can't be undone.",
                    tracked.len() + untracked.len()
                ),
                "Discard all",
            ),
        };
        self.ask(title, text, risky, Op::Discard { tracked, untracked });
    }

    /// Switching, tracking or making a branch: asks first while Claude works here.
    fn switch(&mut self, op: Op, claude_running: usize, out: &mut Outcome) {
        if !self.can_switch() {
            return;
        }
        if claude_running > 0 {
            self.ask(
                "Switch branch",
                "Claude is working in this project. Switching branches changes its files. \
                 Switch anyway?"
                    .into(),
                "Switch",
                op,
            );
        } else {
            out.cmds.push(self.run(op));
        }
    }

    fn ticket(&mut self) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        ticket
    }

    fn diff_cmd(&self, of: DiffOf, ticket: u64) -> Cmd {
        Cmd::Diff {
            root: self.root.clone(),
            of,
            ticket,
        }
    }

    fn show(&mut self, of: DiffOf, heading: String) -> Cmd {
        let ticket = self.ticket();
        self.shown = Some(ShownDiff {
            of: of.clone(),
            heading,
            ticket,
            diff: None,
        });
        self.diff_cmd(of, ticket)
    }

    /// The old names of the staged renames among `paths`.
    fn staged_old_paths(&self, paths: &[String]) -> Vec<String> {
        self.status
            .staged
            .iter()
            .filter(|c| paths.contains(&c.path))
            .filter_map(|c| c.old_path.clone())
            .collect()
    }

    fn show_change(&mut self, staged: bool, path: String) -> Cmd {
        let kind = (!staged)
            .then(|| self.status.unstaged.iter().find(|c| c.path == path))
            .flatten()
            .map(|c| c.kind);
        let (of, heading) = if staged {
            let old_path = self.staged_old_paths(std::slice::from_ref(&path)).pop();
            (
                DiffOf::Staged {
                    path: path.clone(),
                    old_path,
                },
                "Staged changes",
            )
        } else if kind == Some(Kind::Untracked) {
            (DiffOf::Untracked(path.clone()), "New file")
        } else if kind == Some(Kind::Conflict) {
            (DiffOf::Conflict(path.clone()), "Conflicted file")
        } else {
            (DiffOf::Unstaged(path.clone()), "Unstaged changes")
        };
        self.selected = Some(Pick::Change { staged, path });
        self.show(of, heading.to_owned())
    }

    fn show_commit_file(&mut self, id: String, path: String) -> Cmd {
        let old_path = self
            .commit_files
            .get(&id)
            .and_then(|files| files.iter().find(|f| f.path == path))
            .and_then(|f| f.old_path.clone());
        let heading = match self.log.iter().find(|c| c.id == id) {
            Some(c) => format!("In {} · {}", c.short, c.subject),
            None => format!("In {}", id.chars().take(7).collect::<String>()),
        };
        self.selected = Some(Pick::CommitFile {
            id: id.clone(),
            path: path.clone(),
        });
        self.show(DiffOf::InCommit { id, path, old_path }, heading)
    }

    /// Moves `by` rows from the row last clicked, in the list it's in. None at either end.
    fn step(&mut self, by: isize) -> Option<Cmd> {
        match self.selected.clone()? {
            Pick::Change { staged, path } => {
                let rows: Vec<(bool, &String)> = self
                    .status
                    .staged
                    .iter()
                    .map(|c| (true, &c.path))
                    .chain(self.status.unstaged.iter().map(|c| (false, &c.path)))
                    .collect();
                let at = rows.iter().position(|(s, p)| *s == staged && **p == path)?;
                let (staged, path) = rows.get(at.checked_add_signed(by)?)?;
                let (staged, path) = (*staged, (*path).clone());
                Some(self.show_change(staged, path))
            }
            Pick::CommitFile { id, path } => {
                let files = self.commit_files.get(&id)?;
                let at = files.iter().position(|f| f.path == path)?;
                let next = files.get(at.checked_add_signed(by)?)?.path.clone();
                Some(self.show_commit_file(id, next))
            }
        }
    }
}

/// "src/login.rs" → "login.rs".
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::git::command::{Abort, DiffOf, Op};
    use crate::git::parse::{Commit, Diff, FileChange, Kind, Status};
    use crate::workers::git::{Cmd, Event, NoRepo, Progress};

    fn root() -> PathBuf {
        PathBuf::from("proj")
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn change(path: &str, kind: Kind) -> FileChange {
        FileChange {
            path: path.into(),
            old_path: None,
            kind,
        }
    }

    fn on_branch(name: &str) -> Status {
        Status {
            branch: Some(name.into()),
            head: Some("abcdef1234567890abcdef1234567890abcdef12".into()),
            upstream: Some(format!("origin/{name}")),
            ..Default::default()
        }
    }

    fn ready(p: &mut GitPanel, status: Status, remotes: &[&str], progress: Progress) -> Vec<Cmd> {
        p.apply(Event::Status {
            root: root(),
            top: root(),
            status,
            remotes: remotes.iter().map(|r| r.to_string()).collect(),
            progress,
        })
    }

    fn done(op: Op, result: Result<(), &str>) -> Event {
        Event::Done {
            root: root(),
            op,
            result: result.map_err(str::to_owned),
        }
    }

    fn run(op: Op) -> Cmd {
        Cmd::Run { root: root(), op }
    }

    fn commit(n: usize) -> Commit {
        Commit {
            id: format!("{n:040x}"),
            short: format!("{n:07x}"),
            author: "Test".into(),
            time: 0,
            subject: format!("Commit {n}"),
            body: String::new(),
        }
    }

    /// The diff a single Diff command asks for.
    fn diff_of(cmds: &[Cmd]) -> Option<DiffOf> {
        match cmds {
            [Cmd::Diff { of, .. }] => Some(of.clone()),
            [] => None,
            other => panic!("expected one diff, got {other:?}"),
        }
    }

    fn ticket_of(cmds: &[Cmd]) -> u64 {
        match cmds {
            [Cmd::Diff { ticket, .. }] => *ticket,
            other => panic!("expected one diff, got {other:?}"),
        }
    }

    fn confirm_words(p: &GitPanel) -> (&str, &str, &str, bool) {
        let c = p.confirm.as_ref().expect("a confirm");
        (&c.title, &c.text, &c.risky, c.focus_cancel)
    }

    fn staged(path: &str) -> DiffOf {
        DiffOf::Staged {
            path: path.into(),
            old_path: None,
        }
    }

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| i.to_string()).collect()
    }

    #[test]
    fn status_is_asked_for_first_then_bunched_after_changes() {
        let t0 = Instant::now();
        let mut p = GitPanel::new(root());
        assert_eq!(p.requests(t0, false), vec![Cmd::Status(root())]);
        assert_eq!(p.requests(t0, false), vec![], "one status read at a time");
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        assert_eq!(p.requests(t0, false), vec![]);

        let t1 = t0 + ms(1000);
        p.mark_stale(t1);
        assert_eq!(p.requests(t1 + ms(100), false), vec![]);
        assert_eq!(p.next_due(), Some(t1 + ms(300)));
        assert_eq!(p.requests(t1 + ms(300), false), vec![Cmd::Status(root())]);

        // A change while a read is out waits for that read, then asks again.
        p.mark_stale(t1 + ms(400));
        assert_eq!(p.requests(t1 + ms(800), false), vec![]);
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        assert_eq!(p.requests(t1 + ms(800), false), vec![Cmd::Status(root())]);
    }

    #[test]
    fn opening_the_tab_fetches_and_loads_history_and_branches() {
        let now = Instant::now();
        let mut p = GitPanel::new(root());
        let out = p.act(GitAction::Open, 0);
        assert_eq!(out.cmds, vec![run(Op::Fetch)]);
        assert_eq!(p.busy(), Some("Checking the remote…"));

        let cmds = p.requests(now, true);
        assert!(cmds.contains(&Cmd::Log {
            root: root(),
            skip: 0
        }));
        assert!(cmds.contains(&Cmd::Branches(root())));
        let lists = |cmds: &[Cmd]| {
            cmds.iter()
                .filter(|c| matches!(c, Cmd::Log { .. } | Cmd::Branches(_)))
                .count()
        };
        assert_eq!(lists(&p.requests(now, true)), 0, "asked for once");

        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: vec![commit(1)],
            unpushed: HashSet::new(),
        });
        p.apply(Event::Branches {
            root: root(),
            branches: Vec::new(),
        });
        assert_eq!(p.requests(now, true), vec![]);

        // Any finished command reads everything again.
        p.apply(done(Op::Fetch, Ok(())));
        assert_eq!(p.busy(), None);
        let cmds = p.requests(now, true);
        assert!(cmds.contains(&Cmd::Status(root())));
        assert_eq!(lists(&cmds), 2);

        // With the tab closed, history and branches aren't read.
        let mut closed = GitPanel::new(root());
        assert_eq!(closed.requests(now, false), vec![Cmd::Status(root())]);
    }

    #[test]
    fn the_branch_label_shows_the_branch_or_the_commit() {
        let mut p = GitPanel::new(root());
        assert_eq!(p.branch_label(), None, "nothing until git answers");
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        assert_eq!(p.branch_label().as_deref(), Some("main"));

        let detached = Status {
            branch: None,
            head: Some("abcdef1234567890abcdef1234567890abcdef12".into()),
            ..Default::default()
        };
        ready(&mut p, detached, &["origin"], Progress::None);
        assert_eq!(p.branch_label().as_deref(), Some("abcdef1"));

        // A new repo with no commits yet still shows its branch.
        let unborn = Status {
            branch: Some("main".into()),
            head: None,
            ..Default::default()
        };
        ready(&mut p, unborn, &[], Progress::None);
        assert_eq!(p.branch_label().as_deref(), Some("main"));

        p.apply(Event::NoRepo {
            root: root(),
            why: NoRepo::NotARepo,
        });
        assert_eq!(p.repo, RepoState::NotARepo);
        assert_eq!(p.branch_label(), None);
    }

    #[test]
    fn commit_needs_staged_files_and_a_message() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        ready(&mut p, st.clone(), &["origin"], Progress::None);
        p.message = "Fix the login redirect".into();
        assert!(!p.can_commit(), "nothing staged");

        st.staged = vec![change("src/login.rs", Kind::Modified)];
        ready(&mut p, st.clone(), &["origin"], Progress::None);
        assert!(p.can_commit());
        p.message = "  \n ".into();
        assert!(!p.can_commit(), "empty message");
        p.message = "Fix the login redirect".into();

        ready(&mut p, st.clone(), &["origin"], Progress::Rebase);
        assert!(!p.can_commit(), "during a rebase");
        assert_eq!(p.act(GitAction::Commit, 0).cmds, vec![]);
        ready(&mut p, st.clone(), &["origin"], Progress::Merge);
        assert!(p.can_commit(), "a commit finishes a merge");
        ready(&mut p, st.clone(), &["origin"], Progress::None);

        let out = p.act(GitAction::Commit, 0);
        assert_eq!(
            out.cmds,
            vec![run(Op::Commit("Fix the login redirect".into()))]
        );
        assert_eq!(p.busy(), Some("Committing…"));
        assert!(!p.can_commit(), "not while it runs");
        assert_eq!(p.act(GitAction::Commit, 0).cmds, vec![], "no double commit");
        p.apply(done(Op::Commit("Fix the login redirect".into()), Ok(())));
        assert_eq!(p.message, "");

        p.message = "Second".into();
        assert_eq!(
            p.act(GitAction::Commit, 0).cmds,
            vec![run(Op::Commit("Second".into()))]
        );
        p.apply(done(
            Op::Commit("Second".into()),
            Err("error: gpg failed to sign the data"),
        ));
        assert_eq!(p.message, "Second", "a failed commit keeps the message");
        assert_eq!(
            p.error.as_deref(),
            Some("error: gpg failed to sign the data")
        );
        p.act(GitAction::DismissError, 0);
        assert_eq!(p.error, None);
    }

    #[test]
    fn discard_asks_first_with_the_right_words() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.unstaged = vec![
            change("src/login.rs", Kind::Modified),
            change("docs/notes.md", Kind::Untracked),
            change("old.txt", Kind::Deleted),
            change("src/app.rs", Kind::Modified),
            change("src/lib.rs", Kind::Conflict),
        ];
        ready(&mut p, st, &["origin"], Progress::None);

        let out = p.act(GitAction::AskDiscard(s(&["src/login.rs"])), 0);
        assert_eq!(out.cmds, vec![]);
        assert_eq!(
            confirm_words(&p),
            (
                "Discard changes",
                "Discard changes to login.rs? This can't be undone.",
                "Discard",
                true
            )
        );
        assert_eq!(p.act(GitAction::Cancelled, 0).cmds, vec![]);
        assert!(p.confirm.is_none());

        p.act(GitAction::AskDiscard(s(&["docs/notes.md"])), 0);
        assert_eq!(
            confirm_words(&p),
            (
                "Delete file",
                "Delete notes.md? Git doesn't have it, so this can't be undone.",
                "Delete",
                true
            )
        );
        let discard = Op::Discard {
            tracked: vec![],
            untracked: s(&["docs/notes.md"]),
        };
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(discard.clone())]
        );
        assert!(p.confirm.is_none());
        p.apply(done(discard, Ok(())));

        // Discard all: the conflict row is left alone.
        let all = s(&[
            "src/login.rs",
            "docs/notes.md",
            "old.txt",
            "src/app.rs",
            "src/lib.rs",
        ]);
        p.act(GitAction::AskDiscard(all), 0);
        assert_eq!(
            confirm_words(&p),
            (
                "Discard changes",
                "Discard all 4 changes? This can't be undone.",
                "Discard all",
                true
            )
        );
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(Op::Discard {
                tracked: s(&["src/login.rs", "old.txt", "src/app.rs"]),
                untracked: s(&["docs/notes.md"]),
            })]
        );
    }

    #[test]
    fn conflicts_and_staged_files_are_never_discarded() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.staged = vec![change("src/staged.rs", Kind::Modified)];
        st.unstaged = vec![change("src/lib.rs", Kind::Conflict)];
        ready(&mut p, st, &["origin"], Progress::Merge);
        let out = p.act(
            GitAction::AskDiscard(s(&["src/lib.rs", "src/staged.rs"])),
            0,
        );
        assert_eq!(out.cmds, vec![]);
        assert!(p.confirm.is_none());
    }

    #[test]
    fn switching_while_claude_works_asks_first() {
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);

        assert_eq!(p.act(GitAction::Switch("feature".into()), 1).cmds, vec![]);
        assert_eq!(
            confirm_words(&p),
            (
                "Switch branch",
                "Claude is working in this project. Switching branches changes its files. \
                 Switch anyway?",
                "Switch",
                true
            )
        );
        let switch = Op::Switch("feature".into());
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(switch.clone())]
        );
        assert_eq!(p.busy(), Some("Switching…"));
        p.apply(done(switch.clone(), Ok(())));

        assert_eq!(
            p.act(GitAction::Switch("feature".into()), 0).cmds,
            vec![run(switch.clone())],
            "no question when Claude isn't running"
        );
        assert!(p.confirm.is_none());
        p.apply(done(switch, Ok(())));

        // Making a branch asks too.
        p.act(GitAction::StartNewBranch, 0);
        p.new_branch = Some("feature-2".into());
        assert_eq!(p.act(GitAction::CreateBranch, 2).cmds, vec![]);
        assert_eq!(confirm_words(&p).0, "Switch branch");
        assert_eq!(p.new_branch, None);
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(Op::Create("feature-2".into()))]
        );
        p.apply(done(Op::Create("feature-2".into()), Ok(())));

        // No switching while a pull is half done.
        ready(&mut p, on_branch("main"), &["origin"], Progress::Merge);
        assert!(!p.can_switch());
        assert_eq!(p.act(GitAction::Switch("feature".into()), 0).cmds, vec![]);
    }

    #[test]
    fn a_remote_branch_with_a_local_one_just_switches() {
        use crate::git::parse::Branch;
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        let branch = |name: &str, remote: bool| Branch {
            name: name.into(),
            remote,
            current: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        };
        p.apply(Event::Branches {
            root: root(),
            branches: vec![
                branch("main", false),
                branch("feature", false),
                branch("origin/feature", true),
                branch("origin/fix", true),
            ],
        });
        assert_eq!(
            p.act(GitAction::Track("origin/feature".into()), 0).cmds,
            vec![run(Op::Switch("feature".into()))]
        );
        p.apply(done(Op::Switch("feature".into()), Ok(())));
        assert_eq!(
            p.act(GitAction::Track("origin/fix".into()), 0).cmds,
            vec![run(Op::Track("origin/fix".into()))]
        );
    }

    #[test]
    fn a_bad_branch_name_is_refused_before_any_command() {
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        p.act(GitAction::StartNewBranch, 0);
        assert_eq!(p.new_branch.as_deref(), Some(""));

        p.new_branch = Some("-D".into());
        assert_eq!(p.act(GitAction::CreateBranch, 1).cmds, vec![]);
        assert!(p.confirm.is_none());
        assert_eq!(
            p.error.as_deref(),
            Some("A branch name can't start with '-': -D")
        );
        assert_eq!(
            p.new_branch.as_deref(),
            Some("-D"),
            "the box stays to fix it"
        );

        p.new_branch = Some("my branch".into());
        assert_eq!(p.act(GitAction::CreateBranch, 0).cmds, vec![]);
        assert_eq!(
            p.error.as_deref(),
            Some("A branch name can't have spaces: my branch")
        );

        p.act(GitAction::CancelNewBranch, 0);
        assert_eq!(p.new_branch, None);
    }

    #[test]
    fn sync_is_pull_then_push_and_stops_if_the_pull_fails() {
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);

        assert_eq!(p.act(GitAction::Sync, 0).cmds, vec![run(Op::Pull)]);
        assert_eq!(p.busy(), Some("Pulling…"));
        let push = Op::Push { new_upstream: None };
        assert_eq!(p.apply(done(Op::Pull, Ok(()))), vec![run(push.clone())]);
        assert_eq!(p.busy(), Some("Pushing…"));
        assert_eq!(p.apply(done(push, Ok(()))), vec![]);
        assert_eq!(p.busy(), None);

        assert_eq!(p.act(GitAction::Sync, 0).cmds, vec![run(Op::Pull)]);
        let follow = p.apply(done(
            Op::Pull,
            Err("CONFLICT (content): Merge conflict in src/login.rs"),
        ));
        assert_eq!(follow, vec![], "no push after a failed pull");
        assert_eq!(
            p.error.as_deref(),
            Some("CONFLICT (content): Merge conflict in src/login.rs")
        );

        // A plain pull never pushes.
        assert_eq!(p.act(GitAction::Pull, 0).cmds, vec![run(Op::Pull)]);
        assert_eq!(p.error, None, "a new command clears the last error");
        assert_eq!(p.apply(done(Op::Pull, Ok(()))), vec![]);
    }

    #[test]
    fn the_first_push_sets_the_remote_branch() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("feature");
        st.upstream = None;
        let first_push = |remote: &str| Op::Push {
            new_upstream: Some((remote.into(), "feature".into())),
        };

        ready(&mut p, st.clone(), &["origin"], Progress::None);
        assert_eq!(
            p.act(GitAction::Push, 0).cmds,
            vec![run(first_push("origin"))]
        );
        p.apply(done(first_push("origin"), Ok(())));

        ready(&mut p, st.clone(), &["upstream"], Progress::None);
        assert_eq!(
            p.act(GitAction::Push, 0).cmds,
            vec![run(first_push("upstream"))]
        );
        p.apply(done(first_push("upstream"), Ok(())));

        ready(&mut p, st.clone(), &["github", "origin"], Progress::None);
        assert_eq!(
            p.act(GitAction::Push, 0).cmds,
            vec![run(first_push("origin"))]
        );
        p.apply(done(first_push("origin"), Ok(())));

        ready(&mut p, st.clone(), &["github", "gitlab"], Progress::None);
        assert_eq!(p.act(GitAction::Push, 0).cmds, vec![]);
        assert_eq!(
            p.error.as_deref(),
            Some("This repo has no 'origin' remote to push to.")
        );

        ready(&mut p, st, &[], Progress::None);
        assert_eq!(p.remote_ops(), Err("This repo has no remote."));
        assert_eq!(p.act(GitAction::Push, 0).cmds, vec![]);
    }

    #[test]
    fn sync_on_a_branch_never_pushed_just_pushes() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("feature");
        st.upstream = None;
        ready(&mut p, st, &["origin"], Progress::None);
        assert_eq!(
            p.act(GitAction::Sync, 0).cmds,
            vec![run(Op::Push {
                new_upstream: Some(("origin".into(), "feature".into()))
            })]
        );
    }

    #[test]
    fn remote_buttons_follow_merges_rebases_and_detached_heads() {
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        assert_eq!(p.remote_ops(), Ok(()));
        assert!(p.can_switch());

        for progress in [Progress::Merge, Progress::Rebase] {
            ready(&mut p, on_branch("main"), &["origin"], progress);
            assert_eq!(p.remote_ops(), Err("Finish or abort the pull first."));
            assert!(!p.can_switch());
            for action in [GitAction::Pull, GitAction::Push, GitAction::Sync] {
                assert_eq!(p.act(action, 0).cmds, vec![]);
            }
        }

        let detached = Status {
            branch: None,
            head: Some("abcdef1234567890abcdef1234567890abcdef12".into()),
            ..Default::default()
        };
        ready(&mut p, detached, &["origin"], Progress::None);
        assert_eq!(p.remote_ops(), Err("Not on a branch."));
        assert_eq!(p.act(GitAction::Push, 0).cmds, vec![]);
    }

    #[test]
    fn a_failed_fetch_says_the_remote_couldnt_be_reached() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.ahead = 1;
        st.behind = 2;
        ready(&mut p, st, &["origin"], Progress::None);
        assert_eq!(p.act(GitAction::Open, 0).cmds, vec![run(Op::Fetch)]);
        assert_eq!(
            p.act(GitAction::Open, 0).cmds,
            vec![],
            "one fetch at a time"
        );
        p.apply(done(
            Op::Fetch,
            Err("fatal: unable to access 'https://example.com/repo.git/': Could not resolve host"),
        ));
        assert_eq!(
            p.error.as_deref(),
            Some(
                "Couldn't reach the remote. fatal: unable to access \
                 'https://example.com/repo.git/': Could not resolve host"
            )
        );
        assert_eq!((p.status.ahead, p.status.behind), (1, 2));
        assert_eq!(p.remote_ops(), Ok(()), "nothing else stops working");
    }

    #[test]
    fn no_fetch_without_a_repo_or_a_remote() {
        let mut p = GitPanel::new(root());
        p.apply(Event::NoRepo {
            root: root(),
            why: NoRepo::NoGit,
        });
        assert_eq!(p.repo, RepoState::NoGit);
        assert_eq!(p.act(GitAction::Open, 0).cmds, vec![]);

        ready(&mut p, on_branch("main"), &[], Progress::None);
        assert_eq!(p.act(GitAction::Open, 0).cmds, vec![]);
    }

    #[test]
    fn arrows_step_through_the_changes_and_show_each_diff() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.staged = vec![change("a", Kind::Modified)];
        st.unstaged = vec![change("b", Kind::Modified), change("c", Kind::Untracked)];
        ready(&mut p, st, &["origin"], Progress::None);

        let out = p.act(
            GitAction::ShowChange {
                staged: true,
                path: "a".into(),
            },
            0,
        );
        assert!(out.show_diff_tab);
        assert_eq!(diff_of(&out.cmds), Some(staged("a")));
        let mut step = |n| diff_of(&p.act(GitAction::Step(n), 0).cmds);
        assert_eq!(step(1), Some(DiffOf::Unstaged("b".into())));
        assert_eq!(step(1), Some(DiffOf::Untracked("c".into())));
        assert_eq!(step(1), None, "stops at the end");
        assert_eq!(step(-1), Some(DiffOf::Unstaged("b".into())));
        assert_eq!(step(-1), Some(staged("a")));
        assert_eq!(step(-1), None, "stops at the start");

        // An open commit's files.
        let c = commit(7);
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: vec![c.clone()],
            unpushed: HashSet::new(),
        });
        p.act(GitAction::ToggleCommit(c.id.clone()), 0);
        p.apply(Event::CommitFiles {
            root: root(),
            id: c.id.clone(),
            files: vec![
                change("x.rs", Kind::Modified),
                FileChange {
                    path: "y.rs".into(),
                    old_path: Some("old_y.rs".into()),
                    kind: Kind::Renamed,
                },
            ],
        });
        let out = p.act(
            GitAction::ShowCommitFile {
                id: c.id.clone(),
                path: "x.rs".into(),
            },
            0,
        );
        assert!(out.show_diff_tab);
        assert_eq!(
            diff_of(&out.cmds),
            Some(DiffOf::InCommit {
                id: c.id.clone(),
                path: "x.rs".into(),
                old_path: None
            })
        );
        assert_eq!(
            diff_of(&p.act(GitAction::Step(1), 0).cmds),
            Some(DiffOf::InCommit {
                id: c.id.clone(),
                path: "y.rs".into(),
                old_path: Some("old_y.rs".into())
            })
        );
        assert_eq!(diff_of(&p.act(GitAction::Step(1), 0).cmds), None);
    }

    #[test]
    fn old_diffs_are_dropped_and_the_shown_diff_follows_the_file() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.unstaged = vec![change("src/login.rs", Kind::Modified)];
        ready(&mut p, st.clone(), &["origin"], Progress::None);

        let out = p.act(
            GitAction::ShowChange {
                staged: false,
                path: "src/login.rs".into(),
            },
            0,
        );
        let first = ticket_of(&out.cmds);
        assert_eq!(p.shown.as_ref().unwrap().diff, None, "loading");

        // The file changed: git's status comes in, and the diff is asked for again.
        let again = ready(&mut p, st.clone(), &["origin"], Progress::None);
        assert_eq!(
            diff_of(&again),
            Some(DiffOf::Unstaged("src/login.rs".into()))
        );
        let second = ticket_of(&again);
        assert_ne!(first, second);

        let old = Diff {
            binary: true,
            ..Default::default()
        };
        p.apply(Event::Diff {
            root: root(),
            ticket: first,
            diff: Ok(old),
        });
        assert_eq!(
            p.shown.as_ref().unwrap().diff,
            None,
            "a late answer is dropped"
        );
        p.apply(Event::Diff {
            root: root(),
            ticket: second,
            diff: Ok(Diff::default()),
        });
        assert_eq!(p.shown.as_ref().unwrap().diff, Some(Ok(Diff::default())));

        // A refresh keeps the old diff on screen until the new one comes.
        let third = ticket_of(&ready(&mut p, st.clone(), &["origin"], Progress::None));
        assert_eq!(p.shown.as_ref().unwrap().diff, Some(Ok(Diff::default())));
        assert_eq!(p.shown.as_ref().unwrap().ticket, third);

        // A past commit's diff never changes, so it isn't asked for again.
        let c = commit(3);
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: vec![c.clone()],
            unpushed: HashSet::new(),
        });
        p.act(
            GitAction::ShowCommitFile {
                id: c.id,
                path: "src/login.rs".into(),
            },
            0,
        );
        assert_eq!(ready(&mut p, st, &["origin"], Progress::None), vec![]);
    }

    #[test]
    fn history_comes_in_pages_of_100() {
        let now = Instant::now();
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        let first = p.requests(now, true);
        assert!(first.contains(&Cmd::Log {
            root: root(),
            skip: 0
        }));

        let page: Vec<Commit> = (0..100).map(commit).collect();
        let unpushed: HashSet<String> = [page[0].id.clone()].into();
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: page,
            unpushed: unpushed.clone(),
        });
        assert_eq!(p.log.len(), 100);
        assert!(!p.log_done);
        assert_eq!(p.unpushed, unpushed);

        assert_eq!(
            p.act(GitAction::LoadMore, 0).cmds,
            vec![Cmd::Log {
                root: root(),
                skip: 100
            }]
        );
        assert_eq!(
            p.act(GitAction::LoadMore, 0).cmds,
            vec![],
            "already loading"
        );
        p.apply(Event::Log {
            root: root(),
            skip: 100,
            commits: (100..130).map(commit).collect(),
            unpushed: HashSet::new(),
        });
        assert_eq!(p.log.len(), 130);
        assert!(p.log_done);
        assert_eq!(
            p.unpushed, unpushed,
            "later pages keep the first page's marks"
        );
        assert_eq!(p.act(GitAction::LoadMore, 0).cmds, vec![]);

        // Opening a commit asks for its files once; clicking again closes it.
        let id = commit(5).id;
        assert_eq!(
            p.act(GitAction::ToggleCommit(id.clone()), 0).cmds,
            vec![Cmd::CommitFiles {
                root: root(),
                id: id.clone()
            }]
        );
        assert_eq!(p.open_commit.as_deref(), Some(id.as_str()));
        assert_eq!(p.act(GitAction::ToggleCommit(id.clone()), 0).cmds, vec![]);
        assert_eq!(p.open_commit, None);
        assert_eq!(p.act(GitAction::ToggleCommit(id.clone()), 0).cmds, vec![]);
        assert_eq!(p.open_commit.as_deref(), Some(id.as_str()));
    }

    #[test]
    fn abort_asks_first() {
        let mut p = GitPanel::new(root());
        ready(&mut p, on_branch("main"), &["origin"], Progress::Merge);
        assert_eq!(p.act(GitAction::AskAbort, 0).cmds, vec![]);
        assert_eq!(
            confirm_words(&p),
            (
                "Abort the pull",
                "Abort the pull? Your files go back to how they were before it.",
                "Abort",
                true
            )
        );
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(Op::Abort(Abort::Merge))]
        );
        assert_eq!(p.busy(), Some("Aborting…"));
        p.apply(done(Op::Abort(Abort::Merge), Ok(())));

        ready(&mut p, on_branch("main"), &["origin"], Progress::Rebase);
        p.act(GitAction::AskAbort, 0);
        assert_eq!(
            p.act(GitAction::Confirmed, 0).cmds,
            vec![run(Op::Abort(Abort::Rebase))]
        );
        p.apply(done(Op::Abort(Abort::Rebase), Ok(())));

        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        p.act(GitAction::AskAbort, 0);
        assert!(p.confirm.is_none(), "nothing to abort");
    }

    #[test]
    fn the_diff_heading_says_what_is_shown() {
        let mut p = GitPanel::new(root());
        assert_eq!(p.diff_title(), "Diff");
        let mut st = on_branch("main");
        st.staged = vec![change("src/a.rs", Kind::Modified)];
        st.unstaged = vec![
            change("src/b.rs", Kind::Modified),
            change("docs/notes.md", Kind::Untracked),
        ];
        ready(&mut p, st, &["origin"], Progress::None);
        let heading = |p: &GitPanel| p.shown.as_ref().unwrap().heading.clone();

        let show = |staged: bool, path: &str| GitAction::ShowChange {
            staged,
            path: path.into(),
        };
        p.act(show(false, "src/b.rs"), 0);
        assert_eq!(heading(&p), "Unstaged changes");
        assert_eq!(p.diff_title(), "Diff: b.rs");
        p.act(show(true, "src/a.rs"), 0);
        assert_eq!(heading(&p), "Staged changes");
        p.act(show(false, "docs/notes.md"), 0);
        assert_eq!(heading(&p), "New file");
        assert_eq!(p.diff_title(), "Diff: notes.md");

        let c = Commit {
            id: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678".into(),
            short: "a1b2c3d".into(),
            author: "Test".into(),
            time: 0,
            subject: "Fix the login redirect".into(),
            body: String::new(),
        };
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: vec![c.clone()],
            unpushed: HashSet::new(),
        });
        p.act(
            GitAction::ShowCommitFile {
                id: c.id.clone(),
                path: "src/login.rs".into(),
            },
            0,
        );
        assert_eq!(heading(&p), "In a1b2c3d · Fix the login redirect");
        assert_eq!(p.diff_title(), "Diff: login.rs");
    }

    #[test]
    fn a_git_change_refreshes_history_but_a_file_change_doesnt() {
        let t0 = Instant::now();
        let mut p = GitPanel::new(root());
        p.requests(t0, true);
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);
        p.apply(Event::Log {
            root: root(),
            skip: 0,
            commits: vec![],
            unpushed: HashSet::new(),
        });
        p.apply(Event::Branches {
            root: root(),
            branches: vec![],
        });

        let t1 = t0 + ms(1000);
        p.mark_stale(t1);
        assert_eq!(p.requests(t1 + ms(300), true), vec![Cmd::Status(root())]);
        ready(&mut p, on_branch("main"), &["origin"], Progress::None);

        let t2 = t1 + ms(1000);
        p.mark_git_stale(t2);
        assert_eq!(p.requests(t2 + ms(100), true), vec![]);
        let cmds = p.requests(t2 + ms(300), true);
        assert!(cmds.contains(&Cmd::Status(root())));
        assert!(cmds.contains(&Cmd::Log {
            root: root(),
            skip: 0
        }));
        assert!(cmds.contains(&Cmd::Branches(root())));
    }

    #[test]
    fn a_staged_rename_is_shown_and_unstaged_with_its_old_name() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.staged = vec![FileChange {
            path: "new.rs".into(),
            old_path: Some("old.rs".into()),
            kind: Kind::Renamed,
        }];
        ready(&mut p, st, &["origin"], Progress::None);
        let show = GitAction::ShowChange {
            staged: true,
            path: "new.rs".into(),
        };
        assert_eq!(
            diff_of(&p.act(show, 0).cmds),
            Some(DiffOf::Staged {
                path: "new.rs".into(),
                old_path: Some("old.rs".into()),
            })
        );
        assert_eq!(
            p.act(GitAction::Unstage(s(&["new.rs"])), 0).cmds,
            vec![run(Op::Unstage {
                paths: s(&["new.rs", "old.rs"]),
                unborn: false
            })]
        );
    }

    #[test]
    fn a_conflicted_file_shows_its_conflict() {
        let mut p = GitPanel::new(root());
        let mut st = on_branch("main");
        st.unstaged = vec![change("a.txt", Kind::Conflict)];
        ready(&mut p, st, &["origin"], Progress::Merge);
        let show = GitAction::ShowChange {
            staged: false,
            path: "a.txt".into(),
        };
        assert_eq!(
            diff_of(&p.act(show, 0).cmds),
            Some(DiffOf::Conflict("a.txt".into()))
        );
        assert_eq!(p.shown.as_ref().unwrap().heading, "Conflicted file");
    }

    #[test]
    fn unstaging_in_a_new_repo_says_there_is_no_commit_yet() {
        let mut p = GitPanel::new(root());
        let unborn = Status {
            branch: Some("main".into()),
            head: None,
            staged: vec![change("a.txt", Kind::Added)],
            ..Default::default()
        };
        ready(&mut p, unborn, &[], Progress::None);
        assert_eq!(
            p.act(GitAction::Unstage(s(&["a.txt"])), 0).cmds,
            vec![run(Op::Unstage {
                paths: s(&["a.txt"]),
                unborn: true
            })]
        );
        p.apply(done(
            Op::Unstage {
                paths: s(&["a.txt"]),
                unborn: true,
            },
            Ok(()),
        ));
        ready(&mut p, on_branch("main"), &[], Progress::None);
        assert_eq!(
            p.act(GitAction::Stage(s(&["b.txt"])), 0).cmds,
            vec![run(Op::Stage(s(&["b.txt"])))]
        );
    }
}
