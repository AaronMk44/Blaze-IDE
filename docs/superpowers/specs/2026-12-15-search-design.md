# Search (batch D)

Batch D of the owner's "build all" list (2026-12-14). This is a short design.

## Why

Today Blaze can find a file by name (Ctrl+P), but not text. To see where Claude used a function, or to find a word in a long file or in a session's scrollback, the owner has to leave Blaze for another editor or scroll by eye.

## What gets built

Three searches, all with the same look: a search box, a "3 of 12" count, ↑ ↓ buttons, and an **Aa** (match case) toggle.

### 1. Find in files

- **Opening it:** Ctrl+Shift+F (when no terminal has the keyboard), or a search button in the files panel header. It opens a **Search** tab beside the Git tab, one per project.
- **Search box options:**
  - **Aa** (match case), **ab** (whole word) and **.\*** (regular expression).
  - By default it matches the text as typed, ignoring case.
- **When it runs:** as you type, after a short pause, on a background thread. A new query cancels the old one.
- **What it searches:**
  - The files Ctrl+P lists. Git-ignored files and `.git` are skipped.
  - Binary files and files over 2 MB are skipped.
- **Results:**
  - Grouped by file: the relative path and the match count, and each group folds.
  - Each match shows its line number and the line, with the match highlighted. Long lines are trimmed around the match.
  - Clicking a match opens the file at that line, with the same jump and fading mark a terminal link gives.
- **Limits:**
  - At most 5,000 matches. Past that it says "Showing the first 5,000 matches. Narrow the search."
  - A bad regular expression shows its error under the box instead of results.

### 2. Find in a file

- **Opening it:** Ctrl+F in a code tab.
  - In a Markdown, CSV or SVG tab, Ctrl+F switches to its Text view first.
- **The find bar:**
  - It sits at the top of the tab.
  - Every match is highlighted, and the current match more strongly. The view scrolls to the current match.
  - Enter goes to the next match, Shift+Enter to the previous one.
  - Esc closes the bar.
- **My call:** the bar opens with the last thing searched in that tab, selected, so you can type over it.

### 3. Find in a terminal

- **Opening it:** Ctrl+Shift+F while a terminal (Claude's or a shell) has the keyboard. Plain Ctrl+F stays with the program in the terminal, as Batch B decided for other keys.
- **The find bar** is the same as in a file, and searches the whole scrollback.
  - Matches on screen are highlighted.
  - Enter and Shift+Enter scroll the terminal to the next or previous match.
  - Esc closes the bar and gives the keyboard back to the terminal.
- **One shortcut, two meanings:** Ctrl+Shift+F means "find in this terminal" inside a terminal, and "find in files" everywhere else. From inside a terminal, the search button opens find in files.

## Not in this batch

- Replace.
- Include and exclude filters (for example, only `*.rs`).
- Search history.
- Find in the Git diff tab.
- Find in Word, PowerPoint and PDF previews.

## Approaches considered

- **Find in files**
  - **Blaze's own search, chosen.** It walks the project with the same file walker Ctrl+P uses (`ignore`) and matches with the `regex` crate, a new small dependency. It runs on a worker thread. Results match Ctrl+P's file list, and nothing extra needs installing.
  - **Running ripgrep (`rg`), dropped.** It's faster on huge repos, but it isn't installed on most Windows PCs, and shipping it would grow the installer.
  - **ripgrep's library crates (`grep-searcher`), dropped.** They handle more text encodings, but they add a lot of code for files this size (2 MB cap).
- **Find in a terminal**
  - **alacritty's built-in search, chosen.** Blaze's terminals already use alacritty, which can search its own scrollback, wrapped lines included.
  - **Copying the scrollback to text and searching that, dropped.** It's slower, it breaks on wrapped lines, and the matches would be hard to map back to the screen.

## Left to the builder

- How the find bar is shared between the code tab and the terminal.
- How results stream in while a search runs.
- How the highlight colours fit both themes.
- Tests:
  - matching: case, whole word, regular expression, a bad pattern;
  - ignored, binary and large files are skipped;
  - the 5,000 cap;
  - clicking a result opens the file at its line;
  - next and previous wrap around, in a file and in a terminal;
  - the shortcuts by focus;
  - Esc gives the keyboard back.
