# Command Palette Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ctrl+Shift+P opens the Ctrl+P box with `>` typed and lists every Blaze action that can run now, with its shortcut; Enter runs it.

**Architecture:** A new pure module `commands.rs` turns a plain snapshot of what is on screen (`Situation`) into rows (`Entry`), each carrying the existing `Action`s it runs. The Ctrl+P box (`ui/quick_open.rs`) gets a second page: a query starting with `>` lists commands, anything else lists files. Shortcut-only jobs (toggle the files panel, close a tab, find…) become `Action`s so both the keys and the palette run them.

**Tech Stack:** Rust 2024, egui/eframe 0.38, egui_dock 0.23. Tests are `#[cfg(test)]` modules in each file; egui drawing tests use `crate::testutil`.

**Spec:** `docs/superpowers/specs/2026-12-16-command-palette-design.md`

## Global Constraints

- Ctrl+Shift+P opens the commands list everywhere: while Claude's terminal or a shell has the keyboard, and in SSH mode. Ctrl+P opens the files list as today (Code mode, a project picked, no terminal holding Ctrl).
- In the open box, Ctrl+P and Ctrl+Shift+P switch lists; the key of the list already showing closes the box.
- Only commands that can run now are listed.
- Nothing in the palette ends or deletes anything: no Stop, Discard, Disconnect, Remove project/server/snippet, Exit.
- Recent commands: up to 5, newest first, in memory only (never written to `config.toml`).
- Rows show the shortcut form that works while a terminal has the keyboard (`Ctrl+Shift+N`), `Cmd+…` on macOS.
- Copy as written here: labels in Task 2, hint/footer/notes in Task 3.
- Public repo: before every commit grep the staged diff with the private-word pattern and commit only on 0 hits. Never name anything after the private folder; say "scratch". No local paths. No Claude attribution in commit messages.
- Never read the owner's real Blaze config, `~/.claude`, `~/.ssh` or global git config.
- The whole suite and lint stay green: `cargo test --workspace`; at the end `cargo clippy --workspace --all-targets -- -D warnings` for the default target, `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`, and `cargo fmt --check`.
- `App` can't be built in tests (it needs eframe's `CreationContext`). Keep decisions in pure functions that tests can reach; `App` code only gathers state and calls them.

## Review Focus

1. Enter or Esc pressed in the palette reaching Claude or the shell. The box must take them before anything else sees them (guard test in Task 3).
2. The keyboard after a command: a command that opens its own box (Find in files, Rename…) must keep the keyboard in that box; any other command gives it back to the terminal that had it (Task 2 `takes_keyboard` test; wiring in Task 3).
3. The list changing while the box is open (a session ends, Git gets busy): the selection must stay inside the list and Enter must run the row shown (Task 3 test).
4. Long session titles or project names: one line, cut with `…`, never drawn over the shortcut (Task 3 test).
5. A recent command whose target is gone (project removed, server deleted): skipped, no gap, no duplicate (Task 2 test).

---

### Task 1: The palette key, shortcut labels, and actions for shortcut-only jobs

**Files:**
- Modify: `crates/blaze/src/shortcuts.rs`
- Modify: `crates/blaze/src/app.rs` (the `Action` enum, `apply`, `handle_shortcuts`, a new `find_in_session`)

**Interfaces:**
- Produces: `Shortcut::Palette`; `pub fn label(shortcut: Shortcut, mac: bool) -> String` in `shortcuts.rs`.
- Produces: `#[derive(Clone, Debug, PartialEq)]` on `Action`, and new variants `ToggleFiles`, `CloseTab`, `FindInTab`, `FindInSession`, `StepRunning(bool)` (true = next), `SetTheme(ThemeChoice)`.

- [ ] **Step 1: Write the failing tests** in `shortcuts.rs`'s test module

