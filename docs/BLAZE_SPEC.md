# Blaze — Build Spec

Blaze is a lightweight, native desktop workspace for developing with Claude Code. It replaces VS Code for a terminal-first workflow: you add projects, see every Claude session per project, resume or start sessions in an embedded terminal, browse the project's file tree, and view source files in tabs.

**Design reference:** https://claude.ai/artifact/3ZNmhWmCqgyG8bjgYtsHRH — the artboards titled **"D · Combined"** (main window) and **"D · Add project panel"** are the target. Artboards A–C are earlier explorations; ignore them except as context.

---

## 1. Goals and non-goals

**Goals**
- Pure native Rust GUI (egui). No webview, no Electron.
- Idle memory under ~80 MB with 3 projects open and 2 live sessions. Idle CPU ≈ 0% (repaint only on input or new data).
- Single binary for Windows, macOS, Linux.
- Fast: project switch and session list render feel instant (< 50 ms) even with hundreds of sessions.

**Non-goals for v1**
- Editing source files (viewer is read-only). Keep the code viewer design open to editing later.
- LSP, debugger, extensions, git operations beyond showing branch and modified markers.
- Any network calls of its own. Blaze only launches the user's `claude` CLI.

---

## 2. Tech stack (versions checked December 2026)

| Purpose | Crate | Notes |
|---|---|---|
| App shell | `eframe` 0.38 | Use the **glow** renderer (not wgpu) for lower memory and binary size. |
| Docking / panels / tabs | `egui_dock` 0.23 | Right panel's code tabs; allow future splits. |
| Code highlighting | `egui_extras` 0.38 with `syntect` feature | Or `syntect` directly if more control is needed. |
| Terminal emulation | `alacritty_terminal` 0.26 | Grid, parser, selection, scrollback. |
| PTY | `portable-pty` 0.9 | Or alacritty's own `tty` module — pick one, don't mix. Must support Windows ConPTY. |
| File listing | `ignore` 0.4 | Respects `.gitignore`. |
| File watching | `notify` 9 (+ debouncer) | Watch project roots and `~/.claude/projects`. |
| Folder picker | `rfd` | Native dialog. |
| Config / data | `serde`, `serde_json`, `toml`, `dirs`, `uuid` (v4) | |
| Threading | `crossbeam-channel` | Worker → UI events. |

**Important:** `egui_term` 0.1.0 exists but is pinned to egui 0.31 / alacritty_terminal 0.25. Do **not** depend on it. Use it only as a reference implementation; write our own widget against egui 0.38 + alacritty_terminal 0.26.

Fonts (bundle in the binary via `include_bytes!`): **Inter** (UI), **JetBrains Mono** (code + terminal), plus a fallback font covering box-drawing, block elements, arrows, `⎿ ● ✻ ⎇` and common symbols (e.g. Symbols Nerd Font or Noto Sans Symbols 2). Claude Code's TUI uses these glyphs heavily.

---

## 3. Repository layout

Cargo workspace:

```
blaze/
  Cargo.toml                # workspace
  crates/
    blaze-sessions/         # lib: discover + parse Claude Code sessions (no GUI deps)
    blaze-term/             # lib: egui terminal widget on alacritty_terminal + PTY
    blaze/                  # bin: the app
      src/
        main.rs             # eframe setup, fonts, theme
        app.rs              # App state + update()
        theme.rs            # colors, spacing, egui Visuals
        config.rs           # projects list persistence
        workers/            # session indexer, tree loader, file loader, watchers
        ui/
          sidebar.rs        # header, projects, sessions
          session_view.rs   # center: session header + terminal
          files_panel.rs    # right: tree + code tabs
          add_project.rs    # modal
  assets/fonts/
```

---

## 4. Window layout (match "D · Combined")

Default window 1440×900, min 1000×640. Three columns:

### 4.1 Left column (300 px, resizable 240–420)
Top to bottom:
1. **Header (44 px):** small accent square + "Blaze".
2. **PROJECTS section:** label + small **+** button (opens Add Project modal). One row per project:
   - Name on the left.
   - Status badge on the right, priority order:
     - Orange dot + **"needs you"** — any session in the project is waiting for approval/input (see §7.3).
     - Green dot + **"N running"** — N live Claude PTYs in this project.
     - Muted relative time (**"2d ago"**) — last session activity (newest `.jsonl` mtime).
   - Active project: highlighted background + 2 px accent bar on the left.
   - Right-click: Rename, Reveal in file manager, Remove from Blaze (never deletes files).
