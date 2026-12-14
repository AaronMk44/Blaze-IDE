# Terminals Batch (B) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tell the owner when a Claude session needs them or has finished (taskbar flash, desktop notification, green check), and give each project plain shell terminals in a panel under Claude's terminal.

**Architecture:**
- `status.rs` learns "working" from the screen. It peeks at most once a second while output flows, and reports `finished` when a working session goes quiet without a menu.
- A new `notify.rs` shows notifications: a WinRT toast on Windows, which reports clicks; `osascript` on macOS; `notify-send` on Linux.
- A new `shells.rs` holds the per-project tab list. A new `ui/shell_panel.rs` draws it as a resizable bottom panel inside the center area, reusing the session terminal's widget code.

**Tech Stack:** Rust 2024, egui/eframe 0.38, `blaze_term` (alacritty PTY), new dependency `tauri-winrt-notification` 0.8 (Windows only).

**Spec:** `docs/superpowers/specs/2026-12-14-terminals-batch-design.md`

## Global Constraints

- Notification title: the project name. Body: `Claude needs you: <session title>` or `Claude finished: <session title>`. The session title is the one the session list shows.
- Notifications are silent (no sound; sounds are out of scope).
- Config: `notifications = false` (top level of config.toml) turns off desktop notifications only. The flash and the green check stay. Unset means on, and Blaze never writes the key itself.
- Alerts go only to a session that isn't on screen, or to any session while Blaze isn't the focused window. A session being stopped from Blaze never alerts.
- Windows app ID: `Blaze.IDE`.
  - Installer `[Icons]` entry gets `AppUserModelID: "Blaze.IDE"`.
  - Blaze uses this ID (and sets it on its process) only when installed, meaning `unins000.exe` sits next to `blaze.exe`. Otherwise it uses `Toast::POWERSHELL_APP_ID`.
- Clicking a notification shows that session (switching project and to Code mode), un-minimizes and focuses Blaze. It never starts a process.
- Green check: a running session that finished while out of view shows a green check (`t.running`) instead of its dot, until it is shown.
- Shell panel copy:
  - Tabs are labelled `Terminal N`; `+` adds one; `×` closes one.
  - An ended shell shows the text `Ended` and a `Restart` button.
  - Header button `>_` has the hover text `Terminal (Ctrl+Shift+`)`.
  - If a shell fails to start, the notice reads `Couldn't start a terminal: <error>`.
- Shortcuts:
  - Ctrl+Shift+` always toggles the panel.
  - Ctrl+` toggles it only when no terminal has the keys.
  - Cmd on macOS always works.
- A shell runs the default shell (`blaze_term::command::default_shell`, chosen by `TerminalOptions { program: None }`) in the project folder.
  - Code mode only.
  - Not counted by "Close Blaze?".
  - Ended on exit and when the project is removed.