```rust
#[test]
fn ctrl_shift_p_opens_the_palette_even_from_a_terminal() {
    let (taken, left) = press(&[(CTRL_SHIFT, Key::P)], true);
    assert_eq!(taken, [Shortcut::Palette]);
    assert_eq!(left, 0);
    let (taken, _) = press(&[(CTRL_SHIFT, Key::P)], false);
    assert_eq!(taken, [Shortcut::Palette]);
}

#[test]
fn labels_show_the_keys_that_work_from_a_terminal() {
    use Shortcut::*;
    assert_eq!(label(NewSession, false), "Ctrl+Shift+N");
    assert_eq!(label(QuickOpen, false), "Ctrl+P");
    assert_eq!(label(Palette, false), "Ctrl+Shift+P");
    assert_eq!(label(ToggleFiles, false), "Ctrl+Shift+B");
    assert_eq!(label(CloseTab, false), "Ctrl+Shift+W");
    assert_eq!(label(Project(1), false), "Ctrl+2");
    assert_eq!(label(PrevRunning, false), "Ctrl+Shift+[");
    assert_eq!(label(NextRunning, false), "Ctrl+Shift+]");
    assert_eq!(label(ToggleShells, false), "Ctrl+Shift+`");
    assert_eq!(label(Search, false), "Ctrl+Shift+F");
    assert_eq!(label(Find, false), "Ctrl+F");
}

#[test]
fn mac_labels_use_cmd_without_the_extra_shift() {
    use Shortcut::*;
    assert_eq!(label(NewSession, true), "Cmd+N");
    assert_eq!(label(Palette, true), "Cmd+Shift+P");
    assert_eq!(label(Project(0), true), "Cmd+1");
    assert_eq!(label(ToggleShells, true), "Cmd+`");
    assert_eq!(label(Search, true), "Cmd+Shift+F");
    assert_eq!(label(NextRunning, true), "Cmd+Shift+]");
}
```

The existing `ctrl_letters_work_when_the_terminal_is_not_focused` keeps asserting that plain Ctrl+P is `QuickOpen`.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze shortcuts::`
Expected: compile error, `no variant named Palette` / `cannot find function label`.

- [ ] **Step 3: Implement**

- `take`: drop `Key::P` from the letter loop. Handle it like `Key::F`: `take(ctrl_shift, P)` gives `Palette`; otherwise `!terminal_keeps_ctrl && take(ctrl, P)` gives `QuickOpen`.
- `label`: the values in the tests. On Windows and Linux, N/B/W/` get `Ctrl+Shift+`, P gives `Ctrl+P`, digits give `Ctrl+<n+1>`, and F gives `Ctrl+F`. On a Mac, use `Cmd+` with the plain key, except that Palette, Search and the brackets keep their Shift.
- `app.rs`:
  - Add `#[derive(Clone, Debug, PartialEq)]` and the six new `Action` variants. Handle them in `apply` by moving the bodies from `handle_shortcuts`:
    - `ToggleFiles`: flip `right_open` and set `cfg_dirty`.
    - `CloseTab`: only while `right_open`.
    - `FindInTab` → `find_in_tab()`.
    - `StepRunning(f)` → `step_running(f)`.
  - `SetTheme(choice)`: the `CycleTheme` body with `choice` instead of `next()`.
  - `FindInSession` → new `fn find_in_session(&mut self)`:
    - Code mode only.
    - The shown session's `Live` terminal: open its `term_find` bar (`open_now`) and call `ui::session_view::search_again`, as `find_in_terminal` does.
  - In `handle_shortcuts`, route ToggleFiles, CloseTab and the brackets through `self.apply(ctx, Action::…)`. Keep SSH mode's own ToggleFiles line as it is.
  - Until Task 3, `Shortcut::Palette` calls `self.toggle_quick_open()`, today's Ctrl+Shift+P behaviour, so nothing changes for the owner mid-plan. Also skip closing the box for it: `if !matches!(shortcut, Shortcut::QuickOpen | Shortcut::Palette)`.

- [ ] **Step 4: Run the tests and the suite**

Run: `cargo test -p blaze shortcuts::` then `cargo test --workspace`
Expected: the 3 new tests pass; suite 743/743 (740 + 3).

- [ ] **Step 5: Commit** (after the private-word check): `Command palette batch: the palette key, shortcut labels, and actions for shortcut-only jobs`

---

### Task 2: The command list

**Files:**
- Create: `crates/blaze/src/commands.rs` (add `mod commands;` in `main.rs`)
- Modify: `crates/blaze/src/app.rs` (new `pub fn situation(&mut self) -> commands::Situation`)

**Interfaces:**
- Consumes: `shortcuts::label`, `Shortcut`, the Task 1 `Action` variants, `ui::file_menu::mention`, `external::reveal_label`, `config::{Mode, ThemeChoice}`, `git::state::{GitAction, View}`.
- Produces:

