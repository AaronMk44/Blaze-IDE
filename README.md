# Blaze

A lightweight, native desktop workspace for developing with Claude Code (Rust + egui, no webview).
Full spec: [`docs/BLAZE_SPEC.md`](docs/BLAZE_SPEC.md).

![Blaze in dark mode. A session is waiting on a permission prompt, so it shows "needs you".](docs/screenshots/blaze-dark.png)

## Why Blaze

When Claude Code writes the code, you spend your day in a terminal: starting sessions,
answering Claude's questions and checking what it changed. A full editor like VS Code is a lot
of program for that. Blaze is built for just this way of working.

- **Lighter than VS Code.** Blaze is a native Rust app: no webview, no Electron. In the
  screenshots it uses about 50 MB with nothing running and about 60 MB with a session open.
  It only redraws when something changes, so it sits idle when you aren't using it.
- **All your sessions in one place.** Every Claude session for every project is in one list,
  with running ones first. Resume, fork or start a session in one click. No hunting for
  session IDs.
- **Know when Claude needs you.** When a session stops on a permission prompt or a question,
  it gets a **needs you** badge. The window title counts them, and the taskbar flashes if you
  are looking at something else.
- **Review, don't edit.** Claude does the editing. Blaze shows the project's files, marks what
  changed, and previews images, PDFs, CSV, Word and PowerPoint files. The viewer is
  read-only on purpose.

## What you get

| Light theme, a session at work | Previews: a CSV file as a table |
| --- | --- |
| ![Blaze in light mode, with a session running and a code tab open](docs/screenshots/blaze-light.png) | ![Blaze showing a CSV file as a table](docs/screenshots/blaze-csv-preview.png) |

The screenshots use made-up demo projects. The terminal in them runs a stand-in script that
prints a made-up conversation, not Claude Code itself.

- Left: your projects, then the sessions of the selected project (running ones first).
- Center: the selected session's terminal. `+ New` starts `claude`; click an old session to resume it.
  Right-click a session to fork it, copy its ID or stop it.
- Ctrl+click a link in a session to open it: web links in your browser, project files (with
  `:line`) in a code tab. Hold Ctrl to see what is a link.
- Right: the project's files. Click a folder to open it, click a file to show it in a tab.
  Middle-click or × closes a tab. Files changed on disk since Blaze started get a green **M**;
  the header counts files changed since the selected session started.
- Previews: images (PNG, JPEG, GIF, WebP, BMP, ICO) and SVG show as pictures you can zoom
  (Fit, 1:1, −/+, Ctrl+wheel). PDFs show their pages. CSV and TSV files show as a table.
  Word (.docx) and PowerPoint (.pptx) files show as a readable outline. SVG, CSV and TSV can
  switch to their text. Previews refresh when the file changes on disk.
- Add a project with the `+` next to PROJECTS. It finds the Claude sessions you already ran there,
  and lists other folders that have Claude history so you can add them in one click.
- An orange dot and **needs you** mean a session is waiting on a choice from you (a permission
  prompt or a question). The window title counts them, and the taskbar flashes when a session
  you aren't looking at starts waiting.
- **Dev servers**: the *Servers* button in the FILES header opens a tab listing every program
  listening on a TCP port on this machine: the port, the command, its memory and how long it
  has run. Programs started inside one of your projects are grouped under it; the rest are
  under *Other*. **Open** shows `http://localhost:<port>` in your browser. **Stop** asks
  first, then ends the program (on macOS and Linux it is asked to quit, and *Force stop* is
  offered if it stays). The list is read every 2 seconds, and only while the tab is showing.
  On macOS and Linux only your own programs are listed (not another user's or root's, such
  as a system database). On Linux a server that runs several worker processes shows as one
  of them, and stopping it may only restart that worker: stop such servers where you
  started them.
- The footer shows how many sessions run, how many need you, and Blaze's own memory use.
- Light and dark: the button at the right of the footer switches System → Light → Dark.
  System follows your Windows setting. The choice is saved as `theme` under `[ui]` in
  `config.toml`. The terminal stays dark in both.
- Closing the window while sessions run or SSH servers are connected asks first. It says what
  would end. **Keep working** is the default (Enter and Esc keep Blaze open); only a click on
  the red **Exit** closes it. With nothing running, Blaze closes at once.

### Git tab

Click the branch name (`⎇ main`) or "N changed by Claude" in the FILES header to open a
**Git** tab next to the file tabs. It uses the git you have installed (2.31 or newer), with
your own settings and logins: Git Credential Manager, SSH keys and commit signing work as
they do in a terminal.

