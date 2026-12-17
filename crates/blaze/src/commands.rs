//! The command palette's list: every action that can run now, as rows. Plain data in, plain
//! rows out, so tests can check what shows in each situation.

use std::path::PathBuf;

use crate::app::Action;
use crate::config::{Mode, ThemeChoice};
use crate::external::reveal_label;
use crate::git::state::{GitAction, View};
use crate::shortcuts::{Shortcut, label};
use crate::ui::file_menu::mention;

/// What is on screen, as far as the palette cares.
#[derive(Default)]
pub struct Situation {
    pub mode: Mode,
    /// Write shortcuts for macOS (Cmd).
    pub mac: bool,
    /// Every project in sidebar order: (id, name).
    pub projects: Vec<(String, String)>,
    /// The project on screen (its id), whatever the mode.
    pub project: Option<String>,
    /// The session on screen in that project.
    pub session: Option<String>,
    /// That session has a terminal in Blaze (running or ended).
    pub session_terminal: bool,
    /// That session has history on disk, so it can be forked.
    pub session_saved: bool,
    /// Its `claude` runs, so Add to Claude can type into it.
    pub claude_ready: bool,
    /// Running sessions of every project, in sidebar order.
    pub running: Vec<RunningSession>,
    /// The files panel is shown and has a tab in front.
    pub front_tab: bool,
    /// That tab is a file.
    pub front_file: Option<FrontFile>,
    /// The editor's name ("VS Code").
    pub editor: Option<String>,
    /// None: not a git repository (or still loading). Some(true): Pull, Push and Sync can run.
    pub git: Option<bool>,
    pub theme: ThemeChoice,
    /// Every server: (id, name, connected).
    pub servers: Vec<(String, String, bool)>,
    /// The snippets Run works for now: (id, name).
    pub snippets: Vec<(String, String)>,
    /// The project on screen can have branch folders (Code mode, its folder is there).
    pub can_branch: bool,
    /// Some open file, in any project, has unsaved changes.
    pub unsaved: bool,
}

pub struct RunningSession {
    pub project: String,
    pub project_name: String,
    pub session: String,
    pub title: String,
    pub needs_you: bool,
}

#[derive(Default)]
pub struct FrontFile {
    pub path: PathBuf,
    /// The path inside the project, with `/`.
    pub relative: String,
    /// ✎ Edit would work on it now.
    pub can_edit: bool,
    pub editing: bool,
    /// Being edited, with unsaved changes.
    pub dirty: bool,
}

/// What a row does when picked.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// Show the file list in the same box (the `>` goes).
    GoToFile,
    Actions(Vec<Action>),
}

pub struct Entry {
    /// For "recently used": stays the same while the row means the same thing.
    pub id: String,
    pub label: String,
    pub keys: Option<String>,
    pub needs_you: bool,
    pub run: Run,
}

/// Most recent commands kept.
pub const RECENT: usize = 5;