```rust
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
}
pub struct RunningSession { pub project: String, pub project_name: String, pub session: String, pub title: String, pub needs_you: bool }
pub struct FrontFile { pub path: PathBuf, pub relative: String }

#[derive(Clone, Debug, PartialEq)]
pub enum Run { GoToFile, Actions(Vec<Action>) }

pub struct Entry {
    /// For "recently used": stays the same while the row means the same thing.
    pub id: String,
    pub label: String,
    pub keys: Option<String>,
    pub needs_you: bool,
    pub run: Run,
}

pub fn commands(s: &Situation) -> Vec<Entry>;
/// Recent ids first (newest first, gone ones skipped), then the rest in list order.
pub fn ordered(entries: Vec<Entry>, recent: &[String]) -> Vec<Entry>;
/// Put `id` first, drop its older copy, keep at most RECENT (5).
pub fn remember(recent: &mut Vec<String>, id: &str);
/// The action opens a box or form that takes the keyboard.
pub fn takes_keyboard(action: &Action) -> bool;
```

**The list, in order.** "Code" means listed only in Code mode. Keys are `label(…, s.mac)`.

| Label | id | Runs | Listed when |
|---|---|---|---|
| New session | `new-session` | `[NewSession]`, keys NewSession | Code, project |
| Session: Fork | `session-fork` | `[Fork(session)]` | Code, session |
| Session: Copy ID | `session-copy-id` | `[CopyId(session)]` | Code, session |
| Session: Find in output | `session-find` | `[FindInSession]`, keys Search | Code, session_terminal |
| Next running session | `next-running` | `[StepRunning(true)]`, keys NextRunning | Code, running not empty |
| Previous running session | `prev-running` | `[StepRunning(false)]`, keys PrevRunning | Code, running not empty |
| Go to file… | `go-to-file` | `GoToFile`, keys QuickOpen | Code, project |
| Go to project: {name} | `project:{id}` | `[SetMode(Code), SelectProject(id)]`, keys Project(i) for i < 9 in Code mode only | each project, both modes |
| Go to session: {title} — {project_name} | `session:{id}` | `[ShowSession{project, session}]`, `needs_you` copied | each running session, both modes |
| Project: Add… | `project-add` | `[OpenAddProject]` | Code |
| Project: Rename | `project-rename` | `[StartRename(project)]` | Code, project |
| Project: Reveal folder | `project-reveal` | `[RevealProject(project)]` | Code, project |
| File: Add to Claude | `file-add` | `[AddToClaude(mention(&relative, None))]` | Code, front_file, claude_ready, no control character in `relative` |
| File: Open in {editor} | `file-editor` | `[OpenInEditor(path, None)]` | Code, front_file, editor |
| File: {reveal_label()} | `file-reveal` | `[RevealItem(path)]` | Code, front_file |
| File: Copy path | `file-copy-path` | `[CopyText(path.display())]` | Code, front_file |
| File: Find in file | `file-find` | `[FindInTab]`, keys Find | Code, front_file |
| Close tab | `close-tab` | `[CloseTab]`, keys CloseTab | Code, front_tab |
| Find in files | `find-in-files` | `[FindInFiles]`, keys Search | Code, project |
| Show or hide files panel / Show or hide snippets panel (SSH) | `toggle-panel` | `[ToggleFiles]`, keys ToggleFiles | Code with project; always in SSH |
| Show or hide terminal panel | `toggle-terminal` | `[ToggleShells]`, keys ToggleShells | Code, project |
| Terminal: New terminal | `new-terminal` | `[NewShell]` (it already opens the panel) | Code, project |
| Git: Show changes / history / branches | `git-changes` / `git-history` / `git-branches` | `[Git(Open), Git(View(…))]` | Code, git is Some |
| Git: Pull / Push / Sync | `git-pull` / `git-push` / `git-sync` | `[Git(Open), Git(Pull/Push/Sync)]` | Code, git == Some(true) |
| Theme: System / Light / Dark | `theme:system` / `theme:light` / `theme:dark` | `[SetTheme(…)]` | every choice except the current one |
| Switch to SSH mode / Switch to Code mode | `switch-mode` | `[SetMode(other)]` | always |
| Connect to server: {name} (Go to server: {name} when connected) | `server:{id}` | `[SetMode(Ssh), ConnectServer(id)]` | each server |
| Server: Add… | `server-add` | `[SetMode(Ssh), OpenServerForm(None)]` | always |
| Run snippet: {name} | `snippet:{id}` | `[RunSnippet(id)]` | each of `s.snippets` |
| Snippet: Add… | `snippet-add` | `[SetMode(Ssh), OpenSnippetForm(None)]` | always |

