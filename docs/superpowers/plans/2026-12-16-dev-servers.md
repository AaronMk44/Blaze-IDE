# Dev Servers Tab Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A "Dev servers" code tab that lists every program listening on a TCP port on this machine, grouped by Blaze project, with Open and Stop.

**Architecture:** A `ports` module holds the system reading (`scan.rs`), the pure row and group logic (`model.rs`) and the tab's state and actions (`state.rs`). A worker thread (`workers/ports.rs`) does all reading and stopping off the UI thread, shaped like `workers/git.rs`. `ui/ports_tab.rs` draws from the state and pushes actions; the app runs them, as it does for the Git tab.

**Tech Stack:** Rust 1.95+, egui 0.38, egui_dock 0.23, `listeners` 0.6, `sysinfo` 0.40 (`system` feature only), crossbeam-channel.

**Spec:** `docs/superpowers/specs/2026-12-16-dev-servers-design.md`

## Global Constraints

- The tab's title is **Dev servers**; code says **ports** (`ports` module, `PortsWorker`, `Tab::Ports`). "Servers" alone already means SSH hosts.
- Only TCP sockets in the listening state. No UDP.
- Nothing is read while the tab is not showing. All reading and stopping runs on the worker thread, never in a frame.
- Read again every 2 seconds while the tab shows.
- Stop always asks first; Cancel is the default.
- Before ending a process, its start time must still equal the one in the list.
- Works on Windows, macOS and Linux. No `unsafe` and no per-platform code of ours beyond `cfg!(windows)` choices.
- New dependencies go in the workspace `Cargo.toml`: `listeners = "0.6"`, `sysinfo = { version = "0.40", default-features = false, features = ["system"] }`.
- Before every commit: `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` all pass on Windows.
- Commit messages start with `Dev servers: ` and end with the line `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.
- Branch `dev-servers` (on top of `macos-app-bundle`). Remote to push to: `fork`.

## Review Focus

1. A listening process whose folder, command or memory can't be read (elevated, system, another user's): it appears under Other with what is known; nothing panics. → Task 1 (`an_unknown_process_keeps_its_name`), Task 2 (`no_folder_goes_to_other`).
2. Windows path forms: a project stored as `\\?\D:\Code\App` and a process folder `d:\code\app\web`: they match. → Task 2 (`windows_path_forms_match`).
3. The process id was reused between the read and the Stop click: nothing is ended, and the owner is told. → Task 1 (`stop_refuses_a_different_start_time`).
4. The process ended on its own before Stop ran: no error shown. → Task 1 (`stopping_a_gone_process_is_fine`).
5. Reading the ports fails: one line with the reason, the old rows stay, and it is tried again 2 seconds later. → Task 3 (`a_failed_read_keeps_the_rows_and_retries`).

---

### Task 1: Read the system (`ports/scan.rs`)

**Files:**
- Modify: `Cargo.toml` (workspace dependencies), `crates/blaze/Cargo.toml`, `Cargo.lock` (by cargo)
- Create: `crates/blaze/src/ports/mod.rs` (`pub mod scan;`), `crates/blaze/src/ports/scan.rs`
- Modify: `crates/blaze/src/main.rs` (`mod ports;`)

**Interfaces:**
- Produces:

```rust
/// A process as far as it could be read. Unknown parts are empty, `None` or 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,          // lossy UTF-8
    pub cmd: Vec<String>,      // lossy UTF-8; cmd[0] is the program
    pub cwd: Option<PathBuf>,
    pub memory: u64,           // bytes
    pub started: u64,          // seconds since the Unix epoch; 0 = unknown
}

/// One process listening on one TCP port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listening {
    pub port: u16,
    /// Every address it listens on for this port is a loopback address.
    pub local_only: bool,
    pub proc: Proc,
}

