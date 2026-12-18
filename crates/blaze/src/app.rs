//! App state, the per-frame loop, and the actions the panels ask for.
//!
//! Panels only read state and push [`Action`]s; the actions are applied after drawing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::{HistoryFolder, SessionMeta};
use blaze_term::{Rewording, TermFont, Terminal, TerminalOptions, TerminalView};

use crate::config::{self, Config, Mode, Project, Server};
use crate::engine::{self, Engine, LastRun, LocalModelForm, LocalTarget, StartPrompt};
use crate::files::project::ProjectFiles;
use crate::git::state::{GitAction, RepoState};
use crate::launch::{Launch, LaunchMode, find_claude};
use crate::memory::MemoryMeter;
use crate::ports::state::{PortsAction, PortsPanel};
use crate::project_info;
use crate::shortcuts::{self, Shortcut};
use crate::ssh::command::{Helper, ssh_options, ssh_program};
use crate::ssh::form::{ServerForm, SnippetForm};
use crate::ssh::token::Token;
use crate::ssh::{run_bytes, secret};
use crate::status;
use crate::stopper::{StopAction, Stopper};
use crate::ui::quick_open::QuickOpen;
use crate::workers::config_writer::ConfigWriter;
use crate::workers::files::{
    self as files_worker, Cmd as FilesCmd, Event as FilesEvent, FilesWorker,
};
use crate::workers::folder_picker::FolderPicker;
use crate::workers::git::{self as git_worker, GitWorker};
use crate::workers::local_models::ModelLister;
use crate::workers::ports::{self as ports_worker, PortsWorker};
use crate::workers::preview::{PreviewWorker, Timing, this_program};
use crate::workers::sessions::{self, Cmd, Detected, Detection, Event, FolderInfo, SessionWorker};
use crate::{theme, ui};

/// Wait this long after the last keystroke in the Folder field before checking it.
const DETECT_DELAY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct ProjectSessions {
    /// Newest first.
    pub list: Vec<SessionMeta>,
    pub branch: Option<String>,
    pub loaded: bool,
    /// The project folder was deleted or moved.
    pub missing: bool,
}

/// A `claude` process Blaze started, running or ended.
pub struct Live {
    pub project: String,
    pub launch: Launch,
    /// The local model it runs on; none when it runs on Claude.
    pub local: Option<LocalTarget>,
    /// For a local model: what its terminal shows in place of Claude's own labels.
    pub words: Option<Rewording>,
    /// Shown until the session file has a title.
    pub title: String,
    pub started: SystemTime,
    pub term: Terminal,
    pub stopper: Option<Stopper>,
    /// Whether it waits on a choice from you (see [`status::needs_you`]).
    pub watch: status::Watch,
}

impl Live {
    pub fn id(&self) -> &str {
        &self.launch.id
    }

    pub fn running(&self) -> bool {
        self.term.is_running()
    }

    pub fn stopping(&self) -> bool {
        self.stopper.is_some() && self.running()
    }

    pub fn needs_you(&self) -> bool {
        self.watch.waiting
    }
}

/// An ssh session Blaze started for a server, running or ended.
pub struct SshLive {
    pub server: String,
    pub term: Terminal,
    /// Lets the askpass helper give the saved password once on this connection.
    _token: Option<Token>,
}

impl SshLive {
    pub fn running(&self) -> bool {
        self.term.is_running()
    }
}

/// The Add Project dialog's state.
pub struct AddProject {
    pub folder: String,
    pub name: String,
    pub name_edited: bool,
    pub start_session: bool,
    pub detection: Option<Detection>,
    edited_at: Option<Instant>,
    sent: Option<String>,
    pub focus_folder: bool,
}

impl AddProject {
    fn new() -> Self {
        Self {
            folder: String::new(),
            name: String::new(),
            name_edited: false,
            start_session: true,
            detection: None,
            edited_at: None,
            sent: None,
            focus_folder: true,
        }
    }

    /// Call when the Folder text changed.
    pub fn folder_edited(&mut self) {
        self.edited_at = Some(Instant::now());
        if !self.name_edited {
            self.name = project_info::name_from_input(&self.folder);
        }
    }

    fn set_folder(&mut self, text: String) {
        self.folder = text;
        self.folder_edited();
        self.edited_at = Some(Instant::now() - DETECT_DELAY); // check right away
    }

    /// The detection result for the text currently in the Folder field.
    pub fn current(&self) -> Option<&Detected> {
        self.detection
            .as_ref()
            .filter(|d| d.input == self.folder)
            .map(|d| &d.result)
    }

    /// The folder, if it can be added now.
    pub fn ready<'a>(&'a self, cfg: &Config) -> Option<&'a FolderInfo> {
        match self.current() {
            Some(Detected::Folder(info)) if cfg.find_by_path(&info.path).is_none() => Some(info),
            _ => None,
        }
    }
}

pub enum Action {
    SelectProject(String),
    OpenAddProject,
    CloseAddProject,
    PickFolder,
    AddProject {
        path: PathBuf,
        name: String,
        start_session: bool,
    },
    StartRename(String),
    FinishRename {
        id: String,
        name: String,
    },
    CancelRename,
    RevealProject(String),
    RemoveProject(String),
    /// Click on a session row: show its terminal, or resume it.
    SelectSession(String),
    NewSession,
    Resume(String),
    Fork(String),
    Stop(String),
    CopyId(String),
    /// "Where should this session run?": the answer.
    StartOn(Engine),
    /// "Where should this session run?": don't start it.
    CancelStart,
    /// The Local model dialog.
    OpenLocalModel,
    CloseLocalModel,
    /// Ask the server in the dialog which models it has.
    FindLocalModels,
    SaveLocalModel,
    /// Stop offering a local model (the address is kept).
    TurnOffLocalModel,
    DismissNotice,
    /// Files panel: open or close a folder in the tree.
    ToggleDir(PathBuf),
    /// Files panel: show a file in a tab.
    OpenFile(PathBuf),
    /// Terminal link: show a file in a tab and scroll to the line.
    OpenFileAt(PathBuf, Option<u32>),
    /// Terminal link: open a web address in the default browser.
    OpenWeb(String),
    /// Ctrl is held over a terminal: get the project's file list if it is missing or old,
    /// so paths to files can be links.
    WantFileIndex(String),
    CopyText(String),
    CloseQuickOpen,
    /// Footer button: System → Light → Dark → System.
    CycleTheme,
    /// The Code | SSH switch.
    SetMode(Mode),
    /// Click on a server: show it, connecting if it has no session yet.
    SelectServer(String),
    /// Show a server and connect it unless it is connected.
    ConnectServer(String),
    DisconnectServer(String),
    /// The server form: none to add, else the server to edit.
    OpenServerForm(Option<String>),
    SaveServer,
    CloseServerForm,
    RemoveServer(String),
    /// The snippet form: none to add, else the snippet to edit.
    OpenSnippetForm(Option<String>),
    SaveSnippet,
    CloseSnippetForm,
    RemoveSnippet(String),
    RunSnippet(String),
    /// "Close Blaze?": stay open.
    KeepWorking,
    /// Something done in the Git tab (or the FILES header's git button).
    Git(GitAction),
    /// Something done in the Dev servers tab (or the FILES header's Servers button).
    Ports(PortsAction),
    /// "Close Blaze?": close anyway, ending what runs.
    ConfirmExit,
}