/// The rows that can run in situation `s`, in the palette's order.
pub fn commands(s: &Situation) -> Vec<Entry> {
    let code = s.mode == Mode::Code;
    let key = |shortcut: Shortcut| Some(label(shortcut, s.mac));
    let mut list = Rows::default();
    let project = s.project.as_deref().filter(|_| code);

    // Sessions
    if project.is_some() {
        list.add(
            "new-session",
            "New session",
            key(Shortcut::NewSession),
            vec![Action::NewSession],
        );
    }
    if let Some(project) = project.filter(|_| s.can_branch) {
        list.add(
            "session-new-branch",
            "Session: New on its own branch…",
            None,
            vec![Action::OpenNewBranch(project.into())],
        );
    }
    if let Some(session) = s.session.as_deref().filter(|_| code) {
        // Forking needs the session's history on disk.
        if s.session_saved {
            let fork = vec![Action::Fork(session.into())];
            list.add("session-fork", "Session: Fork", None, fork);
        }
        list.add(
            "session-copy-id",
            "Session: Copy ID",
            None,
            vec![Action::CopyId(session.into())],
        );
        if s.session_terminal {
            let keys = key(Shortcut::Search);
            list.add(
                "session-find",
                "Session: Find in output",
                keys,
                vec![Action::FindInSession],
            );
        }
    }
    if code && !s.running.is_empty() {
        let next = key(Shortcut::NextRunning);
        list.add(
            "next-running",
            "Next running session",
            next,
            vec![Action::StepRunning(true)],
        );
        let prev = key(Shortcut::PrevRunning);
        list.add(
            "prev-running",
            "Previous running session",
            prev,
            vec![Action::StepRunning(false)],
        );
    }

    // Go to
    if project.is_some() {
        list.push(Entry {
            id: "go-to-file".into(),
            label: "Go to file…".into(),
            keys: key(Shortcut::QuickOpen),
            needs_you: false,
            run: Run::GoToFile,
        });
    }
    for (i, (id, name)) in s.projects.iter().enumerate() {
        let keys = if code && i < 9 {
            key(Shortcut::Project(i))
        } else {
            None
        };
        let run = vec![
            Action::SetMode(Mode::Code),
            Action::SelectProject(id.clone()),
        ];
        list.add(
            &format!("project:{id}"),
            &format!("Go to project: {name}"),
            keys,
            run,
        );
    }
    for r in &s.running {
        list.push(Entry {
            id: format!("session:{}", r.session),
            label: format!("Go to session: {} — {}", r.title, r.project_name),
            keys: None,
            needs_you: r.needs_you,
            run: Run::Actions(vec![Action::ShowSession {
                project: r.project.clone(),
                session: r.session.clone(),
            }]),
        });
    }

    // Project
    if code {
        list.add(
            "project-add",
            "Project: Add…",
            None,
            vec![Action::OpenAddProject],
        );
    }
    if let Some(id) = project {
        list.add(
            "project-rename",
            "Project: Rename",
            None,
            vec![Action::StartRename(id.into())],
        );
        let reveal = vec![Action::RevealProject(id.into())];
        list.add("project-reveal", "Project: Reveal folder", None, reveal);
    }

    // The file in front
    if let Some(file) = s.front_file.as_ref().filter(|_| code) {
        let typable = !file.relative.chars().any(char::is_control);
        if s.claude_ready && typable {
            let text = mention(&file.relative, None);
            list.add(
                "file-add",
                "File: Add to Claude",
                None,
                vec![Action::AddToClaude(text)],
            );
        }
        if file.dirty {
            let save = vec![Action::SaveFile(file.path.clone())];
            list.add("file-save", "File: Save", key(Shortcut::Save), save);
        }
        if file.editing {
            let done = vec![Action::DoneEditing(file.path.clone())];
            list.add("file-done", "File: Done editing", None, done);
        } else if file.can_edit {
            let edit = vec![Action::EditFile {
                path: file.path.clone(),
                line: None,
            }];
            list.add("file-edit", "File: Edit in Blaze", None, edit);
        }
        if let Some(editor) = &s.editor {
            let open = vec![Action::OpenInEditor(file.path.clone(), None)];
            list.add(
                "file-editor",
                &format!("File: Open in {editor}"),
                None,
                open,
            );
        }
        let reveal = vec![Action::RevealItem(file.path.clone())];
        list.add(
            "file-reveal",
            &format!("File: {}", reveal_label()),
            None,
            reveal,
        );
        let copy = vec![Action::CopyText(file.path.display().to_string())];
        list.add("file-copy-path", "File: Copy path", None, copy);
        list.add(
            "file-find",
            "File: Find in file",
            key(Shortcut::Find),
            vec![Action::FindInTab],
        );
    }
    if s.unsaved {
        list.add(
            "file-save-all",
            "File: Save all",
            None,
            vec![Action::SaveAll],
        );
    }
    if code && s.front_tab {
        list.add(
            "close-tab",
            "Close tab",
            key(Shortcut::CloseTab),
            vec![Action::CloseTab],
        );
    }

    // The right panel and the terminal panel
    if project.is_some() {
        let keys = key(Shortcut::Search);
        list.add(
            "find-in-files",
            "Find in files",
            keys,
            vec![Action::FindInFiles],
        );
    }
    if project.is_some() || !code {
        let label = if code {
            "Show or hide files panel"
        } else {
            "Show or hide snippets panel"
        };
        list.add(
            "toggle-panel",
            label,
            key(Shortcut::ToggleFiles),
            vec![Action::ToggleFiles],
        );
    }
    if project.is_some() {
        let keys = key(Shortcut::ToggleShells);
        list.add(
            "toggle-terminal",
            "Show or hide terminal panel",
            keys,
            vec![Action::ToggleShells],
        );
        list.add(
            "new-terminal",
            "Terminal: New terminal",
            None,
            vec![Action::NewShell],
        );
    }

    // Git
    if let Some(remote_ok) = s.git.filter(|_| project.is_some()) {
        for (id, label, view) in [
            ("git-changes", "Git: Show changes", View::Changes),
            ("git-history", "Git: Show history", View::History),
            ("git-branches", "Git: Show branches", View::Branches),
        ] {
            let run = vec![
                Action::Git(GitAction::Open),
                Action::Git(GitAction::View(view)),
            ];
            list.add(id, label, None, run);
        }
        if remote_ok {
            for (id, label, op) in [
                ("git-pull", "Git: Pull", GitAction::Pull),
                ("git-push", "Git: Push", GitAction::Push),
                ("git-sync", "Git: Sync", GitAction::Sync),
            ] {
                list.add(
                    id,
                    label,
                    None,
                    vec![Action::Git(GitAction::Open), Action::Git(op)],
                );
            }
        }
    }

    // View
    for (id, label, choice) in [
        ("theme:system", "Theme: System", ThemeChoice::System),
        ("theme:light", "Theme: Light", ThemeChoice::Light),
        ("theme:dark", "Theme: Dark", ThemeChoice::Dark),
    ] {
        if choice != s.theme {
            list.add(id, label, None, vec![Action::SetTheme(choice)]);
        }
    }
    let (label, other) = if code {
        ("Switch to SSH mode", Mode::Ssh)
    } else {
        ("Switch to Code mode", Mode::Code)
    };
    list.add("switch-mode", label, None, vec![Action::SetMode(other)]);

    // SSH
    for (id, name, connected) in &s.servers {
        let label = if *connected {
            format!("Go to server: {name}")
        } else {
            format!("Connect to server: {name}")
        };
        let run = vec![
            Action::SetMode(Mode::Ssh),
            Action::ConnectServer(id.clone()),
        ];
        list.add(&format!("server:{id}"), &label, None, run);
    }
    let add_server = vec![Action::SetMode(Mode::Ssh), Action::OpenServerForm(None)];
    list.add("server-add", "Server: Add…", None, add_server);
    for (id, name) in &s.snippets {
        let run = vec![Action::RunSnippet(id.clone())];
        list.add(
            &format!("snippet:{id}"),
            &format!("Run snippet: {name}"),
            None,
            run,
        );
    }
    let add_snippet = vec![Action::SetMode(Mode::Ssh), Action::OpenSnippetForm(None)];
    list.add("snippet-add", "Snippet: Add…", None, add_snippet);
    list.0
}

