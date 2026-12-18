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
- **Know when Claude needs you, or is done.** When a session stops on a permission prompt or a
  question, it gets a **needs you** badge. The window title counts them. When a session you
  aren't looking at needs you or finishes its work, the taskbar flashes and a desktop
  notification says which one; click it to go there.
- **Review first, fix small things.** Claude does most of the editing. Blaze shows the
  project's files, marks what changed, and previews images, PDFs, CSV, Word and PowerPoint
  files. For a small fix, click **✎ Edit** and type it in Blaze.

## What you get

| Light theme, a session at work | Previews: a CSV file as a table |
| --- | --- |
| ![Blaze in light mode, with a session running and a code tab open](docs/screenshots/blaze-light.png) | ![Blaze showing a CSV file as a table](docs/screenshots/blaze-csv-preview.png) |

The screenshots use made-up demo projects. The terminal in them runs a stand-in script that
prints a made-up conversation, not Claude Code itself.

- Left: your projects, then the sessions of the selected project (running ones first).
- Center: the selected session's terminal. `+ New` starts `claude`; click an old session to resume it.
  Right-click a session to fork it, copy its ID or stop it.
- Sessions on their own branch: `⎇+` next to `+ New` starts a session in its own folder and
  branch (a git worktree), so two sessions can work on one project without overwriting each
  other's files. See [below](#sessions-on-their-own-branch).
- Cost: each session shows what it cost at API prices: at the right of its row, in the grey
  line under its title, and (with tokens by kind and cost by model) in the pane of a session
  that isn't running. The project screen adds up all its sessions. Blaze reads the token counts
  Claude Code writes in its session files, subagents included. On a Claude plan (Pro, Max)
  tokens aren't billed one by one, so read it as a size, not a bill. A `+` means some model had
  no price in Blaze: its tokens are counted, its cost isn't.
- Message search: the sessions search box also looks through every prompt you typed and every
  reply Claude wrote (not tool output or thinking). Sessions found only that way show under
  **In messages**, with the first match and how many there are. Select one that isn't running
  to list its matching messages; click a message to read all of it.
- Terminal panel: Ctrl+Shift+` (or Ctrl+` when no terminal has the keyboard, or the `>_` button in
  the session header) opens plain terminals under Claude's, in the project folder: PowerShell on
  Windows, your login shell on macOS and Linux. `+` adds a tab, `×` closes one. They keep running
  while the panel is hidden or you look at another project; each project has its own. Code mode
  only.
- Ctrl+click a link in a session to open it: web links in your browser, project files (with
  `:line`) in a code tab. Hold Ctrl to see what is a link.
- Right: the project's files. Click a folder to open it, click a file to show it in a tab.
  Middle-click or × closes a tab. Files changed on disk since Blaze started get a green **M**;
  the header counts files changed since the selected session started. Files git ignores are
  shown greyed. Right-click a file or folder (or a tab) to add it to the Claude session on screen
  (`@path`), open it in your editor, reveal it in Explorer / Finder, or copy its path. In a file,
  click line numbers (Shift+click for a range) to add just those lines to Claude.
- Find in files: Ctrl+Shift+F, or the magnifier in the files header, opens a Search tab. It
  searches as you type (match case, whole word and regular expression are toggles), skips
  files git ignores, binary files and files over 2 MB, and groups matches by file. Click a
  match to open the file at that line.
- Previews: images (PNG, JPEG, GIF, WebP, BMP, ICO) and SVG show as pictures you can zoom
  (Fit, 1:1, −/+, Ctrl+wheel). PDFs show their pages. CSV and TSV files show as a table.
  Word (.docx) and PowerPoint (.pptx) files show as a readable outline. Markdown files show
  rendered (headings, lists, tables, coloured code, pictures from the project, and links you
  can click); web pictures aren't downloaded. SVG, CSV, TSV and Markdown can switch to their
  text. Previews refresh when the file changes on disk.
