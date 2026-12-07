# Ctrl+click links in the terminal Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ctrl+click (Cmd+click on macOS) in a session's terminal opens web links in the browser and project file paths in Blaze's code tab, jumping to `:line`.

**Architecture:** `blaze-term` finds links in the row under the pointer (pure functions in a new `links.rs`), underlines them while the key is held, and hands a clicked link back to the app. It knows nothing about projects: the app passes it the project folder's text and a lookup into the in-memory file list. The app opens web links with a detached system command and file links through the existing open-file step, plus a one-time scroll to the line. (The spec has the widget open web links itself. The plan hands every clicked link to the app instead, so the browser is started next to `reveal`, the one place that already starts programs meant to outlive Blaze.)

**Tech Stack:** Rust 2024, egui/eframe 0.38, alacritty_terminal 0.26, windows-sys 0.61.

**Spec:** `docs/superpowers/specs/2026-12-07-terminal-links-design.md`

## Global Constraints

- The key is `egui::Modifiers::command` (Ctrl on Windows/Linux, Cmd on macOS). A plain click selects text exactly as today.
- Web links: only `http://` and `https://`. `file://` only as a project file. Every other scheme is ignored.
- File links: only paths in the project's file list (`ProjectFiles::index`, the Ctrl+P list). Relative paths, `./`, `\`, and full paths starting with the project folder (spaces allowed in the folder part, letter case and `\`/`/` ignored on Windows). Optional `:line` or `:line:col`.
- No disk access in the UI loop while hovering or clicking.
- A browser Blaze starts must outlive Blaze (Windows: `CREATE_BREAKAWAY_FROM_JOB`, as `reveal` in `crates/blaze/src/app.rs` does).
- When the program uses the mouse (mouse reporting), Ctrl+click on a link opens the link; every other click goes to the program as today.
- Commit messages: no Claude attribution. Before each commit, grep the staged diff for the private-word list (kept outside the repo); 0 hits.
- Done checks: `cargo fmt --all -- --check`; `cargo test --workspace`; `cargo clippy --workspace --all-targets [--target x86_64-unknown-linux-gnu | --target aarch64-apple-darwin] -- -D warnings`.

## Review Focus

1. Ctrl+click on a link must not also start a selection or reach the program, and its button release must not end up anywhere; a plain click and drag still selects. Check: Task 2 tests `ctrl_click_on_a_link_hands_it_over_and_selects_nothing`, `plain_click_and_drag_still_selects`, `ctrl_click_works_when_the_program_uses_the_mouse`.
2. A file opened from the terminal and the same file opened from the tree must share one tab (no `src/chart.rs` vs `src\chart.rs` duplicates). Check: Task 3 test `terminal_paths_open_the_same_tab_as_the_tree`.
3. The project folder is stored canonicalized (`\\?\D:\...` on Windows), but Claude prints `D:\...`. Check: Task 3 test `root_text_drops_the_windows_prefix`.
4. Terminal text must never launch anything but the browser, and the browser must survive Blaze. Check: Task 4 test `only_web_addresses_get_a_browser_command`; the breakaway flag by review.
5. A link split over soft-wrapped rows underlines on both rows and opens whole; a wide character before a link doesn't shift the underline. Check: Task 2 tests `wrapped_rows_read_as_one_line`, `wide_characters_map_to_their_first_cell`.

---

### Task 1: Finding links in a line of text

**Files:**
- Create: `crates/blaze-term/src/links.rs` (pure functions + `#[cfg(test)] mod tests`)
- Modify: `crates/blaze-term/src/lib.rs` (`pub mod links;` and re-export the types below)