/// The list being built.
#[derive(Default)]
struct Rows(Vec<Entry>);

impl Rows {
    fn push(&mut self, entry: Entry) {
        self.0.push(entry);
    }

    fn add(&mut self, id: &str, label: &str, keys: Option<String>, actions: Vec<Action>) {
        self.push(Entry {
            id: id.into(),
            label: label.into(),
            keys,
            needs_you: false,
            run: Run::Actions(actions),
        });
    }
}

/// Recent ids first (newest first, gone ones skipped), then the rest in list order.
pub fn ordered(entries: Vec<Entry>, recent: &[String]) -> Vec<Entry> {
    let mut rest: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
    let mut list = Vec::with_capacity(rest.len());
    for id in recent {
        if let Some(slot) = rest
            .iter_mut()
            .find(|e| e.as_ref().is_some_and(|e| &e.id == id))
        {
            list.extend(slot.take());
        }
    }
    list.extend(rest.into_iter().flatten());
    list
}

/// Put `id` first, drop its older copy, keep at most [`RECENT`].
pub fn remember(recent: &mut Vec<String>, id: &str) {
    recent.retain(|r| r != id);
    recent.insert(0, id.to_owned());
    recent.truncate(RECENT);
}

/// The action opens a box or form that takes the keyboard.
pub fn takes_keyboard(action: &Action) -> bool {
    matches!(
        action,
        Action::OpenAddProject
            | Action::StartRename(_)
            | Action::FindInFiles
            | Action::FindInTab
            | Action::FindInSession
            | Action::OpenServerForm(_)
            | Action::OpenSnippetForm(_)
            | Action::OpenNewBranch(_)
            | Action::EditFile { .. }
            | Action::SaveFile(_)
            | Action::DoneEditing(_)
    )
}