- Add a project with the `+` next to PROJECTS. It finds the Claude sessions you already ran there,
  and lists other folders that have Claude history so you can add them in one click.
- An orange dot and **needs you** mean a session is waiting on a choice from you (a permission
  prompt or a question). The window title counts them.
- When a session you aren't looking at (or any session, while Blaze is in the background) starts
  waiting or finishes its work, the taskbar flashes and a desktop notification names the project
  and the session. Click it to show that session. A finished session keeps a green check until
  you look at it.
- The footer shows how many sessions run, how many need you, and Blaze's own memory use.
- Command palette: Ctrl+Shift+P lists every Blaze action that can run right now (sessions,
  projects, the file in front, terminals, Git, theme, servers and snippets), with its shortcut.
  Type a few letters, press Enter. It works while a terminal has the keyboard and in SSH mode.
  Delete the `>` to find a file instead. It never stops a session or removes anything; those
  stay in the right-click menus.
- Light and dark: the button at the right of the footer switches System → Light → Dark.
  System follows your Windows setting. The choice is saved as `theme` under `[ui]` in
  `config.toml`. The terminal stays dark in both.
- Closing the window while sessions run, SSH servers are connected or files have unsaved
  changes asks first. It says what would end and which files aren't saved. **Keep working** is
  the default (Enter and Esc keep Blaze open). With unsaved files it also offers **Save all and
  exit**; only a click on the red **Exit** (or **Exit without saving**) closes at once. With
  nothing running and nothing unsaved, Blaze closes at once.

### Editing in Blaze

Claude does most of the editing. For a small fix you don't need another editor.

- Click **✎ Edit** at the top right of a code tab (or in the bar of a Markdown, CSV or SVG tab),
  choose **Edit in Blaze** in a file's right-click menu, or use the command palette. The tab
  becomes an editor, at the line you were looking at.
- Ctrl+S (or **Save**) writes the file. Until then the tab name has a **●** in front and the bar
  says "unsaved changes". There is no auto-save.
- Tab indents with the file's own indent (spaces or a tab; a real tab in a `.tsv` file),
  Shift+Tab outdents, Enter keeps the indent. Ctrl+Z undoes, Ctrl+F finds. Right-click for Cut,
  Copy, Paste and Select all. Click a line number to select that line, Shift+click for a range.