`takes_keyboard` is true for `OpenAddProject`, `StartRename(_)`, `FindInFiles`, `FindInTab`, `FindInSession`, `OpenServerForm(_)` and `OpenSnippetForm(_)`, and false for everything else.

- [ ] **Step 1: Write the failing tests** in `commands.rs`

Helpers: `full()` is the Code-mode situation below. `labels(s)` maps `commands(s)` to their labels. `find(s, label)` returns the entry with that label.

```rust
fn full() -> Situation {
    Situation {
        projects: vec![("p1".into(), "alpha".into()), ("p2".into(), "beta".into())],
        project: Some("p1".into()),
        session: Some("s1".into()),
        session_terminal: true,
        claude_ready: true,
        running: vec![RunningSession { project: "p2".into(), project_name: "beta".into(),
            session: "s9".into(), title: "Fix login".into(), needs_you: true }],
        front_tab: true,
        front_file: Some(FrontFile { path: PathBuf::from("/p/src/main.rs"), relative: "src/main.rs".into() }),
        editor: Some("VS Code".into()),
        git: Some(true),
        servers: vec![("v1".into(), "web".into(), false)],
        ..Default::default()
    }
}

#[test]
fn every_group_is_listed_in_order_when_everything_can_run() {
    let reveal = format!("File: {}", reveal_label());
    assert_eq!(labels(&full()), [
        "New session", "Session: Fork", "Session: Copy ID", "Session: Find in output",
        "Next running session", "Previous running session", "Go to file…",
        "Go to project: alpha", "Go to project: beta", "Go to session: Fix login — beta",
        "Project: Add…", "Project: Rename", "Project: Reveal folder",
        "File: Add to Claude", "File: Open in VS Code", reveal.as_str(), "File: Copy path",
        "File: Find in file", "Close tab", "Find in files", "Show or hide files panel",
        "Show or hide terminal panel", "Terminal: New terminal",
        "Git: Show changes", "Git: Show history", "Git: Show branches",
        "Git: Pull", "Git: Push", "Git: Sync",
        "Theme: Light", "Theme: Dark", "Switch to SSH mode",
        "Connect to server: web", "Server: Add…", "Snippet: Add…",
    ]);
}

#[test]
fn shortcuts_show_the_form_that_works_from_a_terminal() {
    let s = full();
    assert_eq!(find(&s, "New session").keys.as_deref(), Some("Ctrl+Shift+N"));
    assert_eq!(find(&s, "Go to project: beta").keys.as_deref(), Some("Ctrl+2"));
    assert_eq!(find(&s, "Go to file…").keys.as_deref(), Some("Ctrl+P"));
    assert_eq!(find(&s, "Close tab").keys.as_deref(), Some("Ctrl+Shift+W"));
    assert_eq!(find(&s, "Session: Find in output").keys.as_deref(), Some("Ctrl+Shift+F"));
    assert_eq!(find(&s, "Project: Rename").keys, None);
    let mac = Situation { mac: true, ..full() };
    assert_eq!(find(&mac, "New session").keys.as_deref(), Some("Cmd+N"));
}

#[test]
fn what_each_command_runs() {
    use Action::*;
    let s = full();
    let runs = |label| find(&s, label).run;
    assert_eq!(runs("New session"), Run::Actions(vec![NewSession]));
    assert_eq!(runs("Go to file…"), Run::GoToFile);
    assert_eq!(runs("Go to project: beta"), Run::Actions(vec![SetMode(Mode::Code), SelectProject("p2".into())]));
    assert_eq!(runs("Go to session: Fix login — beta"),
        Run::Actions(vec![ShowSession { project: "p2".into(), session: "s9".into() }]));
    assert!(find(&s, "Go to session: Fix login — beta").needs_you);
    assert_eq!(runs("File: Add to Claude"), Run::Actions(vec![AddToClaude("@src/main.rs ".into())]));
    assert_eq!(runs("Git: Pull"), Run::Actions(vec![Git(GitAction::Open), Git(GitAction::Pull)]));
    assert_eq!(runs("Git: Show history"), Run::Actions(vec![Git(GitAction::Open), Git(GitAction::View(View::History))]));
    assert_eq!(runs("Connect to server: web"), Run::Actions(vec![SetMode(Mode::Ssh), ConnectServer("v1".into())]));
    assert_eq!(runs("Theme: Dark"), Run::Actions(vec![SetTheme(ThemeChoice::Dark)]));
    assert_eq!(runs("Project: Rename"), Run::Actions(vec![StartRename("p1".into())]));
}

#[test]
fn without_a_project_only_the_global_commands_show() {
    assert_eq!(labels(&Situation::default()), [
        "Project: Add…", "Theme: Light", "Theme: Dark", "Switch to SSH mode",
        "Server: Add…", "Snippet: Add…",
    ]);
}

#[test]
fn commands_hide_what_cannot_run() {
    let has = |s: &Situation, prefix: &str| labels(s).iter().any(|l| l.starts_with(prefix));
    let no_file = Situation { front_file: None, ..full() };
    assert!(!has(&no_file, "File:") && has(&no_file, "Close tab"));
    let no_tab = Situation { front_file: None, front_tab: false, ..full() };
    assert!(!has(&no_tab, "Close tab"));
    let no_session = Situation { session: None, session_terminal: false, ..full() };
    assert!(!has(&no_session, "Session:"));
    assert!(!has(&Situation { git: None, ..full() }, "Git:"));
    let busy = Situation { git: Some(false), ..full() };
    assert!(has(&busy, "Git: Show changes") && !has(&busy, "Git: Pull") && !has(&busy, "Git: Sync"));
    assert!(!has(&Situation { claude_ready: false, ..full() }, "File: Add to Claude"));
    assert!(!has(&Situation { editor: None, ..full() }, "File: Open in"));
    let idle = Situation { running: vec![], ..full() };
    assert!(!has(&idle, "Next running") && !has(&idle, "Go to session"));
    let light = Situation { theme: ThemeChoice::Light, ..full() };
    assert!(!has(&light, "Theme: Light") && has(&light, "Theme: System") && has(&light, "Theme: Dark"));
    let odd = Situation { front_file: Some(FrontFile { path: "/p/a\nb.rs".into(), relative: "a\nb.rs".into() }), ..full() };
    assert!(!has(&odd, "File: Add to Claude") && has(&odd, "File: Copy path"));
}

#[test]
fn ssh_mode_lists_its_own_commands() {
    let s = Situation {
        mode: Mode::Ssh,
        servers: vec![("v1".into(), "web".into(), true), ("v2".into(), "db".into(), false)],
        snippets: vec![("n1".into(), "disk".into())],
        running: vec![],
        ..full()
    };
    assert_eq!(labels(&s), [
        "Go to project: alpha", "Go to project: beta", "Show or hide snippets panel",
        "Theme: Light", "Theme: Dark", "Switch to Code mode",
        "Go to server: web", "Connect to server: db", "Server: Add…",
        "Run snippet: disk", "Snippet: Add…",
    ]);
    assert_eq!(find(&s, "Go to project: alpha").keys, None);
    assert_eq!(find(&s, "Run snippet: disk").run, Run::Actions(vec![Action::RunSnippet("n1".into())]));
}

#[test]
fn nothing_in_the_list_ends_or_deletes_anything() {
    let ssh = Situation { mode: Mode::Ssh, servers: vec![("v1".into(), "web".into(), true)],
        snippets: vec![("n1".into(), "disk".into())], ..full() };
    for s in [full(), ssh] {
        for entry in commands(&s) {
            let Run::Actions(list) = entry.run else { continue };
            for a in list {
                assert!(!matches!(a, Action::Stop(_) | Action::RemoveProject(_)
                    | Action::RemoveServer(_) | Action::RemoveSnippet(_)
                    | Action::DisconnectServer(_) | Action::ConfirmExit
                    | Action::Git(GitAction::AskDiscard(_)) | Action::Git(GitAction::AskAbort)),
                    "{} runs {a:?}", entry.label);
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
    assert_eq!(first, ["Theme: Dark", "New session", "Session: Fork"]);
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
    let list = ordered(commands(&full()), &["project:gone".into(), "new-session".into()]);
    assert_eq!(list[0].label, "New session");
    assert_eq!(list.len(), all.len());
}

#[test]
fn commands_that_open_a_box_keep_the_keyboard() {
    use Action::*;
    for a in [OpenAddProject, StartRename("p1".into()), FindInFiles, FindInTab, FindInSession,
              OpenServerForm(None), OpenSnippetForm(None)] {
        assert!(takes_keyboard(&a), "{a:?}");
    }
    for a in [NewSession, ToggleFiles, Git(GitAction::Pull), SetMode(Mode::Ssh)] {
        assert!(!takes_keyboard(&a), "{a:?}");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze commands::`
