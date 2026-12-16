# Editing inside Blaze — design (Batch H)

Date: 2026-12-16. Part of "build all" (batch H, the last one). The owner asked for one design per
batch with my calls stated in it; every choice below marked **Call** is mine.

## Why

Today the file viewer is read-only on purpose: Claude edits, the owner reviews. For a small fix
(a typo, a port number, a line Claude got almost right) the owner has to open another editor
with "Open in my editor", or ask Claude to do it. This batch lets the owner make those small
fixes in Blaze itself, without giving up "review first".

## Goals

1. Edit any file Blaze shows as text: code, plain text, Markdown, CSV/TSV and SVG source.
2. The viewer stays read-only until the owner clicks **Edit**. Nothing is typed into a file by
   accident.
3. Nothing is saved without the owner asking (Ctrl+S or Save). No auto-save.
4. Never lose typing silently: an unsaved dot on the tab, and a question before anything would
   throw unsaved edits away.
5. Never overwrite Claude's work silently: if the file changes on disk while the owner has
   unsaved edits, Blaze says so, and saving over it asks first.
6. Keep the file's format. Line endings (LF or CRLF), a UTF-8 BOM, tabs and the final newline
   stay as they were, except where the owner typed.
7. Normal editor keys, colors, line numbers, Ctrl+F, and jumps to a line from links and search.

## Non-goals (not in this batch)

- Replace (find and replace), multiple cursors, autocomplete, LSP, formatting, word wrap.
- Auto-save, and keeping unsaved edits across a restart or a crash.
- New file, rename or delete in the file tree.
- Files that aren't UTF-8 (for example UTF-16), and files over 1 MB.
- A side-by-side view of "my version" and "Claude's version" when both changed.
- Editing in SSH mode (it has no file viewer).

## Anti-goals (a failure even if it works)

- A key meant for Claude goes into a file, or a key meant for the file reaches Claude.
- Blaze changes bytes the owner didn't touch (line endings, tabs, encoding, final newline).
- A save quietly overwrites a change Claude made after the owner started editing.
- Unsaved edits disappear without a question.
- The owner's own saves show up as "changed by Claude".
- Blaze uses more memory or CPU when nothing is being edited.

## Approaches considered

| Approach | Good | Bad | Verdict |
|---|---|---|---|
| **A. egui's built-in text box** (`TextEdit`), with Blaze's colors and a line-number gutter beside it | Cursor, selection, mouse drag, clipboard, undo/redo and typing in other languages (IME) come ready and tested | It lays out the whole file after each change, and its undo keeps whole copies of the text. So it needs a size cap. | **Chosen**, capped at 1 MB |
| B. Blaze's own editor on top of the viewer's rows | Any size; looks exactly like the viewer | Cursor, selection, word moves, clipboard, undo and IME all written from scratch: weeks of fiddly cases | Dropped |
| C. No editor; rely on "Open in my editor" (batch A) | Nothing to build | Doesn't do what was asked | Dropped |

**Call:** A. 1 MB covers nearly every source file, and anything bigger keeps "Open in my editor".

**Call (the cap):** the plan starts with a timing test: one keystroke in a 1 MB file, colors
on. If that takes over 30 ms, the cap drops to 512 KB, and the owner is told. The cap never
goes below 512 KB.

## How it works

### Starting to edit

- A file tab opens read-only, as today.
- A small **✎ Edit** button sits at the top right of a text tab. For Markdown, CSV and SVG
  tabs it sits in their existing bar, next to Preview | Text, and clicking it switches the tab
  to its text first.
- Also: **Edit in Blaze** in the right-click menus (tree file, file tab, code viewer), and
  **File: Edit in Blaze** in the palette.
- Blaze reads the file fresh from disk for editing (not the viewer's copy, which has tabs
  turned into spaces). The cursor goes to the line in the middle of the view, or to the
  picked line, and the editor gets the keyboard, so typing works at once.
- **Edit is greyed**, with the reason on hover, when the file:

  | Case | Hover text |
  |---|---|
  | is over 1 MB | "Too large to edit in Blaze (over 1 MB). Use Open in <editor>." (or "Use another editor." when none is found) |
  | isn't UTF-8 text | "Blaze can only edit UTF-8 text." |
  | is binary, a picture, a PDF or an Office file | not offered at all |
  | was deleted | "This file was deleted." |
  | is still loading | "Loading…" |

  A read-only file (on disk) opens for editing with a note in the bar: "This file is read-only
  on disk. Saving will fail." **Call:** say it up front rather than refuse.

### While editing

