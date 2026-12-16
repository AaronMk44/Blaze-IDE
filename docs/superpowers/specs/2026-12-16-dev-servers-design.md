# Dev servers tab — design

Status: approved by the owner (2026-12-16).

## Why

The owner asked for "glances as a feature", then said what they want from it: **to see all the
running development servers**. While working with Claude Code, servers get started in several
projects and terminals (by the owner and by Claude) and are easy to lose track of. A forgotten
one holds a port and memory. Blaze should show them in one place.

So this is not a general system monitor. It answers one question: *which programs are
listening on a port on this machine, and which project does each belong to?*

## What the owner gets

A **Dev servers** tab in the code tabs (where files, Git and Diff tabs live).

```
DEV SERVERS
──────────────────────────────────────────────────────────
Blaze-IDE                                    (current project)
  :5173   node  vite               142 MB   12 min   Open  Stop
  :8000   python  manage.py …       61 MB   2 h      Open  Stop
shop-api
  :3000   node  next dev           310 MB   4 min    Open  Stop
▸ Other (7)
```

- **What is listed** (the owner's choice): every program listening on a TCP port, not only
  ones Blaze started and not only ones inside a project.
- **One row per port.** A program listening on the same port for IPv4 and IPv6 is one row. A
  program with two ports has two rows. When several processes hold the same port (a server
  and its workers), the row shows the oldest of them and "+2 more"; memory is their sum, and
  Stop ends all of them (Claude's call).
- **Each row shows:** the port; the program's name and a short form of its command line; its
  memory; how long it has been running. A row whose port can be reached from other machines
  (not bound to localhost only) carries a small "network" mark with a hover text saying so.
- **Groups:** a program belongs to the Blaze project whose folder contains the folder the
  program was started in (its working directory). When project folders nest, the deepest one
  wins. The current project's group comes first, then other projects by name, then **Other**:
  everything outside every project, and programs whose folder can't be read. Other starts
  closed and shows its count. Groups with no rows are not drawn.
- **Open** opens `http://localhost:<port>` in the default browser.
- **Stop** asks first ("Stop node on port 5173?"), with Cancel as the default, then ends the
  program holding the port. On macOS and Linux it is asked to quit (SIGTERM), so it can clean
  up; if it is still listed afterwards, the button reads **Force stop** and kills it. On
  Windows there is only the hard way. Whatever started the server (`npm`, a shell) is left
  alone (Claude's calls). If it can't be ended (another user's or a system program), the row's group
  shows a one-line message saying so.
- **Hover** on a row shows the full command line, the process id and the start folder.
  Right-click offers Copy address and Copy command.
- **Opening the tab:** a small button in the FILES header, next to the branch button, with the
  hover text "Dev servers". It opens the tab, or brings it forward if it is already open. Like
  the Git tab, it is remembered among a project's open tabs.
- **Fresh while visible.** The list is read again every 2 seconds while the tab is showing.
  When the tab is hidden or closed, nothing is read at all.
- **Nothing listening:** "No programs are listening on a port." **Reading failed:** one line
  with the reason; it is tried again at the next 2 seconds.

## Goals

- Works the same on Windows, macOS (inside Blaze.app and as the bare binary) and Linux.
  Nothing extra is installed or shipped: no Python, no glances.
- Costs nothing when the tab is not showing. Blaze's memory with the tab closed stays where
  it is today (the README says about 50 MB).

## Not in this version

- CPU, disk and network graphs, and a full process list (the rest of what glances does).
- A server count in the footer. It would need reading in the background all the time.
- UDP ports. Dev servers are TCP.
- Starting or restarting servers, and showing their output.
- Servers on SSH hosts. Only this machine.
- Stopping a whole process tree. Stop ends the program that holds the port.

## What would make it a failure

- Blaze getting heavier or slower when the tab is closed.
- Stop ending a program without asking, or ending the wrong one (the process id being reused
  between the list being read and the click: check that the program's start time still
  matches before ending it).
- A slow or failed read freezing the window. All reading happens off the UI thread.

## Naming (Claude's call)

Blaze already uses "servers" for SSH hosts (`ui/servers.rs`, `ui/server_form.rs`). To keep the
two apart, the tab is titled **Dev servers** and the code uses the word **ports** (`ports`
module, `PortsWorker`, `CodeTab::Ports`).

## Approaches

How to find which program listens on which port:

1. **Two libraries (chosen, Claude's call: the owner left the how to Claude).** `listeners`
   0.6 (MIT) gives every listening socket with its process id, on Windows, macOS and Linux.
   `sysinfo` 0.40 (MIT, needs Rust 1.95, which is the workspace's version) gives each of those
   processes' working directory, command line, memory and start time, and ends a process. The
   least code of ours and the least platform-specific code.
2. **Run the system's tools** (`netstat -ano`, `lsof`, `ss`) and read their text. No new
   dependencies, but the output differs per system, version and language; it is slow; on
   Windows it can flash console windows.
3. **Hand-written system calls per platform**, the way `memory.rs` reads Blaze's memory. No
   dependencies, but a lot of unsafe code for three systems.

Option 1 was chosen because the code can't be compiled on the owner's machine today (see
Constraints), so the path with the least platform-specific code is the one most likely to be
right.

## How it fits the code

- **Reading:** a worker thread in `workers/`, shaped like the Git worker (`workers/git.rs`):
  the app sends it commands over a channel, it sends events back and asks for a repaint. It
  reads only when asked. The app asks every 2 seconds while the Ports tab was drawn in the
  last frame. `sysinfo` is asked to refresh only the listening processes, and only the fields
  shown.
- **State and drawing:** follow the Git tab's split: plain state plus actions
  (`git/state.rs` → here a small `ports` module), a drawing function that takes the state and
  pushes actions (`ui/git_tab.rs` → `ui/ports_tab.rs`), and the app running the actions.
- **The tab:** a new `Ports` variant of `files::project::Tab`, handled wherever `Git` is
  (`ui/files_panel.rs`).
- **Confirm:** reuse the Git tab's confirm dialog (`ui/confirm.rs`). It takes
  `git::state::Confirm` today; make that type usable by both.
- **Open:** the same way the terminal's Ctrl+click opens web links.
- **Dependencies:** added in the workspace `Cargo.toml` with only the features needed
  (`sysinfo` without its default features, `system` only).

## Tests

- Unit tests for the pure parts: grouping by project (nesting, no folder, current project
  first), merging IPv4/IPv6 rows, the short command text, the running-time text.
- Drawing tests in the style of `ui/git_tab.rs`'s: the rows and groups appear; Open and Stop
  push the right actions; Stop asks first.
- One test on the real system, run on all three in CI: open a TCP listener in the test, read
  the ports, and find that port with the test's own process id and working directory.

## Constraints

- **Rust on the owner's machine.** There was none when this was designed; the owner agreed to
  install it, so everything is compiled and tested locally (Windows) before pushing, and
  `Cargo.lock` is updated by `cargo`. macOS and Linux are checked in GitHub Actions on the
  fork.
- **WSL and Docker are out of scope.** The owner's servers run directly on the machine. A
  port forwarded from WSL or Docker shows under its relay program; nothing special is done.
- Format, clippy with warnings as errors, and tests must pass on Windows, macOS and Linux
  (the CI workflow), and the Release workflow must still produce the macOS disk image.
- Work happens on a new branch on top of `macos-app-bundle`, so the feature can be tried in
  the macOS bundle.

## Left to the builder

The exact look of rows within the theme, the icon of the header button, how the command line
is shortened, the wording of messages, and the worker's exact commands and events.