3. Divider.
4. **SESSIONS · {PROJECT NAME}:** search field (filters by title/first message) + **+ New** (accent button).
5. Session list grouped as **RUNNING** then **EARLIER** (sorted by last activity, newest first). Each row:
   - Status dot (green running, orange needs-you, none otherwise).
   - Title (bold if running).
   - For running sessions: first-message preview line (muted, ellipsized).
   - Meta line: `{git branch} · {started HH:MM | today HH:MM | yesterday | D Mon}`.
   - Selected session: highlighted + accent bar.
   - Click: if a live terminal exists → show it; else → resume it.
   - Right-click: Resume, Fork (resume with `--fork-session`), Copy session ID, Stop (if running).
6. **Footer:** totals across all projects — "3 running · 1 needs you" (colored), and Blaze's own memory usage.

### 4.2 Center (flex)
The active session's terminal.
- **Session header (52 px):** status dot, title (14 px semibold), mono sub-line `⎇ {branch} · {short id} · {launch mode}`; right-aligned **Fork** and **Stop** buttons (outlined).
- **Terminal** fills the rest, background darker than panels. When no session is selected: an empty state with "+ New session" and a hint of keyboard shortcuts.
- When a session's process exits, keep the terminal contents visible with a slim banner: "Session ended — Resume".

Running sessions keep running when you switch sessions or projects. Only the visible terminal is rendered.

### 4.3 Right column (500 px, resizable 320–900, collapsible with Ctrl+B)
1. **Header (52 px):** "FILES" label; right side shows "{n} changed by Claude" in green when files changed since the session started (from file watcher events).
2. **File tree (default 250 px tall, resizable split):** lazy-loaded directories, chevrons, mono 12.5 px, 24 px rows. Files modified since app start show a green **M** at the right. Selected file highlighted. Respect `.gitignore`; always hide `.git`.
3. **Code tabs** (`egui_dock`): click a file in the tree to open/focus a tab; middle-click or × closes. Active tab has a 2 px accent top border.
4. **Code viewer:** read-only, syntax highlighted, line-number gutter, virtualized rows (`ScrollArea::show_rows`). Auto-reload when the file changes on disk (keep scroll position). Files > 2 MB: show without highlighting; binary files: "Binary file — {size}"; images (png/jpg/gif/webp/svg-as-text): optional, low priority.

---

## 5. Add Project modal (match "D · Add project panel")

Opens from the **+** in PROJECTS. 600 px wide dialog over a dimmed window.
- Title "Add project", close ×, subtitle: "Pick a folder. Any Claude sessions you've already run there will show up straight away."
- **Folder:** mono text field + **Browse…** (`rfd` folder picker). Supports `~`.
- **Display name:** auto-filled from folder name, editable.
- **Detection box** (green when sessions found): "Found N Claude sessions for this folder", sub-line: git repo + branch, last session relative time, "CLAUDE.md present". Update live (debounced) as the path changes. Show a neutral/red state for "Folder doesn't exist" and "Already added".
- **OTHER FOLDERS WITH CLAUDE HISTORY:** folders found in `~/.claude/projects` that aren't added yet, newest first, each with session count, last activity and an **Add** button. Hide folders that no longer exist.
- Footer: checkbox "Start a new Claude session after adding" (default on), **Cancel**, **Add project** (accent).
- Esc closes, Enter submits.

---

## 6. Theme

Dark only for v1. Define all colors in `theme.rs`.

| Token | Hex | Use |
|---|---|---|
| bg_window | `#121316` | window / code background |
| bg_terminal | `#0F1012` | terminal |
| bg_panel | `#18191D` | left column, modal |
| bg_panel_alt | `#16171A` | right column, headers, tab bars |
| bg_selected | `#26282E` | selected rows / active items |
| border | `#2A2C32` | dividers, 1 px |
| border_input | `#33363D` | inputs, outlined buttons |
| text | `#E2E3E6` | primary |
| text_secondary | `#C4C6CC` | body in lists |
| text_muted | `#A4A7AF` | previews |
| text_faint | `#8A8D95` | labels, meta, timestamps |
| accent | `#E8955F` | primary buttons, active bars, prompts |
| running | `#63C38D` | running dots, "M", success |
| needs_you | `#E8955F` | waiting-for-input dot/label |
| error | `#E08484` | |

Syntax colors: keyword `#D79A72`, type `#7FB7D4`, function `#E7C77E`, string `#9EC27A`, number `#D68AA6`, comment `#868B95`, line numbers `#6B6F78` (build a matching syntect theme).

Spacing: section labels 11 px semibold, letter-spaced, uppercase; rows 6–8 px radius; 1 px borders; no shadows except the modal. UI font Inter 13 px; mono 12.5–13 px.

---

## 7. Core behavior

### 7.1 Projects and config
- Config at `dirs::config_dir()/blaze/config.toml`: list of `{ id, name, path }`, plus UI state (column widths, last active project/session, open tabs per project).
- Paths are stored canonicalized.