pub struct Scanner { /* owns a sysinfo::System */ }
impl Scanner {
    pub fn new() -> Self;
    /// One entry per (pid, port), sorted by port then pid.
    pub fn scan(&mut self) -> Result<Vec<Listening>, String>;
    /// End the process `pid` if its start time is still `started`.
    pub fn stop(&mut self, pid: u32, started: u64, force: bool) -> Result<(), String>;
}
```

Library facts (checked in the sources): `listeners::get_all() -> Result<HashSet<Listener>, Box<dyn Error>>`; `Listener { process: Process { pid: u32, name: String, path: String }, socket: SocketAddr, protocol: Protocol::{TCP,UDP}, state: SocketState::Listen | … }`. `sysinfo::System::refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid]), true, ProcessRefreshKind) -> usize`; `Process::{cwd() -> Option<&Path>, cmd() -> &[OsString], name() -> &OsStr, memory() -> u64, start_time() -> u64, kill() -> bool, kill_with(Signal) -> Option<bool>}`.

- [ ] **Step 1: Add the two dependencies** as the Global Constraints give them; `listeners.workspace = true` and `sysinfo.workspace = true` in `crates/blaze/Cargo.toml`. Run `cargo build -p blaze`; expected: builds, `Cargo.lock` gains both.

- [ ] **Step 2: Write the failing tests** in `scan.rs`:

```rust
#[test]
fn finds_a_listener_of_this_process() {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let found = Scanner::new().scan().unwrap();
    let mine = found.iter().find(|l| l.port == port).expect("our port is listed");
    assert_eq!(mine.proc.pid, std::process::id());
    assert!(mine.local_only);
    assert!(mine.proc.started > 0);
    assert!(mine.proc.memory > 0);
    let cwd = std::env::current_dir().unwrap();
    assert!(blaze_sessions::paths::same_path(mine.proc.cwd.as_deref().unwrap(), &cwd));
}

#[test]
fn a_port_open_to_the_network_is_not_local_only() {
    let socket = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let found = Scanner::new().scan().unwrap();
    assert!(!found.iter().find(|l| l.port == port).unwrap().local_only);
}

#[test]
fn an_unknown_process_keeps_its_name() {
    // `proc_from(pid, name, None)`: what `scan` builds when sysinfo has no such process.
    let p = proc_from(4, "System", None);
    assert_eq!((p.pid, p.name.as_str(), p.cwd, p.memory, p.started), (4, "System", None, 0, 0));
}

#[test]
fn stop_refuses_a_different_start_time() {
    let mut child = sleeper(); // a child that waits: `ping -n 30 127.0.0.1` on Windows, `sleep 30` elsewhere
    let err = Scanner::new().stop(child.id(), 1, false).unwrap_err();
    assert_eq!(err, "That program has already ended.");
    assert!(child.try_wait().unwrap().is_none(), "still running");
    let _ = child.kill();
}

#[test]
fn stop_ends_the_process() {
    let mut child = sleeper();
    let mut scanner = Scanner::new();
    let started = scanner.start_time(child.id()).unwrap();
    scanner.stop(child.id(), started, false).unwrap();
    assert!(!child.wait().unwrap().success());
}

