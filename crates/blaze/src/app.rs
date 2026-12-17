//! App state, the per-frame loop, and the actions the panels ask for.
//!
//! Panels only read state and push [`Action`]s; the actions are applied after drawing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blaze_sessions::paths::same_path;
use blaze_sessions::{HistoryFolder, SessionMeta, Usage};
use blaze_term::{TermFont, Terminal, TerminalOptions, TerminalView};

use crate::commands::{self, FrontFile, RunningSession, Situation};
use crate::config::{self, Config, Mode, Project, Server, ThemeChoice};
use crate::editor::{Editor, find_editor};
use crate::external;
use crate::files::editing::{After, RECOLOR_PAUSE};
use crate::files::find::FindBar;
use crate::files::project::{Edit, OpenFile, ProjectFiles, Refresh, Tab};
use crate::git::state::Confirm;
use crate::git::state::{GitAction, RepoState};
use crate::git::worktree::Removed;
use crate::git::worktree::{BranchFolder, CantBranch, Counts, folder_of};
use crate::launch::{Launch, LaunchMode, find_claude};
use crate::memory::MemoryMeter;
use crate::message_search::MessageSearch;
use crate::notify::{self, Notifier};
use crate::project_info;
use crate::shells::Tabs;
use crate::shortcuts::{self, FindIn, Shortcut};
use crate::ssh::command::{Helper, ssh_options, ssh_program};
use crate::ssh::form::{ServerForm, SnippetForm};
use crate::ssh::token::Token;
use crate::ssh::{run_bytes, secret};
use crate::status;
use crate::stopper::{StopAction, Stopper};
use crate::ui::branch_dialogs::NewBranch;
use crate::ui::branch_dialogs::{
    BranchAsk, BranchConfirm, FolderMenu, merge_offer, merge_text, remove_button, remove_text,
};
use crate::ui::quick_open::{self, Page, QuickOpen};
use crate::workers::branches::{
    self as branches_worker, BranchWorker, Cmd as BranchCmd, Event as BranchEvent,
};
use crate::workers::config_writer::ConfigWriter;
use crate::workers::files::{
    self as files_worker, Cmd as FilesCmd, Event as FilesEvent, FilesWorker,
};
use crate::workers::folder_picker::FolderPicker;
use crate::workers::git::{self as git_worker, GitWorker};
use crate::workers::preview::{PreviewWorker, Timing, this_program};
use crate::workers::sessions::{self, Cmd, Detected, Detection, Event, FolderInfo, SessionWorker};
use crate::workers::usage::{self as usage_worker, UsageWorker};
use crate::{theme, ui};

/// Wait this long after the last keystroke in the Folder field before checking it.
const DETECT_DELAY: Duration = Duration::from_millis(250);

pub struct ProjectSessions {
    /// Newest first.
    pub list: Vec<SessionMeta>,
    pub branch: Option<String>,
    pub loaded: bool,
    /// The project folder was deleted or moved.
    pub missing: bool,
    /// A new number each time a list arrives.
    pub stamp: u64,
    /// Its branch folders (git worktrees), not counting ones that are projects of their own.
    pub folders: Vec<BranchFolder>,
    /// Whether it can have branch folders, and why not.
    pub can_branch: Result<(), CantBranch>,
}

impl Default for ProjectSessions {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            branch: None,
            loaded: false,
            missing: false,
            stamp: 0,
            folders: Vec::new(),
            can_branch: Err(CantBranch::NotARepo),
        }
    }
}

/// A `claude` process Blaze started, running or ended.
pub struct Live {
    pub project: String,
    /// The folder it runs in: the project folder or one of its branch folders.
    pub folder: PathBuf,
    pub launch: Launch,
    /// Shown until the session file has a title.
    pub title: String,
    pub started: SystemTime,
    pub term: Terminal,
    pub stopper: Option<Stopper>,
    /// Whether it waits on a choice from you (see [`status::needs_you`]).
    pub watch: status::Watch,
    /// It finished its work while you weren't looking: a green check until it is shown.
    pub finished_unseen: bool,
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

#[derive(Clone, Debug, PartialEq)]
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
    /// Files panel: open or close a folder in the tree.
    ToggleDir(PathBuf),
    /// Files panel: show a file in a tab.
    OpenFile(PathBuf),
    /// Terminal link: show a file in a tab and scroll to the line.
    OpenFileAt(PathBuf, Option<u32>),
    /// Terminal link: open a web address in the default browser.
    OpenWeb(String),
    /// Open the active project's Search tab with its box ready to type in.
    FindInFiles,
    /// Ctrl is held over a terminal: get the file list of this files state (a `files_key`)
    /// if it is missing or old, so paths to files can be links.
    WantFileIndex(String),
    CopyText(String),
    /// Show a file or folder in Explorer / Finder, selected.
    RevealItem(PathBuf),
    /// Open a file in the editor, at a line if given.
    OpenInEditor(PathBuf, Option<u32>),
    /// Type this into the Claude session on screen (if it is running), without Enter.
    AddToClaude(String),
    /// Show or hide the terminal panel; the first time, start a shell.
    ToggleShells,
    /// Start another shell in the terminal panel.
    NewShell,
    SelectShell(usize),
    /// End a shell and close its tab.
    CloseShell(usize),
    /// Start a new shell in an ended one's tab.
    RestartShell(usize),
    /// A notification was clicked: bring Blaze up showing this session.
    ShowSession {
        project: String,
        session: String,
    },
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
    /// Open "New session on its own branch" for this project id.
    OpenNewBranch(String),
    CloseNewBranch,
    /// Make the branch and its folder, then start a session there.
    StartBranch {
        project: String,
        branch: String,
    },
    /// A new session in this folder (one of the project's branch folders).
    NewSessionIn {
        project: String,
        folder: PathBuf,
    },
    /// Show the project screen (no session picked); running sessions keep running.
    ShowProjectScreen(String),
    /// Ask before merging the branch of this branch folder into the project folder's.
    AskMerge {
        project: String,
        folder: PathBuf,
    },
    /// Ask before removing this branch folder.
    AskRemove {
        project: String,
        folder: PathBuf,
    },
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
    /// "Close Blaze?": close anyway, ending what runs.
    ConfirmExit,
    /// "Close Blaze?": save every unsaved file, then close once all saves worked.
    SaveAllAndExit,
    /// Show or hide the right panel (files; snippets in SSH mode).
    ToggleFiles,
    /// Close the tab in front of the files panel, while the panel is shown.
    CloseTab,
    /// Open the find bar of the code tab in front.
    FindInTab,
    /// Open the find bar over the scrollback of the Claude session on screen.
    FindInSession,
    /// Show the next (true) or previous running session, across projects.
    StepRunning(bool),
    SetTheme(ThemeChoice),
    /// A row picked in the command palette: close the box, remember it, run its actions.
    RunCommand {
        id: String,
        actions: Vec<Action>,
    },
    /// ✎ Edit: show the file in a tab (at a line if given) and edit it in Blaze.
    EditFile {
        path: PathBuf,
        line: Option<u32>,
    },
    /// Save a file being edited.
    SaveFile(PathBuf),
    /// Save every file with unsaved changes.
    SaveAll,
    /// Stop editing (asks first when there are unsaved changes).
    DoneEditing(PathBuf),
    /// "Don't save": drop the unsaved changes and stop editing, closing the tab if the
    /// question came from closing it.
    DiscardEdits(PathBuf),
    /// "Overwrite": save over a file that changed on disk.
    Overwrite(PathBuf),
    /// From the editor's right-click menu. Done by the editor view itself; the app ignores it.
    EditCommand(PathBuf, EditCommand),
}

/// The editor's own right-click items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