- **Changes:** STAGED and CHANGES lists, like VS Code. `+` stages a file, `−` unstages it,
  `+ all` / `− all` do the whole list. Type a message and click **Commit N files**
  (Ctrl+Enter in the box also commits). Blaze never writes the message for you.
- **Diffs:** click a file to see its changes in a **Diff** tab under the list; ↑ and ↓ move
  through the list. Past commits work the same way from **History**.
- **Discard** puts a file back to its last staged or committed version, and deletes a new
  file git doesn't have. It asks first, and it can't be undone.
- **History:** the branch's commits, 100 at a time; `↑` marks commits not pushed yet.
- **Branches:** click one to switch to it; click a remote branch to make a local branch that
  follows it. `+ New branch` makes one from the current commit. While a Claude session runs
  in the project, switching asks first.
- **Pull, Push, Sync:** Sync is Pull, then Push. A branch's first push sets its remote
  branch. Never a force push. Blaze checks the remote when the tab opens.
- The tab stays current on its own: commits, pulls and switches Claude makes in its terminal
  show up within about a second.

### Local models

A session can run on a model on your own computer instead of Claude. Blaze still starts
Claude Code; it points it at a local model server ([Ollama](https://ollama.com)) for that
session only, so nothing in it is sent to Anthropic.

- **Set it up.** Click `Local model: off` above the footer. The address is filled in for
  Ollama on this computer; `Find models` lists what the server has (download one first, for
  example `ollama pull flint-1.1`). `Turn off` in the same dialog stops offering it.
- **Blaze asks every time.** With a local model set up, every new session, resume and fork
  first asks where it should run: `Claude` or `Local model`. Nothing is picked for you: no
  button has the keyboard and Enter does nothing. `C` picks Claude, `L` picks the local
  model, `Esc` starts nothing.
- **Resuming is never automatic.** The question says what the session last ran on. A session
  that ran on a local model is never resumed or forked without asking, even after the local
  model is turned off, because resuming it on Claude sends its whole conversation to
  Anthropic. The dialog says so before you choose.
- **Fewer questions.** Tick `Ask fewer questions in local sessions` in the dialog and local
  sessions start in Claude Code's accept-edits mode with its command sandbox on: file edits
  run without asking, and so do shell commands, which the sandbox keeps inside the project
  folder (macOS and Linux). You are still asked the first time a command reaches a website,
  and when a command needs to leave the sandbox. On Windows there is no sandbox, so only
  file edits stop asking. Nothing checks whether a step is wise, so use it in folders where
  a wrong step can be undone. Sessions on Claude are not changed by this.
- **Why not auto mode.** Claude Code's auto mode can't be used with a local model: its
  safety check runs on Anthropic's servers, which a local session never reaches, so every
  checked step asks ("Auto mode can't check actions in this session"). Running the check on
  the local model takes most of a minute per step, often fails, and is being removed from
  Claude Code.
- **You can see where each one runs.** While the session on screen is running on a local
  model, everything orange in Blaze turns blue (the logo, buttons, links, highlights, the
  "needs you" marks, code keywords); on Claude it is its usual orange. What Claude Code
  draws inside the terminal keeps its own colors, and so does the window icon.
  A running session's header also ends in `Claude` or `local model <name>`, and sessions on
  a local model are marked `local: <name>` in the list.
- **The terminal names the local model, not Claude.** A local session still runs through
  Claude Code, which would name Claude on its start screen, in its hints and in its
  questions. Blaze shows those in other words: the start screen reads `Local model` with the
  model's name, where it runs and how much it reads at once; `Claude` becomes the model's
  name (`Auto mode lets flint-1.1 handle permission prompts…`) and `Claude Code` becomes
  `this tool`; Claude's mascot is not drawn. Only the picture changes: what you type, what
  the model writes and what commands print are shown exactly as they are, and copying text
  gives the original words. A few things still say Claude: web addresses, the word
  `Anthropic`, and a phrase that is split across two lines.
- **Context size.** The dialog's `Context size (tokens)` is how much the model reads at
  once; `Find models` fills it in from the server. Blaze passes it to Claude Code
  (`CLAUDE_CODE_MAX_CONTEXT_TOKENS`), which otherwise assumes a million tokens, says so on
  its start screen, and tidies up a long conversation too late.
- With no local model set up, and for sessions that only ever ran on Claude, nothing changes:
  Blaze starts `claude` straight away.
- Blaze tells the two apart by the model named in the session's latest reply. A session with
  no reply yet has nothing to go by, and counts as a Claude session once the local model is
  turned off.
- If Claude Code's own settings files set `ANTHROPIC_BASE_URL` in an `env` block, that wins
  over what Blaze passes. Blaze also passes the local model's name, so such a session fails
  with an unknown-model error instead of quietly running on Claude.
- A local model is slower and weaker than Claude, cannot read images, and only some of
  Claude Code's tools work fully through Ollama.

### SSH mode

The `Code | SSH` switch under the Blaze name swaps the window to your servers. Code is
everything above; SSH shows servers on the left, a server's terminal in the center and
snippets on the right. Switching never stops anything: Claude sessions and SSH sessions keep
running on the other side. Blaze remembers which side was open.

- **Servers.** Add one with the `+` next to SERVERS: name, host, port, user and an optional
  password. Click a server to connect; click it again later to see its session. One session
  per server, and several servers can be connected at once (green dot). Right-click a server to
  connect, disconnect, edit or remove it (Remove works once it's disconnected). When a connection ends, a "Disconnected — Reconnect"
  banner sits above the kept text.
- **Passwords** are kept in Windows Credential Manager (as `Blaze SSH/<id>`), never in
  `config.toml`. Blaze gives ssh the saved password once per connection, and only when ssh
  asks for that server's own `user@host` login; if the server refuses it, ssh asks in the
  terminal and Edit fixes the saved one. A jump host from `~/.ssh/config`, or a `HostName`
  there that changes the address, is asked about in the terminal instead. Leave the password blank
  to use your SSH keys. Saved passwords are Windows-only; on macOS and Linux ssh asks in the
  terminal.
- **New servers.** The first time, ssh asks in the terminal whether to trust the server's key:
  type `yes`. Blaze never answers that question for you. Any other question (a key's
  passphrase, a one-time code) is also answered in the terminal.
- **Snippets.** Saved commands, for all servers or for one. Run types the command into the
  shown server's session and presses Enter (several lines go one by one). Run is greyed out
  until that server is connected. Right-click a snippet to edit or remove it.
- Blaze runs Windows' own `ssh.exe` (the OpenSSH Client feature), so your keys, agent and
  `~/.ssh/config` work as usual. Blaze never writes to `~/.ssh`.

### Keyboard shortcuts

Ctrl is Cmd on macOS.

| Keys | Does |
| --- | --- |
| Ctrl+N | New session in the current project |
| Ctrl+P | Find a file by typing part of its name (↑↓, Enter, Esc) |
| Ctrl+1 … Ctrl+9 | Switch to project 1 … 9 |
| Ctrl+B | Show or hide the files panel (the snippets panel in SSH mode) |
| Ctrl+W | Close the code tab in front |
| Ctrl+Shift+[ / ] | Previous / next running session, across projects |
| Ctrl+click | Open the web link or project file under the mouse in a session (Cmd+click on macOS) |

Claude Code itself uses Ctrl+N, P, B and W, so while a session's terminal has the keyboard
those keys go to Claude Code. Add Shift (Ctrl+Shift+N, P, B, W) to reach Blaze instead.
(On macOS, Cmd never goes to the terminal.) In SSH mode only Ctrl+B works; the others are for
the Code side.

## Download

[Releases](../../releases) have builds for Windows (x64),
macOS (Apple silicon and Intel) and Linux (x64). You still need Claude Code installed.
The builds are not signed: Windows SmartScreen may warn the first time, and macOS asks
before the first start (see [Install on macOS](#install-on-macos)).

The CI and Release workflows only run when started by hand (Actions tab → Run workflow),
never on push. Run Release on a tag like `v0.1.0` to build all four and attach them to a
GitHub release.

Settings live in `config.toml` in your config folder (`%APPDATA%\blaze\` on Windows,
`~/.config/blaze/` on Linux, `~/Library/Application Support/blaze/` on macOS). Set `BLAZE_CONFIG`
to use another file. If `claude` isn't on your PATH, set `claude_path = "..."` in that file.
The local model is the `[local_model]` table there (`url`, `model`, `hands_off` and `context`); the dialog writes it.
Blaze writes only this file. It reads `~/.claude/projects` but never writes there.

## Install on Windows

Needs Rust and [Inno Setup 6](https://jrsoftware.org/isinfo.php). In the repo folder run
(in cmd or PowerShell):

```bat
.\build.cmd
```

It builds the release `blaze.exe` and then the setup file `dist\blaze-setup-<version>.exe`
(the version comes from `Cargo.toml`). Run that file to install or update Blaze.

- It installs for you only, into `%LOCALAPPDATA%\Programs\Blaze`, with no admin prompt, and
  adds Blaze to the Start menu.
- Close Blaze before you update or uninstall. If it is open, setup asks you to close it; it
  never closes Blaze itself, since that would end your running Claude sessions.
- Uninstall from Windows' Installed apps. Your settings (`config.toml`, above) stay.

## Install on macOS

1. Download the disk image for your Mac from [Releases](../../releases):
   `blaze-<version>-macos-arm64.dmg` for Apple silicon (M1 and later), or
   `blaze-<version>-macos-x64.dmg` for an Intel Mac. Not sure which you have? Apple menu →
   About This Mac: "Chip: Apple M…" is Apple silicon, "Processor: Intel…" is Intel.
2. Open the disk image and drag **Blaze** onto **Applications**. Then eject the disk image.
3. Blaze isn't signed with an Apple developer certificate, so macOS stops the first start
   of a downloaded copy. Allow it once, either way:
   - In Terminal: `xattr -dr com.apple.quarantine /Applications/Blaze.app`
   - Or open Blaze, close the warning, then go to System Settings → Privacy & Security and
     click **Open Anyway** next to the note about Blaze.
4. Open Blaze from Applications or Launchpad. The first time it reads a project in Documents,
   Desktop or Downloads, macOS asks whether Blaze may use that folder: allow it.

Needs macOS 11 or later, and Claude Code installed. Blaze finds `claude` the way your
terminal does: started from Finder, it takes the `PATH` of your login shell. If it still
says it can't find `claude`, set `claude_path = "..."` in
`~/Library/Application Support/blaze/config.toml` (`which claude` in Terminal prints the
path).

To update, drag the new version onto Applications and choose Replace (close Blaze first:
that ends its running sessions). To remove Blaze, move it from Applications to the Trash;
your settings stay in `~/Library/Application Support/blaze/`.

To build the app yourself, run `bash build-macos.sh` on a Mac with Rust and the Xcode
command line tools (add `x86_64-apple-darwin` for Intel). It writes
`dist/blaze-<version>-macos-arm64.dmg`.

## Build from source

```sh
cargo run -p blaze             # or: cargo run -p blaze --release
cargo test -p blaze            # config, launch args, session rows, workers
```

```
Cargo.toml              workspace
crates/
  blaze-term/           egui terminal widget on alacritty_terminal + its PTY   (Milestone 1)
  blaze-sessions/       discover + parse Claude Code sessions (read-only)      (Milestone 2)
  blaze/                the app                                                (Milestone 3)
assets/                 bundled fonts (OFL, see assets/fonts/README.md) and the app icon
docs/                   spec, screenshots
installer/              Inno Setup script for the Windows setup file
```

## Try the terminal widget

```sh
cargo run -p blaze-term --example demo              # your shell (PowerShell on Windows)
cargo run -p blaze-term --example demo -- claude    # any program + args
cargo test -p blaze-term                            # unit tests + real-PTY tests
```

Keys: Ctrl+Shift+C copy, Ctrl+Shift+V (or Ctrl+V) paste, Shift+PgUp/PgDn scroll, right-click menu.
Shift+Enter sends ESC+CR, which Claude Code treats as "new line".

## Try the sessions library

```sh
cargo run -p blaze-sessions --example list -- <folder>   # sessions started in <folder>, newest first
cargo run -p blaze-sessions --example list               # every folder with Claude history
cargo test -p blaze-sessions                             # fixture + temp-folder tests
```

It only reads `~/.claude/projects` (or `$CLAUDE_CONFIG_DIR/projects`). It never writes there.

## Milestones

- [x] 1. Terminal spike (`blaze-term` demo)
- [x] 2. Sessions library (`blaze-sessions` + `list` example)
- [x] 3. App shell
- [x] 4. Files
- [x] 5. Polish

## Notes

- PTY: alacritty_terminal's own `tty` module (ConPTY on Windows). `portable-pty` is not used.
- Box-drawing and block characters are drawn as shapes, so borders and the Claude logo join cleanly.
- Characters no bundled font has (CJK, emoji) fall back to system fonts (eframe `system_fonts`).
- Programs started in the terminal get `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=blaze`.
- Sessions (checked against the real files on the dev machine):
  - A session belongs to the folder in its first recorded `cwd`. The `~/.claude/projects` folder
    name is only a fast first guess, because two folders can encode to the same name and old
    Windows sessions use a lowercase drive letter (`c--…`).
  - Title: `/rename` title, else Claude's AI title (`ai-title` record), else the first prompt
    you typed. Real files have no `summary` records; old ones are still read if present.
  - Reads the start of the file until the first typed prompt, plus the last 64 KB. Real files
    re-write their title up to ~32 KB from the end, so 16 KB was not enough.
  - Results are cached by file size and modification time.
- App:
  - No file reading, process starting or config writing happens in the UI loop. Background
    threads do it and wake the UI when something changes.
  - `~/.claude/projects` is watched. Lists refresh 300 ms after the last change, plus a safety
    refresh every 30 s.
  - New: `claude --session-id <new>`. Resume: `claude --resume <id>`.
    Fork: `claude --resume <id> --fork-session --session-id <new>`.
  - Stop sends Ctrl+C, then Ctrl+C again after 250 ms, and kills the process if it is still
    running after 3 s.
  - Files panel:
    - The tree follows `.gitignore` (and `.ignore`, `.git/info/exclude`, the global gitignore)
      and always hides `.git`. Folders are listed when you open them.
    - Blaze watches the shown project, and any project with a running session (Claude only
      edits while it runs). Changes settle for 200 ms before the tree and open tabs refresh.
      Changes under ignored paths (`target/`, `node_modules/`) are not counted.
    - Colors come from syntect with the `two-face` grammars (TypeScript, TOML and more),
      on their own thread. Files over 2 MB are shown without colors; over 20 MB they aren't
      read. Coloring stops at a line over 5,000 bytes (minified files).
  - Code tabs left open are saved per project (paths relative to the project) and come back
    next time. Quick-open (Ctrl+P) searches up to 20,000 files, listed on the files thread;
    the list is fetched again only after files are added or removed.
  - "Needs you": once a running session has printed nothing for 1.5 s, Blaze reads its screen
    once. It counts as waiting when there is a numbered choice list with one option selected
    (`❯ 1. Yes`) and no input box below it. While it waits, new output is checked at once, so
    the badge goes away as soon as you answer but stays (with no second alert) when the menu
    only redraws. The rules and the screens they were tuned on are in
    `crates/blaze/src/status.rs` and `crates/blaze/tests/fixtures/screens/`. To capture a
    screen: `cargo run -p blaze-term --example screen -- <seconds> <program> [args...]`.
  - Memory in the footer is what Blaze uses, plus the preview helper while it runs: private
    bytes on Windows (what Task Manager shows), anonymous resident memory on Linux, the
    physical footprint on macOS. Measured in a debug build with one project and three code
    tabs open: about 44 MB.
  - Previews:
    - Blaze never decodes an image, PDF or Office file itself. A helper process (the same
      program, started as `blaze --preview-helper`) does it, so a broken file can't crash
      Blaze or its sessions. The helper starts when a preview needs it and quits after 30 s
      with nothing to do. An answer that takes over 10 s ends the helper, and the tab says
      the file took too long.
    - Files over 100 MB, and images over 50 megapixels, aren't previewed. Pictures are drawn
      at most 4096 px on their long side, at the size they are shown. PDFs draw only the
      pages in view. A preview out of sight for 30 s drops its pixels.
    - CSV and TSV use the text limits above (no table over 20 MB). Column widths come from
      the first 200 rows.
    - Word and PowerPoint files are shown as an outline: headings, paragraphs, lists,
      tables, pictures and speaker notes, in order. The page layout, fonts and charts are
      not drawn (charts and diagrams show as `[chart]` / `[diagram]`). Old `.doc` / `.ppt`
      files and password-protected files aren't supported.
  - Killing Blaze ends the `claude` processes it started. On Windows Blaze puts itself in a
    job object that ends everything it started if Blaze crashes or is killed. On a normal exit
    Blaze closes the terminals and Windows then ends the sessions in them (a few seconds later
    in testing); anything else they started, such as a browser Claude opened, keeps running.
    Elsewhere the closed terminal hangs the sessions up.
  - A project whose folder was deleted or moved shows "folder gone", with a button to remove
    it from Blaze. The folder is checked again at least every 30 s.
  - If Blaze is started from inside Claude Code, it clears `CLAUDECODE`,
    `CLAUDE_CODE_ENTRYPOINT` and `CLAUDE_CODE_SSE_PORT` so the sessions it starts don't think
    they are nested.