Expected: compile errors (`commands`, `Situation` not found) until the module skeleton exists; then the assertions fail.

- [ ] **Step 3: Implement `commands.rs`** as in the table, and `App::situation(&mut self) -> Situation` in `app.rs`:

| Field | Filled from |
|---|---|
| `mac` | `cfg!(target_os = "macos")` |
| `project` | the active project id, if it is still in `cfg` |
| `session` | `shown_session()` |
| `session_terminal` | that session has a `Live` |
| `claude_ready` | `shown_live_running().is_some()` |
| `running` | the order `step_running` uses: per project, running `Live`s, newest started first. Title from `session_title`, `needs_you` from `Live::needs_you()` |
| `front_tab` / `front_file` | only while `right_open`. Use the active project's `dock.find_active_focused()`. `relative` is `files::listing::to_relative(&root, &path)`, or the full path |
| `editor` | `self.editor`'s name |
| `git` | `Some(remote_ops().is_ok() && idle())` when the repo is `RepoState::Ready`, else None |
| `theme` | `cfg.ui.theme` |
| `servers` | `cfg.servers`, with `ssh_running(id)` as connected |
| `snippets` | only in SSH mode with the active server connected: the snippets whose `server` is None or that server |

`situation()` isn't used until Task 3; a dead-code warning here is expected and goes away then.