### 7.2 Session discovery (`blaze-sessions`)
Claude Code stores sessions at `~/.claude/projects/<encoded-cwd>/<session-id>.jsonl`.
- **Encoding:** the project's absolute path with every non-alphanumeric character replaced by `-` (e.g. `/home/u/my_app` → `-home-u-my-app`, `C:\code\x` → `C--code-x`). Because encoding is lossy, also verify each session's `cwd` field matches the project path; if the encoded dir isn't found, fall back to scanning dirs and matching on `cwd`.
- Each line is a JSON object. Relevant fields: `type` (`user` | `assistant` | `summary` | others), `sessionId`, `cwd`, `gitBranch`, `timestamp`, `message` (`role`, `content` as string or array of blocks), `isMeta`, `isSidechain`. Possibly `summary` records with a `summary` string.
- **Verify all of the above against real files on the dev machine first** and write fixture-based tests from real (anonymized) samples. Ignore unknown fields/types; never fail on a bad line.
- **Title:** a `summary`/custom title record if present, else the first real user message: skip `isMeta`, skip content starting with `<` (command wrappers / local command output), skip tool results; take first line, trim to ~80 chars.
- Skip sidechain/subagent files and files with no real user message.
- **Performance:** read only the first ~64 KB and last ~16 KB of each file; derive last activity from file mtime. Cache `SessionMeta` keyed by `(path, size, mtime)`. Sessions list for a project with 500 files must load < 100 ms warm.
- Watch `~/.claude/projects` with `notify`; emit updates so new sessions appear automatically.
- Expose: `list_projects_with_history() -> Vec<HistoryFolder>` (for the Add Project modal) and `list_sessions(project_path) -> Vec<SessionMeta>`.

### 7.3 Launching and status
Run in the project directory, inside a PTY, with `TERM=xterm-256color`, `COLORTERM=truecolor`:
- **New:** generate a UUID v4 → `claude --session-id <uuid>`. This lets Blaze link the terminal to the session before the `.jsonl` exists.
- **Resume:** `claude --resume <id>`.
- **Fork:** `claude --resume <id> --fork-session`.
- Windows: launch `claude.exe` directly if found on PATH; if only `claude.cmd` exists, run via `cmd.exe /c`. Show a clear error if `claude` isn't found, with a field in settings for a custom path.