pub struct App {
    pub cfg: Config,
    pub cfg_dirty: bool,
    pub home: Option<PathBuf>,
    pub claude: Result<PathBuf, String>,
    pub font: TermFont,
    /// Per project id.
    pub sessions: HashMap<String, ProjectSessions>,
    pub live: Vec<Live>,
    pub search: String,
    pub add: Option<AddProject>,
    pub history: Vec<HistoryFolder>,
    /// Project being renamed, and the text so far.
    pub renaming: Option<(String, String)>,
    /// An error to show above the terminal.
    pub notice: Option<String>,
    /// Give the visible terminal keyboard focus on the next frame.
    pub focus_terminal: bool,
    /// Files panel state, per project id (created when a project is shown or watched).
    pub files: HashMap<String, ProjectFiles>,
    /// The Dev servers tab's state: one list for the whole machine, whichever project's tab
    /// shows it.
    pub ports: PortsPanel,
    /// The Ctrl+P file finder, when open.
    pub quick_open: Option<QuickOpen>,
    /// SSH sessions, at most one per server.
    pub ssh: Vec<SshLive>,
    pub server_form: Option<ServerForm>,
    pub snippet_form: Option<SnippetForm>,
    /// A session waiting for the answer to "where should it run?".
    pub start_prompt: Option<StartPrompt>,
    /// The Local model dialog, when open.
    pub local_form: Option<LocalModelForm>,
    /// "Close Blaze?" is showing.
    pub close_prompt: bool,
    /// Give "Keep working" the keyboard on the next frame.
    pub focus_keep_working: bool,
    /// Exit was clicked: let the next close through.
    allow_close: bool,
    /// Project folders the files worker watches now.
    watching: Vec<PathBuf>,
    /// The "needs you" count in the window title.
    titled_waiting: usize,
    pub memory: MemoryMeter,
    writer: ConfigWriter,
    worker: SessionWorker,
    files_worker: FilesWorker,
    git_worker: GitWorker,
    ports_worker: PortsWorker,
    /// Runs the helper process that decodes previews.
    preview: PreviewWorker,
    picker: FolderPicker,
    /// Lists a local server's models for the Local model dialog.
    lister: ModelLister,
    /// Sends the title-bar theme again when winit drops it.
    title_bar: theme::TitleBar,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let font = theme::install_fonts(ctx);