- [ ] **Step 4: Run the tests and the suite**

Run: `cargo test -p blaze commands::` then `cargo test --workspace`
Expected: 11 new tests pass; suite 754/754.

- [ ] **Step 5: Commit**: `Command palette batch: the list of commands that can run now`

---

### Task 3: The palette box

**Files:**
- Modify: `crates/blaze/src/ui/quick_open.rs`
- Modify: `crates/blaze/src/app.rs` (`RunCommand`, `recent_commands`, `palette_key`, `handle_shortcuts`, the `ui()` loop)

**Interfaces:**
- Consumes: Task 2's `Entry`, `Run`, `commands`, `ordered`, `remember`, `takes_keyboard`, `App::situation`.
- Produces:
  - `pub enum Page { Files, Commands }` (Clone, Copy, Debug, PartialEq, Eq).
  - `QuickOpen::new(project: Option<String>, page: Page)`, `page(&self) -> Page`, `switch(&mut self, page: Page) -> bool` (true: close), `refresh_commands(&mut self, entries: &[Entry])`, and the field `pub command_hits: Vec<Hit>`.
  - `pub fn opens(page: Page, mode: Mode, has_files: bool) -> bool`.
  - `pub fn take_list_keys(ctx: &egui::Context) -> ListKeys`, where `ListKeys { up, down, enter, escape: bool }`.
  - `show(app, ctx, entries: &[Entry], actions)`.
  - `Action::RunCommand { id: String, actions: Vec<Action> }`.

**Behaviour:**
- `page()`: Commands when the query starts with `>`, else Files.
- `new(_, Commands)` sets the query to `">"`.
- `switch(p)`:
  - If `p` is already the page showing, return true.
  - Otherwise set the query to `">"` (Commands) or `""` (Files), reset the selection, and return false.
- `refresh_commands`:
  - Ranks the text after `>`, trimmed, against the labels with `fuzzy::rank`. The limit is `COMMAND_LIMIT = 200`.
  - It ranks again only when the query or the list of ids changed.
  - When the query changed, the selection goes back to 0. Otherwise it is clamped to the new length.
- `step` moves within the current page's hits.
- `opens`:
  - Commands opens always.
  - Files opens only when `mode == Code && has_files`.
- `show`:
  - Files page with `project` None, or no files entry for it: the note `Pick a project to find its files.`
  - Files hint text: `Go to file… type part of its name, or > for commands`.
  - Commands page with no hits: the note `No commands match “{query after >, trimmed}”.`
  - Commands footer: `↑↓ to move · Enter to run · Esc to close · Delete the > to find a file`.
  - Command rows:
    - The label is one line, matched letters in accent bold, cut with `…`.
    - The right side shows `keys` in the faint small font, or `needs you` in `needs_you` colour.
    - The label's width leaves room for the right-hand text.
  - Enter or a click on a row:
    - `Run::GoToFile` → `switch(Page::Files)`.
    - `Run::Actions(list)` → push `RunCommand { id, actions: list }`.
