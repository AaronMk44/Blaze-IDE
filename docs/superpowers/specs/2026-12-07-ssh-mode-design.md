# Code | SSH: servers and snippets in Blaze — design

Status: draft for the owner's approval (2026-12-07). Checked by a builder read-through; its two fixes are in.

## Why

Blaze is where the owner works with Claude on code. The owner also looks after servers, and
today that means a separate SSH app next to Blaze. This brings the servers into the same
window: pick a server, it connects in Blaze's terminal with no password typing, and the
commands the owner runs again and again sit one click away.

## What the owner gets

- **The switch.** A `Code | SSH` switch in the sidebar, right under the Blaze logo and name,
  above PROJECTS.
  - **Code** is today's Blaze, unchanged: projects, sessions, Claude's terminal, files.
  - **SSH** swaps the sidebar list, the center and the right panel for servers and snippets.
  - Blaze remembers which side was open last time (Claude's call).
  - Switching never stops anything: Claude sessions and SSH sessions keep running in the
    background, as Claude sessions do today when you switch projects.
- **Servers** (sidebar in SSH mode, under a SERVERS heading where PROJECTS was).
  - Each row shows the server's name and its host (IP or host name). A dot shows a server
    that is connected (green, like a running session).
  - `+` next to SERVERS opens a form: name, host, port (default 22), user, password. The
    password is optional: left blank, ssh uses the owner's keys, or asks in the terminal, as
    it normally would.
  - Right-click a server: Connect, Edit, Disconnect (when connected), Remove (Claude's call,
    like the session menu). Edit opens the same form, filled in; the password field shows
    that a password is saved without showing it, and can be replaced or cleared.
- **Connecting** (center in SSH mode).
  - One click on a server opens its session, or shows it if it's already open: one session
    per server (owner's choice). Several servers can be connected at once.
  - With a saved password, the owner never types it.
  - The first time Blaze connects to a server, ssh asks whether to trust the server's
    identity (its host key), in the terminal, and the owner types `yes`, exactly as in any
    terminal. Any other question ssh asks (a key's passphrase, a one-time code) also appears
    in the terminal and is answered there.
  - A wrong saved password: Blaze gives the saved password once per connection, never more
    (servers lock accounts after repeated failures). If the server refuses it, ssh asks
    again in the terminal, where the owner can type the right one; Edit fixes the saved one.
  - When a session ends or the connection drops: a "Disconnected — Reconnect" banner above
    the kept terminal text, like "Session ended — Resume" for Claude. Blaze turns on ssh's
    keep-alive so a dropped connection (sleep, Wi-Fi change) is noticed within about a
    minute and a half instead of freezing (Claude's call; it overrides the same two
    settings in `~/.ssh/config`).
  - With no server selected: the center says to pick a server, or add one with `+`.
  - Ctrl+click on web links works in SSH terminals too (project file links don't apply).
- **Snippets** (right panel in SSH mode, instead of the files).
  - A SNIPPETS heading with `+`. Two groups: ALL SERVERS, then THIS SERVER · <name> for the
    selected server (owner's choice: a snippet is either shared or for one server).
  - Each snippet has a name, a command (several lines allowed) and "for": all servers, or
    one server.
  - Each row shows the name, the start of the command, and a Run button. Run types the
    command into the selected server's session and presses Enter (owner's choice); several
    lines are sent line by line, each followed by Enter.
  - Run is greyed out when that server isn't connected, with a tooltip saying to connect
    first (Claude's call).
  - Right-click a snippet: Edit, Remove. The right panel opens and closes with Ctrl+B and
    keeps its width, as today.
- **Storage.**
  - Passwords: Windows Credential Manager, under the owner's Windows login (owner's choice).
  - Servers and snippets: Blaze's `config.toml`, without passwords.
  - Blaze never reads or writes `~/.ssh` itself (owner's choice: Blaze's own server list, no
    import). ssh, when it runs, still uses the owner's keys, agent and `~/.ssh/config` as
    usual.

```
 ⚡ Blaze                      │                          │ SNIPPETS                  [+]
 ┌──────┬──────┐              │  (web-01's terminal)     │ ALL SERVERS
 │ Code │ SSH  │              │                          │   Disk space   df -h    [Run]
 └──────┴──────┘              │                          │   Containers   docker…  [Run]
 SERVERS               [+]    │                          │ THIS SERVER · web-01
 ● web-01   203.0.113.10      │                          │   Deploy       ./dep…   [Run]
   db-01    203.0.113.11      │                          │
```

## Goals, non-goals, anti-goals

- **Goals:** connect to a saved server in one click without typing a password; keep several
  servers open next to Claude's sessions; run saved commands in one click; manage servers
  and snippets in the app.
- **Non-goals:**
  - Reading or importing `~/.ssh/config` (owner's choice).
  - File transfer (scp/sftp), port forwarding settings, jump hosts in the form. (ssh still
    applies whatever `~/.ssh/config` says.)
  - Several sessions to the same server.
  - Answering `sudo` password prompts on the server. Those appear in the terminal as usual.
  - Saving passwords on macOS and Linux. There the password field isn't shown and ssh asks
    in the terminal; everything else works (Claude's call: the owner uses Windows, and the
    other systems' keychains need extra system libraries).
  - Groups or folders of servers; sharing snippets between machines.
- **Anti-goals** (failures even if it "works"):
  - A password in `config.toml`, in Blaze's log, on ssh's command line, in an environment
    variable, or in the terminal's text or scrollback.
  - Blaze writing anything under `~/.ssh` or `~/.claude`.
  - Blaze answering ssh's "trust this server?" question itself, or switching that check
    off (no `StrictHostKeyChecking=no`, no `accept-new`).
  - A server's name, host or user turning into an ssh option (a host like `-oProxyCommand=…`
    must be refused, not run).
  - Trying a wrong saved password more than once per connection.
  - Switching between Code and SSH stopping, restarting or losing any session.

## Approaches considered

- **How the password gets to ssh** (Claude's call, checked with a test run on this machine):
  1. **Chosen: Windows' own `ssh.exe` in Blaze's terminal, with Blaze as ssh's password
     helper.** ssh has a standard hook for a program that answers its questions
     (`SSH_ASKPASS`, with `SSH_ASKPASS_REQUIRE=force`). Blaze starts ssh with that hook
     pointing at Blaze itself in a helper mode (like the existing `--preview-helper`). Checked
     on this machine (OpenSSH_for_Windows 9.5): ssh calls the helper for the host-key question
     too, and a helper started by ssh inside Blaze's terminal can write that question into
     the terminal and read the owner's typed answer from it. So the saved password goes
     straight from Credential Manager to ssh, and every other question stays in the
     terminal. Blaze's terminal, ssh's host-key checks, keys, agent and `~/.ssh/config` all
     work as they do today. A second test checked the hard case: a windowed program (as
     blaze.exe is in release) started by ssh from a folder whose path has a space (as the
     installer's folder can) attached to ssh's console, asked in Blaze's terminal and read
     the typed answer.
  2. **A built-in SSH library** (e.g. russh). Full control, but the terminal widget would
     need a second backend besides its PTY, Blaze would keep its own trusted-hosts file, and
     `~/.ssh/config`, agents and jump hosts would stop working. Much more code and more
     security-sensitive code. Not chosen.
  3. **Typing the saved password when "password:" shows on screen.** Simple, but Blaze could
     type the password into the wrong place: a server greeting or a program that prints
     "password:" after login would get the password, and it would show in the terminal and
     the shell history. Not chosen.
- **Where passwords live** (owner's choice): Credential Manager over the plain-text config
  file or switching to SSH keys.
- **Sessions** (owner's choice): one per server over several per server or one in total.
- **Snippets** (owner's choices): shared or per server; Run types and presses Enter.

## How it's built

- **Settings (`config.toml`).** New lists `servers` (id, name, host, port, user) and
  `snippets` (id, name, command, server: none for all servers, else a server id). New UI
  state: which side is open (Code or SSH) and the selected server. Old config files load
  unchanged (empty lists, Code side). A snippet whose server was removed is removed with it.
- **Passwords.** A generic credential in Windows Credential Manager per server, named after
  Blaze and the server's id (e.g. `Blaze SSH/<server id>`), written when the form is saved
  with a password, deleted when the password is cleared or the server is removed. Blaze
  already uses the `windows-sys` crate for Windows calls; the credential calls come from
  there (no new crate needed on Windows).
- **Starting a session.** A terminal like a Claude session's, running
  `%SystemRoot%\System32\OpenSSH\ssh.exe` (or `ssh` on PATH if that file is missing, and
  always `ssh` on PATH off Windows) with `-p <port>`, the keep-alive settings
  (`-o ServerAliveInterval=30 -o ServerAliveCountMax=3`), then `--`, then `user@host`.
  - The form refuses a host or user that is empty, starts with `-`, or contains spaces,
    control characters or `@` (user) — so it can never become an option.
  - With a saved password, Blaze also sets `SSH_ASKPASS=<path to blaze.exe>`,
    `SSH_ASKPASS_REQUIRE=force`, and Blaze's own variables that turn on the helper mode and
    name the server and this connection (never the password).
- **The helper mode.** ssh runs `SSH_ASKPASS` as a bare program with the question as its
  only argument, so it can't pass a flag: blaze.exe sees Blaze's helper variable at startup
  (before any window opens, like `--preview-helper`) and acts as the helper.
  - If the question is a password question (it ends in `password:`, any letter case,
    spaces trimmed) and this connection hasn't used the saved password yet, it reads that
    server's password from Credential Manager and prints it to ssh. It never writes the
    password anywhere else.
  - The password is handed out once per connection, enforced by the helper, not by ssh's
    settings: ssh counts password and keyboard-interactive logins separately, and both
    prompts end in `password:`. Blaze holds a one-use token per connection (e.g. a named
    Windows event it creates; the first helper call takes it). Later password questions on
    the same connection go to the terminal like any other question.
  - Any other question, or no saved password: it attaches to ssh's console (the terminal in
    Blaze), shows the question there, reads the owner's typed line, and prints that to ssh.
    Echo is off when the question looks secret (passphrase, password, code), on otherwise
    (yes/no).
  - If the helper can't attach to the console on some machine, it fails the question
    (ssh then refuses the server or the login, safely), and Blaze's log says why (Claude's
    call; tested working on this machine).
- **Snippets Run.** Writes the command to the session's terminal as typed input, each line
  followed by Enter, without the bracketed-paste markers (so it runs at once).
- **UI.** The switch is a two-part toggle under the brand strip. In SSH mode the sidebar
  shows SERVERS instead of PROJECTS and SESSIONS; the footer stays and counts what's shown
  (Claude sessions in Code mode, connected servers in SSH mode). The center shows the
  selected server's terminal; the right panel shows snippets. Shortcuts for Code things
  (Ctrl+P, Ctrl+W, Ctrl+N) do nothing in SSH mode. Closing Blaze ends SSH sessions, as it
  ends Claude sessions (the existing job object).
- **README.** A short section on SSH mode: servers, snippets, where passwords are kept.

## Checks

- Tests:
  - config: old files load; servers and snippets round-trip; no password field in the file.
  - the form's checks on host and user (`-oProxyCommand=x`, spaces, empty).
  - the ssh command line: port, keep-alive, `--`, destination; the helper variables only
    with a saved password; no password anywhere in the command or environment.
  - the helper: which questions count as password questions; that it prints the saved
    password for the first one only, and passes later ones and other questions to the
    terminal.
  - Credential Manager write, read, delete (on Windows, with a test-only name).
  - snippets: shared plus this server's, in that order; removed with their server; Run's
    bytes for one and several lines.
  - switching sides keeps sessions running.
- The owner checks by hand: add a server with a password, connect in one click, trust a new
  server by typing `yes`, run a snippet, switch to Code and back.

## Left to the builder

- The exact look of the switch, the forms and the snippet rows (following Blaze's style).
- How the helper finds the server's password (the variable's name and the credential name).
- Which characters a server name may contain; how long the command preview is.
- Whether a server's dot also shows "needs you"-style states (not required).