Where it runs (`engine.rs`):
- A session runs on **Claude** (plain `claude`, as above) or on a **local model**: the same `claude` with `--model <name>` added and `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, an empty `ANTHROPIC_API_KEY`, `ANTHROPIC_MODEL`, the three `ANTHROPIC_DEFAULT_*_MODEL`s and `CLAUDE_CODE_SUBAGENT_MODEL` set for that process only, pointing at the server in `[local_model]` (Ollama's Anthropic-compatible API).
- **Blaze never chooses.** With a local model set up, every New, Resume and Fork opens "Where should it run?" and starts nothing until it is answered (no default button; Enter does nothing; Esc cancels). A Resume or Fork of a session whose latest reply names a model that isn't Claude's asks even when no local model is set up, and warns that choosing Claude sends the conversation to Anthropic. Only with no local model and no local past does `claude` start without the question.
- What a session last ran on is the `model` of the latest non-sidechain assistant record in the parts of the `.jsonl` that are read (`SessionMeta::model`); a terminal Blaze started on a local model counts as local before its first reply.
- The header shows `Claude` or `local model <name>` for a running session; the list marks local ones.
- While the session on screen is running on a local model every orange color is blue (`DARK_LOCAL`, `LIGHT_LOCAL` in `theme.rs`: accent, "needs you", code keywords and numbers) and so is the bolt in the header; the window icon and the terminal's own contents are not changed. It follows the session shown, not what runs in the background.
- `hands_off = true` in `[local_model]` (the dialog's "Ask fewer questions" checkbox; read as `auto_mode` too, its old name) adds `--permission-mode acceptEdits` to local sessions only, and off Windows also `--settings {"sandbox":{"enabled":true,"autoAllowBashIfSandboxed":true}}`, so sandboxed shell commands run without asking. The question's local choice says when it is on. It is never `--permission-mode auto`: auto mode's check runs on Anthropic's servers, which a local session doesn't reach, so each checked step would ask; checking on the local model (`CLAUDE_CODE_AUTO_MODE_SERVER=0`) is slow, unreliable and being removed.
- `context` in `[local_model]` (tokens; the dialog's field, filled by "Find models" from Ollama's `/api/show`: `num_ctx` if the model sets one, else `<family>.context_length`) is passed as `CLAUDE_CODE_MAX_CONTEXT_TOKENS`. Local sessions also get `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1`.
- **A local session's terminal doesn't name Claude** (`local_words.rs`, drawn by `blaze_term::Rewording`): on rows that are `claude`'s own labels, `Claude Code v<x>` shows as `Local model`, `API Usage Billing` as where the model runs and its context size, `Claude Code` as `this tool`, `Claude` as the model's name (or `the AI` when the row has no blank cells for it), and the mascot's cells are blank. It is display only: the grid, copying, links, `screen_text` and "needs you" see what was printed. Rows of a message (from a row with `❯`, `⏺` or `●` in the first column until the next row that starts in the first two columns with something else; rows at the top of the screen count as inside one) are never reworded, and neither is a word inside a path, address or dashed name. A row keeps its width: a longer phrase takes blank cells from its right, a shorter one gives them back.

Status:
- **running** = PTY child alive.
- **needs you** = heuristic: the session is running, output has been idle > ~1.5 s, and the visible screen contains Claude Code's permission/choice prompt (e.g. a numbered "Do you want to…" choice list). Implement behind a single function with unit tests on captured screen snapshots so it's easy to tune. If unreliable, show "running" only. Optionally notify (OS notification) when a background session flips to needs-you.
- Stop = send Ctrl+C twice, then kill after a timeout.

### 7.4 Terminal widget (`blaze-term`)
- Own widget on `alacritty_terminal::Term` + PTY reader thread. Reader thread feeds the parser and calls `ctx.request_repaint()`; throttle repaints to ~60 fps.
- Render: per row, merge runs of same-style cells into one `LayoutJob`; draw backgrounds, cursor (block, blinking optional), selection. Support 256-color + truecolor, bold/italic/underline/inverse, wide chars.
- Input: when focused, capture **all** keys (use egui's focus lock filter so Tab/arrows/Esc aren't eaten). Correct sequences for Enter, **Shift+Enter** (Claude Code multiline), Esc, Ctrl+letters, arrows, Home/End, PgUp/PgDn, Backspace, Delete. Bracketed paste for Ctrl+Shift+V / Cmd+V. Copy selection with Ctrl+Shift+C / Cmd+C.
- Mouse: wheel scrolls scrollback (or forwards to app in mouse-reporting mode); drag to select; double-click word.
- Resize: compute cols/rows from font cell size; resize both `Term` and PTY.
- Scrollback ~10k lines.
- Keep a demo binary (`cargo run -p blaze-term --example demo`) that opens one terminal running the user's shell — used to test the widget in isolation.

### 7.5 File tree and viewer
- Directory listing via `ignore::WalkBuilder` depth 1, on a worker thread, on expand. Sort dirs first, then case-insensitive name.
- File watcher per open project; debounce 200 ms; refresh affected dirs and open tabs.
- Highlight on a worker thread; cache `LayoutJob` per open file; re-highlight only on change.

### 7.6 Threading rule
Never do I/O in `update()`. UI sends `Command`s to workers; workers send `Event`s back over channels and call `request_repaint()`. UI drains the event channel at the start of each frame.

### 7.7 Keyboard shortcuts
- Ctrl/Cmd+N: new session in active project
- Ctrl/Cmd+P: quick-open file (fuzzy)
- Ctrl/Cmd+1..9: switch project
- Ctrl/Cmd+B: toggle right panel
- Ctrl/Cmd+W: close code tab
- Ctrl/Cmd+Shift+[ / ]: previous / next running session

---

## 8. Milestones (each must be demoable)

1. **Terminal spike** — `blaze-term` demo: shell and `claude` run correctly; colors, resize, Shift+Enter, Esc, Ctrl+C, paste, scrollback, selection all work. *This is the riskiest part; get it solid first.*
2. **Sessions library** — `blaze-sessions` with tests against fixtures + a tiny CLI (`cargo run -p blaze-sessions --example list -- <path>`) printing sessions for a folder.
3. **App shell** — three-column layout, theme, fonts, projects from config, Add Project modal, session list, new/resume/fork in the center terminal, multiple live sessions, running badges.
4. **Files** — tree, code tabs, highlighting, watcher, "changed by Claude" markers.
5. **Polish** — needs-you detection, notifications, shortcuts, persisted UI state, empty/error states, memory readout, release builds for all three OSes (GitHub Actions).

## 9. Acceptance checks
- Idle CPU ~0% with two sessions idle; memory target per §1 (measure and report).
- Claude Code renders identically to a normal terminal (compare side by side).
- Killing Blaze leaves no orphaned `claude` processes (kill children on exit).
- Removing a project never touches files on disk or in `~/.claude`.
- Blaze never writes to `~/.claude`; it only reads.