- Shell environment: `main.rs::forget_parent_claude` already removes `CLAUDECODE`, `CLAUDE_CODE_ENTRYPOINT` and `CLAUDE_CODE_SSE_PORT` from Blaze's own environment at start. Shells inherit that, so there is no new code. Other `CLAUDE_CODE_*` are user settings and stay, as they do for Claude sessions.
- Panel height: remembered in `ui.shell_height` (default 260). The panel never takes the whole center: at most `available − 160`, at least 100.
- Never write to `~/.claude`, `~/.ssh` or git config. No private data in commits (see the project's pre-commit check). No Claude attribution in commit messages.

## Review Focus

1. **Claude's real screen while working doesn't match `is_working`**, for example a renamed hint or another spinner glyph. Then "finished" never fires. Expected: either the `esc to interrupt` hint or a spinner line (`✶ Pondering… (3s …)`) counts. Covered by the `working_spinner` fixture test (Task 1). The owner hand-tests it with the real `claude`.
2. **A menu at the end of work must alert "needs you", not "finished" as well.** After the menu is answered and the work ends, exactly one "finished" alert follows. Tests in Task 1.
3. **Keys while the shell has focus.** Typing and Ctrl+` go to the shell, not to Claude. Claude's terminal must not take focus back while the shell has it. Test: `ctrl_backtick_stays_in_a_focused_terminal` (Task 4). The reviewer checks `terminal_has_keys` and the session view's "nothing focused" rule.
4. **A window shorter than the remembered panel height** must keep room for Claude's terminal. Test: `the_panel_leaves_room_for_claude` (Task 4).
5. **A notification clicked after its session ended, its project was removed, or while in SSH mode.** Expected: show what still exists, never panic, never start a second Blaze. App glue can't be built in tests (as before), so the reviewer checks the `ShowSession` handling by reading it.

---

### Task 1: "Working" and "finished" from the screen

**Files:**
- Modify: `crates/blaze/src/status.rs`
- Create: `crates/blaze/tests/fixtures/screens/working_spinner.txt`, `crates/blaze/tests/fixtures/screens/finished.txt`

**Interfaces:**
- Produces:
  - `pub fn is_working(screen: &str) -> bool`
  - `Watch.working: bool` (pub)
  - `Tick.finished: bool`
  - `pub enum Alert { NeedsYou, Finished }` (derive Clone, Copy, Debug, PartialEq, Eq)
  - `pub fn alert(tick: &Tick, in_view: bool) -> Option<Alert>`
  - `pub const PEEK_EVERY: Duration = Duration::from_secs(1)`

- [ ] **Step 1: Write the fixtures**

`working_spinner.txt` is a copy of `working.txt` with the spinner line replaced by `✶ Pondering… (3s · ↑ 1.2k tokens)`, so it has no "esc to interrupt".

`finished.txt` is a copy of `working.txt` with the spinner line replaced by `✻ Worked for 1m 12s`.

- [ ] **Step 2: Write the failing tests** (in `status.rs` tests; add `fn idle() -> String { screen!("finished").to_owned() }`)

```rust
#[test]
fn claude_at_work_is_working() {
    assert!(is_working(screen!("working")));
    assert!(is_working(screen!("working_spinner")));
}

#[test]
fn claude_at_rest_is_not_working() {
    for s in [screen!("idle_prompt"), screen!("finished"), screen!("bash_permission"),
              screen!("question"), screen!("typing_list"), screen!("login_method")] {
        assert!(!is_working(s), "{s}");
    }
    // Text that only looks like a spinner line.
    assert!(!is_working("* Loading… the config"));
    assert!(!is_working("· two words… (3s)"));
}

#[test]
fn needs_you_is_decided_only_once_output_is_quiet() {
    // Replaces the_screen_is_read_only_once_output_is_quiet: the screen is now peeked at
    // while output flows, but a menu still waits for quiet.
    let t0 = Instant::now();
    let mut w = Watch::default();
    let tick = w.tick(t(t0, 500), t0, menu);
    assert_eq!(tick.again_in, Some(Duration::from_millis(1000)));
    assert!(!w.waiting);
}

#[test]
fn the_screen_is_peeked_at_most_once_a_second_while_output_flows() {
    let t0 = Instant::now();
    let mut w = Watch::default();
    w.tick(t(t0, 100), t0, idle);
    assert!(!w.working);
    w.tick(t(t0, 600), t(t0, 500), || panic!("peeked too often"));
    w.tick(t(t0, 1200), t(t0, 1100), working);
    assert!(w.working);
}

#[test]
fn going_quiet_after_work_is_finished_once() {
    let t0 = Instant::now();
    let mut w = Watch::default();
    w.tick(t(t0, 100), t0, working);
    let tick = w.tick(t(t0, 9000), t(t0, 7000), idle);
    assert!(tick.finished);
    assert!(!tick.started);
    assert!(!w.working);
    let tick = w.tick(t(t0, 20000), t(t0, 15000), idle);
    assert!(!tick.finished);
}

#[test]
fn a_menu_after_work_needs_you_and_is_not_finished() {
    let t0 = Instant::now();
    let mut w = Watch::default();
    w.tick(t(t0, 100), t0, working);
    let tick = w.tick(t(t0, 9000), t(t0, 7000), menu);
    assert!(tick.started);
    assert!(!tick.finished);
}

#[test]
fn quiet_without_work_is_not_finished() {
    let t0 = Instant::now();
    let mut w = Watch::default();
    assert!(!w.tick(t(t0, 2000), t0, idle).finished);
}

#[test]
fn work_after_an_answer_then_quiet_is_finished() {
    let t0 = Instant::now();
    let mut w = Watch::default();
    w.tick(t(t0, 2000), t0, menu);
    w.tick(t(t0, 3010), t(t0, 3000), working); // answered: back at work
    assert!(!w.waiting);
    assert!(w.working);
    assert!(w.tick(t(t0, 9000), t(t0, 7000), idle).finished);
}

#[test]
fn alerts_go_only_to_sessions_out_of_view() {
    let needs = Tick { started: true, ..Default::default() };
    let done = Tick { finished: true, ..Default::default() };
    assert_eq!(alert(&needs, false), Some(Alert::NeedsYou));
    assert_eq!(alert(&done, false), Some(Alert::Finished));
    assert_eq!(alert(&needs, true), None);
    assert_eq!(alert(&done, true), None);
    assert_eq!(alert(&Tick::default(), false), None);
}
```

Delete `the_screen_is_read_only_once_output_is_quiet`; the new test above replaces it.

- [ ] **Step 3: Run and watch them fail**

Run: `cargo test -p blaze status::`
Expected: compile errors (no `is_working`, `alert`, `finished`, `working`).

- [ ] **Step 4: Implement**

`is_working(screen)` is true when any line:
- contains `esc to interrupt` (ASCII case-insensitive), or
- after trimming, starts with one of `· ✢ ✳ ✶ ✻ ✽ *`, then a space, then one word of letters (3–20 chars) directly followed by `…`, then either nothing or ` (`.

`Watch::tick` changes. Add a private `peeked: Option<Instant>`.
- **Waiting branch:** read the screen once. Set `waiting = needs_you(&s)`. If no longer waiting, set `working = is_working(&s)`.
- **Not quiet yet:** if `!working` and (`peeked` is None or `now − peeked ≥ PEEK_EVERY`), set `peeked = now` and `working = is_working(&screen())`. Then return `again_in` as today.
- **Quiet:**
  - Read the screen once. Set `waiting = needs_you(&s)`.
  - `finished = was_working && !waiting`.
  - Then set `working = false` if finished, else `is_working(&s)`.
  - Return `Tick { started: waiting, finished, again_in: None }`.

`alert`: `None` if `in_view`; else `NeedsYou` if `started`, `Finished` if `finished`, else `None`.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p blaze status::`
Expected: all pass, including the old needs-you tests.

- [ ] **Step 6: Commit**

```bash
git add crates/blaze/src/status.rs crates/blaze/tests/fixtures/screens/working_spinner.txt crates/blaze/tests/fixtures/screens/finished.txt
git commit -m "Terminals batch: tell when Claude is working and when it finished"
```

### Task 2: Desktop notifications

**Files:**
- Create: `crates/blaze/src/notify.rs`
- Modify:
  - `crates/blaze/Cargo.toml`: Windows deps add `tauri-winrt-notification = "0.8"`; `windows-sys` normal deps gain `Win32_UI_Shell`
  - `crates/blaze/src/main.rs`: `mod notify;`, and call `notify::use_app_id()` after `forget_parent_claude()`
  - `crates/blaze/src/config.rs`
  - `crates/blaze/src/app.rs`
  - `installer/blaze.iss`
  - `README.md`

**Interfaces:**
- Consumes: `status::{Alert, alert, Tick}` (Task 1).
- Produces:
  - `pub const APP_ID: &str = "Blaze.IDE"`
  - `pub struct Note { pub title: String, pub body: String }`
  - `pub fn note(alert: Alert, project: &str, session: &str) -> Note`
  - `pub fn installed(exe: &Path) -> bool`
  - `pub fn use_app_id()`: Windows sets the process's AppUserModelID when installed; a no-op elsewhere.
  - `pub struct Clicked { pub project: String, pub session: String }`
  - `pub struct Notifier` with `new(ctx: egui::Context) -> Self`, `show(&self, note: Note, project: &str, session: &str)` and `clicked(&self) -> Option<Clicked>`.
  - `Config.notifications: Option<bool>` and `Config::notifications_on(&self) -> bool`.
  - `Action::ShowSession { project: String, session: String }`.
  - `App::session_title(&self, project: &str, session: &str) -> String`: the title the list shows (session meta title, else `Live.title`).

- [ ] **Step 1: Write the failing tests**

In `notify.rs`:

```rust
#[test]
fn the_text_names_the_project_and_the_session() {
    let n = note(Alert::NeedsYou, "web-app", "Fix the login form");
    assert_eq!((n.title.as_str(), n.body.as_str()), ("web-app", "Claude needs you: Fix the login form"));
    let n = note(Alert::Finished, "web-app", "Fix the login form");
    assert_eq!(n.body, "Claude finished: Fix the login form");
}

#[test]
fn an_install_is_told_by_its_uninstaller() {
    let dir = TempDir::new("installed");
    let exe = dir.path().join("blaze.exe");
    assert!(!installed(&exe));
    std::fs::write(dir.path().join("unins000.exe"), "").unwrap();
    assert!(installed(&exe));
}

#[test]
fn the_installer_gives_the_shortcut_blazes_app_id() {
    let iss = include_str!("../../../installer/blaze.iss");
    assert!(iss.contains(&format!("AppUserModelID: \"{APP_ID}\"")));
}

#[test]
fn applescript_text_is_quoted() {
    assert_eq!(applescript_string(r#"say "hi" \ bye"#), r#""say \"hi\" \\ bye""#);
}
```

In `config.rs`:

```rust
#[test]
fn notifications_are_on_unless_turned_off() {
    let on: Config = toml::from_str("").unwrap();
    assert!(on.notifications_on());
    assert!(!toml::to_string(&on).unwrap().contains("notifications"));
    let off: Config = toml::from_str("notifications = false").unwrap();
    assert!(!off.notifications_on());
}
```

- [ ] **Step 2: Run and watch them fail**

Run: `cargo test -p blaze notify:: config::`
Expected: compile errors (no `notify` module, no `notifications_on`).

- [ ] **Step 3: Implement**

`notify.rs`:
- `Notifier` holds a crossbeam channel of `Clicked`, the `egui::Context`, and the app ID chosen once at `new`: `APP_ID` when `installed(current_exe)`, else `Toast::POWERSHELL_APP_ID`. Off Windows the app ID is unused.
- `show` spawns a short-lived thread, so the UI never waits:
  - **Windows:** `Toast::new(app_id).title(..).text1(..).sound(None).on_activated(..).show()`. The callback sends `Clicked` and calls `ctx.request_repaint()`.
  - **macOS:** `osascript -e "display notification <body> with title <title>"`, both quoted with `applescript_string`.
  - **Linux:** `notify-send --app-name=Blaze <title> <body>`, when `find_program("notify-send")` finds it.
  - Errors are logged with `log::warn!` and otherwise ignored.
- `applescript_string(s)` wraps `s` in `"` and escapes `\` and `"`.
- `use_app_id`: on Windows, if `installed(current_exe)`, call `SetCurrentProcessExplicitAppUserModelID` with `APP_ID` as wide text. It must run before the window exists.

`config.rs`: add `#[serde(skip_serializing_if = "Option::is_none")] pub notifications: Option<bool>`. `notifications_on` returns `self.notifications != Some(false)`.

`app.rs`:
- Add the field `App.notifier: Notifier`.
- Rename `tick_needs_you` to `tick_alerts`. In each live session's loop, after `tick`:
  - `let alert = status::alert(&tick, in_view)`.
  - Flash when any alert is `Some`, as `NeedsYou` already does.
  - If `cfg.notifications_on()`, call `notifier.show(note(alert, project name, &self.session_title(..)), project, session)`.
  - Sessions that are `stopping()` also get `live.watch.working = false`.
- Each frame, drain `notifier.clicked()` into `Action::ShowSession`. Applying it:
  - Ignore it if the project is gone.
  - Set `cfg.ui.mode = Mode::Code` and the active project (clear the search when the project changes, as `step_running` does).
  - Call `select_session`, set `focus_terminal = true`, and send `ViewportCommand::Minimized(false)` then `ViewportCommand::Focus`.

`installer/blaze.iss`: change `[Icons]` to `Name: "{autoprograms}\Blaze"; Filename: "{app}\blaze.exe"; AppUserModelID: "Blaze.IDE"`, with a comment that `notify::APP_ID` must match.

`README.md`: in the session list text, add that Blaze flashes and shows a desktop notification when a session you aren't looking at needs you or finishes, and that clicking it opens that session. In the config section, add `notifications = false`.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/notify.rs crates/blaze/Cargo.toml Cargo.lock crates/blaze/src/main.rs crates/blaze/src/config.rs crates/blaze/src/app.rs installer/blaze.iss README.md
git commit -m "Terminals batch: desktop notifications when Claude needs you or finishes"
```

### Task 3: Green check for a finished session

**Files:**
- Modify: `crates/blaze/src/model.rs`, `crates/blaze/src/ui/sidebar.rs`, `crates/blaze/src/app.rs`

**Interfaces:**
- Consumes: `status::Alert::Finished` from `tick_alerts` (Task 2).
- Produces: `Live.finished_unseen: bool`, `LiveRef.finished: bool`, `Row.finished: bool`.

- [ ] **Step 1: Write the failing tests**

In `model.rs` tests (extend the existing `LiveRef` helper with `finished`):

```rust
#[test]
fn a_finished_running_session_is_marked() {
    // A LiveRef with running: true, finished: true gives a running Row with finished: true;
    // a session that isn't running never shows finished.
}
```

The implementer writes the body against the existing helpers. Assert `rows.running[0].finished` and that every row in `earlier` has `finished == false`.

In `sidebar.rs` tests:

```rust
#[test]
fn a_finished_session_shows_a_check_not_a_dot() {
    // Draw session_row for a running Row with finished: true (dark theme) and collect shapes.
    // No filled circle in t.running; at least one line in t.running (the check's strokes).
}
```

Use `testutil::shapes`, `fill_count` and `line_count`.

- [ ] **Step 2: Run and watch them fail**

Run: `cargo test -p blaze model:: sidebar::`
Expected: compile errors (no `finished` field).

- [ ] **Step 3: Implement**

- `model.rs`: copy `finished` from `LiveRef` into running rows; `earlier` rows get `false`.
- `sidebar.rs`: build `LiveRef.finished` from `Live.finished_unseen`. In `session_row`, a running row with `finished` and not `needs_you` draws a check where the dot goes: two line segments, 1.5 px, `t.running`, about 8 px wide, centred on the dot's position. Otherwise draw the dot as today.
- `app.rs` `tick_alerts`:
  - Set `finished_unseen = true` on `Some(Alert::Finished)`.
  - Clear it whenever `in_view`.
  - Clear it when the session stops running.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/model.rs crates/blaze/src/ui/sidebar.rs crates/blaze/src/app.rs
git commit -m "Terminals batch: green check on a session that finished out of view"
```

### Task 4: Shell tabs, panel height and the shortcut

**Files:**
- Create: `crates/blaze/src/shells.rs`
- Modify: `crates/blaze/src/shortcuts.rs`, `crates/blaze/src/config.rs`, `crates/blaze/src/main.rs` (`mod shells;`)

**Interfaces:**
- Produces:
  - `pub struct Tab<T> { pub number: usize, pub term: T }`
  - `pub struct Tabs<T> { pub tabs: Vec<Tab<T>>, pub active: usize, pub open: bool }` (Default: empty, closed)
  - `Tabs::add(&mut self, term: T) -> usize`: lowest unused number from 1. The new tab becomes active and the panel opens. Returns the number.
  - `Tabs::close(&mut self, index: usize) -> Option<T>`: the active tab moves to the left neighbour (or stays at 0). Closing the last tab sets `open = false`.
  - `Tabs::replace(&mut self, index: usize, term: T) -> Option<T>`: used for Restart; keeps the number.
  - `Tabs::label(&self, index: usize) -> String`: `"Terminal N"`.
  - `Tabs::active_mut(&mut self) -> Option<&mut Tab<T>>`
  - `pub const MIN_HEIGHT: f32 = 100.0`
  - `pub const DEFAULT_HEIGHT: f32 = 260.0`
  - `pub fn panel_height(saved: f32, available: f32) -> f32`: clamps to `MIN_HEIGHT ..= max(available − 160, MIN_HEIGHT)`.
  - `Shortcut::ToggleShells`
  - `UiState.shell_height: f32`, defaulting to `DEFAULT_HEIGHT`.

- [ ] **Step 1: Write the failing tests**

In `shells.rs`:

```rust
#[test]
fn tabs_are_numbered_from_one_and_reuse_free_numbers() {
    let mut tabs = Tabs::default();
    assert_eq!((tabs.add('a'), tabs.add('b'), tabs.add('c')), (1, 2, 3));
    assert_eq!(tabs.close(0), Some('a'));
    assert_eq!(tabs.add('d'), 1);
    assert_eq!(tabs.label(tabs.active), "Terminal 1");
}

#[test]
fn closing_moves_left_and_the_last_close_hides_the_panel() {
    let mut tabs = Tabs::default();
    tabs.add('a');
    tabs.add('b');
    assert!(tabs.open);
    assert_eq!(tabs.active, 1);
    tabs.close(1);
    assert_eq!(tabs.active, 0);
    assert!(tabs.open);
    tabs.close(0);
    assert!(!tabs.open);
    assert!(tabs.tabs.is_empty());
}

#[test]
fn restart_keeps_the_tab_number() {
    let mut tabs = Tabs::default();
    tabs.add('a');
    tabs.add('b');
    assert_eq!(tabs.replace(1, 'c'), Some('b'));
    assert_eq!(tabs.label(1), "Terminal 2");
}

#[test]
fn the_panel_leaves_room_for_claude() {
    assert_eq!(panel_height(260.0, 900.0), 260.0);
    assert_eq!(panel_height(800.0, 600.0), 440.0);
    assert_eq!(panel_height(260.0, 200.0), MIN_HEIGHT);
    assert_eq!(panel_height(20.0, 900.0), MIN_HEIGHT);
}
```

In `shortcuts.rs` (using the file's own `press` and `CTRL_SHIFT`, plus a `CTRL` modifier like it):

```rust
#[test]
fn ctrl_backtick_toggles_the_terminal_panel_outside_a_terminal() {
    let (taken, _) = press(&[(CTRL, Key::Backtick)], false);
    assert_eq!(taken, [Shortcut::ToggleShells]);
}

#[test]
fn ctrl_backtick_stays_in_a_focused_terminal() {
    let (taken, left) = press(&[(CTRL, Key::Backtick)], true);
    if cfg!(target_os = "macos") {
        assert_eq!(taken, [Shortcut::ToggleShells]);
    } else {
        assert!(taken.is_empty());
        assert_eq!(left, 1);
    }
    let (taken, _) = press(&[(CTRL_SHIFT, Key::Backtick)], true);
    assert_eq!(taken, [Shortcut::ToggleShells]);
}
```

In `config.rs`: `the_shell_height_defaults_to_260`. It asserts that `toml::from_str::<Config>("")` gives `ui.shell_height == 260.0`.

- [ ] **Step 2: Run and watch them fail**

Run: `cargo test -p blaze shells:: shortcuts:: config::`
Expected: compile errors.

- [ ] **Step 3: Implement**

- `shells.rs` as in Interfaces.
- `shortcuts.rs`: add `(Key::Backtick, Shortcut::ToggleShells)` to the N/P/B/W loop, so it follows the same rule.
- `config.rs`: add the field, and use `crate::shells::DEFAULT_HEIGHT` in `UiState::default`.
- `app.rs`: `Shortcut::ToggleShells => self.apply(ctx, Action::ToggleShells)` will be added in Task 5. Until then, match it with `Shortcut::ToggleShells => {}` so the build stays green.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/shells.rs crates/blaze/src/shortcuts.rs crates/blaze/src/config.rs crates/blaze/src/main.rs crates/blaze/src/app.rs
git commit -m "Terminals batch: shell tabs, panel height and Ctrl+Shift+backtick"
```

### Task 5: The shell panel

**Files:**
- Create: `crates/blaze/src/ui/shell_panel.rs`
- Modify:
  - `crates/blaze/src/ui/mod.rs`
  - `crates/blaze/src/ui/session_view.rs`: extract the terminal widget code; add the header `>_` button; call the panel
  - `crates/blaze/src/app.rs`
  - `README.md`

**Interfaces:**
- Consumes: `shells::{Tabs, panel_height, MIN_HEIGHT}`, `Shortcut::ToggleShells`, `UiState.shell_height` (Task 4).
- Produces:
  - `App.shells: HashMap<String, Tabs<Terminal>>` (by project id)
  - `App.focus_shell: bool`
  - `Action::{ToggleShells, NewShell, SelectShell(usize), CloseShell(usize), RestartShell(usize)}`
  - `session_view::show_terminal(ui: &mut Ui, term: &mut Terminal, font: &TermFont, files: Option<&ProjectFiles>, project_id: &str, actions: &mut Vec<Action>) -> Response`: the link and Ctrl handling that `body` has today. `body` calls it.
  - `shell_panel::show(app: &mut App, ui: &mut Ui, project_id: &str, actions: &mut Vec<Action>)`
  - `shell_panel::tab_strip(ui: &mut Ui, labels: &[String], active: usize, actions: &mut Vec<Action>)`
  - `shell_panel::ended_bar(ui: &mut Ui, index: usize, actions: &mut Vec<Action>)`

- [ ] **Step 1: Write the failing tests** (in `shell_panel.rs`, using `testutil::shapes`)

```rust
#[test]
fn the_tab_strip_shows_each_terminal_and_the_add_button() {
    // tab_strip with labels ["Terminal 1", "Terminal 2"], active 1: the drawn text includes
    // "Terminal 1", "Terminal 2", "+" and two "×".
}

#[test]
fn an_ended_shell_offers_restart() {
    // ended_bar draws the text "Ended" and a "Restart" button.
}
```

The implementer writes the bodies by collecting text shapes from `testutil::shapes`, as other UI tests in the repo do.

- [ ] **Step 2: Run and watch them fail**

Run: `cargo test -p blaze shell_panel::`
Expected: compile errors (no module).

- [ ] **Step 3: Implement**

`shell_panel::show`:
- Draw `Panel::bottom("shells")`, resizable, with:
  - `default_size(panel_height(cfg.ui.shell_height, center height))`
  - `size_range(MIN_HEIGHT..=max(center height − 160, MIN_HEIGHT))`
  - the `t.bg_window` fill and a 1 px `t.border` line on top
- Inside: the tab strip, then either the active terminal through `show_terminal` with `ended_bar` above it when its shell has exited, or nothing if there are no tabs.
- After showing, store a changed height (more than 0.5 px) in `cfg.ui.shell_height` and set `cfg_dirty`.
- When `focus_shell` is set and no modal is open, request focus for the active shell's `TerminalView::id`, then clear the flag.

`session_view::show`: after the missing-folder check, when `app.shells` for the project is `open` and the mode is Code, call `shell_panel::show` before `header`/`body` or `no_session`. The bottom panel must be added before the `CentralPanel`.

`header`: a `>_` outlined button, left of Fork, with the hover text from Global Constraints, pushes `Action::ToggleShells`.

`app.rs`:
- **`ToggleShells`** (Code mode, active project, folder not missing):
  - Hidden with no tabs: spawn one (`NewShell` path).
  - Hidden with tabs: set `open = true` and `focus_shell = true`.
  - Open: set `open = false` and `focus_terminal = true`.
- **`NewShell`:** `Terminal::spawn(ctx, TerminalOptions { program: None, cwd: Some(project.path), ..Default::default() })`. On `Ok`, call `tabs.add` and set `focus_shell = true`. On `Err(e)`, set `self.notice = Some(format!("Couldn't start a terminal: {e}"))`.
- **`SelectShell(i)`:** set `active = i` and `focus_shell = true`.
- **`CloseShell(i)`:** take the terminal out with `tabs.close(i)` and call `shutdown()` on it. Set `focus_terminal = true` if the panel closed, else `focus_shell = true`.
- **`RestartShell(i)`:** spawn as in `NewShell`, then `tabs.replace(i, term)`.
- **`terminal_has_keys`:** also true when the active project's active shell has focus.
- **`remove_project`:** also `self.shells.remove(id)`. Dropping a `Terminal` shuts it down.
- **`on_exit`:** call `shutdown()` on every shell.
- **`Shortcut::ToggleShells`:** apply `Action::ToggleShells`.

`README.md`: add a centre bullet describing the terminal panel: Ctrl+Shift+` (Ctrl+` outside a terminal) or `>_`; tabs; it runs PowerShell (your login shell on macOS/Linux) in the project folder; it keeps running when hidden; Code mode only.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace`
Expected: all pass. Then `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` for the default, `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin` targets: clean.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/ui/shell_panel.rs crates/blaze/src/ui/mod.rs crates/blaze/src/ui/session_view.rs crates/blaze/src/app.rs README.md
git commit -m "Terminals batch: a plain terminal panel per project"
```