- Blaze keeps the file's line endings (LF or CRLF) and its UTF-8 byte order mark.
- When Claude or another program changes the file while you edit: with nothing unsaved the
  editor takes the new text quietly, keeping your place (Ctrl+Z won't undo their change). With
  unsaved changes a bar offers **Load theirs** or **Keep mine** (Ctrl+Z after Load theirs brings
  your text back). Saving over a change made on disk asks first.
- **Done** goes back to the viewer. Done, closing the tab or closing Blaze with unsaved changes
  asks whether to save. Removing a project or branch folder waits until its files are saved
  or closed. Commit and Merge say that they use what's saved on disk.
- "Add lines to Claude" and "Open in your editor" are greyed while the file has unsaved
  changes, because Claude reads the file on disk.
- Blaze edits UTF-8 text up to 1 MB. Bigger files and other encodings open in your editor
  instead.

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

### Sessions on their own branch

Two Claude sessions in one folder edit the same files. To keep them apart, click `⎇+` next to
`+ New` (or right-click the project, or use the command palette) and type a branch name. Blaze
makes the branch from the project folder's last commit (`git worktree add`) in a folder next to
the project, `shop-app.worktrees\fix-login` (a `/` in the name becomes `-`), and starts the
session there.

- The session's row shows `⎇ fix-login`. While it is on screen, the files panel, the Git tab,
  Find in files, Ctrl+P and new terminals all use its folder.
- Uncommitted changes in the project folder stay there: the branch starts from the last commit.
- Files git ignores (like `.env`) aren't copied. List the ones a branch needs in a
  `.worktreeinclude` file in the project's top folder (same patterns as `.gitignore`); Blaze
  copies the ignored files that match.
- Click the open project in the sidebar to see its project screen. **Branches with their own
  folder** lists each one: its sessions, commits not in the project's branch, and uncommitted
  changes. From there, the `⎇ fix-login ▾` menu in the session header, or a session's
  right-click menu: **New session here**, **Merge into main…** (`git merge` in the project
  folder; fix any conflicts in the project's Git tab) and **Remove…**.
- Remove deletes the folder. The branch goes too only when all its commits are merged;
  otherwise it stays, so no commit is lost. A folder with uncommitted changes asks with a red
  **Remove and lose changes** button. Remove waits until no session or terminal runs there.
- The project must be the top folder of a git repository, checked out the normal way (not
  itself a worktree or a submodule).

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
| Ctrl+Shift+P | Command palette: every action by name (delete the `>` to find a file) |
| Ctrl+P | Find a file by typing part of its name (↑↓, Enter, Esc) |
| Ctrl+1 … Ctrl+9 | Switch to project 1 … 9 |
| Ctrl+B | Show or hide the files panel (the snippets panel in SSH mode) |
| Ctrl+W | Close the code tab in front |
| Ctrl+S | Save the code tab in front, while it has unsaved changes |
| Ctrl+Shift+F | Find in files, or in the scrollback of the terminal that has the keyboard |
| Ctrl+F | Find in the code tab in front, or the one under the mouse (Enter / Shift+Enter, Esc) |
| Ctrl+Shift+[ / ] | Previous / next running session, across projects |
| Ctrl+click | Open the web link or project file under the mouse in a session (Cmd+click on macOS) |

Claude Code itself uses Ctrl+N, P, B and W, so while a session's terminal has the keyboard
those keys go to Claude Code. Add Shift (Ctrl+Shift+N, B, W) to reach Blaze instead;
Ctrl+Shift+P opens the command palette, where Backspace switches to files. (On macOS, Cmd
never goes to the terminal.) In SSH mode only Ctrl+B and Ctrl+Shift+P work; the others are
for the Code side.

## Download

[Releases](../../releases) have builds for Windows (x64),
macOS (Apple silicon and Intel) and Linux (x64). You still need Claude Code installed.
The builds are not signed: Windows SmartScreen may warn the first time, and on macOS run
`xattr -dr com.apple.quarantine /Applications/Blaze.app` once after dragging Blaze from the
disk image to Applications (or allow it under System Settings → Privacy & Security).

To build the macOS app yourself, run `bash build-macos.sh` on a Mac (add
`x86_64-apple-darwin` for Intel). It writes `dist/blaze-<version>-macos-arm64.dmg`.

The CI and Release workflows only run when started by hand (Actions tab → Run workflow),
never on push. Run Release on a tag like `v0.1.0` to build all four and attach them to a
GitHub release.

Settings live in `config.toml` in your config folder (`%APPDATA%\blaze\` on Windows,
`~/.config/blaze/` on Linux, `~/Library/Application Support/blaze/` on macOS). Set `BLAZE_CONFIG`
to use another file. If `claude` isn't on your PATH, set `claude_path = "..."` in that file.
To choose the editor for "Open in…", set `editor = ["program", "args…"]` (`{file}` and `{line}`
are filled in). Otherwise Blaze uses VS Code, Cursor, Zed or Sublime Text if one is on your PATH,
then Notepad (TextEdit on macOS).
`notifications = false` turns off the desktop notifications (the taskbar still flashes).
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
Ctrl+Shift+F find in the scrollback (Enter and Shift+Enter step through the matches, Esc closes).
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
    - The tree shows every file and greys what git ignores (`.gitignore`, `.git/info/exclude`,
      the global gitignore); it always hides `.git`. Ctrl+P and terminal links skip ignored
      files. Folders are listed when you open them.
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