#[test]
fn stopping_a_gone_process_is_fine() {
    let mut child = sleeper();
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(Scanner::new().stop(child.id(), 123, false), Ok(()));
}
```

- [ ] **Step 3: Run** `cargo test -p blaze ports::scan`; expected: fails to compile (`Scanner` not found).

- [ ] **Step 4: Implement `scan.rs`.** `scan`: keep listeners with `protocol == TCP`, `state == Listen` and a non-zero port; refresh sysinfo for exactly those pids with `ProcessRefreshKind::nothing().with_memory().with_cwd(UpdateKind::OnlyIfNotSet).with_cmd(UpdateKind::OnlyIfNotSet)`; build one `Listening` per (pid, port), `local_only` true only if all of that pair's addresses are loopback. Private helpers: `proc_from(pid: u32, name: &str, process: Option<&sysinfo::Process>) -> Proc` and `start_time(&mut self, pid: u32) -> Option<u64>`. `stop`: refresh the pid; absent → `Ok(())`; start time differs → `Err("That program has already ended.")`; `force || cfg!(windows)` → `kill()`, else `kill_with(Signal::Term)` falling back to `kill()` on `None`; a `false` result → `Err(format!("Blaze isn't allowed to stop {name}."))`. `get_all` failing → `Err(format!("Couldn't read the open ports: {e}"))`.

- [ ] **Step 5: Run** `cargo test -p blaze ports::scan`; expected: 6 passed.

- [ ] **Step 6: Commit** (`Dev servers: read the listening ports and their processes`).

### Task 2: Rows and groups (`ports/model.rs`)

**Files:**
- Create: `crates/blaze/src/ports/model.rs`; Modify: `crates/blaze/src/ports/mod.rs`
- Modify if needed: `crates/blaze-sessions/src/paths.rs` (make `normalize` `pub`)

**Interfaces:**
- Consumes: `scan::{Listening, Proc}`; `blaze_sessions::paths::normalize`.
- Produces:

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub port: u16,
    pub name: String,            // the leading process's name, without ".exe"
    pub command: String,         // short_command of the leading process
    pub full_command: String,    // its arguments joined by spaces
    pub cwd: Option<PathBuf>,
    /// Every process holding the port: (pid, started). The leading one is first.
    pub pids: Vec<(u32, u64)>,
    pub memory: u64,             // the sum
    pub started: u64,            // the leading process's
    pub network: bool,           // some process has local_only == false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind { Current, Project, Other }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group { pub title: String, pub kind: GroupKind, pub rows: Vec<Row> }

/// One row per port, sorted by port. The leading process is the oldest (smallest
/// non-zero `started`; ties and unknowns by smallest pid).
pub fn rows(listening: Vec<Listening>) -> Vec<Row>;
/// `projects`: (name, folder). Order: the current project's group, the other projects by
/// name (case ignored), then "Other". Empty groups are left out.
pub fn groups(rows: &[Row], projects: &[(String, PathBuf)], current: Option<&Path>) -> Vec<Group>;
pub fn short_command(name: &str, cmd: &[String]) -> String;
pub fn running_for(seconds: u64) -> String;
```

- [ ] **Step 1: Write the failing tests.** Use a helper `listening(port, pid, started, cwd: Option<&str>, local_only)` whose `Proc` has `name: "node"`, `cmd: ["node", "server.js"]`, `memory: 10`.

```rust
#[test]
fn processes_sharing_a_port_become_one_row() {
    let r = rows(vec![listening(3000, 30, 200, None, true), listening(3000, 20, 100, None, false), listening(80, 5, 0, None, true)]);
    assert_eq!(r.iter().map(|r| r.port).collect::<Vec<_>>(), [80, 3000]);
    assert_eq!(r[1].pids, [(20, 100), (30, 200)]);
    assert_eq!((r[1].memory, r[1].started, r[1].network), (20, 100, true));
    assert!(!r[0].network);
}

#[test]
fn the_deepest_project_wins_and_the_current_one_comes_first() {
    let projects = [("zeta".to_owned(), p("/code/zeta")), ("Alpha".to_owned(), p("/code/alpha")), ("inner".to_owned(), p("/code/alpha/inner"))];
    let r = rows(vec![listening(1, 1, 1, Some("/code/alpha/src"), true), listening(2, 2, 1, Some("/code/alpha/inner/web"), true), listening(3, 3, 1, Some("/code/zeta"), true), listening(4, 4, 1, Some("/elsewhere"), true)]);
    let g = groups(&r, &projects, Some(Path::new("/code/zeta")));
    let seen: Vec<_> = g.iter().map(|g| (g.title.as_str(), g.kind, g.rows[0].port)).collect();
    assert_eq!(seen, [("zeta", GroupKind::Current, 3), ("Alpha", GroupKind::Project, 1), ("inner", GroupKind::Project, 2), ("Other", GroupKind::Other, 4)]);
}

#[test]
fn no_folder_goes_to_other() {
    let g = groups(&rows(vec![listening(9, 9, 0, None, true)]), &[("a".to_owned(), p("/a"))], None);
    assert_eq!((g.len(), g[0].kind), (1, GroupKind::Other));
}

#[test]
fn a_folder_that_only_starts_like_a_project_is_not_in_it() {
    let g = groups(&rows(vec![listening(9, 9, 1, Some("/code/app-old"), true)]), &[("app".to_owned(), p("/code/app"))], None);
    assert_eq!(g[0].kind, GroupKind::Other);
}

#[cfg(windows)]
#[test]
fn windows_path_forms_match() {
    let g = groups(&rows(vec![listening(9, 9, 1, Some(r"d:\code\app\web"), true)]), &[("App".to_owned(), PathBuf::from(r"\\?\D:\Code\App"))], None);
    assert_eq!(g[0].title, "App");
}

#[test]
fn commands_are_shortened() {
    let s = |name: &str, cmd: &[&str]| short_command(name, &cmd.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(s("node.exe", &["node", r"C:\app\node_modules\vite\bin\vite.js"]), "node vite.js");
    assert_eq!(s("python", &["python", "manage.py", "runserver"]), "python manage.py runserver");
    assert_eq!(s("node", &["/usr/bin/node", "--inspect", "server.js"]), "node server.js");
    assert_eq!(s("postgres", &[]), "postgres");
    assert_eq!(s("java", &["java", &"x".repeat(60)]).chars().count(), 40);
}

#[test]
fn running_time_reads_in_one_unit() {
    assert_eq!([running_for(59), running_for(60), running_for(3599), running_for(7200), running_for(86_400), running_for(3 * 86_400)],
               ["<1 min", "1 min", "59 min", "2 h", "1 day", "3 days"]);
}
```