- App:
  - `recent_commands: Vec<String>`.
  - `RunCommand` does these steps in order:
    1. Set `quick_open = None`.
    2. Call `remember`.
    3. Set `focus_terminal = !actions.iter().any(takes_keyboard)`.
    4. Call `apply` on each action, in order.
  - `palette_key(page)`:
    - If the box is open: when `switch` returns true, close the box and set `focus_terminal = true`.
    - Otherwise: if `opens(page, mode, has_files)`, create the box. Its project is the Code-mode active project that has a files entry; request that project's file index (as `toggle_quick_open` does). It replaces `toggle_quick_open`.
  - `handle_shortcuts` (Code mode): QuickOpen → `palette_key(Files)`; Palette → `palette_key(Commands)`.
  - In `ui()`, build `ordered(commands(&self.situation()), &self.recent_commands)` only while the box shows the Commands page. Otherwise pass an empty slice.

- [ ] **Step 1: Write the failing tests** in `quick_open.rs`

The existing tests change `QuickOpen::new("p".into())` to `QuickOpen::new(Some("p".into()), Page::Files)`. `entry(label, keys, needs_you)` is a test helper with `run: Run::GoToFile`.

```rust
#[test]
fn the_greater_than_sign_picks_the_list() {
    let mut q = QuickOpen::new(Some("p".into()), Page::Commands);
    assert_eq!((q.query.as_str(), q.page()), (">", Page::Commands));
    q.query = "src>".into();
    assert_eq!(q.page(), Page::Files);
    q.query.clear();
    assert_eq!(q.page(), Page::Files);
}

#[test]
fn the_keys_switch_lists_and_close_the_one_showing() {
    let mut q = QuickOpen::new(Some("p".into()), Page::Commands);
    q.query = ">git".into();
    assert!(!q.switch(Page::Files));
    assert_eq!((q.query.as_str(), q.page()), ("", Page::Files));
    assert!(!q.switch(Page::Commands));
    assert_eq!(q.query, ">");
    assert!(q.switch(Page::Commands));
}

#[test]
fn files_open_only_in_code_mode_with_a_project() {
    assert!(opens(Page::Files, Mode::Code, true));
    assert!(!opens(Page::Files, Mode::Code, false));
    assert!(!opens(Page::Files, Mode::Ssh, true));
    assert!(opens(Page::Commands, Mode::Ssh, false));
    assert!(opens(Page::Commands, Mode::Code, false));
}

#[test]
fn commands_are_ranked_by_what_follows_the_sign() {
    let list = [entry("New session", None, false), entry("Git: Pull", None, false), entry("Git: Push", None, false)];
    let mut q = QuickOpen::new(None, Page::Commands);
    q.refresh_commands(&list);
    assert_eq!(q.command_hits.iter().map(|h| h.index).collect::<Vec<_>>(), [0, 1, 2]);
    q.query = "> gpu".into();
    q.refresh_commands(&list);
    assert_eq!(q.command_hits.iter().map(|h| h.index).collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn the_selection_stays_in_range_when_the_list_shrinks() {
    let three = [entry("a", None, false), entry("b", None, false), entry("c", None, false)];
    let mut q = QuickOpen::new(None, Page::Commands);
    q.refresh_commands(&three);
    q.step(true);
    q.refresh_commands(&three);
    assert_eq!(q.selected, 1);
    q.step(true);
    q.refresh_commands(&three[..1]);
    assert_eq!(q.selected, 0);
}

#[test]
fn a_command_row_shows_its_keys_and_bold_matches() {
    let list = [entry("New session", Some("Ctrl+Shift+N"), false), entry("Go to session: Fix — beta", None, true)];
    let mut q = QuickOpen::new(None, Page::Commands);
    q.query = ">ns".into();
    q.refresh_commands(&list);
    let drawn = shapes(egui::ThemePreference::Dark, |ui| { command_rows(ui, &mut q, &list); });
    let t = colors_of(true);
    assert!(text_center(&drawn, "Ctrl+Shift+N").is_some());
    assert!(has_text_color(&drawn, t.accent));
    q.query = ">".into();
    q.refresh_commands(&list);
    let drawn = shapes(egui::ThemePreference::Dark, |ui| { command_rows(ui, &mut q, &list); });
    assert!(has_text_color(&drawn, t.needs_you));
}

#[test]
fn a_long_label_is_cut_to_one_line_and_keeps_its_keys() {
    let long = format!("Go to project: {}", "x".repeat(300));
    let list = [entry(&long, Some("Ctrl+2"), false)];
    let mut q = QuickOpen::new(None, Page::Commands);
    q.refresh_commands(&list);
    let drawn = shapes(egui::ThemePreference::Dark, |ui| { ui.set_width(600.0); command_rows(ui, &mut q, &list); });
    // Find the label's text shape: its galley text ends with '…'. Assert it has one row and
    // that its right edge is left of text_center(&drawn, "Ctrl+2").x.
}

#[test]
fn palette_keys_are_taken_before_the_text_box_sees_them() {
    // One pass with Enter, Escape, ArrowUp, ArrowDown pressed: take_list_keys returns all
    // four true and no key event is left in the input.
}
```

