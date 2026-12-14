# File tree batch (A): ignored files, Reveal, Open in editor, Add to Claude

Batch A of the owner's "build all" list (2026-12-14). Short design: a small change.

## Why

The owner works in Blaze next to Claude and wants fewer trips to other tools:
- See every file in the project, including `.env`, `dist/` and other gitignored ones.
- Jump from a file in Blaze to Explorer or to their real editor.
- Point Claude at a file or a few lines without typing the path.

## What gets built

### 1. Gitignored files show in the tree, greyed

- The tree lists everything in a folder except `.git` (still always hidden).
- A file or folder git ignores is drawn in the faint text color (`text_faint`), also when
  selected. Everything inside an ignored folder is greyed too.
- "Ignored" uses the same rules the file watcher already uses (`files/ignore_rules.rs`), so the
  tree and "N changed by Claude" always agree. Outside a git repo nothing is greyed.
- Ignored files never get the green **M** and never count toward "N changed by Claude".
- Ctrl+P and Ctrl+click terminal links still skip ignored files (owner's choice).
- Live updates: a change to an ignored path no longer gets dropped. The watcher turns it into
  "this folder changed" (one per folder per batch of changes, so a build writing 5,000 files
  into one folder is one event). Blaze re-lists that folder only if it is open in the tree, and
  reloads open tabs of files in that folder (so an open `.env` stays current).
- My call: files hidden only by a ripgrep `.ignore` file (not git) now show, not greyed.

### 2. Reveal in File Explorer

- Right-click a file or folder in the tree, or a file's tab: **Reveal in File Explorer**.
- Windows: Explorer opens the parent folder with the item selected (`explorer /select,`).
  Paths with spaces or commas must work.
- macOS: **Reveal in Finder** (`open -R`). Linux: **Open Containing Folder** (opens the
  parent folder; there is no standard way to select the item).
- Reuses `app.rs`'s `reveal`/`detach` (the program outlives Blaze).

### 3. Open in my editor

- Right-click a file in the tree or its tab: **Open in VS Code** (the name of the editor found).
  In the code viewer, right-click opens it at that line (or the first selected line, see 4).
- Which editor:
  - `editor` in `config.toml`, if set: a list, program first, with `{file}` and `{line}`
    filled in, e.g. `editor = ["C:/Program Files/Notepad++/notepad++.exe", "-n{line}", "{file}"]`.
    No `{file}` → the file goes last. No `{line}` → no line.
  - Otherwise the first found on PATH: VS Code (`code -g file:line`), Cursor (`cursor -g
    file:line`), Zed (`zed file:line`), Sublime Text (`subl file:line`).
  - Otherwise Notepad on Windows, TextEdit on macOS (`open -t`). Linux: the item is greyed out
    with a hint to set `editor`.
- Never "open with the default app": for `.exe`, `.bat`, `.ps1` and the like that would run
  the file.
- Folders don't get this item (my call).
- README: one line on `editor` next to `claude_path`.

### 4. Add to Claude

- Right-click a file or folder in the tree, a file's tab, or lines in the code viewer:
  **Add to Claude**.
- It types `@src/main.rs ` (relative path, `/` separators, trailing space, no Enter) into the
  Claude session shown in the middle for this project. Then it brings that terminal to the
  front with the keyboard in it, so the owner keeps typing.
- From the viewer with lines: `@src/main.rs lines 10-20 ` (one line: `line 12`).
- The item is greyed when the shown session isn't running, with the hover text "Open a running
  Claude session first".
- Picking lines in the viewer (new): click a line number to select that line, Shift+click
  another to select the range. Selected lines get a light highlight. Esc or a plain click on
  the code clears it. Normal text selection in the viewer must keep working. Right-click with
  no lines selected uses the line that was clicked.

### Menus

| Where | Items, in order |
|---|---|
| Tree, file | Add to Claude, Open in <editor>, Reveal in File Explorer, —, Copy path, Copy relative path |
| Tree, folder | Add to Claude, Reveal in File Explorer, —, Copy path, Copy relative path |
| File tab | the same as Tree, file |
| Code viewer | Add line(s) to Claude, Open in <editor> at line N, —, Copy path |

## Not in this batch

- Opening ignored files from Ctrl+P or terminal links.
- Editing in Blaze (batch H).
- Opening folders in an editor.

## Approaches considered

- **Greying:** use the watcher's ignore rules (chosen; the tree and the change count agree, and
  the contents of `target/` grey without extra work) vs. listing each folder twice, with and
  without rules, and comparing (dropped: two passes, and the files inside an opened `target/`
  would look normal).
- **Add to Claude:** type into the session (chosen) vs. copy `@path` to the clipboard (dropped:
  an extra paste every time).
- **Editor:** find a known editor, with a config override (chosen) vs. the system's default app
  (dropped: it would run scripts and programs).

## Left to the builder

- Whether Claude Code's `@` mention needs a special form for paths with spaces. Check the
  Claude Code docs; if there is none, type the path as it is.
- How the watcher tells the project which folders changed (new event or a flag on the existing
  one).
- How the viewer's line picking sits alongside egui's text selection.
- Tests: ignored entries marked in a listing (including inside an ignored folder), the folder
  event for ignored changes (one per folder), no M or count for ignored files, the reveal
  command per OS, editor choice and argument filling (with a fake PATH), the Add to Claude text,
  line picking, and the menus showing and greying the right items.