**Interfaces:**
- Produces (all `pub`, in `blaze_term::links`, types re-exported from the crate root):
  - `pub enum LinkTarget { Web(String), File(FileLink) }` (`Clone, Debug, PartialEq, Eq`)
  - `pub struct FileLink { pub path: String, pub line: Option<u32> }` — `path` is relative to the project, `/` separators, spelled as the file list spells it.
  - `pub struct Found { pub start: usize, pub end: usize, pub target: LinkTarget }` — char indices into the text, `end` exclusive, covering any `:line:col`.
  - `pub struct FileLinks<'a> { pub root: &'a str, pub find: &'a dyn Fn(&str) -> Option<String> }` — `root` is the project folder as text (no `\\?\`); `find` takes a relative `/` path and returns the file list's spelling if it is a project file.
  - `pub fn link_at(text: &str, at: usize, files: Option<&FileLinks<'_>>) -> Option<Found>` — the link covering char index `at`. Order: web address, then full path, then relative path.
  - `pub fn osc8_target(uri: &str, files: Option<&FileLinks<'_>>) -> Option<LinkTarget>` — `http(s)` → `Web`; `file://` (percent-decoded, `file:///D:/x` → `D:/x`) → `File` via the full-path rule; anything else `None`.

- [ ] **Step 1: Write the failing tests** in `links.rs`. A helper `fn files(list: &[&str]) -> impl Fn(&str) -> Option<String>` returns the matching entry. Use root `r"D:\My Code\app"`. Cases (assert the full `Found`, char indices):

```rust
#[test] fn web_address_in_text()            // "see https://example.com/a?b=1&c=2 now", at 6 → Web("https://example.com/a?b=1&c=2"), start 4, end 33
#[test] fn trailing_punctuation_is_trimmed() // "(https://example.com/x)." → "https://example.com/x"; "https://example.com/a," → no comma;
                                             // "https://en.wikipedia.org/wiki/Rust_(programming_language)" keeps its balanced ")"
#[test] fn other_schemes_are_not_links()     // "ftp://x.org/a", "javascript:alert(1)", "mailto:a@b.c", "file:///D:/x" (no files) → None
#[test] fn outside_a_link_is_none()          // "see https://example.com", at 1 → None
#[test] fn relative_path_with_line()         // list ["src/chart.rs"]; "Update(src/chart.rs:42) done", at 9 → File{ "src/chart.rs", Some(42) }, span covers "src/chart.rs:42"
#[test] fn line_and_column()                 // "src/chart.rs:42:7" → line Some(42), span covers ":42:7"
#[test] fn dot_slash_and_backslashes()       // "./src/chart.rs" and r"src\chart.rs" → path "src/chart.rs"
#[test] fn unknown_paths_are_not_links()     // "src/nope.rs" → None; "/src/chart.rs" (absolute, not under root) → None
#[test] fn full_path_with_spaces_in_the_root() // r"Wrote D:\My Code\app\src\chart.rs:9 ok", at on 'c' of chart → File{ "src/chart.rs", Some(9) }, start at 'D'
#[test] fn full_path_outside_the_project()   // r"D:\Other\src\chart.rs" → None
#[cfg(windows)] #[test] fn full_path_ignores_case_and_slashes() // "d:/my code/APP/src/chart.rs" → File "src/chart.rs"
#[test] fn without_a_file_list_only_web_links() // files None: "src/chart.rs" → None; a web address still found
#[test] fn char_index_after_wide_text()      // "→ 日本 https://x.org", at on 'h' → Web
#[test] fn osc8_targets()                    // "https://x.org" → Web; "file:///D:/My%20Code/app/src/chart.rs" → File "src/chart.rs";
                                             // "ms-settings:display" → None; "file:///D:/Other/x.rs" → None
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze-term links::`
Expected: compile error (`link_at` missing).

- [ ] **Step 3: Implement** `link_at` and `osc8_target`. Scan by hand (no new crates). Address characters: anything but whitespace and `<>"'` plus backtick; trim trailing `.,;:!?` and an unmatched `)`/`]`/`}`. Path characters: letters, digits, `._-/\@+~`; the `:line(:col)?` suffix is digits only. Full paths: find the root text in the line (case- and separator-insensitive under `cfg!(windows)`), require a separator after it, then path characters.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze-term links::`
Expected: all pass.

- [ ] **Step 5: Commit** `git commit -m "Terminal links: find web addresses and project paths in a line"`

---

### Task 2: The terminal underlines links and hands clicks back

**Files:**
- Modify: `crates/blaze-term/src/view.rs` (hover, underline, click), `crates/blaze-term/src/terminal.rs` (`take_link_click`)
- Test: `#[cfg(test)]` in `view.rs` (or a new `crates/blaze-term/src/rows.rs` if the row reading is split out)

**Interfaces:**
- Consumes: Task 1's `link_at`, `osc8_target`, `FileLinks`, `LinkTarget`, `Found`.
- Produces:
  - `TerminalView::file_links(self, links: FileLinks<'a>) -> Self` (builder; without it only web links work).
  - `Terminal::take_link_click(&mut self) -> Option<LinkTarget>` — the link Ctrl+clicked since the last call. Web links are handed back too; the app opens them.
  - `pub(crate) struct LineText { pub text: String, pub cells: Vec<(usize, usize)> }` — the logical line through a viewport row: soft-wrapped rows (`Flags::WRAPLINE` on a row's last cell) joined; `cells[i]` = (viewport row, column) of char `i`; wide-char spacer cells skipped.
  - `pub(crate) fn line_through<T: EventListener>(term: &Term<T>, row: usize) -> LineText` (viewport row, honours `display_offset`).
  - `pub(crate) fn link_cells(line: &LineText, found: &Found) -> Vec<(usize, usize, usize)>` — (row, first col, last col exclusive) per row, wide chars covering both cells.

- [ ] **Step 1: Write the failing tests.** Build a `Term<VoidListener>` (alacritty's `event::VoidListener`) of 10 columns × 4 rows and feed bytes with `vte::ansi::Processor::advance`.

```rust
#[test] fn wrapped_rows_read_as_one_line()   // feed "ab https://x.org/abc" (wraps at 10): line_through(row 1).text == "ab https://x.org/abc";
                                             // link_cells(.., link_at(..)) == [(0,3,10),(1,0,10)]
#[test] fn wide_characters_map_to_their_first_cell() // feed "日本 a.rs": text == "日本 a.rs"; cells[3] == (0, 5)
#[test] fn rows_scrolled_back_are_read()     // feed "line 1\r\n…\r\nline 6" (no trailing newline), scroll up 2: line_through(0).text == "line 1"
```

Then three tests of the real widget, headless: `Terminal::spawn` a program that exits at once (`cmd /c exit` / `sh -c true`), wait until it has exited, then write the screen by feeding bytes into `terminal.term` with `alacritty_terminal::vte::ansi::Processor`. Run frames with `egui::Context::run_ui(raw_input, |ui| { TerminalView::new(&mut t, &TermFont::default()).show(ui); })`, a fixed `screen_rect`, and `PointerMoved`/`PointerButton` events. Work out the link's cell position from the font's cell size (as `show` does).

```rust
#[test] fn ctrl_click_on_a_link_hands_it_over_and_selects_nothing() // screen "go https://example.com/abc"; Ctrl held, press + release on the link
                                                                    // → take_link_click() == Some(Web("https://example.com/abc")); term.selection.is_none();
                                                                    // a second take_link_click() == None
#[test] fn plain_click_and_drag_still_selects()  // same screen; press on the link, drag 5 cells, release, no Ctrl → take_link_click() == None; term.selection.is_some()
#[test] fn ctrl_click_works_when_the_program_uses_the_mouse() // feed "\x1b[?1000h" first; Ctrl+click on the link → Some(Web(..))
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze-term -- wrapped wide_char rows_scrolled ctrl_click plain_click`
Expected: compile error (`line_through` missing).

- [ ] **Step 3: Implement**
  - `line_through`, `link_cells` as above.
  - In `show`: when the pointer is over the terminal and `modifiers.command` is held, read the line under the pointer, check the cell's OSC 8 link first (`cell.hyperlink()` → `osc8_target`; its span is the run of cells with the same link), else `link_at`. Keep the result for this frame.
  - Draw a 1-px underline under the link cells in the text color (after `draw`), and set `CursorIcon::PointingHand`.
  - In `handle_mouse`: a primary press with `command` held over a link stores the target for `take_link_click`, and does not start a selection or send a mouse report (also when reporting is on). Its release is ignored. Nothing else changes.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze-term`
Expected: all pass (unit and PTY tests).

- [ ] **Step 5: Commit** `git commit -m "Terminal links: underline with Ctrl held, hand Ctrl+clicks to the app"`

---

### Task 3: The app opens project files at a line

**Files:**
- Modify: `crates/blaze/src/files/listing.rs` (`AllFiles::find`), `crates/blaze/src/files/project.rs` (`open_file_at`, `root_text`, `OpenFile` fields), `crates/blaze/src/ui/files_panel.rs` (jump + mark in `code_view`/`text_view`), `crates/blaze/src/app.rs` (`Action::OpenFileAt`, `Action::WantFileIndex`)

**Interfaces:**
- Consumes: Task 2's `take_link_click`, `FileLink`.
- Produces:
  - `AllFiles::find(&self, relative: &str) -> Option<String>` in `listing.rs` — binary search in `files`; on Windows a case-insensitive fallback; returns the list's spelling. (On `AllFiles`, not `ProjectFiles`, so the terminal can hold a clone of the index `Arc` without borrowing the app.)
  - `ProjectFiles::open_file_at(&mut self, path: PathBuf, line: Option<u32>) -> Option<u64>` — `open_file`, then sets that file's `goto_line`.
  - `OpenFile.goto_line: Option<u32>` (waiting for text to load), `OpenFile.mark: Option<(u32, Instant)>` (line marked, and since when).
  - `pub fn root_text(root: &Path) -> String` in `crates/blaze/src/files/project.rs`: the root without `\\?\` (use `blaze_sessions::paths::normalize`).
  - `fn jump_offset(line: u32, lines: usize, row_h: f32, view_h: f32) -> f32` in `files_panel.rs`: puts the line a third of the way down; `((line.clamp(1, lines.max(1)) - 1) * row_h - view_h / 3).max(0)` (an empty file counts as one line).
  - `Action::OpenFileAt(PathBuf, Option<u32>)`, `Action::WantFileIndex(String /* project id */)`.
  - `text_view(.., jump: Option<u32>, mark: Option<u32>)` — other callers pass `None, None`.

- [ ] **Step 1: Write the failing tests**

```rust
// listing.rs
#[test] fn find_uses_the_list()              // AllFiles ["README.md","src/chart.rs"]: find("src/chart.rs") == Some("src/chart.rs"); find("src/x.rs") == None; find("src") == None
#[cfg(windows)] #[test] fn find_ignores_case_on_windows() // find("SRC/Chart.rs") == Some("src/chart.rs")
// project.rs
#[test] fn opening_at_a_line_asks_the_view_to_jump() // open_file_at(p, Some(42)) → Some(1), open[p].goto_line == Some(42);
                                                     // again with Some(7) → None, goto_line == Some(7)
#[test] fn terminal_paths_open_the_same_tab_as_the_tree() // from_relative(root, "src/chart.rs") == root.join("src").join("chart.rs"); one tab after opening both
#[cfg(windows)] #[test] fn root_text_drops_the_windows_prefix() // root_text(Path::new(r"\\?\D:\My Code\app")) eq_ignore_ascii_case r"D:\My Code\app"
// files_panel.rs
#[test] fn jump_offset_puts_the_line_a_third_down() // (1, 100, 20.0, 300.0) → 0.0; (100, 200, 20.0, 300.0) → 1880.0; (500, 200, 20.0, 300.0) → 3880.0; (5, 0, 20.0, 300.0) → 0.0
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze -- find_uses find_ignores opening_at_a_line terminal_paths root_text jump_offset`
Expected: compile errors (missing functions).

- [ ] **Step 3: Implement**
  - `AllFiles::find`, `open_file_at`, `root_text`, `jump_offset`, the two `OpenFile` fields.
  - `code_view`: for text content, take `goto_line`, set `mark = Some((line, now))`, pass `jump` and the marked line to `text_view`. For previews and tables, drop `goto_line`.
  - `text_view` sets the scroll offset once (`ScrollArea::vertical_scroll_offset(jump_offset(..))`) and fills the marked row with the accent color at low alpha. The mark fades out over 1.5 s (repaint until then).
  - `apply`: `OpenFileAt(path, line)` behaves like `OpenFile` but calls `open_file_at`. `WantFileIndex(id)` sends `FilesCmd::ListAll` when `wants_index()` says so (as `toggle_quick_open` does).

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze`
Expected: all pass.

- [ ] **Step 5: Commit** `git commit -m "Open project files at a line, for terminal links"`

---

### Task 4: Wiring the session terminal, the browser, README

**Files:**
- Modify: `crates/blaze/src/ui/session_view.rs` (`body`), `crates/blaze/src/app.rs` (`Action::OpenWeb`, `browser_command`, a shared `detach` used by `reveal`), `README.md`

**Interfaces:**
- Consumes: Task 2's `file_links`/`take_link_click`; Task 3's `AllFiles::find`, `root_text`, `OpenFileAt`, `WantFileIndex`.
- Produces:
  - `fn browser_command(url: &str) -> Option<std::process::Command>` — `None` unless the address starts with `http://` or `https://` (case-insensitive). Windows: `rundll32.exe url.dll,FileProtocolHandler <url>` (no shell parsing of `&`); macOS `open <url>`; Linux `xdg-open <url>`. Detached as in `reveal`.
  - `Action::OpenWeb(String)`.

- [ ] **Step 1: Write the failing test**

```rust
#[test] fn only_web_addresses_get_a_browser_command() // "https://x.org/a?b=1&c=2" → Some, last arg is the address unchanged;
                                                      // "HTTP://X.ORG" → Some; "file:///C:/x", "ms-settings:", "javascript:x" → None
```

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p blaze only_web_addresses`
Expected: compile error (`browser_command` missing).

- [ ] **Step 3: Implement**
  - `browser_command` and `Action::OpenWeb` (spawn, log a warning on error).
  - `body`: when the project has `ProjectFiles` with an index, clone the index `Arc`, build `FileLinks { root: &root_text(&pf.tree.root), find: &|p| index.find(p) }` and pass it with `.file_links(..)`. Without an index, pass nothing (web links only).
  - After `show`, turn `take_link_click()` into `OpenWeb` or `OpenFileAt(from_relative(root, &link.path), link.line)`.
  - While `command` is held over the terminal, push `WantFileIndex(project.id)`.
  - README: one bullet under "What you get" ("Ctrl+click a link in a session to open it: web links in your browser, project files (with `:line`) in a code tab") and a row in the shortcuts table.

- [ ] **Step 4: Run the Done checks** (Global Constraints).
Expected: all green.

- [ ] **Step 5: Hand check what can be checked without clicking.** Build release, start Blaze on throwaway demo data (temp `BLAZE_CONFIG`/`CLAUDE_CONFIG_DIR`, a stand-in that prints a web address and a project path), take one PrintWindow capture. No click tooling (posted clicks don't reach egui); the owner checks Ctrl+hover and Ctrl+click.

- [ ] **Step 6: Commit** `git commit -m "Ctrl+click links in session terminals: browser for web links, code tab for project files"`

**Owner's hand-check list:**
- Hold Ctrl over a web address in a real Claude session: underline and hand pointer. Ctrl+click opens the browser; closing Blaze leaves the browser open.
- Ctrl+click `src/...:42` that Claude printed: the file opens at line 42, marked for a moment.
- A plain click and drag still selects; right-click menu unchanged.