Use `crate::testutil::{shapes, flat_shapes, text_center, has_text_color}`. In the long-label test, find the label's `Shape::Text` among the flat shapes.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze quick_open::`
Expected: compile errors (`Page`, `opens`, `command_rows`, `take_list_keys` missing).

- [ ] **Step 3: Implement** the behaviour above in `quick_open.rs` and `app.rs`.
  - `take_list_keys` is the existing `consume_key` block, moved out.
  - `command_rows` follows the shape of `results`: `allocate_exact_size`, `row_background`, `scroll_to_me` when the selection moved with the keys.

- [ ] **Step 4: Run the tests and the suite**

Run: `cargo test -p blaze quick_open::` then `cargo test --workspace`
Expected: 8 new tests pass. `palette_keys_are_taken_before_the_text_box_sees_them` guards keys today's code already takes, so it passes as soon as it compiles. Suite 762/762.

- [ ] **Step 5: Commit**: `Command palette batch: Ctrl+Shift+P lists commands in the Ctrl+P box`

---

### Task 4: SSH mode, the SSH terminal's focus, and the README

**Files:**
- Modify: `crates/blaze/src/app.rs` (`handle_shortcuts`, SSH branch)
- Modify: `crates/blaze/src/ui/ssh_view.rs` (the terminal's focus grab)
- Modify: `README.md`

**Interfaces:**
- Consumes: `palette_key`, `opens` (Task 3).

- [ ] **Step 1: Wire SSH mode**
  - `handle_shortcuts`, SSH branch: ToggleFiles as today. Palette → `palette_key(Page::Commands)`. QuickOpen → `palette_key(Page::Files)`, which switches an open box to the note and never opens one, because `opens` says no in SSH mode.
  - `ssh_view.rs`: add `&& app.quick_open.is_none()` to the condition that gives the SSH terminal the keyboard, matching `session_view.rs`. Without it, an SSH terminal asked to take the keyboard (`focus_terminal`) would take it from the palette's box.
  - `App` can't be built in tests, so this wiring has no unit test. The decisions it relies on (`opens`, `switch`) are tested in Task 3. Ledger that as a ruling.

- [ ] **Step 2: README**
  - Under "What you get", add a bullet before "Light and dark":

    > - Command palette: Ctrl+Shift+P lists every action Blaze has that can run right now (sessions, projects, the file in front, terminals, Git, theme, servers and snippets), with its shortcut. Type a few letters, press Enter. It works while a terminal has the keyboard and in SSH mode. Delete the `>` to find a file instead. It never stops a session or removes anything; those stay in the right-click menus.

  - Keyboard shortcuts table: add `| Ctrl+Shift+P | Command palette: every action by name (delete the > to find a file) |` above the Ctrl+P row.
  - Change the paragraph under the table to: "…Add Shift (Ctrl+Shift+N, B, W) to reach Blaze instead; Ctrl+Shift+P opens the command palette, where Backspace switches to files. (On macOS, Cmd never goes to the terminal.) In SSH mode only Ctrl+B and Ctrl+Shift+P work; the others are for the Code side."

- [ ] **Step 3: Run the suite and lint**

Run: `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and the same clippy with `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`
Expected: suite 762/762; fmt and all three lints clean.

- [ ] **Step 4: Commit**: `Command palette batch: SSH mode and the README`