pub struct App {
    pub cfg: Config,
    pub cfg_dirty: bool,
    pub home: Option<PathBuf>,
    pub claude: Result<PathBuf, String>,
    /// For "Open in…" (None: no editor found; the item is greyed).
    pub editor: Option<Editor>,
    pub font: TermFont,
    /// Per project id.
    pub sessions: HashMap<String, ProjectSessions>,
    /// What each session used, by session id (filled in by the usage worker).
    pub usage: HashMap<String, Usage>,
    pub live: Vec<Live>,
    pub search: String,
    /// The search box's search through every message of the active project's sessions.
    pub message_search: MessageSearch,
    pub add: Option<AddProject>,
    pub history: Vec<HistoryFolder>,
    /// Project being renamed, and the text so far.
    pub renaming: Option<(String, String)>,
    /// An error to show above the terminal.
    pub notice: Option<String>,
    /// Give the visible terminal keyboard focus on the next frame.
    pub focus_terminal: bool,
    /// Plain shells in the terminal panel, by project id.
    pub shells: HashMap<String, Tabs<Terminal>>,
    /// Give the terminal panel's shown shell the keyboard on the next frame.
    pub focus_shell: bool,
    /// Each terminal's find bar (Ctrl+Shift+F), by `Terminal::id`.
    pub term_find: HashMap<u64, FindBar>,
    /// The shell (not Claude) had the keyboard last: give it back there after a dialog or
    /// menu closes.
    pub keys_in_shell: bool,
    /// Files panel state, per project id (created when a project is shown or watched).
    pub files: HashMap<String, ProjectFiles>,
    /// The Ctrl+P file finder, when open.
    pub quick_open: Option<QuickOpen>,
    /// The palette's commands run last, newest first (this run only).
    pub recent_commands: Vec<String>,
    /// SSH sessions, at most one per server.
    pub ssh: Vec<SshLive>,
    pub server_form: Option<ServerForm>,
    /// The "New session on its own branch" dialog, while open.
    pub new_branch: Option<NewBranch>,
    /// An open Merge or Remove question.
    pub branch_confirm: Option<BranchConfirm>,
    /// A Merge or Remove asked for (project id, folder), waiting for git to count the folder.
    pending_ask: Option<(String, PathBuf, BranchAsk)>,
    pub snippet_form: Option<SnippetForm>,
    /// "Close Blaze?" is showing.
    pub close_prompt: bool,
    /// Give "Keep working" the keyboard on the next frame.
    pub focus_keep_working: bool,
    /// Exit was clicked: let the next close through.
    allow_close: bool,
    /// "Save all and exit" was clicked: close once every save has worked.
    exit_after_save: bool,
    /// The file in a project not shown whose question was last brought into view.
    brought_question: Option<(String, PathBuf)>,
    /// The editor (its file) that had the keyboard before the palette or "Close Blaze?"
    /// opened: it gets the keyboard back when they close.
    editor_keys: Option<PathBuf>,
    /// Files being edited last frame: an editor that stops leaves nothing in egui's memory.
    editing_paths: HashSet<PathBuf>,
    /// Project folders the files worker watches now.
    watching: Vec<PathBuf>,
    /// The "needs you" count in the window title.
    titled_waiting: usize,
    /// Desktop notifications, and clicks on them.
    notifier: Notifier,
    pub memory: MemoryMeter,
    writer: ConfigWriter,
    worker: SessionWorker,
    usage_worker: UsageWorker,
    /// The project and list (by stamp) the usage worker was last asked to count.
    usage_sent: Option<(String, u64)>,
    /// What git counted in each branch folder (by folder path), for the project screen.
    pub branch_counts: HashMap<PathBuf, Counts>,
    /// The project and list (by stamp) whose branch folders were last counted.
    counts_sent: Option<(String, u64)>,
    /// When the project screen last asked git to count, and whether that answer is still
    /// to come.
    counted_at: Option<Instant>,
    counting: bool,
    /// The last stamp given to a session list.
    stamps: u64,
    files_worker: FilesWorker,
    git_worker: GitWorker,
    branch_worker: BranchWorker,
    /// Runs the helper process that decodes previews.
    preview: PreviewWorker,
    picker: FolderPicker,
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
            editor: find_editor(cfg.editor.as_deref(), &blaze_term::command::find_program),
            cfg,
            cfg_dirty: false,
            home: dirs::home_dir(),
            font,
            sessions: HashMap::new(),
            usage: HashMap::new(),
            live: Vec::new(),
            search: String::new(),
            message_search: MessageSearch::default(),
            add: None,
            history: Vec::new(),
            renaming: None,
            notice: loaded.warning,
            focus_terminal: false,
            shells: HashMap::new(),
            focus_shell: false,
            term_find: HashMap::new(),
            keys_in_shell: false,
            files: HashMap::new(),
            quick_open: None,
            recent_commands: Vec::new(),
            ssh: Vec::new(),
            server_form: None,
            new_branch: None,
            branch_confirm: None,
            pending_ask: None,
            snippet_form: None,
            close_prompt: false,
            focus_keep_working: false,
            allow_close: false,
            exit_after_save: false,
            brought_question: None,
            editor_keys: None,
            editing_paths: HashSet::new(),
            watching: Vec::new(),
            titled_waiting: 0,
            notifier: Notifier::new(ctx.clone()),
            memory: MemoryMeter::spawn(ctx.clone(), preview.helper_pid()),
            writer: ConfigWriter::spawn(cfg_path),
            worker: sessions::spawn(ctx.clone(), blaze_sessions::default_projects_dir()),
            usage_worker: usage_worker::spawn(ctx.clone()),
            usage_sent: None,
            branch_counts: HashMap::new(),
            counts_sent: None,
            counted_at: None,
            counting: false,
            stamps: 0,
            files_worker: files_worker::spawn(ctx.clone()),
            git_worker: git_worker::spawn(ctx.clone()),
            branch_worker: branches_worker::spawn(ctx.clone()),
            preview,
            picker: FolderPicker::default(),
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