- [ ] **Step 2: Run** `cargo test -p blaze ports::model`; expected: fails to compile.

- [ ] **Step 3: Implement.** `short_command`: the name without a trailing `.exe` (case ignored), then up to two of the arguments after `cmd[0]`, skipping ones that start with `-`, each cut to its last path part (`/` or `\`); if longer than 40 characters, the first 39 plus `…`. `groups`: compare `normalize`d paths with `Path::starts_with` (whole components), the longest project path wins.

- [ ] **Step 4: Run** `cargo test -p blaze ports::model`; expected: all pass.

- [ ] **Step 5: Commit** (`Dev servers: rows, groups and their texts`).

### Task 3: The worker and the tab's state

**Files:**
- Create: `crates/blaze/src/workers/ports.rs`, `crates/blaze/src/ports/state.rs`
- Modify: `crates/blaze/src/workers/mod.rs`, `crates/blaze/src/ports/mod.rs`

**Interfaces:**
- Consumes: `scan::{Scanner, Listening}`, `model::{Row, rows}`.
- Produces:

```rust
// workers/ports.rs
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    Scan,
    Stop { port: u16, pids: Vec<(u32, u64)>, force: bool },
    /// The tab is hidden: drop the Scanner (and its memory) until the next Scan.
    Rest,
}
#[derive(Debug)]
pub enum Event {
    Scanned(Result<Vec<Listening>, String>),
    Stopped { port: u16, result: Result<(), String> },
}
pub struct PortsWorker { pub tx: Sender<Cmd>, pub rx: Receiver<Event> }
pub fn spawn(ctx: egui::Context) -> PortsWorker;   // thread "blaze-ports"; repaint after each event