```
 ● main.rs  ×   Cargo.toml  ×
┌──────────────────────────────────────────────────────────────┐
│ Editing · unsaved changes                     [Save]  [Done] │
├──────────────────────────────────────────────────────────────┤
│   1  fn main() {                                             │
│   2      let port = 8081;▌                                   │
│   3      serve(port);                                        │
```

- A bar on top: on the left "Editing · unsaved changes" or "Editing · saved"; on the right
  **Save** and **Done**.
- The tab name gets a "●" in front while there are unsaved changes.
- Line numbers on the left, the same colors and font as the viewer. The line with the cursor
  gets a faint highlight.
- Colors are worked out again in the background after typing stops for 0.3 s. Until then each
  line keeps its old colors where they still fit (the viewer already does this after a reload).
- Keys:

  | Key | Does |
  |---|---|
  | typing, Backspace, Delete, arrows, Home, End, Page Up/Down, Ctrl+arrows (by word), Shift to select, mouse drag, double-click a word | as in any editor (from egui) |
  | Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z | undo / redo |
  | Ctrl+X / C / V / A | cut / copy / paste / select all |
  | Enter | new line with the same indent as the current line |
  | Tab / Shift+Tab | indent / outdent; on a multi-line selection, every selected line |
  | Ctrl+S | save |
  | Ctrl+F | the find bar over the editor (matches highlighted; Enter selects the next one) |
  | Esc | nothing (it never leaves edit mode and never reaches Claude) |

  **Call:** Tab inserts what the file already uses: a tab if its indented lines start with tabs,
  else spaces, as many as the file's indent step (2 or 4; 4 when unsure).
- Clicking a line number selects that line in the editor; Shift+click selects a range.
- A link click, a search result or Ctrl+P on a file being edited moves the cursor to that line.
- Undo keeps up to 100 steps. For big files it keeps fewer, so undo copies stay under 32 MB.
- Edit mode and the unsaved text stay while the owner switches tabs, sessions or projects.
  They are only in memory: a crash or a restart loses them (non-goal).

### The keyboard: Claude or the file

Today, when no text box has the keyboard, Claude's terminal (or the shell panel) takes it
back. That rule stays, because Blaze is terminal-first. The editor works with it like this
(**Call**):

- Anything inside a tab being edited gives the keyboard to the editor: a click on the text,
  the line numbers, the empty space below the last line, the bars and their buttons, and
  closing its find bar.
- Bringing a tab being edited to the front gives the keyboard to the editor: clicking its tab,
  a link click, a search result, Ctrl+P, and the palette's Edit, Save and Done entries.
- The editor's questions ("Save changes?", "changed on disk") give the keyboard back to the
  editor when they close, not to Claude.
- Esc is caught before egui sees it: egui would otherwise drop the keyboard, and the terminal
  would take it.
- A click anywhere else (the file tree, a session, the terminal) works as today: the keyboard
  goes back to Claude. So clicking a folder in the tree and then typing types to Claude, as it
  does now.
- App shortcuts keep working in the editor: Ctrl+P, Ctrl+Shift+P, Ctrl+W (asks if unsaved),
  Ctrl+B, Ctrl+N, Ctrl+1–9.
- **Call:** Ctrl+S saves the code tab in front whenever that tab has unsaved changes, even if
  a terminal has the keyboard. Otherwise Ctrl+S goes where it goes today. So "Ctrl+S after
  clicking the tree" still saves, and Ctrl+S reaches Claude or the shell only when there's
  nothing to save. The palette's **File: Save** works from anywhere.

### Saving

- Ctrl+S, Save, or the palette. Saving happens on a background thread, never on the screen's
  thread.
- Blaze writes the text back with the file's line endings and BOM. It writes the same file in
  place, so its permissions and links stay. **Call:** in place, not "write a temp file and
  rename it": no temp files flash in the tree, and on Windows a rename fails while another
  program has the file open.
- **Call (mixed line endings):** a file with both LF and CRLF is saved with whichever it has
  more of. The bar says so while editing: "This file mixes line endings. Saving uses CRLF
  everywhere." (or LF). Rare, and the bar warns first.
- **Before writing**, Blaze checks the disk still holds what it last loaded or saved. If not
  (Claude, git or another program changed it), it doesn't write, and asks:

  > **main.rs changed on disk**
  > Claude or another program changed this file after you started editing.
  > ! Overwriting replaces their changes with yours.
  > [Cancel] [Overwrite] (red)

- If saving fails (read-only, locked, disk full), the bar shows it in red: "Couldn't save:
  <reason>". The edits stay.
- **Call:** Blaze's own saves don't count as "changed by Claude": no green M, no count. Blaze
  knows what it wrote and compares. A file Claude had already changed keeps its M.