    /// A session's title, as the session list shows it.
    pub fn session_title(&self, project_id: &str, session_id: &str) -> String {
        self.meta(project_id, session_id)
            .map(|m| m.title.clone())
            .or_else(|| {
                self.live_index(session_id)
                    .map(|i| self.live[i].title.clone())
            })
            .unwrap_or_default()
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

    /// The folder a session works in (see [`folder_of`]).
    pub fn session_folder(&self, project_id: &str, session_id: &str) -> PathBuf {
        let project = self
            .cfg
            .project(project_id)
            .map(|p| p.path.clone())
            .unwrap_or_default();
        let folders = self
            .sessions
            .get(project_id)
            .map(|s| s.folders.as_slice())
            .unwrap_or(&[]);
        let started_in = self
            .live_index(session_id)
            .map(|i| self.live[i].folder.as_path());
        let recorded = self.meta(project_id, session_id).map(|m| m.cwd.as_path());
        folder_of(&project, folders, started_in, recorded)
    }

    /// The folder the files panel and new terminals work on: the shown session's folder, or
    /// the project folder.
    pub fn shown_folder(&self) -> Option<PathBuf> {
        let project = self.active_project()?;
        Some(match self.selected_session(&project.id) {
            Some(session) => self.session_folder(&project.id, session),
            None => project.path.clone(),
        })
    }

    /// The branch of `folder` when it is one of the project's branch folders.
    pub fn folder_branch(&self, project_id: &str, folder: &Path) -> Option<String> {
        self.sessions
            .get(project_id)?
            .folders
            .iter()
            .find(|f| same_path(&f.path, folder))
            .map(|f| f.label().to_owned())
    }

    /// Claude sessions and terminals running in `folder`.
    pub fn running_in_folder(&self, folder: &Path) -> usize {
        let claude = self
            .live
            .iter()
            .filter(|l| l.running() && same_path(&l.folder, folder))
            .count();
        let terminals: usize = (self.shells.values())
            .map(|tabs| tabs.count_in(folder, |term| term.is_running()))
            .sum();
        claude + terminals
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

    /// What the command palette needs to know about the screen.
    pub fn situation(&mut self) -> Situation {
        let project = self.active_project().map(|p| p.id.clone());
        let can_branch = project.as_deref().is_some_and(|p| {
            self.cfg.ui.mode == Mode::Code
                && !self.is_missing(p)
                && self.sessions.get(p).is_some_and(|s| s.can_branch.is_ok())
        });
        // As the screen shows it: a remembered session with no terminal and no history (its
        // file was deleted) isn't on screen, nor is any session on the "folder is gone" screen.
        let (mut session, mut session_terminal, mut session_saved) = (None, false, false);
        if let Some(p) = project.as_deref()
            && let Some(id) = self.shown_session()
        {
            let live = self.live_index(id).is_some();
            let saved = self.meta(p, id).is_some();
            if live || (saved && !self.is_missing(p)) {
                session = Some(id.to_owned());
                session_terminal = live;
                session_saved = saved;
            }
        }
        // The same order as Ctrl+Shift+[ and ]: by project, newest started first.
        let mut running = Vec::new();
        for p in &self.cfg.projects {
            let mut here: Vec<&Live> = self
                .live
                .iter()
                .filter(|l| l.project == p.id && l.running())
                .collect();
            here.sort_by_key(|l| std::cmp::Reverse(l.started));
            running.extend(here.into_iter().map(|l| RunningSession {
                project: p.id.clone(),
                project_name: p.name.clone(),
                session: l.id().to_owned(),
                title: self.session_title(&p.id, l.id()),
                needs_you: l.needs_you(),
            }));
        }
        let (mut front_tab, mut front_file, mut git) = (false, None, None);
        let shown_key = project.as_ref().and(self.shown_files_key());
        if let Some(pf) = shown_key.and_then(|key| self.files.get_mut(&key)) {
            if self.cfg.ui.right_open
                && let Some((_, tab)) = pf.dock.find_active_focused()
            {
                front_tab = true;
                if let Tab::File(path) = tab {
                    let relative = crate::files::listing::to_relative(&pf.tree.root, path)
                        .unwrap_or_else(|| path.display().to_string());
                    let open = pf.open.get(path.as_path());
                    let editor = self.editor.as_ref().map(|e| e.name.as_str());
                    let can_edit = open.is_some_and(|f| {
                        matches!(f.edit, Edit::Off)
                            && ui::editor::edit_offer(f, editor) == ui::editor::EditOffer::Enabled
                    });
                    front_file = Some(FrontFile {
                        path: path.clone(),
                        relative,
                        can_edit,
                        editing: open.is_some_and(|f| matches!(f.edit, Edit::On(_))),
                        dirty: open.is_some_and(OpenFile::is_dirty),
                    });
                }
            }
            if matches!(pf.git.repo, RepoState::Ready { .. }) {
                git = Some(pf.git.remote_ops().is_ok() && pf.git.idle());
            }
        }
        let shown_server = self
            .active_server()
            .map(|s| s.id.clone())
            .filter(|id| self.cfg.ui.mode == Mode::Ssh && self.ssh_running(id));
        let snippets = match &shown_server {
            Some(server) => self
                .cfg
                .snippets
                .iter()
                .filter(|n| n.server.as_ref().is_none_or(|s| s == server))
                .map(|n| (n.id.clone(), n.name.clone()))
                .collect(),
            None => Vec::new(),
        };
        Situation {
            mode: self.cfg.ui.mode,
            mac: cfg!(target_os = "macos"),
            projects: (self.cfg.projects.iter())
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect(),
            claude_ready: self.shown_live_running().is_some(),
            project,
            session,
            session_terminal,
            session_saved,
            running,
            front_tab,
            front_file,
            editor: self.editor.as_ref().map(|e| e.name.clone()),
            git,
            theme: self.cfg.ui.theme,
            servers: (self.cfg.servers.iter())
                .map(|s| (s.id.clone(), s.name.clone(), self.ssh_running(&s.id)))
                .collect(),
            snippets,
            can_branch,
            unsaved: self.files.values().any(|pf| !pf.unsaved().is_empty()),
        }
    }

    /// The session whose terminal is on screen.
    fn shown_session(&self) -> Option<&str> {
        self.selected_session(&self.active_project()?.id)
    }

    /// The live session on screen, if its `claude` is running.
    pub(crate) fn shown_live_running(&self) -> Option<usize> {
        let i = self.live_index(self.shown_session()?)?;
        self.live[i].running().then_some(i)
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

    /// Files changed in the selected session's folder since it started (if Blaze started it).
    pub fn changed_count(&self, project_id: &str) -> usize {
        let Some(session) = self.selected_session(project_id) else {
            return 0;
        };
        let Some(project) = self.cfg.project(project_id) else {
            return 0;
        };
        let folder = self.session_folder(project_id, session);
        let Some(files) = self
            .files
            .get(&files_key(project_id, &project.path, &folder))
        else {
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
                    folders,
                    can_branch,
                } => {
                    if let Some(p) = self.cfg.projects.iter().find(|p| p.path == project) {
                        self.stamps += 1;
                        let entry = ProjectSessions {
                            list: sessions,
                            branch,
                            loaded: true,
                            missing: !exists,
                            stamp: self.stamps,
                            folders,
                            can_branch,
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

    /// Ask git to count the open project's branch folders while its project screen shows,
    /// when that project or its list changed.
    fn tick_branch_counts(&mut self, ctx: &egui::Context) {
        let Some(project) = self.active_project() else {
            return;
        };
        if self.selected_session(&project.id).is_some() {
            return;
        }
        let Some(ps) = self.sessions.get(&project.id) else {
            return;
        };
        let key = (project.id.clone(), ps.stamp);
        let changed = !ps.folders.is_empty() && self.counts_sent.as_ref() != Some(&key);
        let since = self.counted_at.map(|at| at.elapsed());
        match count_wait(changed, self.counting, since) {
            None => {}
            Some(wait) if !wait.is_zero() => ctx.request_repaint_after(wait),
            Some(_) => {
                let _ = self.branch_worker.tx.send(BranchCmd::Counts {
                    project: project.path.clone(),
                    folders: ps.folders.clone(),
                });
                self.counts_sent = Some(key);
                self.counted_at = Some(Instant::now());
                self.counting = true;
            }
        }
    }

    /// The buttons of branch folder `folder` of project `project_id`, when it is one.
    pub fn folder_menu(&self, project_id: &str, folder: &Path) -> Option<FolderMenu> {
        let ps = self.sessions.get(project_id)?;
        let folder = ps.folders.iter().find(|f| same_path(&f.path, folder))?;
        Some(FolderMenu {
            project: project_id.to_owned(),
            merge: merge_offer(
                folder,
                self.branch_counts.get(&folder.path),
                ps.branch.as_deref(),
            ),
            running: self.running_in_folder(&folder.path),
            unsaved: self.unsaved_in_folder(project_id, &folder.path),
            folder: folder.clone(),
        })
    }

    /// Sessions of project `project_id` that work in `folder` (listed, or new and running).
    pub fn sessions_in_folder(&self, project_id: &str, folder: &Path) -> usize {
        let listed = self
            .sessions
            .get(project_id)
            .map_or(&[][..], |s| &s.list[..]);
        let mut ids: Vec<&str> = listed
            .iter()
            .filter(|s| same_path(&s.cwd, folder))
            .map(|s| s.id.as_str())
            .collect();
        for l in self.live.iter().filter(|l| l.project == project_id) {
            if l.running() && same_path(&l.folder, folder) && !ids.contains(&l.id()) {
                ids.push(l.id());
            }
        }
        ids.len()
    }

    /// Take what the usage worker counted, then ask it to count the open project's sessions
    /// when that project or its list changed.
    fn tick_usage(&mut self) {
        while let Ok(usage_worker::Event::Counted { id, usage }) = self.usage_worker.rx.try_recv() {
            self.usage.insert(id, usage);
        }
        let Some(id) = self.cfg.ui.active_project.clone() else {
            return;
        };
        let Some(ps) = self.sessions.get(&id) else {
            return;
        };
        let key = (id, ps.stamp);
        if self.usage_sent.as_ref() == Some(&key) {
            return;
        }
        let list = ps
            .list
            .iter()
            .map(|s| (s.id.clone(), s.file.clone()))
            .collect();
        let _ = self.usage_worker.tx.send(usage_worker::Cmd::Want(list));
        self.usage_sent = Some(key);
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
                    let Some(pf) = files_for_root(&mut self.files, &root) else {
                        continue;
                    };
                    let refresh = pf.changed(changes, SystemTime::now());
                    pf.git.mark_stale(Instant::now());
                    send_refresh(&self.files_worker.tx, root, refresh);
                }
                FilesEvent::EditRead { path, result } => {
                    for pf in self.files.values_mut() {
                        pf.edit_read(&path, result.clone());
                    }
                }
                FilesEvent::Saved { path, result } => {
                    for pf in self.files.values_mut() {
                        let saving = pf
                            .open
                            .get_mut(&path)
                            .and_then(OpenFile::editing)
                            .is_some_and(|ed| ed.is_saving());
                        if !saving {
                            continue;
                        }
                        let worked = result.is_ok();
                        let refresh = pf.saved(&path, result.clone());
                        if worked {
                            // Blaze's own saves send no change event: the Git tab looks again.
                            pf.git.mark_stale(Instant::now());
                        }
                        send_refresh(&self.files_worker.tx, pf.tree.root.clone(), refresh);
                    }
                }
                FilesEvent::EditColored {
                    path,
                    generation,
                    spans,
                } => {
                    for pf in self.files.values_mut() {
                        if let Some(ed) = pf.open.get_mut(&path).and_then(OpenFile::editing) {
                            ed.colored(generation, spans.clone());
                        }
                    }
                }
                FilesEvent::IgnoredChanged { root, dirs } => {
                    // git's status leaves ignored files out: the Git tab needn't look again.
                    let Some(pf) = files_for_root(&mut self.files, &root) else {
                        continue;
                    };
                    let refresh = pf.ignored_changed(dirs);
                    send_refresh(&self.files_worker.tx, root, refresh);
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

    /// Take what each project's search found, and start searches once typing pauses. A
    /// closed Search tab stops its search.
    fn tick_search(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for pf in self.files.values_mut() {
            if !pf.has_search_tab() {
                pf.search.stop();
                continue;
            }
            pf.search.poll();
            if let Some(wait) = pf.search.tick(&pf.tree.root, now, ctx) {
                ctx.request_repaint_after(wait);
            }
        }
    }

    /// Empty the sessions search box and stop its message search.
    fn clear_search(&mut self) {
        self.search.clear();
        self.message_search.clear();
    }

    /// Take what the message search found, and start it once typing pauses, over the
    /// active project's sessions, newest first.
    fn tick_message_search(&mut self, ctx: &egui::Context) {
        self.message_search.poll();
        let project = self.cfg.ui.active_project.clone();
        let sessions = &self.sessions;
        let files = || {
            let Some(ps) = project.and_then(|id| sessions.get(&id)) else {
                return Vec::new();
            };
            let mut list: Vec<&SessionMeta> = ps.list.iter().collect();
            list.sort_by_key(|s| std::cmp::Reverse(s.last_activity));
            list.into_iter()
                .map(|s| (s.id.clone(), s.file.clone()))
                .collect()
        };
        if let Some(wait) = self
            .message_search
            .tick(&self.search, files, Instant::now(), ctx)
        {
            ctx.request_repaint_after(wait);
        }
    }

    /// Show the active project's Search tab (opening the right panel), ready to type in.
    fn find_in_files(&mut self) {
        if !self.cfg.ui.right_open {
            self.cfg.ui.right_open = true;
            self.cfg_dirty = true;
        }
        if let Some(pf) = self.active_files() {
            pf.show_search();
            pf.search.focus = true;
        }
    }

    /// Ctrl+F: open the find bar of the code tab in front (switching a preview to its text),
    /// or put the keyboard in the Search tab's box. Only while the panel is shown.
    fn find_in_tab(&mut self) {
        if !self.cfg.ui.right_open {
            return;
        }
        let Some(pf) = self.active_files() else {
            return;
        };
        match pf.dock.find_active_focused().map(|(_, tab)| tab.clone()) {
            Some(Tab::File(path)) => {
                if let Some(file) = pf.open.get_mut(&path) {
                    file.open_find();
                }
            }
            Some(Tab::Search) => pf.search.focus = true,
            _ => {}
        }
    }

    /// Something done in the shown folder's Git tab.
    fn git_action(&mut self, ctx: &egui::Context, action: GitAction) {
        let Some(id) = self.shown_files_key() else {
            return;
        };
        match action {
            GitAction::Copy(text) => return ctx.copy_text(text),
            GitAction::OpenFile(path) => {
                let Some(pf) = self.files.get(&id) else {
                    return;
                };
                let RepoState::Ready { top } = &pf.git.repo else {
                    return;
                };
                // Spelled like the tree's paths, so the file isn't opened twice and its menu
                // (Add to Claude, Reveal, Copy relative path) sees it inside the project.
                let path = project_info::in_tree_form(&pf.tree.root, &top.join(path));
                return self.open_file_at(path, None);
            }
            GitAction::Open if !self.cfg.ui.right_open => {
                self.cfg.ui.right_open = true;
                self.cfg_dirty = true;
            }
            _ => {}
        }
        let Some(root) = self.files.get(&id).map(|pf| pf.tree.root.clone()) else {
            return;
        };
        let claude_running = self.claude_in_folder(&root);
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

    /// A dialog that holds the keyboard is open: "Close Blaze?" or a Git tab question.
    pub fn modal_open(&self) -> bool {
        self.close_prompt
            || self.new_branch.is_some()
            || self.branch_confirm.is_some()
            || self
                .shown_files()
                .is_some_and(|pf| pf.git.confirm.is_some() || pf.asking())
    }

    /// Watch the shown project and any with a running session (Claude only edits while it
    /// runs), and list the shown project's folder the first time the panel needs it.
    fn prepare_files(&mut self) {
        // (files key, folder): the shown folder, then every running session's folder.
        let mut roots: Vec<(String, PathBuf)> = Vec::new();
        if let (Some(p), Some(folder)) = (self.active_project(), self.shown_folder()) {
            roots.push((files_key(&p.id, &p.path, &folder), folder));
        }
        for live in self.live.iter().filter(|l| l.running()) {
            if let Some(p) = self.cfg.project(&live.project) {
                let key = files_key(&p.id, &p.path, &live.folder);
                if !roots.iter().any(|(k, _)| *k == key) {
                    roots.push((key, live.folder.clone()));
                }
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
                    let refresh = pf.watched(now);
                    send_refresh(&self.files_worker.tx, pf.tree.root.clone(), refresh);
                }
            }
            let _ = self.files_worker.tx.send(FilesCmd::Watch(paths.clone()));
            self.watching = paths;
        }
        if self.cfg.ui.right_open
            && let Some(key) = self.shown_files_key()
            && let Some(pf) = self.files.get_mut(&key)
            && pf.tree.start_root()
        {
            let _ = self.files_worker.tx.send(FilesCmd::List {
                root: pf.tree.root.clone(),
                dir: pf.tree.root.clone(),
            });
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

    /// Check the terminals for a choice Claude is waiting on, or work it just finished.
    /// For a session you aren't looking at, flash the taskbar and show a notification.
    fn tick_alerts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let shown = self.shown_session().map(str::to_owned);
        let code_mode = self.cfg.ui.mode == Mode::Code;
        let mut alerts = Vec::new();
        for live in &mut self.live {
            if !live.running() || live.stopping() {
                // Stopped from Blaze, or ended: nothing to tell.
                live.watch.waiting = false;
                live.watch.working = false;
                live.finished_unseen = false;
                continue;
            }
            let term = &live.term;
            let tick = live
                .watch
                .tick(now, term.last_output(), || term.screen_text());
            if let Some(wait) = tick.again_in {
                ctx.request_repaint_after(wait);
            }
            let in_view = status::in_view(code_mode, focused, shown.as_deref(), live.id());
            if in_view {
                live.finished_unseen = false;
            }
            if let Some(alert) = status::alert(&tick, in_view) {
                live.finished_unseen |= alert == status::Alert::Finished;
                alerts.push((alert, live.project.clone(), live.id().to_owned()));
            }
        }
        if !alerts.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if self.cfg.notifications_on() {
            for (alert, project, session) in alerts {
                let name = self.cfg.project(&project).map(|p| p.name.as_str());
                let title = self.session_title(&project, &session);
                let note = notify::note(alert, name.unwrap_or_default(), &title);
                self.notifier.show(note, &project, &session);
            }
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
                    self.clear_search();
                }
                self.cfg.ui.active_project = Some(id);
                self.cfg_dirty = true;
                self.focus_claude();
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
                    external::reveal_folder(&p.path);
                }
            }
            Action::RemoveProject(id) => self.remove_project(&id),
            Action::SelectSession(session) => {
                let Some(project) = self.cfg.ui.active_project.clone() else {
                    return;
                };
                self.select_session(&project, &session);
                if self.live_index(&session).is_some() {
                    self.focus_claude();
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
                    self.focus_claude();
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
            Action::CycleTheme => {
                let choice = self.cfg.ui.theme.next();
                self.apply(ctx, Action::SetTheme(choice));
            }
            Action::SetTheme(choice) => {
                self.cfg.ui.theme = choice;
                ctx.set_theme(choice.preference());
                ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(choice.title_bar()));
                self.cfg_dirty = true;
            }
            Action::ToggleFiles => {
                self.cfg.ui.right_open = !self.cfg.ui.right_open;
                self.cfg_dirty = true;
            }
            Action::CloseTab => {
                // Not a tab you can't see.
                if self.cfg.ui.right_open
                    && let Some(pf) = self.active_files()
                {
                    pf.close_active_tab();
                }
            }
            Action::RunCommand { id, actions } => {
                self.quick_open = None;
                commands::remember(&mut self.recent_commands, &id);
                // Back to the editor or terminal that had the keyboard, unless the command
                // opens a box of its own.
                self.keys_back(commands::keys_after(&actions, self.editor_keys.is_some()));
                for action in actions {
                    self.apply(ctx, action);
                }
            }
            Action::FindInTab => self.find_in_tab(),
            Action::EditFile { path, line } => {
                // A tab already open starts where its text view was (a new tab: the top).
                let open = (self.active_files()).is_some_and(|pf| pf.open.contains_key(&path));
                let shown = open.then(|| ui::editor::middle_line(ctx, &path)).flatten();
                // The line goes to the editor only: an Edit that fails leaves the view alone.
                self.open_file_at(path.clone(), None);
                // One editor per file: the editing actions find it by its path.
                let Some(key) = self.shown_files_key() else {
                    return;
                };
                if let Some(other) = edited_elsewhere(&self.files, &key, &path) {
                    let name = self.files_name(other);
                    if let Some(file) =
                        (self.files.get_mut(&key)).and_then(|pf| pf.open.get_mut(&path))
                    {
                        file.edit_error =
                            Some(crate::files::edit_text::CantEdit::EditedElsewhere(name));
                    }
                    return;
                }
                let read = self
                    .active_files()
                    .is_some_and(|pf| pf.start_edit_at(&path, line, shown));
                if read {
                    let _ = self.files_worker.tx.send(FilesCmd::ReadForEdit { path });
                }
            }
            Action::SaveFile(path) => {
                // The Save button or the palette: the editor keeps (gets back) the keyboard.
                self.save_file(&path, false);
                self.focus_editor(&path);
            }
            Action::Overwrite(path) => self.save_file(&path, true),
            Action::SaveAll => {
                let unsaved: Vec<PathBuf> = self
                    .files
                    .values()
                    .flat_map(ProjectFiles::unsaved)
                    .collect();
                for path in unsaved {
                    self.save_file(&path, false);
                }
            }
            Action::DoneEditing(path) => {
                for pf in self.files.values_mut() {
                    pf.done_editing(&path);
                }
            }
            Action::DiscardEdits(path) => {
                for pf in self.files.values_mut() {
                    if pf.open.contains_key(&path) && pf.discard_edits(&path) == After::Close {
                        pf.close_file(&path);
                    }
                }
            }
            Action::EditCommand(..) => {}
            Action::FindInSession => self.find_in_session(),
            Action::StepRunning(forward) => self.step_running(forward),
            Action::ToggleDir(dir) => {
                if let Some(pf) = self.active_files()
                    && let Some(dir) = pf.tree.toggle(&dir)
                {
                    let root = pf.tree.root.clone();
                    let _ = self.files_worker.tx.send(FilesCmd::List { root, dir });
                }
            }
            Action::OpenFile(path) => self.open_file_at(path, None),
            Action::OpenFileAt(path, line) => self.open_file_at(path, line),
            Action::FindInFiles => self.find_in_files(),
            Action::OpenWeb(url) => {
                if let Some(mut command) = browser_command(&url)
                    && let Err(e) = command.spawn()
                {
                    log::warn!("couldn't open a web link: {e}");
                }
            }
            Action::WantFileIndex(id) => self.request_file_index(&id),
            Action::CopyText(text) => ctx.copy_text(text),
            Action::RevealItem(path) => external::reveal_item(&path),
            Action::OpenInEditor(path, line) => {
                if let Some(editor) = &self.editor {
                    editor.open(&path, line);
                }
            }
            Action::AddToClaude(text) => {
                // Checked now: the session may have ended since the menu opened. Never type
                // control characters (an Enter in a file name).
                if !text.chars().any(char::is_control)
                    && let Some(i) = self.shown_live_running()
                {
                    self.live[i].term.write(text.into_bytes());
                    self.focus_claude();
                }
            }
            Action::CloseQuickOpen => {
                self.quick_open = None;
                self.keys_back(commands::keys_after(&[], self.editor_keys.is_some()));
            }
            Action::ToggleShells => {
                let Some(id) = self.active_project().map(|p| p.id.clone()) else {
                    return;
                };
                if self.cfg.ui.mode != Mode::Code || self.is_missing(&id) {
                    return;
                }
                let tabs = self.shells.entry(id).or_default();
                if tabs.open {
                    tabs.open = false;
                    self.focus_shell = false;
                    self.focus_claude();
                } else if !tabs.tabs.is_empty() {
                    tabs.open = true;
                    self.focus_terminal = false;
                    self.focus_shell = true;
                } else {
                    self.apply(ctx, Action::NewShell);
                }
            }
            Action::NewShell => {
                let Some(id) = self.active_project().map(|p| p.id.clone()) else {
                    return;
                };
                let Some(folder) = self.shown_folder() else {
                    return;
                };
                let branch = self.folder_branch(&id, &folder);
                if let Some(term) = self.spawn_shell(ctx, folder.clone()) {
                    self.shells.entry(id).or_default().add(term, folder, branch);
                    self.focus_terminal = false;
                    self.focus_shell = true;
                }
            }
            Action::SelectShell(i) => {
                if let Some(tabs) = self.active_shells()
                    && i < tabs.tabs.len()
                {
                    tabs.active = i;
                }
                self.focus_shell = true;
            }
            Action::CloseShell(i) => {
                let Some(tabs) = self.active_shells() else {
                    return;
                };
                if let Some(mut term) = tabs.close(i) {
                    term.shutdown();
                }
                if tabs.open {
                    self.focus_shell = true;
                } else {
                    self.focus_claude();
                }
            }
            Action::RestartShell(i) => {
                let folder = self
                    .active_project()
                    .and_then(|p| self.shells.get(&p.id))
                    .and_then(|tabs| tabs.tabs.get(i))
                    .map(|tab| tab.folder.clone());
                if let Some(folder) = folder
                    && let Some(term) = self.spawn_shell(ctx, folder)
                    && let Some(tabs) = self.active_shells()
                {
                    if let Some(mut old) = tabs.replace(i, term) {
                        old.shutdown();
                    }
                    tabs.active = i.min(tabs.tabs.len().saturating_sub(1));
                    self.focus_shell = true;
                }
            }
            Action::ShowSession { project, session } => {
                // The project may have been removed since the notification.
                if self.cfg.project(&project).is_none() {
                    return;
                }
                if self.cfg.set_mode(Mode::Code) {
                    self.quick_open = None;
                }
                if self.cfg.ui.active_project.as_deref() != Some(project.as_str()) {
                    self.clear_search();
                    self.quick_open = None;
                    self.cfg.ui.active_project = Some(project.clone());
                }
                self.select_session(&project, &session);
                self.focus_claude();
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Action::SetMode(mode) => {
                if self.cfg.set_mode(mode) {
                    self.cfg_dirty = true;
                }
                self.quick_open = None;
                self.focus_claude();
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
            Action::OpenNewBranch(project) => {
                let Some(path) = self.cfg.project(&project).map(|p| p.path.clone()) else {
                    return;
                };
                self.new_branch = Some(NewBranch::new(project));
                let _ = self
                    .branch_worker
                    .tx
                    .send(BranchCmd::Check { project: path });
            }
            Action::CloseNewBranch => {
                self.new_branch = None;
                self.focus_terminal = true;
            }
            Action::StartBranch { project, branch } => {
                let Some(path) = self.cfg.project(&project).map(|p| p.path.clone()) else {
                    return;
                };
                if let Some(dialog) = self.new_branch.as_mut() {
                    dialog.busy = true;
                    dialog.error = None;
                }
                let _ = self.branch_worker.tx.send(BranchCmd::Add {
                    project: path,
                    branch,
                });
            }
            Action::NewSessionIn { project, folder } => {
                self.start_in(ctx, &project, folder, Launch::new_session());
            }
            Action::ShowProjectScreen(id) => {
                // Count the branch folders again: commits made in a terminal don't change
                // the session list.
                self.counts_sent = None;
                if self.cfg.ui.active_session.remove(&id).is_some() {
                    self.cfg_dirty = true;
                }
                if self.cfg.ui.active_project.as_deref() != Some(id.as_str()) {
                    self.clear_search();
                    self.cfg.ui.active_project = Some(id);
                    self.cfg_dirty = true;
                }
            }
            Action::AskMerge { project, folder } => {
                self.ask_branch(project, folder, BranchAsk::Merge);
            }
            Action::AskRemove { project, folder } => {
                self.ask_branch(project, folder, BranchAsk::Remove { force: false });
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
                self.keys_back(commands::keys_after(&[], self.editor_keys.is_some()));
            }
            Action::Git(action) => self.git_action(ctx, action),
            Action::ConfirmExit => {
                self.close_prompt = false;
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::SaveAllAndExit => {
                self.close_prompt = false;
                self.apply(ctx, Action::SaveAll);
                self.exit_after_save = true;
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
        // Only the project folder's tabs are kept between runs (`files_key` == project id).
        let Some(id) = self.cfg.ui.active_project.clone() else {
            return;
        };
        if self.shown_files_key().as_deref() != Some(id.as_str()) {
            return;
        }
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

    /// Closing the window with sessions running or files unsaved asks first ("Close Blaze?").
    fn hold_close(&mut self, ctx: &egui::Context) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        let running = self.total_running() + self.ssh_connected_count();
        let unsaved = || self.unsaved_names().len();
        if ui::close_prompt::hold_close(requested, self.allow_close, running, unsaved) {
            self.exit_after_save = false;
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
        // A terminal's find bar counts as its terminal: Ctrl+Shift+F there selects its text.
        let has_keys = self.terminal_has_keys(ctx) || self.find_target(ctx).is_some();
        let unsaved = self.front_unsaved();
        for shortcut in shortcuts::take(ctx, has_keys, unsaved.is_some()) {
            // SSH mode shows no projects, Claude sessions or code tabs: only the right
            // panel's toggle applies there.
            if self.cfg.ui.mode == Mode::Ssh {
                match shortcut {
                    Shortcut::ToggleFiles => self.apply(ctx, Action::ToggleFiles),
                    Shortcut::Palette => self.palette_key(Page::Commands),
                    // Never opens the box here (no files); switches an open one to its note.
                    Shortcut::QuickOpen => self.palette_key(Page::Files),
                    _ => {}
                }
                continue;
            }
            if !matches!(shortcut, Shortcut::QuickOpen | Shortcut::Palette) {
                self.quick_open = None;
            }
            match shortcut {
                Shortcut::NewSession => self.apply(ctx, Action::NewSession),
                Shortcut::QuickOpen => self.palette_key(Page::Files),
                Shortcut::Palette => self.palette_key(Page::Commands),
                Shortcut::ToggleFiles => self.apply(ctx, Action::ToggleFiles),
                Shortcut::CloseTab => self.apply(ctx, Action::CloseTab),
                Shortcut::Project(i) => {
                    if let Some(id) = self.cfg.projects.get(i).map(|p| p.id.clone()) {
                        self.apply(ctx, Action::SelectProject(id));
                    }
                }
                Shortcut::PrevRunning => self.apply(ctx, Action::StepRunning(false)),
                Shortcut::NextRunning => self.apply(ctx, Action::StepRunning(true)),
                Shortcut::ToggleShells => self.apply(ctx, Action::ToggleShells),
                Shortcut::Save => {
                    // The keyboard stays where it is, a terminal included.
                    if let Some(path) = unsaved.clone() {
                        self.save_file(&path, false);
                    }
                }
                Shortcut::Search | Shortcut::Find => match shortcuts::find_in(shortcut, has_keys) {
                    Some(FindIn::Files) => self.find_in_files(),
                    Some(FindIn::Tab) => self.find_in_tab(),
                    Some(FindIn::Terminal) => self.find_in_terminal(ctx),
                    None => {}
                },
            }
        }
    }

    /// The terminal Ctrl+Shift+F finds in: the shown shell or Claude's terminal, whichever
    /// has the keyboard, or whose find bar does. Not in SSH mode.
    fn find_target(&self, ctx: &egui::Context) -> Option<u64> {
        if self.cfg.ui.mode != Mode::Code {
            return None;
        }
        let has = |term: &Terminal| {
            ctx.memory(|m| m.has_focus(TerminalView::id(term)))
                || self
                    .term_find
                    .get(&term.id())
                    .is_some_and(|b| b.keys.is_some_and(|id| ctx.memory(|m| m.has_focus(id))))
        };
        if let Some(shell) = self.shown_shell().filter(|t| has(t)) {
            return Some(shell.id());
        }
        let i = self.shown_session().and_then(|id| self.live_index(id))?;
        has(&self.live[i].term).then(|| self.live[i].term.id())
    }

    /// Ctrl+Shift+F in a terminal: open its find bar, its text selected, and search again
    /// for that text.
    fn find_in_terminal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.find_target(ctx) else {
            return;
        };
        let bar = self.term_find.entry(id).or_default();
        bar.open_now();
        let shells = self.shells.values_mut().flat_map(|t| t.tabs.iter_mut());
        let term = shells
            .map(|tab| &mut tab.term)
            .chain(self.live.iter_mut().map(|l| &mut l.term))
            .find(|t| t.id() == id);
        if let Some(term) = term {
            ui::session_view::search_again(term, bar);
        }
    }

    /// Open the find bar over the scrollback of the Claude session on screen (Code mode).
    fn find_in_session(&mut self) {
        if self.cfg.ui.mode != Mode::Code {
            return;
        }
        let Some(i) = self.shown_session().and_then(|id| self.live_index(id)) else {
            return;
        };
        let term = &mut self.live[i].term;
        let bar = self.term_find.entry(term.id()).or_default();
        bar.open_now();
        ui::session_view::search_again(term, bar);
    }

    /// Forget the find bars of terminals that are gone.
    fn prune_term_find(&mut self) {
        let shells = self.shells.values().flat_map(|t| t.tabs.iter());
        let ids: std::collections::HashSet<u64> = shells
            .map(|tab| tab.term.id())
            .chain(self.live.iter().map(|l| l.term.id()))
            .collect();
        self.term_find.retain(|id, _| ids.contains(id));
    }

    /// The terminal on screen has the keyboard.
    fn terminal_has_keys(&self, ctx: &egui::Context) -> bool {
        let term = if self.cfg.ui.mode == Mode::Ssh {
            let Some(i) = self.active_server().and_then(|s| self.ssh_index(&s.id)) else {
                return false;
            };
            &self.ssh[i].term
        } else {
            if let Some(shell) = self.shown_shell()
                && ctx.memory(|m| m.has_focus(TerminalView::id(shell)))
            {
                return true;
            }
            let Some(i) = self.shown_session().and_then(|id| self.live_index(id)) else {
                return false;
            };
            &self.live[i].term
        };
        ctx.memory(|m| m.has_focus(TerminalView::id(term)))
    }

    /// Show Claude's terminal and give it the keyboard (not the shell's).
    fn focus_claude(&mut self) {
        self.focus_terminal = true;
        self.keys_in_shell = false;
    }

    /// Remember which terminal has the keyboard, to give it back there after a dialog or
    /// menu closes.
    fn track_keys(&mut self, ctx: &egui::Context) {
        if self.cfg.ui.mode != Mode::Code {
            return;
        }
        let has = |term: &Terminal| ctx.memory(|m| m.has_focus(TerminalView::id(term)));
        if self.shown_shell().is_some_and(has) {
            self.keys_in_shell = true;
        } else if let Some(i) = self.shown_session().and_then(|id| self.live_index(id))
            && has(&self.live[i].term)
        {
            self.keys_in_shell = false;
        }
    }

    /// The active project's terminal panel, if it has one.
    fn active_shells(&mut self) -> Option<&mut Tabs<Terminal>> {
        let id = self.cfg.ui.active_project.as_deref()?;
        self.shells.get_mut(id)
    }

    /// The shell on screen in the terminal panel, if the panel is open.
    fn shown_shell(&self) -> Option<&Terminal> {
        let tabs = self.shells.get(self.cfg.ui.active_project.as_deref()?)?;
        let tab = tabs.tabs.get(tabs.active)?;
        tabs.open.then_some(&tab.term)
    }

    /// Start the default shell in `cwd`.
    fn spawn_shell(&mut self, ctx: &egui::Context, cwd: PathBuf) -> Option<Terminal> {
        let options = TerminalOptions {
            program: None,
            cwd: Some(cwd),
            ..Default::default()
        };
        match Terminal::spawn(ctx, options) {
            Ok(term) => Some(term),
            Err(e) => {
                self.notice = Some(format!("Couldn't start a terminal: {e}"));
                None
            }
        }
    }

    /// Ctrl+P (files) or Ctrl+Shift+P (commands): open the box on that list, switch the open
    /// box to it, or close the box when that list is already showing.
    fn palette_key(&mut self, page: Page) {
        if let Some(open) = self.quick_open.as_mut() {
            if open.switch(page) {
                self.quick_open = None;
                self.keys_back(commands::keys_after(&[], self.editor_keys.is_some()));
            }
            return;
        }
        let mode = self.cfg.ui.mode;
        let project = self
            .shown_files_key()
            .filter(|key| mode == Mode::Code && self.files.contains_key(key));
        if !quick_open::opens(page, mode, project.is_some()) {
            return;
        }
        if let Some(id) = &project {
            self.request_file_index(id);
        }
        self.quick_open = Some(QuickOpen::new(project, page));
    }

    /// Ask the files worker for the file list of files state `id` (a [`files_key`]), if it is
    /// missing or out of date.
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

    /// Save `path` wherever it is being edited. `overwrite`: whatever the disk holds now.
    fn save_file(&mut self, path: &Path, overwrite: bool) {
        for pf in self.files.values_mut() {
            let Some(ed) = pf.open.get_mut(path).and_then(OpenFile::editing) else {
                continue;
            };
            let job = if overwrite {
                ed.overwrite_job()
            } else {
                ed.save_job()
            };
            if let Some((bytes, expect)) = job {
                let _ = self.files_worker.tx.send(FilesCmd::Save {
                    path: path.to_path_buf(),
                    bytes,
                    expect,
                });
            }
        }
    }

    /// A files state as people know it: "shop-app", or "shop-app (fix-login)" for a branch
    /// folder.
    fn files_name(&self, key: &str) -> String {
        let (id, folder) = key.split_once('|').unwrap_or((key, ""));
        let name = (self.cfg.project(id)).map_or_else(|| id.to_owned(), |p| p.name.clone());
        match Path::new(folder).file_name() {
            Some(f) => format!("{name} ({})", f.to_string_lossy()),
            None => name,
        }
    }

    /// Editors that stopped since last frame (Done, Don't save, a closed tab or project) drop
    /// their text layout and undo steps.
    fn forget_finished_editors(&mut self, ctx: &egui::Context) {
        let now: HashSet<PathBuf> = (self.files.values())
            .flat_map(|pf| pf.open.iter())
            .filter(|(_, f)| matches!(f.edit, Edit::On(_)))
            .map(|(p, _)| p.clone())
            .collect();
        for path in self.editing_paths.difference(&now) {
            ui::editor::forget(ctx, path);
        }
        self.editing_paths = now;
    }

    /// The palette or "Close Blaze?" closed: give the keyboard back.
    fn keys_back(&mut self, to: commands::KeysTo) {
        self.focus_terminal = false;
        match to {
            commands::KeysTo::Itself => {}
            commands::KeysTo::Terminal => self.focus_terminal = true,
            commands::KeysTo::Editor => {
                let path = self.editor_keys.clone();
                if !path.is_some_and(|p| self.focus_editor(&p)) {
                    self.focus_terminal = true;
                }
            }
        }
    }

    /// Give the editor of `path` the keyboard (next frame). False when it isn't being edited.
    fn focus_editor(&mut self, path: &Path) -> bool {
        let mut found = false;
        for pf in self.files.values_mut() {
            if let Some(ed) = pf.open.get_mut(path).and_then(OpenFile::editing) {
                ed.focus = true;
                found = true;
            }
        }
        found
    }

    /// The file whose editor has the keyboard now, in the shown files.
    fn focused_editor(&self, ctx: &egui::Context) -> Option<PathBuf> {
        let focused = ctx.memory(|m| m.focused())?;
        let pf = self.shown_files()?;
        (pf.open.iter())
            .filter(|(_, f)| matches!(f.edit, Edit::On(_)))
            .map(|(p, _)| p)
            .find(|p| ui::editor::edit_id(p) == focused)
            .cloned()
    }

    /// The names of every file with unsaved changes, in any project or folder.
    pub fn unsaved_names(&self) -> Vec<String> {
        let mut paths: Vec<PathBuf> = self
            .files
            .values()
            .flat_map(ProjectFiles::unsaved)
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|p| {
                p.file_name().map_or_else(
                    || p.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            })
            .collect()
    }

    /// Files with unsaved changes in project `id`, its branch folders included.
    pub fn unsaved_in_project(&self, id: &str) -> usize {
        let prefix = format!("{id}|");
        self.files
            .iter()
            .filter(|(key, _)| *key == id || key.starts_with(&prefix))
            .map(|(_, pf)| pf.unsaved().len())
            .sum()
    }

    /// Files with unsaved changes in folder `folder` of project `id`.
    fn unsaved_in_folder(&self, id: &str, folder: &Path) -> usize {
        let Some(project) = self.cfg.project(id) else {
            return 0;
        };
        self.files
            .get(&files_key(id, &project.path, folder))
            .map_or(0, |pf| pf.unsaved().len())
    }

    /// After "Save all and exit": close once every save worked. A save that failed, was
    /// refused or asks first ("changed on disk") keeps Blaze open and shows that file.
    fn tick_exit_after_save(&mut self, ctx: &egui::Context) {
        if !self.exit_after_save {
            return;
        }
        let saving = (self.files.values())
            .flat_map(|pf| pf.open.values())
            .filter(|f| matches!(&f.edit, Edit::On(ed) if ed.is_saving()))
            .count();
        let mut unsaved: Vec<(String, PathBuf)> = (self.files.iter())
            .flat_map(|(key, pf)| pf.unsaved().into_iter().map(|p| (key.clone(), p)))
            .collect();
        unsaved.sort();
        if ui::close_prompt::exit_now(true, saving, unsaved.len()) {
            self.exit_after_save = false;
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if saving > 0 {
            return;
        }
        self.exit_after_save = false;
        if let Some((key, path)) = unsaved.into_iter().next() {
            self.show_unsaved(ctx, &key, path);
        }
    }

    /// A save in a project that isn't shown (palette Save all) asks first ("changed on
    /// disk"): show that file once, so the question isn't left waiting out of sight.
    fn tick_hidden_question(&mut self, ctx: &egui::Context) {
        if self.close_prompt {
            return;
        }
        let shown = self.shown_files_key();
        let hidden = hidden_question(&self.files, shown.as_deref(), |k| self.can_show(k));
        if hidden.is_some() && hidden != self.brought_question {
            let (key, path) = hidden.clone().unwrap_or_default();
            self.show_unsaved(ctx, &key, path);
        }
        self.brought_question = hidden;
    }

    /// A session of `project` that runs (or ran) in `folder`, to show that folder.
    fn session_in_folder(&self, project: &str, folder: &Path) -> Option<String> {
        (self.live.iter())
            .filter(|l| l.project == project && same_path(&l.folder, folder))
            .max_by_key(|l| l.running())
            .map(|l| l.id().to_owned())
    }

    /// Whether files state `key` can be shown: a project's own folder, or a branch folder
    /// with a session to select.
    fn can_show(&self, key: &str) -> bool {
        match key.split_once('|') {
            None => true,
            Some((project, _)) => (self.files.get(key))
                .is_some_and(|pf| self.session_in_folder(project, &pf.tree.root).is_some()),
        }
    }

    /// Show `path`, a file of files state `key`: its project (and, in a branch folder, a
    /// session there), in Code mode, its tab in front.
    fn show_unsaved(&mut self, ctx: &egui::Context, key: &str, path: PathBuf) {
        let project = key.split('|').next().unwrap_or(key).to_owned();
        if self.cfg.ui.mode != Mode::Code {
            self.apply(ctx, Action::SetMode(Mode::Code));
        }
        if self.cfg.ui.active_project.as_deref() != Some(project.as_str()) {
            self.apply(ctx, Action::SelectProject(project.clone()));
        }
        if key.contains('|')
            && let Some(root) = self.files.get(key).map(|pf| pf.tree.root.clone())
            && let Some(session) = self.session_in_folder(&project, &root)
        {
            self.select_session(&project, &session);
        }
        if !self.cfg.ui.right_open {
            self.cfg.ui.right_open = true;
            self.cfg_dirty = true;
        }
        if let Some(pf) = self.files.get_mut(key) {
            let _ = pf.open_file_at(path, None);
        }
    }

    /// Ask for colors for the shown files' editors once typing pauses, and wake up then.
    fn tick_edit_colors(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let Some(key) = self.shown_files_key() else {
            return;
        };
        let Some(pf) = self.files.get_mut(&key) else {
            return;
        };
        let mut waiting = false;
        for (path, file) in &mut pf.open {
            let Some(ed) = file.editing() else {
                continue;
            };
            if let Some((generation, text)) = ed.recolor(now) {
                let _ = self.files_worker.tx.send(FilesCmd::ColorEdit {
                    path: path.clone(),
                    generation,
                    text,
                });
            }
            waiting |= ed.wants_color();
        }
        if waiting {
            ctx.request_repaint_after(RECOLOR_PAUSE);
        }
    }

    /// The code tab in front of the shown files, when it has unsaved changes (Ctrl+S saves it).
    fn front_unsaved(&mut self) -> Option<PathBuf> {
        if self.cfg.ui.mode != Mode::Code || !self.cfg.ui.right_open {
            return None;
        }
        let pf = self.active_files()?;
        let path = pf.active_file()?;
        pf.open.get(&path)?.is_dirty().then_some(path)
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
            self.clear_search();
            self.cfg.ui.active_project = Some(project.clone());
        }
        self.select_session(&project, &session);
        self.focus_claude();
    }

    fn active_files(&mut self) -> Option<&mut ProjectFiles> {
        let key = self.shown_files_key()?;
        self.files.get_mut(&key)
    }

    /// The files-panel state key of the shown folder (see [`files_key`]).
    pub fn shown_files_key(&self) -> Option<String> {
        let project = self.active_project()?;
        let folder = self.shown_folder()?;
        Some(files_key(&project.id, &project.path, &folder))
    }

    /// The files-panel state of the shown folder.
    pub fn shown_files(&self) -> Option<&ProjectFiles> {
        self.files.get(&self.shown_files_key()?)
    }

    /// Claude sessions running in `folder` (terminals not counted).
    pub fn claude_in_folder(&self, folder: &Path) -> usize {
        self.live
            .iter()
            .filter(|l| l.running() && same_path(&l.folder, folder))
            .count()
    }

    fn select_session(&mut self, project: &str, session: &str) {
        self.cfg
            .ui
            .active_session
            .insert(project.to_owned(), session.to_owned());
        self.cfg_dirty = true;
    }

    /// Start `claude` for a session in a new terminal and show it: a new session in the
    /// project folder, a resumed one in its own folder, a fork in its source's folder.
    fn start(&mut self, ctx: &egui::Context, project_id: &str, launch: Launch) {
        let Some(project) = self.cfg.project(project_id).map(|p| p.path.clone()) else {
            return;
        };
        let folder = match (launch.mode, launch.source.as_deref()) {
            (LaunchMode::New, _) | (_, None) => project,
            (_, Some(source)) => self.session_folder(project_id, source),
        };
        self.start_in(ctx, project_id, folder, launch);
    }

    /// Start `claude` in `folder` (the project folder or a branch folder) and show it.
    pub(crate) fn start_in(
        &mut self,
        ctx: &egui::Context,
        project_id: &str,
        folder: PathBuf,
        launch: Launch,
    ) {
        let claude = match &self.claude {
            Ok(path) => path.clone(),
            Err(e) => {
                self.notice = Some(e.clone());
                return;
            }
        };
        let cwd = folder;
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
                    folder: cwd.clone(),
                    launch,
                    title,
                    started: SystemTime::now(),
                    term,
                    stopper: None,
                    watch: status::Watch::default(),
                    finished_unseen: false,
                });
                self.select_session(project_id, &id);
                self.focus_claude();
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
        self.clear_search();
        self.add = None;
        let _ = self.worker.tx.send(Cmd::WatchHistory(false));
        self.track();
        if start_session {
            self.start(ctx, &id, Launch::new_session());
        }
    }

    fn remove_project(&mut self, id: &str) {
        if ui::sidebar::remove_block(self.running_in(id), self.unsaved_in_project(id)).is_some() {
            return; // the menu item is disabled too
        }
        self.live.retain(|l| l.project != id);
        // Dropping a terminal ends its shell.
        self.shells.remove(id);
        self.sessions.remove(id);
        let branch_prefix = format!("{id}|");
        self.files
            .retain(|key, _| key != id && !key.starts_with(&branch_prefix));
        self.cfg.remove_project(id);
        if self.cfg.ui.active_project.is_none() {
            self.cfg.ui.active_project = self.cfg.projects.first().map(|p| p.id.clone());
        }
        self.cfg_dirty = true;
        self.track();
    }

    /// Tell the worker which folders to keep listed.
    /// What the branches worker did: fill the dialog, start the new branch's session.
    fn drain_branch_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.branch_worker.rx.try_recv() {
            match event {
                BranchEvent::Checked { project, result } => {
                    if let Some(dialog) = self.new_branch.as_mut()
                        && self
                            .cfg
                            .project(&dialog.project)
                            .is_some_and(|p| p.path == project)
                    {
                        dialog.start = Some(result);
                    }
                }
                BranchEvent::Added { project, result } => {
                    let Some(id) = self.project_at(&project) else {
                        continue;
                    };
                    match result {
                        Ok(folder) => {
                            self.new_branch = None;
                            self.track();
                            self.cfg.ui.active_project = Some(id.clone());
                            self.cfg_dirty = true;
                            self.start_in(ctx, &id, folder, Launch::new_session());
                        }
                        Err(e) => {
                            if let Some(dialog) = self.new_branch.as_mut() {
                                dialog.busy = false;
                                dialog.error = Some(e);
                            }
                        }
                    }
                }
                BranchEvent::Counted { counts } => {
                    self.counting = false;
                    let asked = self.pending_ask.take_if(|(_, folder, _)| {
                        counts.iter().any(|(path, _)| same_path(path, folder))
                    });
                    self.branch_counts.extend(counts);
                    if let Some((project, folder, ask)) = asked {
                        self.open_branch_confirm(project, &folder, ask);
                    }
                }
                BranchEvent::Merged {
                    project,
                    branch,
                    result,
                    conflict,
                } => {
                    let Some(id) = self.project_at(&project) else {
                        continue;
                    };
                    self.counts_sent = None;
                    let target = (self.sessions.get(&id))
                        .and_then(|s| s.branch.clone())
                        .unwrap_or_else(|| "the project folder".to_owned());
                    match result {
                        Ok(()) => self.notice = Some(format!("Merged {branch} into {target}.")),
                        Err(_) if conflict => {
                            self.notice = Some(
                                "The merge stopped with conflicts. Fix them in the project's Git tab, or Abort there."
                                    .to_owned(),
                            );
                            self.apply(ctx, Action::ShowProjectScreen(id.clone()));
                            self.cfg.ui.right_open = true;
                            self.cfg_dirty = true;
                            self.prepare_files();
                            if let Some(pf) = self.files.get_mut(&id) {
                                pf.show_git();
                            }
                        }
                        Err(e) => self.notice = Some(e),
                    }
                }
                BranchEvent::Removed { folder, result } => {
                    let name = folder_name(&folder);
                    match result {
                        Ok(how) => {
                            let mut text = format!("Removed the {name} folder.");
                            match how {
                                Removed::WithBranch => {
                                    text.push_str(" The branch was deleted too.")
                                }
                                Removed::BranchKept(None) => {
                                    text.push_str(&format!(" The branch {name} keeps its commits."))
                                }
                                Removed::BranchKept(Some(e)) => {
                                    text.push_str(&format!(" The branch {name} was kept: {e}"))
                                }
                                Removed::NoBranch => {}
                            }
                            self.notice = Some(text);
                            // Its ended sessions have nowhere to resume.
                            self.live
                                .retain(|l| l.running() || !same_path(&l.folder, &folder.path));
                        }
                        Err(e) => self.notice = Some(e),
                    }
                    // List and count again either way: a failed Remove may still have
                    // changed what git knows.
                    self.counts_sent = None;
                    self.track();
                }
            }
        }
    }

    /// Count the folder afresh, then ask about merging or removing it.
    fn ask_branch(&mut self, project_id: String, folder: PathBuf, ask: BranchAsk) {
        let Some(project) = self.cfg.project(&project_id).map(|p| p.path.clone()) else {
            return;
        };
        let Some(found) = (self.sessions.get(&project_id))
            .and_then(|ps| ps.folders.iter().find(|f| same_path(&f.path, &folder)))
            .cloned()
        else {
            return;
        };
        let _ = self.branch_worker.tx.send(BranchCmd::Counts {
            project,
            folders: vec![found],
        });
        self.pending_ask = Some((project_id, folder, ask));
    }

    /// Open the Merge or Remove question for branch folder `folder`, with its counts.
    fn open_branch_confirm(&mut self, project_id: String, folder: &Path, ask: BranchAsk) {
        let Some(project) = self.cfg.project(&project_id).cloned() else {
            return;
        };
        let Some(ps) = self.sessions.get(&project_id) else {
            return;
        };
        let Some(f) = ps
            .folders
            .iter()
            .find(|f| same_path(&f.path, folder))
            .cloned()
        else {
            return;
        };
        let counts = self.branch_counts.get(&f.path).copied().unwrap_or_default();
        let (confirm, ask) = match ask {
            BranchAsk::Merge => {
                let (Some(branch), Some(target)) = (f.branch.clone(), ps.branch.clone()) else {
                    return;
                };
                if counts.project_detached {
                    self.notice = Some(
                        "The project folder isn't on a branch, so there's nothing to merge into."
                            .to_owned(),
                    );
                    return;
                }
                if counts.ahead == 0 {
                    self.notice = Some(format!("{branch} has nothing new to merge into {target}."));
                    return;
                }
                let claude = self.claude_in_folder(&project.path) > 0;
                let unsaved = self.unsaved_in_folder(&project_id, &f.path);
                let (text, warnings) =
                    merge_text(&branch, &target, &project.name, &counts, claude, unsaved);
                let confirm = Confirm {
                    title: format!("Merge {branch} into {target}?"),
                    text,
                    risky: "Merge".to_owned(),
                    ops: Vec::new(),
                    focus_cancel: true,
                    warnings,
                };
                (confirm, BranchAsk::Merge)
            }
            BranchAsk::Remove { .. } => {
                let shown = project_info::display_path(&f.path, self.home.as_deref());
                let sessions = self.sessions_in_folder(&project_id, &f.path);
                let (text, warnings) = remove_text(&f, &shown, sessions, &counts);
                let confirm = Confirm {
                    title: format!("Remove the {} folder?", folder_name(&f)),
                    text,
                    risky: remove_button(&counts).to_owned(),
                    ops: Vec::new(),
                    focus_cancel: true,
                    warnings,
                };
                let force = counts.uncommitted > 0 && !f.gone;
                (confirm, BranchAsk::Remove { force })
            }
        };
        self.branch_confirm = Some(BranchConfirm {
            project: project_id,
            folder: f,
            ask,
            confirm,
        });
    }

    /// The Merge or Remove question was answered (`go`: the risky button).
    fn branch_answer(&mut self, go: bool) {
        let Some(bc) = self.branch_confirm.take() else {
            return;
        };
        self.focus_terminal = true;
        let Some(project) = self.cfg.project(&bc.project).map(|p| p.path.clone()) else {
            return;
        };
        if !go {
            return;
        }
        match bc.ask {
            BranchAsk::Merge => {
                if let Some(branch) = bc.folder.branch.clone() {
                    let _ = (self.branch_worker.tx).send(BranchCmd::Merge { project, branch });
                }
            }
            BranchAsk::Remove { force } => {
                if self.running_in_folder(&bc.folder.path) > 0 {
                    self.notice =
                        Some("Stop the sessions and terminals in that folder first.".to_owned());
                    return;
                }
                if self.unsaved_in_folder(&bc.project, &bc.folder.path) > 0 {
                    self.notice =
                        Some("Save or close the unsaved files in that folder first.".to_owned());
                    return;
                }
                // Windows can't delete a folder that is watched: stop showing and
                // watching it before git removes it.
                let shown_there = (self.cfg.ui.active_session.get(&bc.project)).is_some_and(|s| {
                    same_path(&self.session_folder(&bc.project, s), &bc.folder.path)
                });
                if shown_there {
                    self.cfg.ui.active_session.remove(&bc.project);
                    self.cfg_dirty = true;
                }
                self.files
                    .remove(&files_key(&bc.project, &project, &bc.folder.path));
                self.branch_counts.remove(&bc.folder.path);
                self.prepare_files();
                let _ = self.branch_worker.tx.send(BranchCmd::Remove {
                    project,
                    folder: bc.folder,
                    force,
                });
            }
        }
    }

    /// The id of the project in folder `path`.
    fn project_at(&self, path: &Path) -> Option<String> {
        (self.cfg.projects.iter())
            .find(|p| p.path == path)
            .map(|p| p.id.clone())
    }

    fn track(&self) {
        let paths = self.cfg.projects.iter().map(|p| p.path.clone()).collect();
        let _ = self.worker.tx.send(Cmd::Track(paths));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events();
        self.tick_usage();
        self.tick_branch_counts(&ctx);
        self.drain_file_events();
        self.tick_edit_colors(&ctx);
        self.drain_git_events();
        self.drain_branch_events(&ctx);
        self.drain_preview_events();
        self.prepare_files();
        self.tick_git(&ctx);
        self.tick_search(&ctx);
        self.tick_message_search(&ctx);
        self.prune_term_find();
        self.poll_picker();
        self.tick_detect(&ctx);
        self.tick_stoppers(&ctx);
        self.tick_alerts(&ctx);
        while let Some(clicked) = self.notifier.clicked() {
            let (project, session) = (clicked.project, clicked.session);
            self.apply(&ctx, Action::ShowSession { project, session });
        }
        if self.quick_open.is_none() && !self.modal_open() {
            self.editor_keys = self.focused_editor(&ctx);
        }
        self.hold_close(&ctx);
        self.track_keys(&ctx);
        self.handle_shortcuts(&ctx);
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
        ui::branch_dialogs::show_new_branch(self, &ctx, &mut actions);
        ui::snippet_form::show(self, &ctx, &mut actions);
        ui::close_prompt::show(self, &ctx, &mut actions);
        if !self.close_prompt
            && let Some(id) = self.shown_files_key()
            && let Some(pf) = self.files.get_mut(&id)
        {
            ui::editor::show_questions(&ctx, pf, &mut actions);
        }
        if !self.close_prompt
            && let Some(id) = self.shown_files_key()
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
        }
        let branch_answer = match self.branch_confirm.as_mut() {
            Some(bc) if !self.close_prompt => ui::confirm::show(&ctx, &mut bc.confirm),
            _ => None,
        };
        if let Some(go) = branch_answer {
            self.branch_answer(go);
        }
        if self.add.is_some() {
            ui::add_project::show(self, &ctx, &mut actions);
        }
        if self.quick_open.is_some() {
            // Built only while the commands list shows: it reads the whole screen.
            let entries = match self.quick_open.as_ref().map(QuickOpen::page) {
                Some(Page::Commands) => {
                    commands::ordered(commands::commands(&self.situation()), &self.recent_commands)
                }
                _ => Vec::new(),
            };
            ui::quick_open::show(self, &ctx, &entries, &mut actions);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
        self.tick_exit_after_save(&ctx);
        self.tick_hidden_question(&ctx);
        self.forget_finished_editors(&ctx);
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
        for tab in self.shells.values_mut().flat_map(|tabs| &mut tabs.tabs) {
            tab.term.shutdown();
        }
        // The sessions end with their terminals. Anything else they started (a browser
        // opened for a login) should stay open after a normal exit.
        blaze_term::keep_other_programs_on_exit();
    }
}

/// Fewest seconds between two counts of the project screen's branch folders: a running
/// session changes the session list often, and each count runs git in every folder.
const COUNT_GAP: Duration = Duration::from_secs(2);

/// When to count the branch folders again: None while nothing `changed` or the last count
/// is still running (`counting`); else after what is left of [`COUNT_GAP`] since the last
/// count (`since`).
fn count_wait(changed: bool, counting: bool, since: Option<Duration>) -> Option<Duration> {
    if !changed || counting {
        return None;
    }
    Some(since.map_or(Duration::ZERO, |since| COUNT_GAP.saturating_sub(since)))
}

/// What the user calls a branch folder: its branch, or its folder's name when detached.
fn folder_name(folder: &BranchFolder) -> String {
    match &folder.branch {
        Some(branch) => branch.clone(),
        None => (folder.path.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder.label().to_owned()),
    }
}

/// The files-panel state for folder `root`, if it has one.
fn files_for_root<'a>(
    files: &'a mut HashMap<String, ProjectFiles>,
    root: &Path,
) -> Option<&'a mut ProjectFiles> {
    files.values_mut().find(|pf| pf.tree.root == root)
}

/// The key of a project's files-panel state for `folder`: the project id for the project
/// folder, `"<id>|<folder>"` for one of its branch folders.
/// The files state other than `key` editing `path` (opening or open), if any.
pub fn edited_elsewhere<'a>(
    files: &'a HashMap<String, ProjectFiles>,
    key: &str,
    path: &Path,
) -> Option<&'a str> {
    (files.iter())
        .find(|(k, pf)| {
            *k != key
                && pf
                    .open
                    .get(path)
                    .is_some_and(|f| !matches!(f.edit, Edit::Off))
        })
        .map(|(k, _)| k.as_str())
}

/// The first file asking a question (files state key, path) in a files state that isn't
/// `shown` but that `can_show` can bring into view: none while the shown one asks.
pub fn hidden_question(
    files: &HashMap<String, ProjectFiles>,
    shown: Option<&str>,
    can_show: impl Fn(&str) -> bool,
) -> Option<(String, PathBuf)> {
    if shown
        .and_then(|k| files.get(k))
        .is_some_and(ProjectFiles::asking)
    {
        return None;
    }
    let mut asking: Vec<(String, PathBuf)> = (files.iter())
        .filter(|(k, _)| Some(k.as_str()) != shown && can_show(k))
        .flat_map(|(k, pf)| {
            (pf.open.iter())
                .filter(|(_, f)| matches!(&f.edit, Edit::On(ed) if ed.ask.is_some()))
                .map(|(p, _)| (k.clone(), p.clone()))
        })
        .collect();
    asking.sort();
    asking.into_iter().next()
}

pub fn files_key(project_id: &str, project: &Path, folder: &Path) -> String {
    if same_path(folder, project) {
        project_id.to_owned()
    } else {
        format!("{project_id}|{}", blaze_sessions::paths::normalize(folder))
    }
}

/// Ask the files worker for what a change on disk needs: folders to list, files to read.
fn send_refresh(tx: &crossbeam_channel::Sender<FilesCmd>, root: PathBuf, refresh: Refresh) {
    for dir in refresh.list {
        let _ = tx.send(FilesCmd::List {
            root: root.clone(),
            dir,
        });
    }
    for (path, version) in refresh.load {
        let _ = tx.send(FilesCmd::Load { path, version });
    }
    for path in refresh.edit {
        let _ = tx.send(FilesCmd::ReadForEdit { path });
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
    external::detach(&mut command);
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn a_file_is_edited_in_one_place_at_a_time() {
        // shop-app and shop-app/web are both projects: one file, two files states.
        let path = PathBuf::from("/w/shop-app/web/main.rs");
        let mut files = HashMap::new();
        for key in ["p1", "p2"] {
            let mut pf = ProjectFiles::new(PathBuf::from("/w"));
            pf.open.insert(path.clone(), OpenFile::default());
            files.insert(key.to_owned(), pf);
        }
        assert_eq!(edited_elsewhere(&files, "p2", &path), None);
        files
            .get_mut("p1")
            .unwrap()
            .open
            .get_mut(&path)
            .unwrap()
            .edit = Edit::Opening(None);
        assert_eq!(edited_elsewhere(&files, "p2", &path), Some("p1"));
        assert_eq!(
            edited_elsewhere(&files, "p1", &path),
            None,
            "its own editor"
        );
    }

    #[test]
    fn a_question_in_a_hidden_project_is_found() {
        // Save all saved shop-app's main.rs while try-redis was shown; it asks Overwrite.
        use crate::files::edit_text::{ForEdit, decode};
        use crate::files::editing::{Ask, Editing};
        let path = PathBuf::from("/w/shop-app/main.rs");
        let mut files = HashMap::new();
        for key in ["shop-app", "try-redis"] {
            files.insert(key.to_owned(), ProjectFiles::new(PathBuf::from("/w")));
        }
        let any = |_: &str| true;
        assert_eq!(hidden_question(&files, Some("try-redis"), any), None);
        let open = |files: &mut HashMap<String, ProjectFiles>, key: &str, path: &PathBuf| {
            let read = ForEdit {
                raw: decode(b"a").unwrap(),
                bytes: b"a".to_vec(),
                read_only: false,
            };
            let mut ed = Editing::new(read, None);
            ed.ask = Some(Ask::Overwrite);
            let file = OpenFile {
                edit: Edit::On(Box::new(ed)),
                ..Default::default()
            };
            let pf = (files.entry(key.to_owned()))
                .or_insert_with(|| ProjectFiles::new(PathBuf::from("/w")));
            pf.open.insert(path.clone(), file);
        };
        open(&mut files, "shop-app", &path);
        assert_eq!(
            hidden_question(&files, Some("try-redis"), any),
            Some(("shop-app".to_owned(), path.clone()))
        );
        assert_eq!(
            hidden_question(&files, Some("shop-app"), any),
            None,
            "shown"
        );
        // A branch folder with no session to select can't be shown: the next one can.
        let fix = PathBuf::from("/w/shop-app-fix-login/main.rs");
        open(&mut files, "shop-app|/w/shop-app-fix-login", &fix);
        let main_only = |k: &str| !k.contains('|');
        assert_eq!(
            hidden_question(&files, Some("try-redis"), main_only),
            Some(("shop-app".to_owned(), path))
        );
        files.remove("shop-app");
        assert_eq!(hidden_question(&files, Some("try-redis"), main_only), None);
    }

    #[test]
    fn branch_folders_are_counted_one_batch_at_a_time_and_not_too_often() {
        let secs = Duration::from_secs_f32;
        assert_eq!(count_wait(false, false, None), None);
        assert_eq!(count_wait(true, true, None), None);
        assert_eq!(count_wait(true, false, None), Some(Duration::ZERO));
        assert_eq!(count_wait(true, false, Some(secs(0.5))), Some(secs(1.5)));
        assert_eq!(
            count_wait(true, false, Some(secs(3.0))),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn files_state_is_kept_per_folder() {
        let p = Path::new("/w/shop-app");
        assert_eq!(files_key("p1", p, p), "p1");
        assert_eq!(files_key("p1", p, Path::new("/w/shop-app/")), "p1");
        let k = files_key("p1", p, Path::new("/w/shop-app.worktrees/fix-login"));
        assert!(k.starts_with("p1|") && k.ends_with("fix-login"), "{k}");
    }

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
