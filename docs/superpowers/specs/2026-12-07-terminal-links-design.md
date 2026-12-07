# Ctrl+click links in the terminal — design

Status: approved by the owner (2026-12-07).

## Why

The owner noticed that links in a Blaze session's terminal can't be opened. In other terminals
you hold Ctrl and click a link to open it. Blaze is where the owner reads what Claude did, so
the paths Claude prints (`src/chart.rs`, `src/chart.rs:42`) should open too, in Blaze's own
code tab, the way VS Code's terminal does.

## What the owner gets

- **The key.** Hold Ctrl (Cmd on macOS) and click a link. A plain click still selects text,
  exactly as today. Nothing ever opens without the key held.
- **Hover.** While the key is held, the link under the mouse is underlined and the pointer
  becomes a hand. Without the key, the terminal looks and acts as it does now.
- **Web links** open in the default browser:
  - addresses written out in the text, starting with `http://` or `https://`;
  - links a program marks on purpose (the terminal's hyperlink code, OSC 8) whose address
    starts with `http://` or `https://`.
- **File paths** open in Blaze's code tab on the right (or its preview, for images, PDFs and the
  other files Blaze previews). The right panel opens if it was closed.
  - Forms: `src/chart.rs`, `./src/chart.rs`, `src\chart.rs`, a full path such as
    `D:\code\app\src\chart.rs`, each optionally followed by `:42` or `:42:7`.
  - Relative paths are read from the project folder (sessions start there). Full paths count
    only when they are inside the project folder. A full path is recognised by the project
    folder's own path at its start, matched exactly even when the folder's name has spaces
    (`D:\My Code\app\...`), ignoring letter case and `\` versus `/` on Windows. Only the
    part after the project folder has to be free of spaces (Claude's call: project folders
    often have spaces, and Claude often prints full paths).
  - A path is a link only if it is one of the project's files in Blaze's file list: the same
    list Ctrl+P searches, which follows `.gitignore` and stops at 20,000 files (owner's
    choice). So everything underlined opens.
  - With a line number, the code tab scrolls so that line is in view and marks it for a
    moment. A line past the end of the file just shows the end. Previews ignore the line.
  - File links a program marks with OSC 8 (`file://` addresses) are treated like paths, with
    the same checks.
- **Where it works.** In every session terminal, on the screen you see, including when scrolled
  back. Lines the terminal itself wrapped (a line longer than the terminal is wide) count as one
  line. When the program uses the mouse itself (mouse reporting), a Ctrl+click on a link still
  opens the link; any other click goes to the program as today.

## Goals, non-goals, anti-goals

- **Goals:** Ctrl+click opens web links and project files; you can see what is a link before
  you click; text selection and copy work exactly as before.
- **Non-goals:**
  - Joining a link that the program split over two lines itself. Claude Code breaks long lines
    on its own, so a very long address may only open partly or not at all. Other terminals
    have the same problem with Claude Code.
  - Paths with spaces inside the project part (there's no telling where they end). Spaces in
    the project folder's own path are fine (see above).
  - Files hidden by `.gitignore`, files outside the project, and folders.
  - Asking Claude Code to mark its own links (the `FORCE_HYPERLINK` setting). What it marks is
    up to Claude and can change between versions.
  - Plain clicks opening anything, and editing files.
- **Anti-goals** (a failure even if it "works"):
  - opening anything on a click without the key held;
  - terminal text starting a program other than the browser (only `http`/`https` web
    addresses open; `file:` only as a project file in Blaze; every other kind is ignored);
  - the UI stuttering: no disk access while hovering or clicking (Blaze's threading rule);
  - a browser that Blaze started closing when Blaze closes or crashes. Blaze ends what it
    started when it goes (its Windows job object), so the browser must be started the way
    Blaze already starts programs that should outlive it ("Reveal in file manager").

## Approaches considered

- **Which paths are links** (owner's choice: real project files only). Checking candidates
  against Blaze's in-memory file list means everything underlined opens and nothing touches
  the disk. The other way, underlining anything path-shaped and checking the disk on click,
  would also reach ignored files but underline text that then doesn't open.
- **Web links and file paths** (owner's choice: both). Web links alone would be a change only
  inside the terminal widget. File paths add a way for the terminal to hand a path to the app.
- **Opening the browser** (Claude's call): hand the address to the system's default handler
  (on Windows the shell, as "Reveal in file manager" does with folders; `open` on macOS,
  `xdg-open` on Linux), started so it isn't part of Blaze's job object. egui's `open_url`
  (eframe's `links` feature and the `webbrowser` crate) is fine only if the builder confirms a
  browser it starts survives Blaze closing; otherwise it isn't used.
- **Finding links** (Claude's call): only while the key is held, and only on the row under the
  mouse (plus the rows it is wrapped with), so it costs nothing the rest of the time.

## How it's built

- **`blaze-term` (the terminal widget)**
  - Finds web addresses and path-shaped text in the row under the mouse while the key is held.
    It also reads OSC 8 links, which the terminal library already keeps per cell.
  - Trims trailing punctuation that isn't part of an address (`.`, `,`, `;`, `:`, quotes, and
    a `)` or `]` with no matching opening bracket).
  - Draws the underline, sets the hand pointer, opens web links in the browser, and stops a
    Ctrl+click on a link from starting a selection or reaching the program.
  - Knows nothing about projects. The app gives it a way to ask "is this path a project file?"
    and gets clicked paths back.
- **`blaze` (the app)**
  - Answers that question from the shown project's file list (sorted, so a lookup is fast).
    It asks the files thread for the list when the key is held over a terminal and the list
    is missing or out of date (files were added or removed since), the same way Ctrl+P does.
    So a file Claude has just created becomes a link once the fresh list arrives. Until the
    list arrives, only web links work.
  - Gives the widget what it needs to spot full paths: the project folder's path (to match
    at the start of a full path, spaces included) and the check above.
  - Opens a clicked path in a code tab (the existing "open file" step) and passes the line on.
    The code view scrolls to the line once the file has loaded and marks it for a moment.
- **README:** one line under the feature list and the keyboard notes.

## Checks

- Tests: finding addresses and paths (with line numbers, trimming, wrapped rows, OSC 8 links);
  the project-file check (relative, `./`, backslashes, full paths inside and outside the
  project, ignored files); ignoring other kinds of addresses; a plain click still selecting;
  opening a file at a line.
- The owner checks by hand: Ctrl+hover and Ctrl+click a web link and a file path in a real
  Claude session; a plain click still selects.

## Left to the builder

- The exact patterns for addresses and paths, the underline's look, how long the line stays
  marked, and the names in the code.
- Which file extensions count when a path has no folder in it (`README.md`): the project-file
  check settles it either way.