// ports/state.rs
pub const EVERY: Duration = Duration::from_secs(2);
/// The tab counts as showing this long after it was last drawn.
pub const SEEN_FOR: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortsAction {
    Open, Browse(u16), AskStop(u16), Confirmed, Cancelled, ToggleOther, Copy(String), DismissError,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopQuestion { pub title: String, pub text: String, pub risky: String, pub focus_cancel: bool, pub port: u16 }

pub struct PortsPanel {
    pub rows: Option<Vec<Row>>,        // None until the first read
    pub error: Option<String>,         // the last read failed
    pub stop_error: Option<String>,
    pub other_open: bool,              // starts false
    pub confirm: Option<StopQuestion>,
    /* private: last_seen, last_asked, waiting, asked_to_quit: HashSet<u16>, resting */
}
impl PortsPanel {
    pub fn new() -> Self;
    pub fn seen(&mut self, now: Instant);                       // the tab was drawn
    pub fn requests(&mut self, now: Instant) -> Vec<Cmd>;       // Scan when due, Rest once when hidden
    pub fn next_due(&self, now: Instant) -> Option<Instant>;    // None when hidden
    pub fn apply(&mut self, event: Event) -> Vec<Cmd>;          // Stopped → an immediate Scan
    pub fn act(&mut self, action: PortsAction) -> Vec<Cmd>;     // Open, Browse and Copy are the app's: they return nothing here
    /// The row's button reads "Force stop": it was asked to quit and is still listed.
    pub fn force(&self, port: u16) -> bool;                     // always false on Windows
}
```

Stop when several processes share the port: the worker stops each pid; the first error is the result.

- [ ] **Step 1: Write the failing tests** in `state.rs` (helper `row(port)`; `scanned(&[ports])` builds `Event::Scanned(Ok(..))`):

```rust
#[test]
fn reads_every_two_seconds_only_while_seen() {
    let t0 = Instant::now();
    let mut p = PortsPanel::new();
    assert!(p.requests(t0).is_empty(), "never drawn: nothing is read");
    p.seen(t0);
    assert_eq!(p.requests(t0), [Cmd::Scan]);
    assert!(p.requests(t0 + ms(100)).is_empty(), "one read at a time");
    p.apply(scanned(&[3000]));
    assert!(p.requests(t0 + ms(1900)).is_empty());
    assert_eq!(p.next_due(t0 + ms(1900)), Some(t0 + EVERY));
    p.seen(t0 + ms(1900));
    assert_eq!(p.requests(t0 + ms(2000)), [Cmd::Scan]);
    p.apply(scanned(&[3000]));
    // Hidden: one Rest, then silence.
    assert_eq!(p.requests(t0 + ms(6000)), [Cmd::Rest]);
    assert!(p.requests(t0 + ms(9000)).is_empty());
    assert_eq!(p.next_due(t0 + ms(9000)), None);
}

#[test]
fn a_failed_read_keeps_the_rows_and_retries() {
    let t0 = Instant::now();
    let mut p = PortsPanel::new();
    p.seen(t0);
    p.requests(t0);
    p.apply(scanned(&[3000]));
    p.seen(t0 + ms(2000));
    p.requests(t0 + ms(2000));
    p.apply(Event::Scanned(Err("Couldn't read the open ports: x".into())));
    assert_eq!(p.error.as_deref(), Some("Couldn't read the open ports: x"));
    assert_eq!(p.rows.as_ref().unwrap().len(), 1);
    p.seen(t0 + ms(4000));
    assert_eq!(p.requests(t0 + ms(4000)), [Cmd::Scan]);
    p.apply(scanned(&[3000]));
    assert_eq!(p.error, None);
}

#[test]
fn stop_asks_first_and_cancel_does_nothing() {
    let mut p = with_rows(&[5173]);            // row(5173): name "node", pids [(7, 100)]
    assert!(p.act(PortsAction::AskStop(5173)).is_empty());
    let q = p.confirm.clone().unwrap();
    assert_eq!((q.title.as_str(), q.risky.as_str(), q.focus_cancel), ("Stop node on port 5173?", "Stop", true));
    assert!(p.act(PortsAction::Cancelled).is_empty());
    assert_eq!(p.confirm, None);
}

#[test]
fn confirmed_stops_the_ports_processes_then_reads_again() {
    let mut p = with_rows(&[5173]);
    p.act(PortsAction::AskStop(5173));
    assert_eq!(p.act(PortsAction::Confirmed), [Cmd::Stop { port: 5173, pids: vec![(7, 100)], force: false }]);
    assert_eq!(p.apply(Event::Stopped { port: 5173, result: Ok(()) }), [Cmd::Scan]);
}

#[test]
fn a_failed_stop_is_shown_and_can_be_dismissed() {
    let mut p = with_rows(&[80]);
    p.act(PortsAction::AskStop(80));
    p.act(PortsAction::Confirmed);
    p.apply(Event::Stopped { port: 80, result: Err("Blaze isn't allowed to stop node.".into()) });
    assert_eq!(p.stop_error.as_deref(), Some("Blaze isn't allowed to stop node."));
    p.act(PortsAction::DismissError);
    assert_eq!(p.stop_error, None);
}

#[cfg(not(windows))]
#[test]
fn a_server_that_ignores_quit_gets_force_stop() {
    let mut p = with_rows(&[5173]);
    p.act(PortsAction::AskStop(5173));
    p.act(PortsAction::Confirmed);
    p.apply(Event::Stopped { port: 5173, result: Ok(()) });
    p.apply(scanned(&[5173]));                 // still listed
    assert!(p.force(5173));
    p.act(PortsAction::AskStop(5173));
    assert_eq!(p.confirm.as_ref().unwrap().risky, "Force stop");
    assert_eq!(p.act(PortsAction::Confirmed), [Cmd::Stop { port: 5173, pids: vec![(7, 100)], force: true }]);
    p.apply(Event::Stopped { port: 5173, result: Ok(()) });
    p.apply(scanned(&[]));                     // gone
    assert!(!p.force(5173));
}

#[test]
fn a_port_that_left_the_list_is_not_stopped() {
    let mut p = with_rows(&[5173]);
    p.act(PortsAction::AskStop(5173));
    p.apply(scanned(&[]));
    assert!(p.act(PortsAction::Confirmed).is_empty());
}
```

And in `workers/ports.rs`:

```rust
#[test]
fn the_worker_scans_and_answers() {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let worker = spawn(egui::Context::default());
    worker.tx.send(Cmd::Scan).unwrap();
    let Event::Scanned(Ok(found)) = worker.rx.recv_timeout(Duration::from_secs(20)).unwrap() else { panic!("no scan") };
    assert!(found.iter().any(|l| l.port == port));
}
```

- [ ] **Step 2: Run** `cargo test -p blaze ports`; expected: fails to compile.

- [ ] **Step 3: Implement both files.** The confirm text: `"{command} (process {pid}) will be ended. Anything it hasn't saved is lost."`; with more processes, `"… and {n} more"` before the full stop of the first sentence.

- [ ] **Step 4: Run** `cargo test -p blaze ports`; expected: all pass.

- [ ] **Step 5: Commit** (`Dev servers: the worker and the tab's state`).

### Task 4: The tab, the header button and the wiring

**Files:**
- Create: `crates/blaze/src/ui/ports_tab.rs`; Modify: `crates/blaze/src/ui/mod.rs`
- Modify: `crates/blaze/src/files/project.rs` (`Tab::Ports`, `show_ports`, `has_ports_tab`, saved tabs), `crates/blaze/src/config.rs` (`OpenTabs.ports`, like `git`, and `is_empty`)
- Modify: `crates/blaze/src/ui/files_panel.rs` (`header`, `CodeTabs`), `crates/blaze/src/ui/confirm.rs`, `crates/blaze/src/app.rs`
- Modify: `README.md`

**Interfaces:**
- Consumes: everything Tasks 1–3 produce.
- Produces:
  - `ui::ports_tab::show(ui: &mut Ui, panel: &PortsPanel, groups: &[Group], now_unix: u64, actions: &mut Vec<PortsAction>)`
  - `ui::confirm::show(ctx: &egui::Context, title: &str, text: &str, risky: &str, focus_cancel: &mut bool) -> Option<bool>` (was `&mut git::state::Confirm`; the Git caller passes its fields).
  - `Action::Ports(PortsAction)`; `App.ports: PortsPanel`, `App.ports_worker: PortsWorker`.
  - `ProjectFiles::show_ports(&mut self)`, `has_ports_tab(&self) -> bool`.

- [ ] **Step 1: Write the failing tests.** In `ui/ports_tab.rs`, in the style of `ui/git_tab.rs`'s tests (its `texts`, `y_of` and click helpers):

```rust
#[test]
fn groups_and_rows_are_drawn_in_order() {
    // groups: "Blaze-IDE" (Current) with ports 5173 and 8000; "Other" (Other) with 5432; other_open = false
    let texts = draw(&panel, &groups);
    assert!(y_of(&texts, "Blaze-IDE") < y_of(&texts, ":5173"));
    assert!(y_of(&texts, ":5173") < y_of(&texts, ":8000"));
    assert!(y_of(&texts, ":8000") < y_of(&texts, "Other (1)"));
    assert!(!texts.iter().any(|(t, _)| t == ":5432"), "Other starts closed");
}

#[test]
fn other_opens_when_toggled() { /* click "Other (1)" → [PortsAction::ToggleOther]; with other_open = true, ":5432" is drawn */ }

#[test]
fn open_and_stop_push_their_actions() { /* click "Open" on :5173 → [Browse(5173)]; click "Stop" → [AskStop(5173)] */ }

#[test]
fn empty_and_failed_states_say_so() {
    // rows = Some(vec![]) → "No programs are listening on a port."
    // rows = None → "Looking for servers…"
    // error = Some("Couldn't read the open ports: x") → that line is drawn
}
```

In `files/project.rs`:

```rust
#[test]
fn the_ports_tab_opens_once_and_is_remembered() {
    let mut pf = ProjectFiles::new(root());
    pf.show_ports();
    pf.show_ports();
    assert_eq!(pf.dock.iter_all_tabs().filter(|(_, t)| **t == Tab::Ports).count(), 1);
    let saved = pf.saved_tabs();
    assert!(saved.ports && !saved.is_empty());
    let mut again = ProjectFiles::new(root());
    again.restore_tabs(&saved);
    assert!(again.has_ports_tab());
}
```

In `config.rs`: an `OpenTabs` with `ports: false` serializes without a `ports` key, and old config text without the key still loads.

- [ ] **Step 2: Run** `cargo test -p blaze`; expected: fails to compile.

- [ ] **Step 3: Implement the tab type and saved tabs** (`Tab::Ports`, title "Dev servers", every `match` on `Tab` that names `Git`).

- [ ] **Step 4: Implement `ui/ports_tab.rs`.** A row: `:{port}`, name, `command` (muted), a small "network" mark when `network` (hover: "Other machines on your network can reach this port."), memory via `memory::format_memory`, `running_for(now_unix - started)` (blank when `started == 0`), "+{n} more" when `pids.len() > 1`, then **Open** and **Stop** (or **Force stop** when `panel.force(port)`). Hover: full command, process id, folder. Right-click: "Copy address" (`http://localhost:{port}`), "Copy command". `stop_error` is one dismissible line at the top, like the Git tab's error line.

- [ ] **Step 5: Wire it into the app.**
  - `files_panel::header`: a text button "Servers" styled like `branch_button`, hover text "Dev servers", left of the branch button; it pushes `Action::Ports(PortsAction::Open)`.
  - `CodeTabs`: on `Tab::Ports`, call `panel.seen(Instant::now())`, build the groups from `app.cfg.projects` and the active project's path, and call `ports_tab::show`.
  - `App`: a `drain_port_events` and a `tick_ports` beside the Git ones (`requests`, then `ctx.request_repaint_after` until `next_due`); `Action::Ports`: `Open` opens the right panel if closed and calls `show_ports` on the active project; `Browse(port)` applies `Action::OpenWeb(format!("http://localhost:{port}"))`; `Copy` copies; the rest go to `ports.act` and its commands to the worker.
  - The stop question is shown with `ui::confirm::show` where the Git one is; `modal_open` also counts `ports.confirm`.

- [ ] **Step 6: Run** the three checks from Global Constraints; expected: all pass.

- [ ] **Step 7: Try it for real.** `cargo run -p blaze`, start `python -m http.server 8765` in a project folder, open the tab: the row appears under that project within 2 seconds; Open shows the listing in the browser; Stop asks, then the row disappears. Close the tab; confirm in the log or a debugger that no scan runs.

- [ ] **Step 8: README.** One bullet in the feature list and one line in the notes section saying what is listed (TCP listeners), how grouping works, and that it reads only while the tab shows.

- [ ] **Step 9: Commit** (`Dev servers: the tab, opened from the FILES header`).

### Task 5: macOS and Linux

**Files:** none expected; fixes go where the failures point.

- [ ] **Step 1:** Push `dev-servers` to `fork` and run the CI workflow on it: `gh workflow run ci.yml --repo Kalandekapaya/Blaze-IDE --ref dev-servers`. Expected: format, clippy and tests pass on Windows, macOS and Linux. (macOS runners can sit in the queue and be cancelled for lack of capacity; re-run those jobs.)
- [ ] **Step 2:** Fix what fails, with a test where one was missing; push; re-run until green.
- [ ] **Step 3:** Run the Release workflow on the branch. Expected: `blaze-<version>-macos-arm64.dmg` is among the artifacts.
- [ ] **Step 4:** Commit any fixes (`Dev servers: fixes from the macOS and Linux runs`).