        let cfg_path = config::default_path();
        let loaded = match cfg_path.as_deref() {
            Some(path) => config::load(path),
            None => config::Loaded {
                config: Config::default(),
                warning: None,
            },
        };
        let mut cfg = loaded.config;
        theme::apply_style(ctx, cfg.ui.theme.preference());
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(cfg.ui.theme.title_bar()));
        if cfg
            .ui
            .active_project
            .as_deref()
            .is_none_or(|id| cfg.project(id).is_none())
        {
            cfg.ui.active_project = cfg.projects.first().map(|p| p.id.clone());
        }

        let preview = PreviewWorker::spawn(ctx.clone(), this_program(), Timing::default());
        let app = Self {
            claude: find_claude(cfg.claude_path.as_deref()),
            cfg,
            cfg_dirty: false,
            home: dirs::home_dir(),
            font,
            sessions: HashMap::new(),
            live: Vec::new(),
            search: String::new(),
            add: None,
            history: Vec::new(),
            renaming: None,
            notice: loaded.warning,
            focus_terminal: false,
            files: HashMap::new(),
            ports: PortsPanel::new(),
            quick_open: None,
            ssh: Vec::new(),
            server_form: None,
            snippet_form: None,
            start_prompt: None,
            local_form: None,
            close_prompt: false,
            focus_keep_working: false,
            allow_close: false,
            watching: Vec::new(),
            titled_waiting: 0,
            memory: MemoryMeter::spawn(ctx.clone(), preview.helper_pid()),
            writer: ConfigWriter::spawn(cfg_path),
            worker: sessions::spawn(ctx.clone(), blaze_sessions::default_projects_dir()),
            files_worker: files_worker::spawn(ctx.clone()),
            git_worker: git_worker::spawn(ctx.clone()),
            ports_worker: ports_worker::spawn(ctx.clone()),
            preview,
            picker: FolderPicker::default(),
            lister: ModelLister::default(),
            title_bar: theme::TitleBar::default(),
        };
        app.track();
        app
    }

    // ----- Lookups used by the panels -----

    pub fn active_project(&self) -> Option<&Project> {
        self.cfg
            .ui
            .active_project
            .as_deref()
            .and_then(|id| self.cfg.project(id))
    }

    pub fn selected_session(&self, project_id: &str) -> Option<&str> {
        self.cfg
            .ui
            .active_session
            .get(project_id)
            .map(String::as_str)
    }

    pub fn meta(&self, project_id: &str, session_id: &str) -> Option<&SessionMeta> {
        self.sessions
            .get(project_id)?
            .list
            .iter()
            .find(|s| s.id == session_id)
    }

    pub fn live_index(&self, session_id: &str) -> Option<usize> {
        self.live.iter().position(|l| l.id() == session_id)
    }

    pub fn running_in(&self, project_id: &str) -> usize {
        self.live
            .iter()
            .filter(|l| l.project == project_id && l.running())
            .count()
    }

    pub fn ssh_index(&self, server: &str) -> Option<usize> {
        self.ssh.iter().position(|s| s.server == server)
    }

    pub fn ssh_running(&self, server: &str) -> bool {
        self.ssh_index(server)
            .is_some_and(|i| self.ssh[i].running())
    }

    pub fn ssh_connected_count(&self) -> usize {
        self.ssh.iter().filter(|s| s.running()).count()
    }

    /// The server shown in SSH mode, if it still exists.
    pub fn active_server(&self) -> Option<&Server> {
        self.cfg
            .ui
            .active_server
            .as_deref()
            .and_then(|id| self.cfg.server(id))
    }

    pub fn total_running(&self) -> usize {
        self.live.iter().filter(|l| l.running()).count()
    }

    pub fn needs_you_in(&self, project_id: &str) -> usize {
        self.live
            .iter()
            .filter(|l| l.project == project_id && l.needs_you())
            .count()
    }

    pub fn total_needs_you(&self) -> usize {
        self.live.iter().filter(|l| l.needs_you()).count()
    }

    /// The session whose terminal is on screen.
    fn shown_session(&self) -> Option<&str> {
        self.selected_session(&self.active_project()?.id)
    }

    /// The session on screen is running on a local model (the window turns blue for it).
    fn shown_runs_local(&self) -> bool {
        self.cfg.ui.mode == Mode::Code
            && self
                .shown_session()
                .and_then(|id| self.live_index(id))
                .is_some_and(|i| self.live[i].running() && self.live[i].local.is_some())
    }

    pub fn last_activity(&self, project_id: &str) -> Option<SystemTime> {
        self.sessions
            .get(project_id)?
            .list
            .first()
            .map(|s| s.last_activity)
    }

    /// The project's folder was deleted or moved (as of the last check).
    pub fn is_missing(&self, project_id: &str) -> bool {
        self.sessions.get(project_id).is_some_and(|s| s.missing)
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_open()
    }

    /// Files changed in the project since the selected session started (if Blaze started it).
    pub fn changed_count(&self, project_id: &str) -> usize {
        let Some(files) = self.files.get(project_id) else {
            return 0;
        };
        let Some(session) = self.selected_session(project_id) else {
            return 0;
        };
        self.live
            .iter()
            .find(|l| l.id() == session)
            .map_or(0, |l| files.changes.count_since(l.started))
    }

    // ----- Frame -----

    fn drain_events(&mut self) {
        while let Ok(event) = self.worker.rx.try_recv() {
            match event {
                Event::Sessions {
                    project,
                    sessions,
                    branch,
                    exists,
                } => {
                    if let Some(p) = self.cfg.projects.iter().find(|p| p.path == project) {
                        let entry = ProjectSessions {
                            list: sessions,
                            branch,
                            loaded: true,
                            missing: !exists,
                        };
                        self.sessions.insert(p.id.clone(), entry);
                    }
                }
                Event::History(history) => self.history = history,
                Event::Detected(d) => {
                    if let Some(add) = &mut self.add {
                        add.detection = Some(d);
                    }
                }
            }
        }
    }

    /// Give each preview answer to the tabs showing that file.
    fn drain_preview_events(&mut self) {
        while let Ok(event) = self.preview.rx().try_recv() {
            for pf in self.files.values_mut() {
                if let Some(file) = pf.open.get_mut(&event.want.path) {
                    file.preview.received(&event.want, event.result.clone());
                }
            }
        }
        let now = Instant::now();
        for pf in self.files.values_mut() {
            pf.drop_hidden_previews(now);
        }
    }

    fn drain_file_events(&mut self) {
        while let Ok(event) = self.files_worker.rx.try_recv() {
            match event {
                FilesEvent::Listed { dir, result } => {
                    for pf in self.files.values_mut() {
                        if dir.starts_with(&pf.tree.root) {
                            pf.tree.listed(dir.clone(), result.clone());
                        }
                    }
                }
                FilesEvent::Loaded {
                    path,
                    version,
                    content,
                } => {
                    for pf in self.files.values_mut() {
                        pf.loaded(&path, version, content.clone());
                    }
                }
                FilesEvent::Highlighted {
                    path,
                    version,
                    spans,
                } => {
                    for pf in self.files.values_mut() {
                        pf.highlighted(&path, version, spans.clone());
                    }
                }
                FilesEvent::GitChanged { root } => {
                    if let Some(pf) = self.files.values_mut().find(|pf| pf.tree.root == root) {
                        pf.git.mark_git_stale(Instant::now());
                    }
                }
                FilesEvent::AllFiles { root, all } => {
                    if let Some(pf) = self.files.values_mut().find(|pf| pf.tree.root == root) {
                        pf.indexed(all);
                    }
                }
                FilesEvent::Changed { root, changes } => {
                    let Some(id) = self
                        .cfg
                        .projects
                        .iter()
                        .find(|p| p.path == root)
                        .map(|p| p.id.clone())
                    else {
                        continue;
                    };
                    let Some(pf) = self.files.get_mut(&id) else {
                        continue;
                    };
                    let refresh = pf.changed(changes, SystemTime::now());
                    pf.git.mark_stale(Instant::now());
                    for dir in refresh.list {
                        let _ = self.files_worker.tx.send(FilesCmd::List(dir));
                    }
                    for (path, version) in refresh.load {
                        let _ = self.files_worker.tx.send(FilesCmd::Load { path, version });
                    }
                }
            }
        }
    }

    fn drain_git_events(&mut self) {
        while let Ok(event) = self.git_worker.rx.try_recv() {
            if let git_worker::Event::Found { root, git_dirs } = &event {
                let _ = self.files_worker.tx.send(FilesCmd::WatchGit {
                    root: root.clone(),
                    dirs: git_dirs.clone(),
                });
            }
            let Some(pf) = self
                .files
                .values_mut()
                .find(|pf| pf.tree.root == event.root())
            else {
                continue;
            };
            for cmd in pf.git.apply(event) {
                let _ = self.git_worker.tx.send(cmd);
            }
        }
    }

    /// Send the git reads that are due, and wake up for the next one.
    fn tick_git(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for pf in self.files.values_mut() {
            let tab_open = pf.has_git_tab();
            for cmd in pf.git.requests(now, tab_open) {
                let _ = self.git_worker.tx.send(cmd);
            }
            if let Some(due) = pf.git.next_due() {
                ctx.request_repaint_after(due.saturating_duration_since(now));
            }
        }
    }

    /// Something done in the active project's Git tab.
    fn git_action(&mut self, ctx: &egui::Context, action: GitAction) {
        let Some(id) = self.cfg.ui.active_project.clone() else {
            return;
        };
        match action {
            GitAction::Copy(text) => return ctx.copy_text(text),
            GitAction::OpenFile(path) => {
                let top = match self.files.get(&id).map(|pf| &pf.git.repo) {
                    Some(RepoState::Ready { top }) => top.join(path),
                    _ => return,
                };
                // The same form as the tree's paths, so the file isn't opened twice.
                let path = std::fs::canonicalize(&top).unwrap_or(top);
                return self.open_file_at(path, None);
            }
            GitAction::Open if !self.cfg.ui.right_open => {
                self.cfg.ui.right_open = true;
                self.cfg_dirty = true;
            }
            _ => {}
        }
        let claude_running = self.running_in(&id);
        let Some(pf) = self.files.get_mut(&id) else {
            return;
        };
        if action == GitAction::Open {
            pf.show_git();
        }
        let outcome = pf.git.act(action, claude_running);
        for cmd in outcome.cmds {
            let _ = self.git_worker.tx.send(cmd);
        }
        if outcome.show_diff_tab {
            pf.show_diff();
        }
    }

    fn drain_port_events(&mut self) {
        while let Ok(event) = self.ports_worker.rx.try_recv() {
            for cmd in self.ports.apply(event, Instant::now()) {
                let _ = self.ports_worker.tx.send(cmd);
            }
        }
    }

    /// Read the ports again when that is due (only while the Dev servers tab shows), and
    /// wake up for the next read.
    fn tick_ports(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for cmd in self.ports.requests(now) {
            let _ = self.ports_worker.tx.send(cmd);
        }
        if let Some(due) = self.ports.next_due(now) {
            ctx.request_repaint_after(due.saturating_duration_since(now));
        }
    }

    /// Something done in the Dev servers tab.
    fn ports_action(&mut self, ctx: &egui::Context, action: PortsAction) {
        match action {
            PortsAction::Open => {
                if !self.cfg.ui.right_open {
                    self.cfg.ui.right_open = true;
                    self.cfg_dirty = true;
                }
                if let Some(pf) = self.active_files() {
                    pf.show_ports();
                }
            }
            PortsAction::Browse(port) => {
                self.apply(ctx, Action::OpenWeb(format!("http://localhost:{port}")));
            }
            PortsAction::Copy(text) => ctx.copy_text(text),
            action => {
                for cmd in self.ports.act(action) {
                    let _ = self.ports_worker.tx.send(cmd);
                }
            }
        }
    }

    /// A dialog that holds the keyboard is open: "Close Blaze?", a Git tab question or the
    /// Dev servers tab's "Stop …?".
    pub fn modal_open(&self) -> bool {
        self.close_prompt
            || self.start_prompt.is_some()
            || self.local_form.is_some()
            || self.ports.confirm.is_some()
            || self
                .cfg
                .ui
                .active_project
                .as_deref()
                .and_then(|id| self.files.get(id))
                .is_some_and(|pf| pf.git.confirm.is_some())
    }

    /// Watch the shown project and any with a running session (Claude only edits while it
    /// runs), and list the shown project's folder the first time the panel needs it.
    fn prepare_files(&mut self) {
        let mut roots: Vec<(String, PathBuf)> = Vec::new();
        if let Some(p) = self.active_project() {
            roots.push((p.id.clone(), p.path.clone()));
        }
        for live in self.live.iter().filter(|l| l.running()) {
            if let Some(p) = self.cfg.project(&live.project)
                && !roots.iter().any(|(id, _)| *id == p.id)
            {
                roots.push((p.id.clone(), p.path.clone()));
            }
        }
        for (id, path) in &roots {
            if self.files.contains_key(id) {
                continue;
            }
            let mut pf = ProjectFiles::new(path.clone());
            if let Some(saved) = self.cfg.ui.open_tabs.get(id) {
                for (path, version) in pf.restore_tabs(saved) {
                    let _ = self.files_worker.tx.send(FilesCmd::Load { path, version });
                }
            }
            self.files.insert(id.clone(), pf);
        }
        let mut paths: Vec<PathBuf> = roots.into_iter().map(|(_, p)| p).collect();
        paths.sort();
        if paths != self.watching {
            let now = Instant::now();
            for pf in self.files.values_mut() {
                let was = self.watching.contains(&pf.tree.root);
                let is = paths.contains(&pf.tree.root);
                if was && !is {
                    pf.unwatched();
                } else if is && !was {
                    pf.watched(now);
                }
            }
            let _ = self.files_worker.tx.send(FilesCmd::Watch(paths.clone()));
            self.watching = paths;
        }
        if self.cfg.ui.right_open
            && let Some(id) = self.cfg.ui.active_project.clone()
            && let Some(pf) = self.files.get_mut(&id)
            && pf.tree.start_root()
        {
            let _ = self
                .files_worker
                .tx
                .send(FilesCmd::List(pf.tree.root.clone()));
        }
    }

    fn poll_picker(&mut self) {
        if let Some(path) = self.picker.poll()
            && let Some(add) = &mut self.add
        {
            add.set_folder(path.display().to_string());
        }
    }

    /// Send the Folder field to the worker once typing pauses.
    fn tick_detect(&mut self, ctx: &egui::Context) {
        let Some(add) = &mut self.add else { return };
        let Some(at) = add.edited_at else { return };
        let due = at + DETECT_DELAY;
        let now = Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        add.edited_at = None;
        if add.sent.as_deref() != Some(add.folder.as_str()) {
            add.sent = Some(add.folder.clone());
            let _ = self.worker.tx.send(Cmd::Detect(add.folder.clone()));
        }
    }

    /// Check quiet terminals for a choice Claude is waiting on. Flash the taskbar when a
    /// session you aren't looking at starts waiting.
    fn tick_needs_you(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let shown = self.shown_session().map(str::to_owned);
        let mut alert = false;
        for live in &mut self.live {
            if !live.running() || live.stopping() {
                live.watch.waiting = false;
                continue;
            }
            let term = &live.term;
            let tick = live
                .watch
                .tick(now, term.last_output(), || term.screen_text());
            if let Some(wait) = tick.again_in {
                ctx.request_repaint_after(wait);
            }
            let in_view = focused && shown.as_deref() == Some(live.id());
            alert |= tick.started && !in_view;
        }
        if alert {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        let waiting = self.total_needs_you();
        if waiting != self.titled_waiting {
            self.titled_waiting = waiting;
            let title = match waiting {
                0 => "Blaze".to_owned(),
                n => format!("Blaze · {n} needs you"),
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    fn tick_stoppers(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for live in &mut self.live {
            let running = live.term.is_running();
            let Some(stopper) = &mut live.stopper else {
                continue;
            };
            match stopper.poll(now, running) {
                StopAction::SendCtrlC => live.term.write(&b"\x03"[..]),
                StopAction::Kill => live.term.shutdown(),
                StopAction::Nothing => {}
            }
            if let Some(wait) = stopper.wake_in(now) {
                ctx.request_repaint_after(wait);
            }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::SelectProject(id) => {
                if self.cfg.ui.active_project.as_deref() != Some(id.as_str()) {
                    self.search.clear();
                }
                self.cfg.ui.active_project = Some(id);
                self.cfg_dirty = true;
                self.focus_terminal = true;
            }
            Action::OpenAddProject => {
                self.add = Some(AddProject::new());
                let _ = self.worker.tx.send(Cmd::WatchHistory(true));
            }
            Action::CloseAddProject => {
                self.add = None;
                let _ = self.worker.tx.send(Cmd::WatchHistory(false));
            }
            Action::PickFolder => {
                let start = self.add.as_ref().and_then(|a| {
                    let base = self.home.clone().unwrap_or_default();
                    project_info::expand_input(&a.folder, self.home.as_deref(), &base)
                });
                self.picker.open(ctx, start.or_else(|| self.home.clone()));
            }
            Action::AddProject {
                path,
                name,
                start_session,
            } => self.add_project(ctx, path, name, start_session),
            Action::StartRename(id) => {
                if let Some(p) = self.cfg.project(&id) {
                    self.renaming = Some((id, p.name.clone()));
                }
            }
            Action::FinishRename { id, name } => {
                let name = name.trim();
                if let Some(p) = self.cfg.projects.iter_mut().find(|p| p.id == id)
                    && !name.is_empty()
                {
                    p.name = name.to_owned();
                    self.cfg_dirty = true;
                }
                self.renaming = None;
            }
            Action::CancelRename => self.renaming = None,
            Action::RevealProject(id) => {
                if let Some(p) = self.cfg.project(&id) {
                    reveal(&p.path);
                }
            }
            Action::RemoveProject(id) => self.remove_project(&id),
            Action::SelectSession(session) => {
                let Some(project) = self.cfg.ui.active_project.clone() else {
                    return;
                };
                self.select_session(&project, &session);
                if self.live_index(&session).is_some() {
                    self.focus_terminal = true;
                } else {
                    self.request_start(ctx, &project, Launch::resume(&session));
                }
            }
            Action::NewSession => {
                if let Some(project) = self.cfg.ui.active_project.clone() {
                    self.request_start(ctx, &project, Launch::new_session());
                }
            }
            Action::Resume(session) => {
                let Some(project) = self.cfg.ui.active_project.clone() else {
                    return;
                };
                let running = self
                    .live_index(&session)
                    .is_some_and(|i| self.live[i].running());
                if running {
                    self.select_session(&project, &session);
                    self.focus_terminal = true;
                } else {
                    self.request_start(ctx, &project, Launch::resume(&session));
                }
            }
            Action::Fork(session) => {
                if let Some(project) = self.cfg.ui.active_project.clone() {
                    self.request_start(ctx, &project, Launch::fork(&session));
                }
            }
            Action::StartOn(engine) => self.answer_start(ctx, engine),
            Action::CancelStart => self.start_prompt = None,
            Action::OpenLocalModel => {
                self.local_form = Some(LocalModelForm::new(&self.cfg.local_model));
            }
            Action::CloseLocalModel => self.local_form = None,
            Action::FindLocalModels => self.find_local_models(ctx),
            Action::SaveLocalModel => self.save_local_model(),
            Action::TurnOffLocalModel => {
                self.cfg.local_model.model.clear();
                self.cfg_dirty = true;
                self.local_form = None;
            }
            Action::Stop(session) => {
                if let Some(i) = self.live_index(&session)
                    && self.live[i].stopper.is_none()
                {
                    self.live[i].stopper = Some(Stopper::new(Instant::now()));
                    ctx.request_repaint();
                }
            }
            Action::CopyId(session) => ctx.copy_text(session),
            Action::DismissNotice => self.notice = None,
            Action::CycleTheme => {
                let choice = self.cfg.ui.theme.next();
                self.cfg.ui.theme = choice;
                ctx.set_theme(choice.preference());
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(choice.title_bar()));
                self.cfg_dirty = true;
            }
            Action::ToggleDir(dir) => {
                if let Some(pf) = self.active_files()
                    && let Some(dir) = pf.tree.toggle(&dir)
                {
                    let _ = self.files_worker.tx.send(FilesCmd::List(dir));
                }
            }
            Action::OpenFile(path) => self.open_file_at(path, None),
            Action::OpenFileAt(path, line) => self.open_file_at(path, line),
            Action::OpenWeb(url) => {
                if let Some(mut command) = browser_command(&url)
                    && let Err(e) = command.spawn()
                {
                    log::warn!("couldn't open a web link: {e}");
                }
            }
            Action::WantFileIndex(id) => self.request_file_index(&id),
            Action::CopyText(text) => ctx.copy_text(text),
            Action::CloseQuickOpen => {
                self.quick_open = None;
                self.focus_terminal = true;
            }
            Action::SetMode(mode) => {
                if self.cfg.set_mode(mode) {
                    self.cfg_dirty = true;
                }
                self.quick_open = None;
                self.focus_terminal = true;
            }
            Action::SelectServer(id) => {
                self.select_server(&id);
                if self.ssh_index(&id).is_none() {
                    self.connect(ctx, &id);
                }
            }
            Action::ConnectServer(id) => {
                self.select_server(&id);
                if !self.ssh_running(&id) {
                    self.connect(ctx, &id);
                }
            }
            Action::DisconnectServer(id) => {
                if let Some(i) = self.ssh_index(&id) {
                    self.ssh[i].term.shutdown();
                }
            }
            Action::OpenServerForm(id) => {
                self.server_form = match id {
                    None => Some(ServerForm::new()),
                    Some(id) => self
                        .cfg
                        .server(&id)
                        .map(|s| ServerForm::edit(s, secret::exists(&secret::target(&s.id)))),
                };
            }
            Action::SaveServer => self.save_server(),
            Action::CloseServerForm => {
                self.server_form = None;
                self.focus_terminal = true;
            }
            Action::RemoveServer(id) => self.remove_server(&id),
            Action::OpenSnippetForm(id) => {
                self.snippet_form = match id {
                    None => Some(SnippetForm::new(None)),
                    Some(id) => self.cfg.snippet(&id).map(SnippetForm::edit),
                };
            }
            Action::SaveSnippet => self.save_snippet(),
            Action::CloseSnippetForm => {
                self.snippet_form = None;
                self.focus_terminal = true;
            }
            Action::RemoveSnippet(id) => {
                self.cfg.remove_snippet(&id);
                self.cfg_dirty = true;
            }
            Action::RunSnippet(id) => self.run_snippet(&id),
            Action::KeepWorking => {
                self.close_prompt = false;
                self.focus_terminal = true;
            }
            Action::Git(action) => self.git_action(ctx, action),
            Action::Ports(action) => self.ports_action(ctx, action),
            Action::ConfirmExit => {
                self.close_prompt = false;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    // ----- SSH mode -----

    fn select_server(&mut self, id: &str) {
        if self.cfg.server(id).is_some() && self.cfg.ui.active_server.as_deref() != Some(id) {
            self.cfg.ui.active_server = Some(id.to_owned());
            self.cfg_dirty = true;
        }
        self.focus_terminal = true;
    }

    /// Start ssh for a server, replacing its ended session if there is one.
    fn connect(&mut self, ctx: &egui::Context, server_id: &str) {
        let Some(server) = self.cfg.server(server_id).cloned() else {
            return;
        };
        // With a saved password, ssh asks Blaze (once per connection) instead of the
        // terminal. If that can't be set up, ssh simply asks in the terminal.
        let mut token = None;
        let mut helper = None;
        if secret::exists(&secret::target(&server.id)) {
            match (Token::create(), std::env::current_exe()) {
                (Ok(t), Ok(exe)) => {
                    helper = Some(Helper {
                        exe,
                        server_id: server.id.clone(),
                        token: t.name().to_owned(),
                    });
                    token = Some(t);
                }
                (Err(e), _) | (_, Err(e)) => {
                    log::warn!("ssh will ask for the password in the terminal: {e}");
                }
            }
        }
        let options = ssh_options(ssh_program(), &server, helper.as_ref());
        match Terminal::spawn(ctx, options) {
            Ok(term) => {
                self.ssh.retain(|s| s.server != server.id);
                self.ssh.push(SshLive {
                    server: server.id.clone(),
                    term,
                    _token: token,
                });
                self.focus_terminal = true;
            }
            Err(e) => self.notice = Some(format!("Couldn't start ssh: {e}")),
        }
    }

    fn save_server(&mut self) {
        let Some(form) = self.server_form.as_mut() else {
            return;
        };
        let fields = match form.check() {
            Ok(fields) => fields,
            Err(message) => {
                form.error = Some(message);
                return;
            }
        };
        let Some(form) = self.server_form.take() else {
            return;
        };
        let (name, user) = (fields.name.clone(), fields.user.clone());
        let id = match form.editing {
            Some(id) if self.cfg.server(&id).is_some() => {
                self.cfg.update_server(&id, fields);
                id
            }
            _ => {
                let id = self.cfg.add_server(fields);
                self.cfg.ui.active_server = Some(id.clone());
                id
            }
        };
        self.cfg_dirty = true;
        let target = secret::target(&id);
        if !form.password.is_empty() {
            if let Err(e) = secret::save(&target, &user, &form.password) {
                self.notice = Some(format!(
                    "Saved {name}, but couldn't save its password in Windows Credential Manager: {e}"
                ));
            }
        } else if form.clear_saved
            && let Err(e) = secret::delete(&target)
        {
            self.notice = Some(format!("Couldn't remove the saved password: {e}"));
        }
        self.focus_terminal = true;
    }

    fn remove_server(&mut self, id: &str) {
        // The menu offers Remove only when disconnected; never end a live session here.
        if self.ssh_running(id) {
            return;
        }
        if let Some(i) = self.ssh_index(id) {
            let mut live = self.ssh.remove(i);
            live.term.shutdown();
        }
        if let Err(e) = secret::delete(&secret::target(id)) {
            self.notice = Some(format!("Couldn't remove the saved password: {e}"));
        }
        self.cfg.remove_server(id);
        self.cfg_dirty = true;
        if self.server_form.as_ref().and_then(|f| f.editing.as_deref()) == Some(id) {
            self.server_form = None;
        }
        if self
            .snippet_form
            .as_ref()
            .is_some_and(|f| f.server.as_deref() == Some(id))
        {
            self.snippet_form = None;
        }
    }

    fn save_snippet(&mut self) {
        let Some(form) = self.snippet_form.as_mut() else {
            return;
        };
        let fields = match form.check() {
            Ok(fields) => fields,
            Err(message) => {
                form.error = Some(message);
                return;
            }
        };
        match self.snippet_form.take().and_then(|f| f.editing) {
            Some(id) if self.cfg.snippet(&id).is_some() => self.cfg.update_snippet(&id, fields),
            _ => {
                self.cfg.add_snippet(fields);
            }
        }
        self.cfg_dirty = true;
        self.focus_terminal = true;
    }

    /// Type a snippet into the shown server's session, if it is connected and the snippet
    /// is for every server or for this one.
    fn run_snippet(&mut self, id: &str) {
        let Some(server) = self.cfg.ui.active_server.clone() else {
            return;
        };
        let Some(snippet) = self.cfg.snippet(id) else {
            return;
        };
        if snippet.server.as_deref().is_some_and(|s| s != server) {
            return;
        }
        let bytes = run_bytes(&snippet.command);
        if let Some(i) = self.ssh_index(&server)
            && self.ssh[i].running()
        {
            self.ssh[i].term.write(bytes);
            self.focus_terminal = true;
        }
    }

    /// Keep the active project's open tabs in the config.
    fn remember_tabs(&mut self) {
        let Some(id) = self.cfg.ui.active_project.clone() else {
            return;
        };
        let Some(pf) = self.files.get_mut(&id) else {
            return;
        };
        let tabs = pf.saved_tabs();
        let saved = self.cfg.ui.open_tabs.get(&id);
        if saved == Some(&tabs) || (saved.is_none() && tabs.is_empty()) {
            return;
        }
        if tabs.is_empty() {
            self.cfg.ui.open_tabs.remove(&id);
        } else {
            self.cfg.ui.open_tabs.insert(id, tabs);
        }
        self.cfg_dirty = true;
    }

    // ----- Keyboard shortcuts -----

    /// Closing the window with sessions running asks first ("Close Blaze?").
    fn hold_close(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        let running = self.total_running() + self.ssh_connected_count();
        if ui::close_prompt::hold_close(requested, self.allow_close, running) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.close_prompt {
                self.close_prompt = true;
                self.focus_keep_working = true;
                self.quick_open = None;
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.add.is_some()
            || self.modal_open()
            || self.renaming.is_some()
            || self.server_form.is_some()
            || self.snippet_form.is_some()
        {
            return;
        }
        for shortcut in shortcuts::take(ctx, self.terminal_has_keys(ctx)) {
            // SSH mode shows no projects, Claude sessions or code tabs: only the right
            // panel's toggle applies there.
            if self.cfg.ui.mode == Mode::Ssh {
                if shortcut == Shortcut::ToggleFiles {
                    self.cfg.ui.right_open = !self.cfg.ui.right_open;
                    self.cfg_dirty = true;
                }
                continue;
            }
            if shortcut != Shortcut::QuickOpen {
                self.quick_open = None;
            }
            match shortcut {
                Shortcut::NewSession => self.apply(ctx, Action::NewSession),
                Shortcut::QuickOpen => self.toggle_quick_open(),
                Shortcut::ToggleFiles => {
                    self.cfg.ui.right_open = !self.cfg.ui.right_open;
                    self.cfg_dirty = true;
                }
                Shortcut::CloseTab => {
                    // Not a tab you can't see.
                    if self.cfg.ui.right_open
                        && let Some(pf) = self.active_files()
                    {
                        pf.close_active_tab();
                    }
                }
                Shortcut::Project(i) => {
                    if let Some(id) = self.cfg.projects.get(i).map(|p| p.id.clone()) {
                        self.apply(ctx, Action::SelectProject(id));
                    }
                }
                Shortcut::PrevRunning => self.step_running(false),
                Shortcut::NextRunning => self.step_running(true),
            }
        }
    }

    /// The terminal on screen has the keyboard.
    fn terminal_has_keys(&self, ctx: &egui::Context) -> bool {
        let term = if self.cfg.ui.mode == Mode::Ssh {
            let Some(i) = self.active_server().and_then(|s| self.ssh_index(&s.id)) else {
                return false;
            };
            &self.ssh[i].term
        } else {
            let Some(i) = self.shown_session().and_then(|id| self.live_index(id)) else {
                return false;
            };
            &self.live[i].term
        };
        ctx.memory(|m| m.has_focus(TerminalView::id(term)))
    }

    fn toggle_quick_open(&mut self) {
        if self.quick_open.take().is_some() {
            self.focus_terminal = true;
            return;
        }
        let Some(project) = self.active_project() else {
            return;
        };
        let id = project.id.clone();
        if !self.files.contains_key(&id) {
            return;
        }
        self.request_file_index(&id);
        self.quick_open = Some(QuickOpen::new(id));
    }

    /// Ask the files worker for project `id`'s file list, if it is missing or out of date.
    fn request_file_index(&mut self, id: &str) {
        if let Some(pf) = self.files.get_mut(id)
            && pf.wants_index()
        {
            let _ = self
                .files_worker
                .tx
                .send(FilesCmd::ListAll(pf.tree.root.clone()));
        }
    }

    /// Show `path` in a tab of the active project (opening the right panel), and scroll to
    /// `line` once its text is shown.
    fn open_file_at(&mut self, path: PathBuf, line: Option<u32>) {
        if !self.cfg.ui.right_open {
            self.cfg.ui.right_open = true;
            self.cfg_dirty = true;
        }
        if let Some(pf) = self.active_files()
            && let Some(version) = pf.open_file_at(path.clone(), line)
        {
            let _ = self.files_worker.tx.send(FilesCmd::Load { path, version });
        }
    }

    /// Show the next (or previous) running session, across all projects in sidebar order.
    fn step_running(&mut self, forward: bool) {
        let mut order: Vec<(String, String)> = Vec::new();
        for project in &self.cfg.projects {
            let mut here: Vec<&Live> = self
                .live
                .iter()
                .filter(|l| l.project == project.id && l.running())
                .collect();
            here.sort_by_key(|l| std::cmp::Reverse(l.started));
            order.extend(here.iter().map(|l| (project.id.clone(), l.id().to_owned())));
        }
        let shown = self.shown_session();
        let current = order.iter().position(|(_, s)| Some(s.as_str()) == shown);
        let Some(next) = shortcuts::cycle(order.len(), current, forward) else {
            return;
        };
        let (project, session) = order.swap_remove(next);
        if self.cfg.ui.active_project.as_deref() != Some(project.as_str()) {
            self.search.clear();
            self.cfg.ui.active_project = Some(project.clone());
        }
        self.select_session(&project, &session);
        self.focus_terminal = true;
    }

    fn active_files(&mut self) -> Option<&mut ProjectFiles> {
        let id = self.cfg.ui.active_project.as_deref()?;
        self.files.get_mut(id)
    }

    fn select_session(&mut self, project: &str, session: &str) {
        self.cfg
            .ui
            .active_session
            .insert(project.to_owned(), session.to_owned());
        self.cfg_dirty = true;
    }

    /// Start a session, or first ask where it should run. Nothing that could run in two
    /// places is started without the answer, and neither is a resume or fork of a session
    /// that last ran on a local model (see [`engine::must_ask`]).
    fn request_start(&mut self, ctx: &egui::Context, project_id: &str, launch: Launch) {
        let source = launch.source.as_deref();
        let meta = source.and_then(|id| self.meta(project_id, id));
        let mut last = engine::last_run(meta.and_then(|m| m.model.as_deref()));
        // A session Blaze started on a local model may have no reply in its file yet.
        if last == LastRun::Unknown
            && let Some(i) = source.and_then(|id| self.live_index(id))
            && let Some(target) = &self.live[i].local
        {
            last = LastRun::Other(target.model.clone());
        }
        let local_ready = self.cfg.local_model.target().is_some();
        if !engine::must_ask(launch.mode, local_ready, &last) {
            self.start(ctx, project_id, launch, None);
            return;
        }
        if let Err(e) = &self.claude {
            self.notice = Some(e.clone());
            return;
        }
        let title = meta.map(|m| m.title.clone());
        self.start_prompt = Some(StartPrompt {
            project: project_id.to_owned(),
            launch,
            title,
            last,
        });
    }

    /// "Where should this session run?" was answered: start it there.
    fn answer_start(&mut self, ctx: &egui::Context, engine: Engine) {
        let Some(prompt) = self.start_prompt.take() else {
            return;
        };
        let local = match engine {
            Engine::Claude => None,
            Engine::Local => match self.cfg.local_model.target() {
                Some(target) => Some(target),
                None => {
                    // No local model is set up: keep the question and open the dialog.
                    self.start_prompt = Some(prompt);
                    self.local_form = Some(LocalModelForm::new(&self.cfg.local_model));
                    return;
                }
            },
        };
        self.start(ctx, &prompt.project, prompt.launch, local);
    }

    fn find_local_models(&mut self, ctx: &egui::Context) {
        let Some(form) = self.local_form.as_mut() else {
            return;
        };
        match engine::clean_url(&form.url) {
            Ok(url) => {
                form.error = None;
                form.found = None;
                form.asking = Some(url.clone());
                self.lister.ask(ctx, url);
            }
            Err(e) => form.error = Some(e),
        }
    }

    /// Take the server's list of models, if the dialog still waits for it.
    fn poll_lister(&mut self) {
        let Some((url, answer)) = self.lister.poll() else {
            return;
        };
        let Some(form) = self.local_form.as_mut() else {
            return;
        };
        if form.asking.as_deref() != Some(url.as_str()) {
            return;
        }
        form.asking = None;
        // A server with one model: fill it in, unless a name is typed already.
        if let Ok(models) = &answer {
            match models.as_slice() {
                [only] if form.model.trim().is_empty() => form.pick(only),
                _ => {
                    // The model typed is on the server: take its context size if none is typed.
                    let typed = form.model.trim();
                    if form.context.trim().is_empty()
                        && let Some(size) = models
                            .iter()
                            .find(|m| m.name == typed)
                            .and_then(|m| m.context)
                    {
                        form.context = size.to_string();
                    }
                }
            }
        }
        form.found = Some(answer);
    }

    fn save_local_model(&mut self) {
        let Some(form) = self.local_form.as_mut() else {
            return;
        };
        match form.check() {
            Ok(local) => {
                self.cfg.local_model = local;
                self.cfg_dirty = true;
                self.local_form = None;
            }
            Err(e) => form.error = Some(e),
        }
    }

    /// Start `claude` for a session in a new terminal and show it: on the local model
    /// `local`, or on Claude when there is none.
    fn start(
        &mut self,
        ctx: &egui::Context,
        project_id: &str,
        launch: Launch,
        local: Option<LocalTarget>,
    ) {
        let claude = match &self.claude {
            Ok(path) => path.clone(),
            Err(e) => {
                self.notice = Some(e.clone());
                return;
            }
        };
        let Some(cwd) = self.cfg.project(project_id).map(|p| p.path.clone()) else {
            return;
        };
        let title_of = |id: &str| self.meta(project_id, id).map(|m| m.title.clone());
        let title = match launch.mode {
            LaunchMode::New => "New session".to_owned(),
            LaunchMode::Resume => {
                title_of(&launch.id).unwrap_or_else(|| "Resumed session".to_owned())
            }
            LaunchMode::Fork => {
                let source = launch.source.as_deref().and_then(title_of);
                format!("Fork of {}", source.as_deref().unwrap_or("session"))
            }
        };
        let mut args = launch.args();
        let mut env = HashMap::new();
        if let Some(target) = &local {
            args.extend(target.args());
            env = target.env();
        }
        let options = TerminalOptions {
            program: Some(claude.to_string_lossy().into_owned()),
            args,
            cwd: Some(cwd.clone()),
            env,
            ..Default::default()
        };
        match Terminal::spawn(ctx, options) {
            Ok(term) => {
                let id = launch.id.clone();
                // Resuming a session whose terminal has ended replaces that terminal.
                self.live.retain(|l| l.id() != id);
                self.live.push(Live {
                    project: project_id.to_owned(),
                    launch,
                    words: local.as_ref().map(crate::local_words::rewording),
                    local,
                    title,
                    started: SystemTime::now(),
                    term,
                    stopper: None,
                    watch: status::Watch::default(),
                });
                self.select_session(project_id, &id);
                self.focus_terminal = true;
                self.notice = None;
            }
            Err(e) => {
                self.notice = Some(format!("Couldn't start claude in {}: {e}", cwd.display()))
            }
        }
    }

    fn add_project(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        name: String,
        start_session: bool,
    ) {
        let id = match self.cfg.find_by_path(&path) {
            Some(existing) => existing.id.clone(),
            None => {
                let name = if name.trim().is_empty() {
                    project_info::folder_name(&path)
                } else {
                    name.trim().to_owned()
                };
                self.cfg.add_project(name, path)
            }
        };
        self.cfg.ui.active_project = Some(id.clone());
        self.cfg_dirty = true;
        self.search.clear();
        self.add = None;
        let _ = self.worker.tx.send(Cmd::WatchHistory(false));
        self.track();
        if start_session {
            self.request_start(ctx, &id, Launch::new_session());
        }
    }

    fn remove_project(&mut self, id: &str) {
        if self.running_in(id) > 0 {
            return; // the menu item is disabled too
        }
        self.live.retain(|l| l.project != id);
        self.sessions.remove(id);
        self.files.remove(id);
        self.cfg.remove_project(id);
        if self.cfg.ui.active_project.is_none() {
            self.cfg.ui.active_project = self.cfg.projects.first().map(|p| p.id.clone());
        }
        self.cfg_dirty = true;
        self.track();
    }

    /// Tell the worker which folders to keep listed.
    fn track(&self) {
        let paths = self.cfg.projects.iter().map(|p| p.path.clone()).collect();
        let _ = self.worker.tx.send(Cmd::Track(paths));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events();
        self.drain_file_events();
        self.drain_git_events();
        self.drain_port_events();
        self.drain_preview_events();
        self.prepare_files();
        self.tick_git(&ctx);
        self.tick_ports(&ctx);
        self.poll_picker();
        self.poll_lister();
        self.tick_detect(&ctx);
        self.tick_stoppers(&ctx);
        self.tick_needs_you(&ctx);
        self.hold_close(&ctx);
        self.handle_shortcuts(&ctx);
        theme::set_local_look(&ctx, self.shown_runs_local());
        let (system, focused) = (ctx.system_theme(), ctx.input(|i| i.focused));
        if let Some(theme) = self.title_bar.update(self.cfg.ui.theme, system, focused) {
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(theme));
        }

        let mut actions = Vec::new();
        ui::sidebar::show(self, ui, &mut actions);
        let wants = ui::files_panel::show(self, ui, &mut actions);
        self.preview.want(wants);
        if self.cfg.ui.mode == Mode::Ssh {
            ui::ssh_view::show(self, ui, &mut actions);
        } else {
            ui::session_view::show(self, ui, &mut actions);
        }
        ui::server_form::show(self, &ctx, &mut actions);
        ui::snippet_form::show(self, &ctx, &mut actions);
        ui::close_prompt::show(self, &ctx, &mut actions);
        if !self.close_prompt {
            // The dialog is opened from the question too, and then shows in its place.
            if self.local_form.is_some() {
                ui::local_model_form::show(self, &ctx, &mut actions);
            } else if self.start_prompt.is_some() {
                ui::start_prompt::show(self, &ctx, &mut actions);
            }
        }
        if !self.close_prompt
            && let Some(id) = self.cfg.ui.active_project.clone()
            && let Some(confirm) = self
                .files
                .get_mut(&id)
                .and_then(|pf| pf.git.confirm.as_mut())
            && let Some(go) = ui::confirm::show(&ctx, confirm)
        {
            let answer = if go {
                GitAction::Confirmed
            } else {
                GitAction::Cancelled
            };
            actions.push(Action::Git(answer));
        } else if !self.close_prompt
            && let Some(question) = self.ports.confirm.as_mut()
            && let Some(go) = ui::confirm::show_question(
                &ctx,
                &question.title,
                &question.text,
                &question.risky,
                &mut question.focus_cancel,
            )
        {
            let answer = if go {
                PortsAction::Confirmed
            } else {
                PortsAction::Cancelled
            };
            actions.push(Action::Ports(answer));
        }
        if self.add.is_some() {
            ui::add_project::show(self, &ctx, &mut actions);
        }
        if self.quick_open.is_some() {
            ui::quick_open::show(self, &ctx, &mut actions);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
        self.remember_tabs();

        if self.cfg_dirty {
            self.writer.save(&self.cfg);
            self.cfg_dirty = false;
        }
        // Keep "2m ago" labels fresh without busy repainting.
        ctx.request_repaint_after(Duration::from_secs(30));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.writer.save(&self.cfg);
        self.writer.finish();
        self.preview.end_helper();
        for live in &mut self.live {
            live.term.shutdown();
        }
        for live in &mut self.ssh {
            live.term.shutdown();
        }
        // The sessions end with their terminals. Anything else they started (a browser
        // opened for a login) should stay open after a normal exit.
        blaze_term::keep_other_programs_on_exit();
    }
}

/// Open a folder in Explorer / Finder / the file manager.
fn reveal(path: &Path) {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    let mut command = std::process::Command::new(program);
    command.arg(path);
    detach(&mut command);
    if let Err(e) = command.spawn() {
        log::warn!("couldn't open {}: {e}", path.display());
    }
}

/// The command that opens `url` in the default browser. Only `http://` and `https://`
/// addresses: terminal text must never start anything else.
fn browser_command(url: &str) -> Option<std::process::Command> {
    let web = ["http://", "https://"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
            && url.len() > scheme.len()
    });
    // Links a program marks (OSC 8) can hold any text. Nothing that would need quoting on a
    // command line goes to the shell's handler; addresses found in text never have these.
    let needs_quoting =
        |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '`');
    if !web || url.chars().any(needs_quoting) {
        return None;
    }
    // Windows: hand the address to the shell's handler directly; no command line parsing,
    // so `&` and the like stay part of the address.
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url);
    detach(&mut command);
    Some(command)
}

/// Let a program Blaze starts outlive Blaze (see `blaze_term::end_children_with_this_process`).
fn detach(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        command.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn only_web_addresses_get_a_browser_command() {
        let url = "https://x.org/a?b=1&c=2";
        let command = browser_command(url).expect("a web address opens");
        assert_eq!(command.get_args().last(), Some(OsStr::new(url)));
        #[cfg(windows)]
        assert_eq!(command.get_program(), "rundll32.exe");
        assert!(browser_command("HTTP://X.ORG").is_some());
        for refused in [
            "file:///C:/x",
            "ms-settings:",
            "javascript:x",
            "httpx://a",
            "",
        ] {
            assert!(browser_command(refused).is_none(), "{refused}");
        }
    }

    /// A program can mark any text as a link (OSC 8). Addresses that would need quoting on
    /// a command line are refused rather than handed to the shell's handler.
    #[test]
    fn web_addresses_with_spaces_or_quotes_get_no_command() {
        for refused in [
            "https://x.org/a b",
            "https://x.org/\"a",
            "https://x.org/<a>",
            "https://x.org/`a`",
            "https://x.org/a\tb",
            "https://x.org/a\u{7}",
        ] {
            assert!(browser_command(refused).is_none(), "{refused:?}");
        }
        assert!(browser_command("https://x.org/it's").is_some());
    }
}
