# Terminals batch (B): alerts from Claude, plain terminals

Batch B of the owner's "build all" list (2026-12-14). Short design: a small change.

## Why

The owner runs Claude in Blaze and wants to:
- Do other work without checking back. Blaze should say when Claude needs them or is done.
- Run commands (`cargo test`, `npm run dev`, git) without leaving Blaze.

## Today

- When a session starts waiting on a choice and isn't on screen (or Blaze isn't in front),
  Blaze flashes its taskbar button. The window title shows "Blaze · N needs you", and the
  session gets an orange "needs you" dot.
- Nothing tells the owner when Claude finishes. Nothing shows text outside Blaze.
- Blaze's terminals only run `claude` (Code mode) or `ssh` (SSH mode). The terminal widget
  can already run the default shell (`pwsh`, else `powershell`; the login shell elsewhere).

## What gets built

### 1. Alerts

- Two moments:
  - **Needs you**: already detected.
  - **Finished**: new. Claude was working, and now it's back at its prompt and quiet. "Working"
    is read from the screen like "needs you" is, from the "esc to interrupt" line Claude Code
    shows while it works.
- When either happens to a session that isn't on screen, or while Blaze isn't in front:
  - The taskbar button flashes (already done for "needs you"; now also for "finished").
  - A desktop notification appears:
    - Title: the project name.
    - Text: "Claude needs you: <session title>" or "Claude finished: <session title>".
  - Clicking the notification brings Blaze to the front with that session shown, where the
    system allows it. Otherwise it is only a message.
- A finished session gets a green check in the session list until it is shown.
- My call: a setting `notifications = false` in `config.toml` turns the desktop notifications
  off. The flash and the check stay. On by default.
- My call: a session that is stopped from Blaze (Stop) doesn't alert.
- Windows: so the notification says "Blaze", the installer gives the Start menu shortcut
  Blaze's app ID. A copy run straight from `target\` may show another app's name. That's fine
  for development.

### 2. Plain terminal per project

- A terminal panel under Claude's terminal in the middle, like VS Code's. Its height can be
  dragged; Blaze remembers it.
- **Ctrl+`** shows or hides it. A terminal has the keyboard most of the time, so, like Blaze's
  other shortcuts, **Ctrl+Shift+`** works always. There is also a `>_` button in the session
  header.
- The first time it's shown for a project, it starts the default shell in the project folder.
- Tabs across the top of the panel: "Terminal 1", "Terminal 2"…; **+** adds one and **×**
  closes one (ending its shell). When the last one is closed, the panel hides.
- Shells keep running when the panel is hidden, and when the owner switches session or project.
  Each project has its own.
- When a shell exits, its tab shows "Ended — Restart" (like a session's "Session ended — Resume").
- Ctrl+click links and the right-click copy work as in session terminals (same widget).
- Code mode only. SSH mode is unchanged.
- My call: "Close Blaze?" doesn't count open shells, so an idle shell doesn't trigger it every
  time. Closing Blaze ends them, as it ends everything it started.
- My call: Blaze strips `CLAUDECODE` and `CLAUDE_CODE_*` from the shell's environment, so
  `claude` started inside it doesn't think it's nested.

## Not in this batch

- Sounds.
- Alerts for SSH sessions.
- Choosing a different shell (a `shell` setting can come later).
- Splitting the panel side by side.

## Approaches considered

- **Desktop notification:** a small notification crate that covers Windows, macOS and Linux
  (chosen) vs. taskbar flash only (dropped: it carries no text, and the owner wants to know
  which project without switching).
- **"Finished" detection:** read the screen, as "needs you" does (chosen) vs. Claude Code hooks
  (dropped: hooks live in `~/.claude` settings, which Blaze never writes).
- **Where shells live:** a panel under Claude's terminal (chosen; Claude and a shell visible
  together) vs. extra rows in the session list (dropped: a shell would replace Claude on
  screen) vs. a tab in the right-hand file tabs (dropped: too narrow for build output).

## Left to the builder

- Which notification crate, and how clicks come back (it must not start a second Blaze).
- The exact "working" text to match, checked against Claude Code's current screen, with tests
  on recorded screens.
- How the panel's tabs and split are drawn (egui panel inside the center area, or `egui_dock`).
- Tests: "finished" detection (working → idle; not on Stop; not twice), which moments alert
  (on screen and in front: no alert), the notification text, the shortcut in and out of a
  focused terminal, a shell starting in the project folder without the `CLAUDE*` variables,
  restart after exit, and the config setting.