/// Where the keyboard goes when the palette closes.
#[derive(Debug, PartialEq, Eq)]
pub enum KeysTo {
    Terminal,
    /// The editor that had the keyboard before the palette opened.
    Editor,
    /// The command opens a box (or the editor) that takes the keyboard itself.
    Itself,
}

/// After the palette closes, having run `actions` (none for Esc). `editor_had_keys`: an
/// editor had the keyboard when the palette opened.
pub fn keys_after(actions: &[Action], editor_had_keys: bool) -> KeysTo {
    if actions.iter().any(takes_keyboard) {
        KeysTo::Itself
    } else if editor_had_keys {
        KeysTo::Editor
    } else {
        KeysTo::Terminal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Situation {
        Situation {
            projects: vec![("p1".into(), "alpha".into()), ("p2".into(), "beta".into())],
            project: Some("p1".into()),
            session: Some("s1".into()),
            session_terminal: true,
            session_saved: true,
            claude_ready: true,
            running: vec![RunningSession {
                project: "p2".into(),
                project_name: "beta".into(),
                session: "s9".into(),
                title: "Fix login".into(),
                needs_you: true,
            }],
            front_tab: true,
            front_file: Some(FrontFile {
                path: PathBuf::from("/p/src/main.rs"),
                relative: "src/main.rs".into(),
                can_edit: true,
                ..Default::default()
            }),
            editor: Some("VS Code".into()),
            git: Some(true),
            servers: vec![("v1".into(), "web".into(), false)],
            can_branch: true,
            ..Default::default()
        }
    }

    fn has(s: &Situation, label: &str) -> bool {
        labels(s).iter().any(|l| l == label)
    }

    #[test]
    fn a_branch_session_can_start_from_the_palette_only_where_allowed() {
        let label = "Session: New on its own branch…";
        assert!(has(&full(), label));
        let cant = Situation {
            can_branch: false,
            ..full()
        };
        assert!(!has(&cant, label));
        assert_eq!(
            find(&full(), label).run,
            Run::Actions(vec![Action::OpenNewBranch("p1".into())])
        );
        assert!(takes_keyboard(&Action::OpenNewBranch("p1".into())));
    }

    fn labels(s: &Situation) -> Vec<String> {
        commands(s).into_iter().map(|e| e.label).collect()
    }

    fn find(s: &Situation, label: &str) -> Entry {
        commands(s)
            .into_iter()
            .find(|e| e.label == label)
            .unwrap_or_else(|| panic!("no row {label:?}"))
    }

    #[test]
    fn every_group_is_listed_in_order_when_everything_can_run() {
        let reveal = format!("File: {}", reveal_label());
        assert_eq!(
            labels(&full()),
            [
                "New session",
                "Session: New on its own branch…",
                "Session: Fork",
                "Session: Copy ID",
                "Session: Find in output",
                "Next running session",
                "Previous running session",
                "Go to file…",
                "Go to project: alpha",
                "Go to project: beta",
                "Go to session: Fix login — beta",
                "Project: Add…",
                "Project: Rename",
                "Project: Reveal folder",
                "File: Add to Claude",
                "File: Edit in Blaze",
                "File: Open in VS Code",
                reveal.as_str(),
                "File: Copy path",
                "File: Find in file",
                "Close tab",
                "Find in files",
                "Show or hide files panel",
                "Show or hide terminal panel",
                "Terminal: New terminal",
                "Git: Show changes",
                "Git: Show history",
                "Git: Show branches",
                "Git: Pull",
                "Git: Push",
                "Git: Sync",
                "Theme: Light",
                "Theme: Dark",
                "Switch to SSH mode",
                "Connect to server: web",
                "Server: Add…",
                "Snippet: Add…",
            ]
        );
    }

    #[test]
    fn shortcuts_show_the_form_that_works_from_a_terminal() {
        let s = full();
        let keys = |label| find(&s, label).keys;
        assert_eq!(keys("New session").as_deref(), Some("Ctrl+Shift+N"));
        assert_eq!(keys("Go to project: beta").as_deref(), Some("Ctrl+2"));
        assert_eq!(keys("Go to file…").as_deref(), Some("Ctrl+P"));
        assert_eq!(keys("Close tab").as_deref(), Some("Ctrl+Shift+W"));
        assert_eq!(
            keys("Session: Find in output").as_deref(),
            Some("Ctrl+Shift+F")
        );
        assert_eq!(keys("Project: Rename"), None);
        let mac = Situation {
            mac: true,
            ..full()
        };
        assert_eq!(find(&mac, "New session").keys.as_deref(), Some("Cmd+N"));
    }

    #[test]
    fn what_each_command_runs() {
        use Action::*;
        let s = full();
        let runs = |label| find(&s, label).run;
        assert_eq!(runs("New session"), Run::Actions(vec![NewSession]));
        assert_eq!(runs("Go to file…"), Run::GoToFile);
        assert_eq!(
            runs("Go to project: beta"),
            Run::Actions(vec![SetMode(Mode::Code), SelectProject("p2".into())])
        );
        assert_eq!(
            runs("Go to session: Fix login — beta"),
            Run::Actions(vec![ShowSession {
                project: "p2".into(),
                session: "s9".into()
            }])
        );
        assert!(find(&s, "Go to session: Fix login — beta").needs_you);
        assert_eq!(
            runs("File: Add to Claude"),
            Run::Actions(vec![AddToClaude("@src/main.rs ".into())])
        );
        assert_eq!(
            runs("Git: Pull"),
            Run::Actions(vec![Git(GitAction::Open), Git(GitAction::Pull)])
        );
        assert_eq!(
            runs("Git: Show history"),
            Run::Actions(vec![
                Git(GitAction::Open),
                Git(GitAction::View(View::History))
            ])
        );
        assert_eq!(
            runs("Connect to server: web"),
            Run::Actions(vec![SetMode(Mode::Ssh), ConnectServer("v1".into())])
        );
        assert_eq!(
            runs("Theme: Dark"),
            Run::Actions(vec![SetTheme(ThemeChoice::Dark)])
        );
        assert_eq!(
            runs("Project: Rename"),
            Run::Actions(vec![StartRename("p1".into())])
        );
    }

    #[test]
    fn without_a_project_only_the_global_commands_show() {
        assert_eq!(
            labels(&Situation::default()),
            [
                "Project: Add…",
                "Theme: Light",
                "Theme: Dark",
                "Switch to SSH mode",
                "Server: Add…",
                "Snippet: Add…",
            ]
        );
    }

    #[test]
    fn commands_hide_what_cannot_run() {
        let has = |s: &Situation, prefix: &str| labels(s).iter().any(|l| l.starts_with(prefix));
        let no_file = Situation {
            front_file: None,
            ..full()
        };
        assert!(!has(&no_file, "File:") && has(&no_file, "Close tab"));
        let no_tab = Situation {
            front_file: None,
            front_tab: false,
            ..full()
        };
        assert!(!has(&no_tab, "Close tab"));
        let no_session = Situation {
            session: None,
            session_terminal: false,
            ..full()
        };
        // Starting one on its own branch is about the project, not the shown session.
        let session_rows: Vec<String> = labels(&no_session)
            .into_iter()
            .filter(|l| l.starts_with("Session:"))
            .collect();
        assert_eq!(session_rows, ["Session: New on its own branch…"]);
        // Just started, nothing sent yet: no history to fork from.
        let fresh = Situation {
            session_saved: false,
            ..full()
        };
        assert!(!has(&fresh, "Session: Fork") && has(&fresh, "Session: Copy ID"));
        assert!(!has(
            &Situation {
                git: None,
                ..full()
            },
            "Git:"
        ));
        let busy = Situation {
            git: Some(false),
            ..full()
        };
        assert!(has(&busy, "Git: Show changes"));
        assert!(!has(&busy, "Git: Pull") && !has(&busy, "Git: Sync"));
        let not_ready = Situation {
            claude_ready: false,
            ..full()
        };
        assert!(!has(&not_ready, "File: Add to Claude"));
        assert!(!has(
            &Situation {
                editor: None,
                ..full()
            },
            "File: Open in"
        ));
        let idle = Situation {
            running: vec![],
            ..full()
        };
        assert!(!has(&idle, "Next running") && !has(&idle, "Go to session"));
        let light = Situation {
            theme: ThemeChoice::Light,
            ..full()
        };
        assert!(!has(&light, "Theme: Light"));
        assert!(has(&light, "Theme: System") && has(&light, "Theme: Dark"));
        let odd = Situation {
            front_file: Some(FrontFile {
                path: "/p/a\nb.rs".into(),
                relative: "a\nb.rs".into(),
                ..Default::default()
            }),
            ..full()
        };
        assert!(!has(&odd, "File: Add to Claude") && has(&odd, "File: Copy path"));
    }

    #[test]
    fn ssh_mode_lists_its_own_commands() {
        let s = Situation {
            mode: Mode::Ssh,
            servers: vec![
                ("v1".into(), "web".into(), true),
                ("v2".into(), "db".into(), false),
            ],
            snippets: vec![("n1".into(), "disk".into())],
            running: vec![],
            ..full()
        };
        assert_eq!(
            labels(&s),
            [
                "Go to project: alpha",
                "Go to project: beta",
                "Show or hide snippets panel",
                "Theme: Light",
                "Theme: Dark",
                "Switch to Code mode",
                "Go to server: web",
                "Connect to server: db",
                "Server: Add…",
                "Run snippet: disk",
                "Snippet: Add…",
            ]
        );
        assert_eq!(find(&s, "Go to project: alpha").keys, None);
        assert_eq!(
            find(&s, "Run snippet: disk").run,
            Run::Actions(vec![Action::RunSnippet("n1".into())])
        );
    }

    fn with_front(can_edit: bool, editing: bool, dirty: bool) -> Situation {
        Situation {
            front_file: Some(FrontFile {
                path: PathBuf::from("/p/src/main.rs"),
                relative: "src/main.rs".into(),
                can_edit,
                editing,
                dirty,
            }),
            ..full()
        }
    }

    fn actions_of(s: &Situation, label: &str) -> Vec<Action> {
        let entry = commands(s).into_iter().find(|e| e.label == label);
        match entry.map(|e| e.run) {
            Some(Run::Actions(list)) => list,
            other => panic!("{label}: {other:?}"),
        }
    }

    #[test]
    fn edit_save_and_done_follow_the_front_file() {
        let file = || PathBuf::from("/p/src/main.rs");
        let shown = |s: &Situation| {
            ["File: Edit in Blaze", "File: Save", "File: Done editing"].map(|l| has(s, l))
        };
        assert_eq!(
            shown(&with_front(false, false, false)),
            [false, false, false]
        );
        assert_eq!(shown(&with_front(true, false, false)), [true, false, false]);
        assert_eq!(shown(&with_front(true, true, false)), [false, false, true]);
        assert_eq!(shown(&with_front(true, true, true)), [false, true, true]);
        let editing = with_front(true, true, true);
        assert_eq!(
            actions_of(&with_front(true, false, false), "File: Edit in Blaze"),
            [Action::EditFile {
                path: file(),
                line: None
            }]
        );
        assert_eq!(
            actions_of(&editing, "File: Save"),
            [Action::SaveFile(file())]
        );
        assert_eq!(
            actions_of(&editing, "File: Done editing"),
            [Action::DoneEditing(file())]
        );
        let save = commands(&editing)
            .into_iter()
            .find(|e| e.label == "File: Save")
            .unwrap();
        assert_eq!(save.keys.as_deref(), Some("Ctrl+S"));
        let labels = labels(&editing);
        let add = labels
            .iter()
            .position(|l| l == "File: Add to Claude")
            .unwrap();
        assert_eq!(labels[add + 1], "File: Save");
    }

    #[test]
    fn save_all_shows_when_anything_is_unsaved() {
        assert!(!has(&full(), "File: Save all"));
        let unsaved = Situation {
            unsaved: true,
            front_file: None,
            front_tab: false,
            ..full()
        };
        assert!(has(&unsaved, "File: Save all"));
        assert_eq!(actions_of(&unsaved, "File: Save all"), [Action::SaveAll]);
    }

    #[test]
    fn the_keyboard_goes_back_where_it_was() {
        let copy = Action::CopyText("x".into());
        // Esc, or a command that opens nothing: back to the editor that had the keyboard.
        assert_eq!(keys_after(&[], true), KeysTo::Editor);
        assert_eq!(keys_after(&[Action::SaveAll], true), KeysTo::Editor);
        assert_eq!(keys_after(&[], false), KeysTo::Terminal);
        assert_eq!(
            keys_after(std::slice::from_ref(&copy), false),
            KeysTo::Terminal
        );
        // A command with a box (or the editor) of its own keeps it.
        assert_eq!(keys_after(&[Action::FindInFiles], true), KeysTo::Itself);
        assert_eq!(
            keys_after(&[Action::SaveFile("/p/a.rs".into())], false),
            KeysTo::Itself
        );
    }

    #[test]
    fn editing_commands_keep_the_keyboard_off_the_terminal() {
        let path = PathBuf::from("/p/a.rs");
        for action in [
            Action::EditFile {
                path: path.clone(),
                line: None,
            },
            Action::SaveFile(path.clone()),
            Action::DoneEditing(path),
        ] {
            assert!(takes_keyboard(&action), "{action:?}");
        }
    }

    #[test]
    fn nothing_in_the_list_ends_or_deletes_anything() {
        let ssh = Situation {
            mode: Mode::Ssh,
            servers: vec![("v1".into(), "web".into(), true)],
            snippets: vec![("n1".into(), "disk".into())],
            ..full()
        };
        for s in [full(), ssh] {
            for entry in commands(&s) {
                let Run::Actions(list) = entry.run else {
                    continue;
                };
                for a in list {
                    assert!(
                        !matches!(
                            a,
                            Action::Stop(_)
                                | Action::RemoveProject(_)
                                | Action::RemoveServer(_)
                                | Action::RemoveSnippet(_)
                                | Action::DisconnectServer(_)
                                | Action::ConfirmExit
                                | Action::Git(GitAction::AskDiscard(_))
                                | Action::Git(GitAction::AskAbort)
                                | Action::DiscardEdits(_)
                                | Action::Overwrite(_)
                        ),
                        "{} runs {a:?}",
                        entry.label
                    );
                }
            }
        }
    }

    #[test]
    fn recently_used_commands_come_first_newest_first() {
        let mut recent = Vec::new();
        remember(&mut recent, "theme:dark");
        remember(&mut recent, "new-session");
        remember(&mut recent, "theme:dark");
        assert_eq!(recent, ["theme:dark", "new-session"]);
        let list = ordered(commands(&full()), &recent);
        let first: Vec<&str> = list.iter().take(3).map(|e| e.label.as_str()).collect();
        assert_eq!(
            first,
            [
                "Theme: Dark",
                "New session",
                "Session: New on its own branch…"
            ]
        );
        assert_eq!(list.len(), commands(&full()).len());
    }

    #[test]
    fn only_five_recent_commands_are_kept() {
        let mut recent = Vec::new();
        for id in ["a", "b", "c", "d", "e", "f", "g"] {
            remember(&mut recent, id);
        }
        assert_eq!(recent, ["g", "f", "e", "d", "c"]);
    }

    #[test]
    fn recent_ids_that_are_gone_are_skipped() {
        let all = commands(&full());
        let list = ordered(
            commands(&full()),
            &["project:gone".into(), "new-session".into()],
        );
        assert_eq!(list[0].label, "New session");
        assert_eq!(list.len(), all.len());
    }

    #[test]
    fn commands_that_open_a_box_keep_the_keyboard() {
        use Action::*;
        for a in [
            OpenAddProject,
            StartRename("p1".into()),
            FindInFiles,
            FindInTab,
            FindInSession,
            OpenServerForm(None),
            OpenSnippetForm(None),
        ] {
            assert!(takes_keyboard(&a), "{a:?}");
        }
        for a in [
            NewSession,
            ToggleFiles,
            Git(GitAction::Pull),
            SetMode(Mode::Ssh),
        ] {
            assert!(!takes_keyboard(&a), "{a:?}");
        }
    }
}
