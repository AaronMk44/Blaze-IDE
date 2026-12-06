//! App state, the per-frame loop, and the actions the panels ask for.
//!
//! Panels only read state and push [`Action`]s; the actions are applied after drawing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::{HistoryFolder, SessionMeta};
use blaze_term::{TermFont, Terminal, TerminalOptions};

use crate::config::{self, Config, Project};
use crate::launch::{Launch, LaunchMode, find_claude};
use crate::project_info;
use crate::stopper::{StopAction, Stopper};
use crate::workers::config_writer::ConfigWriter;
use crate::workers::folder_picker::FolderPicker;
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
}

/// A `claude` process Blaze started, running or ended.
pub struct Live {
    pub project: String,
    pub launch: Launch,
    /// Shown until the session file has a title.
    pub title: String,
    pub started: SystemTime,
    pub term: Terminal,
    pub stopper: Option<Stopper>,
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
    DismissNotice,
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
    writer: ConfigWriter,
    worker: SessionWorker,
    picker: FolderPicker,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let font = theme::install_fonts(ctx);
        theme::apply_style(ctx);

        let cfg_path = config::default_path();
        let loaded = match cfg_path.as_deref() {
            Some(path) => config::load(path),
            None => config::Loaded {
                config: Config::default(),
                warning: None,
            },
        };
        let mut cfg = loaded.config;
        if cfg
            .ui
            .active_project
            .as_deref()
            .is_none_or(|id| cfg.project(id).is_none())
        {
            cfg.ui.active_project = cfg.projects.first().map(|p| p.id.clone());
        }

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
            writer: ConfigWriter::spawn(cfg_path),
            worker: sessions::spawn(ctx.clone(), blaze_sessions::default_projects_dir()),
            picker: FolderPicker::default(),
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

    pub fn total_running(&self) -> usize {
        self.live.iter().filter(|l| l.running()).count()
    }

    pub fn last_activity(&self, project_id: &str) -> Option<SystemTime> {
        self.sessions
            .get(project_id)?
            .list
            .first()
            .map(|s| s.last_activity)
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_open()
    }

    // ----- Frame -----

    fn drain_events(&mut self) {
        while let Ok(event) = self.worker.rx.try_recv() {
            match event {
                Event::Sessions {
                    project,
                    sessions,
                    branch,
                } => {
                    if let Some(p) = self.cfg.projects.iter().find(|p| p.path == project) {
                        let entry = ProjectSessions {
                            list: sessions,
                            branch,
                            loaded: true,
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
                    self.start(ctx, &project, Launch::resume(&session));
                }
            }
            Action::NewSession => {
                if let Some(project) = self.cfg.ui.active_project.clone() {
                    self.start(ctx, &project, Launch::new_session());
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
                    self.start(ctx, &project, Launch::resume(&session));
                }
            }
            Action::Fork(session) => {
                if let Some(project) = self.cfg.ui.active_project.clone() {
                    self.start(ctx, &project, Launch::fork(&session));
                }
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
        }
    }

    fn select_session(&mut self, project: &str, session: &str) {
        self.cfg
            .ui
            .active_session
            .insert(project.to_owned(), session.to_owned());
        self.cfg_dirty = true;
    }

    /// Start `claude` for a session in a new terminal and show it.
    fn start(&mut self, ctx: &egui::Context, project_id: &str, launch: Launch) {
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
        let options = TerminalOptions {
            program: Some(claude.to_string_lossy().into_owned()),
            args: launch.args(),
            cwd: Some(cwd.clone()),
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
                    title,
                    started: SystemTime::now(),
                    term,
                    stopper: None,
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
            self.start(ctx, &id, Launch::new_session());
        }
    }

    fn remove_project(&mut self, id: &str) {
        if self.running_in(id) > 0 {
            return; // the menu item is disabled too
        }
        self.live.retain(|l| l.project != id);
        self.sessions.remove(id);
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
        self.poll_picker();
        self.tick_detect(&ctx);
        self.tick_stoppers(&ctx);

        let mut actions = Vec::new();
        ui::sidebar::show(self, ui, &mut actions);
        ui::files_panel::show(self, ui);
        ui::session_view::show(self, ui, &mut actions);
        if self.add.is_some() {
            ui::add_project::show(self, &ctx, &mut actions);
        }
        for action in actions {
            self.apply(&ctx, action);
        }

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
        for live in &mut self.live {
            live.term.shutdown();
        }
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
    if let Err(e) = std::process::Command::new(program).arg(path).spawn() {
        log::warn!("couldn't open {}: {e}", path.display());
    }
}