### The file changes on disk while editing

| Situation | What happens |
|---|---|
| No unsaved changes | The editor takes the new text quietly. The cursor stays on the same line number. |
| Unsaved changes | A yellow bar: "Claude or another program changed this file." with **Load theirs** and **Keep mine**. |
| The file is deleted | A bar: "This file was deleted. Save to create it again." |

- **Load theirs** replaces the text with the disk's. **Call:** Ctrl+Z brings the owner's text
  back, if egui's undo allows it cheaply; otherwise Load theirs asks first.
- **Keep mine** hides the bar. The next save overwrites without asking again (the owner just
  decided).
- Git's Discard or a branch switch in the Git tab is a disk change like any other.

### Not losing unsaved edits

| When | What Blaze does |
|---|---|
| **Done** with unsaved changes | Asks "Save changes to main.rs?" [Cancel] [Don't save] (red) [Save] |
| Closing a tab (×, middle click, Ctrl+W, palette) with unsaved changes | The same question |
| Closing Blaze with unsaved files | The existing "Close Blaze?" prompt also says "2 files have unsaved changes: main.rs, Cargo.toml." Buttons: **Keep working** (default), **Save all and exit**, **Exit without saving** (red). It now shows even when no session runs. |
| "Save all and exit" and one save fails or needs the "changed on disk" question | Blaze stays open and shows that tab |
| "Remove from Blaze" on a project with unsaved files | Greyed: "Save or close its unsaved files first" (like running sessions today) |
| "Remove…" on a branch folder (batch G) with unsaved files in it | Greyed with the same text |
| Commit in the Git tab while files have unsaved changes | A line above the commit box: "! 2 files have unsaved changes in Blaze. Commit uses what's saved on disk." Commit still works. |
| "Merge into main…" (batch G) with unsaved files in that folder | A red line in the question: "! 2 files in this folder have unsaved changes in Blaze. Merge uses what's saved on disk." |

**Call:** Commit and Merge warn but don't block. They read the disk, so a fix that isn't saved
would be left out quietly. Blocking them would be heavy-handed, since the unsaved file may
have nothing to do with the commit.

### Menus and palette

- Code viewer menu while editing: Cut, Copy, Paste, Select all, —, Add line(s) to Claude,
  Open in <editor> at line N, —, Copy path.
- **Call:** "Add line(s) to Claude" and "Open in <editor>" are greyed while there are unsaved
  changes: "Save first. Claude reads the file on disk." Line numbers would point at the wrong
  lines otherwise.
- Palette entries, shown only when they can run:

  | Entry | When |
  |---|---|
  | File: Edit in Blaze | the tab in front is a text file that can be edited and isn't being edited |
  | File: Save (Ctrl+S) | the tab in front has unsaved changes |
  | File: Save all | any open file has unsaved changes |
  | File: Done editing | the tab in front is being edited |

### Markdown, CSV and SVG

- Edit switches the tab to Text. While editing, the Preview | Text switch is hidden.
- **Call:** after Done, the tab goes back to Preview (or Table), drawn from the saved file.

### Other places

- README: the "Review, don't edit" point becomes "Review first, fix small things", and a short
  "Editing" section explains Edit, Save, the unsaved dot and the "changed on disk" bar.
- Files in a branch folder (batch G) are edited the same way.

## Constraints

- Rust 2024, egui/eframe 0.38, egui_dock 0.23. No new crates expected.
- No disk reads or writes on the screen's thread: reading for editing and saving go through
  the files worker.
- Blaze never writes anywhere but the file being saved (no backups, no temp files, nothing in
  `~/.claude`, `~/.ssh` or git config).
- Idle cost unchanged: editing state exists only for tabs being edited.
- The public repo rules: made-up demo data in tests and docs (shop-app, fix-login).

## Left to the builder

- Where the editing state lives (for example `OpenFile.edit: Option<Editing>`), and the worker
  messages for "read for editing" and "save".
- How the gutter lines up with egui's text box, and caching the colored layout so an unchanged
  file isn't laid out again every frame.
- How Blaze tells its own save from a later change (for example, compare the bytes read back
  after the watcher fires with the bytes it wrote).
- How tabs are drawn inside the editor: 4 columns wide, like the viewer.
- The exact undo step count per file size.

## Hand checks for the owner (after the build)

- Edit, save and Done on a real project, in both themes.
- Claude changing a file while it's open for editing: with and without unsaved changes.
- Typing in another language (IME), if the owner uses one.
- A big file near 1 MB: typing should still feel instant.
- Closing Blaze with unsaved files.
