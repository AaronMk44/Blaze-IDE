# File Tree Batch (A) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Gitignored files show greyed in the tree; files and folders get Reveal in File Explorer, Open in my editor and Add to Claude on their right-click menus.

**Architecture:** The files worker marks each listed entry `ignored` with the same `IgnoreRules` the watcher uses, and turns changes to ignored paths into one "folder changed" event per folder. Starting outside programs (Explorer, the editor) lives in two new small modules. The menus are built by pure functions in a new `ui/file_menu.rs` (easy to test) and drawn by one shared function; the app carries out the new actions.

**Tech Stack:** Rust 2024, egui/eframe 0.38, egui_dock 0.23, ignore 0.4, notify 9. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-14-file-tree-batch-design.md`

## Global Constraints

- `.git` is always hidden from the tree. Ctrl+P (`list_all`) and terminal links keep skipping ignored files: `list_all` does not change.
- Ignored files never get the green **M** and never count toward "N changed by Claude".
- Never do I/O in `update()` (BLAZE_SPEC §7.6). Editor lookup happens once at startup; launching a program from an action is a spawn (the existing pattern).
- The editor is never "the system's default app" (no `rundll32`, `start`, `xdg-open`, `open` without `-t`): that would run `.exe`, `.bat`, `.ps1` files.
- Copy, exactly: "Add to Claude", "Add line 12 to Claude", "Add lines 10–20 to Claude", "Open in <editor name>", "Open in <editor name> at line 12", "Reveal in File Explorer" (Windows) / "Reveal in Finder" (macOS) / "Open Containing Folder" (Linux), "Copy path", "Copy relative path". Hint when Add to Claude is greyed: "Open a running Claude session first". Hint when no editor: "Set editor in Blaze's config.toml".
- Mention text typed into Claude: `@src/main.rs ` / `@src/main.rs line 12 ` / `@src/main.rs lines 10-20 ` (hyphen, trailing space, no Enter). A path with whitespace is quoted: `@"my docs/a.md" `.
- Commits: run the private-word check on the staged diff and commit only on 0 hits. No Claude attribution in commit messages.
- Never read the owner's real Blaze config, `~/.ssh`, `~/.claude` or git config. Never type into the owner's real `claude`.
- Every task ends green on: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. Before the final review also clippy with `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`.
- In Bash, first `export PATH="$HOME/.cargo/bin:$PATH"`.

## Review Focus

1. A build writing hundreds of files into an ignored folder (`target/`): a few folder events, no `Changed` entries for them, no M, no count. Test: Task 2 `a_build_in_an_ignored_folder_is_a_few_folder_events`.
2. Editing `.gitignore` while folders are open: greying updates without reopening them. Tests: Task 1 `an_edited_gitignore_changes_the_next_listing` and Task 2 `editing_a_gitignore_relists_the_folders_below_it`.
3. Paths with spaces and commas in Reveal, the editor and the mention. Tests: Task 3 `select_arg_quotes_spaces_and_commas`, `file_with_spaces_is_one_argument`; Task 4 `mention_cases`.
4. The shown session stops between opening the menu and clicking Add to Claude: nothing is typed, nothing breaks. The app re-checks "running" when it carries out the action (app glue; no unit test, App can't be built in tests).
5. A huge ignored folder (`node_modules`) opened in the tree: the `ignored` flag comes from the worker; the UI does no ignore checks per row. Test: Task 1 `everything_inside_an_ignored_folder_is_marked` (flag on the entry).

---

### Task 1: The tree lists ignored entries and greys them

**Files:**
- Modify: `crates/blaze/src/files/listing.rs` (Entry, list_dir, tests)
- Modify: `crates/blaze/src/workers/files.rs` (Cmd::List, shared rules, tests)
- Modify: `crates/blaze/src/app.rs` (3 `FilesCmd::List` call sites: ~539, ~684, ~877)
- Modify: `crates/blaze/src/ui/files_panel.rs` (`tree_row` color, test)
- Modify: other `Entry { .. }` literals in tests (`files/tree.rs`, `files/project.rs`) to add `ignored: false`

**Interfaces:**
- Produces: `Entry { name: String, path: PathBuf, is_dir: bool, ignored: bool }`.
- Produces: `pub fn list_dir(dir: &Path, rules: &mut IgnoreRules) -> io::Result<Vec<Entry>>` — `std::fs::read_dir`, skips `.git`, follows symlinks for `is_dir`, `ignored = rules.is_ignored(&path, is_dir)`, same sort as today (folders first, lowercase name, then exact name). Unreadable folder → the `read_dir` error, as today.
- Produces: `Cmd::List { root: PathBuf, dir: PathBuf }`. The worker keeps `rules: HashMap<PathBuf, IgnoreRules>` (moved out of `Watched`), used by listing and by `on_fs`. Created on first use for a root; `Cmd::Watch` creates fresh rules for a root it starts watching; a `.gitignore` change calls `forget` on that root's rules.

- [ ] **Step 1: Write the failing tests** (listing.rs; replace `gitignored_files_and_dot_git_are_hidden_but_dotfiles_are_shown`)

```rust
fn ignored(entries: &[Entry]) -> Vec<&str> {
    entries.iter().filter(|e| e.ignored).map(|e| e.name.as_str()).collect()
}

#[test]
fn ignored_entries_are_listed_and_marked_but_dot_git_is_hidden() {
    // .git, target/debug, src/{debug.log, lib.rs}, app.log, .env.example; .gitignore "target/\n*.log\n"
    let mut rules = IgnoreRules::new(root);
    let top = list_dir(root, &mut rules).unwrap();
    assert_eq!(names(&top), ["src", "target", ".env.example", ".gitignore", "app.log"]);
    assert_eq!(ignored(&top), ["target", "app.log"]);
    let src = list_dir(&root.join("src"), &mut rules).unwrap();
    assert_eq!(names(&src), ["debug.log", "lib.rs"]);
    assert_eq!(ignored(&src), ["debug.log"]);
}

#[test]
fn everything_inside_an_ignored_folder_is_marked() {
    // target/ ignored; list target/ → ["debug"] marked ignored
}

#[test]
fn nothing_is_marked_outside_a_git_repo() {
    // no .git; .gitignore "*.log"; a.log listed, not marked
}
```

In `workers/files.rs` tests: update `lists_a_folder` to `Cmd::List { root, dir }`, and add:

```rust
#[test]
fn an_edited_gitignore_changes_the_next_listing() {
    // canonical root with .git; watching(&w, &root); list root → notes.md not ignored;
    // write .gitignore "notes.md\n"; changes_until(&w, &root.join(".gitignore"));
    // list root again → notes.md ignored
}
```

In `ui/files_panel.rs` tests:

```rust
#[test]
fn ignored_entries_are_drawn_in_the_faint_color() {
    // run tree_row for an Entry { ignored: true, .. } (selected and not selected):
    // the name's text shape uses colors(ui).text_faint; an Entry { ignored: false } doesn't.
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --workspace ignored 2>&1 | tail -20`
Expected: compile errors (`ignored` field, `list_dir` arity, `Cmd::List` shape).

- [ ] **Step 3: Implement** `Entry.ignored`, the new `list_dir`, `Cmd::List { root, dir }` with the worker's shared `rules`, the three app call sites (`root: pf.tree.root.clone()`), and in `tree_row` draw the name in `t.text_faint` when `entry.ignored` (also when selected).

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace 2>&1 | tail -5`
Expected: all pass (`list_all`'s tests unchanged and passing: Ctrl+P still skips ignored files).

- [ ] **Step 5: fmt, clippy, commit**

```bash
git add -A crates/blaze/src && git commit -m "File tree batch: list gitignored files, greyed"
```

### Task 2: Changes to ignored paths refresh open folders only

**Files:**
- Modify: `crates/blaze/src/workers/files.rs` (`Event::IgnoredChanged`, `on_fs`, `flush`, tests)
- Modify: `crates/blaze/src/files/tree.rs` (`is_listed`, `listed_under`, tests)
- Modify: `crates/blaze/src/files/project.rs` (`ignored_changed`, `.gitignore` in `changed`, tests)
- Modify: `crates/blaze/src/app.rs` (drain `FilesEvent::IgnoredChanged`)

**Interfaces:**
- Consumes: Task 1's shared `rules` in the worker.
- Produces: `Event::IgnoredChanged { root: PathBuf, dirs: Vec<PathBuf> }` — sent by `flush`, at most one per root per batch; `dirs` are the parent folders of the ignored paths, each once. Paths with a `.git` component are still dropped. Ignored paths start the debounce timers like other changes.
- Produces: `FileTree::is_listed(&self, dir: &Path) -> bool` (has a listing or one is loading) and `FileTree::listed_under(&self, dir: &Path) -> Vec<PathBuf>` (`dir` and every listed folder below it).
- Produces: `ProjectFiles::ignored_changed(&mut self, dirs: Vec<PathBuf>) -> Refresh` — `list`: the dirs the tree has listed; `load`: open files whose parent is one of the dirs (version bumped). Records nothing in `changes`; leaves the quick-open index alone.
- Produces: in `ProjectFiles::changed`, a change whose file name is `.gitignore` adds `tree.listed_under(parent)` to `refresh.list` (any kind, including Modified).

- [ ] **Step 1: Write the failing tests**

`workers/files.rs`:

```rust
#[test]
fn a_build_in_an_ignored_folder_is_a_few_folder_events() {
    // .git, .gitignore "target/\n", watching; write 500 files into target/ then lib.rs.
    // Collect events until Changed has lib.rs and an IgnoredChanged with target/ has come.
    // Every IgnoredChanged lists target/ at most once; no Changed holds a target/ path;
    // .git/index written meanwhile appears in neither.
}
```

`files/project.rs`:

```rust
#[test]
fn an_ignored_change_relists_only_open_folders() {
    // tree has root and root/target listed, root/dist not; ignored_changed([target, dist])
    // → refresh.list == [target]
}

#[test]
fn an_ignored_change_reloads_open_tabs_in_that_folder() {
    // .env open (version 1); ignored_changed([root]) → refresh.load == [(root/.env, 2)]
}

#[test]
fn an_ignored_change_is_not_counted() {
    // after ignored_changed: changes.count_since(UNIX_EPOCH) == 0 and !changes.is_changed(root/.env)
}

#[test]
fn editing_a_gitignore_relists_the_folders_below_it() {
    // root, src, src/ui listed; changed([Modified root/.gitignore]) → refresh.list has all three
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --workspace ignored_change 2>&1 | tail -20`
Expected: compile errors (`IgnoredChanged`, `ignored_changed`).

- [ ] **Step 3: Implement** the event in `on_fs`/`flush` (a `Vec<(PathBuf, PathBuf)>` of (root, dir) kept without repeats), `is_listed`, `listed_under`, `ignored_changed`, the `.gitignore` rule in `changed`, and in `app.rs` drain `IgnoredChanged` like `Changed` (send `List { root, dir }` and `Load`), without marking git stale.

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace 2>&1 | tail -5`
Expected: all pass, including the old `reports_changed_files_but_not_ignored_ones`.

- [ ] **Step 5: fmt, clippy, commit** — `File tree batch: refresh open folders when ignored files change`

### Task 3: Reveal and the editor

**Files:**
- Create: `crates/blaze/src/external.rs` (starting Explorer/Finder; `detach` moves here from `app.rs`)
- Create: `crates/blaze/src/editor.rs`
- Modify: `crates/blaze/src/main.rs` (`mod external; mod editor;`)
- Modify: `crates/blaze/src/app.rs` (use `external::detach`; `App.editor`; set at startup)
- Modify: `crates/blaze/src/config.rs` (`editor` field, test)
- Modify: `README.md` (one line on `editor` after the `claude_path` line)

**Interfaces:**
- Produces (`external.rs`):
  - `pub(crate) fn detach(command: &mut Command)` (unchanged behavior, moved).
  - `pub(crate) fn detach_quietly(command: &mut Command)` — Windows flags `CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW` (a `.cmd` editor like `code.cmd` must not flash a console); elsewhere same as `detach`.
  - `pub fn select_arg(path: &Path) -> String` → `/select,"<path>"` (Windows; passed with `raw_arg`, since Explorer doesn't parse normal quoting).
  - `pub fn reveal_label() -> &'static str` (per OS, copy in Global Constraints).
  - `pub fn reveal_item(path: &Path)` — Windows `explorer.exe` + `raw_arg(select_arg)`; macOS `open -R <path>`; Linux `xdg-open <parent>`. Detached; spawn errors logged with `log::warn!`. Explorer's exit code is ignored.
- Produces (`editor.rs`):
  - `pub struct Editor { pub name: String, program: PathBuf, args: Vec<String> }`
  - `pub fn find_editor(custom: Option<&[String]>, lookup: &dyn Fn(&str) -> Option<PathBuf>) -> Option<Editor>` — custom (non-empty) wins: name = program's file stem, program = `custom[0]`, args = rest. Else first found of `code` "VS Code" `["-g", "{file}:{line}"]`, `cursor` "Cursor" `["-g", "{file}:{line}"]`, `zed` "Zed" `["{file}:{line}"]`, `subl` "Sublime Text" `["{file}:{line}"]`. Else Windows: "Notepad", `lookup("notepad")` or `notepad.exe`, `["{file}"]`; macOS: "TextEdit", `open`, `["-t", "{file}"]`; Linux: None.
  - `impl Editor { pub fn args_for(&self, file: &Path, line: Option<u32>) -> Vec<String>; pub fn open(&self, file: &Path, line: Option<u32>) }` — with a line, `{line}` → the number; without, `:{line}` is removed and any arg still holding `{line}` is dropped. `{file}` → the path. No arg holds `{file}` → the path goes last. `open` spawns with `detach_quietly`, errors logged.
- Produces: `Config.editor: Option<Vec<String>>` (`skip_serializing_if = "Option::is_none"`); `App.editor: Option<Editor>` = `find_editor(cfg.editor.as_deref(), &|n| blaze_term::command::find_program(n))` in `App::new`.

- [ ] **Step 1: Write the failing tests**

```rust
// editor.rs
fn path_with(names: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> { /* Some("/bin/<n>") if listed */ }

#[test] fn a_custom_editor_fills_file_and_line() {
    // ["/opt/np/notepad++", "-n{line}", "{file}"] → name "notepad++"; args_for(/p/a.rs, Some(12)) == ["-n12", "/p/a.rs"]
}
#[test] fn no_file_placeholder_puts_the_file_last() { /* ["ed", "--wait"] → ["--wait", "/p/a.rs"] */ }
#[test] fn no_line_drops_the_line_parts() {
    // VS Code: args_for(/p/a.rs, None) == ["-g", "/p/a.rs"]; notepad++ custom: ["/p/a.rs"]
}
#[test] fn file_with_spaces_is_one_argument() { /* VS Code, "/p/my docs/a.rs", 3 → ["-g", "/p/my docs/a.rs:3"] */ }
#[test] fn the_first_known_editor_on_path_wins() { /* lookup has cursor and subl → name "Cursor" */ }
#[test] fn an_empty_custom_list_is_ignored() { /* Some(&[]) + lookup has code → "VS Code" */ }
#[cfg(windows)] #[test] fn without_a_known_editor_windows_uses_notepad() { /* name "Notepad" */ }
#[cfg(all(unix, not(target_os = "macos")))] #[test] fn without_an_editor_linux_has_none() {}

// external.rs
#[cfg(windows)] #[test] fn select_arg_quotes_spaces_and_commas() {
    assert_eq!(select_arg(Path::new(r"C:\a b,c\x.txt")), r#"/select,"C:\a b,c\x.txt""#);
}
#[test] fn reveal_label_matches_the_os() { /* cfg-picked expected string */ }

// config.rs
#[test] fn the_editor_list_is_read_from_the_config() {
    // editor = ["subl", "{file}:{line}"] → Some(vec!["subl", "{file}:{line}"]); unset → None and not written back
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --workspace editor 2>&1 | tail -20`
Expected: compile errors (modules missing).

- [ ] **Step 3: Implement** both modules, the config field, `App.editor`, move `detach`, and the README line: ``Set `editor = ["program", "args…"]` to choose the editor for "Open in…" (`{file}` and `{line}` are filled in). Otherwise Blaze uses VS Code, Cursor, Zed or Sublime Text if one is on your PATH, then Notepad.``

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace 2>&1 | tail -5`
Expected: all pass.

- [ ] **Step 5: fmt, clippy, commit** — `File tree batch: Reveal in File Explorer and Open in editor`

### Task 4: The menus, Add to Claude and line picking

**Files:**
- Create: `crates/blaze/src/files/line_pick.rs` (+ `pub mod line_pick;` in `files/mod.rs`)
- Create: `crates/blaze/src/ui/file_menu.rs` (+ `pub mod file_menu;` in `ui/mod.rs`)
- Modify: `crates/blaze/src/files/project.rs` (`OpenFile.pick: LinePick`)
- Modify: `crates/blaze/src/ui/files_panel.rs` (tree, tab and code menus; gutter picking; `text_view`'s new last parameter)
- Modify: `crates/blaze/src/ui/preview/image.rs`, `ui/preview/table.rs` (pass `None` for the new parameter)
- Modify: `crates/blaze/src/app.rs` (new actions; `shown_session` made `pub(crate)`)

**Interfaces:**
- Consumes: `external::reveal_label`, `external::reveal_item`, `Editor::{name, open}`, `listing::to_relative`.
- Produces (`line_pick.rs`): `#[derive(Clone, Copy, Debug, Default, PartialEq)] pub struct LinePick` with `click(&mut self, line: u32, shift: bool)` (shift with a pick extends from the first clicked line; shift with none picks one line), `clear(&mut self)`, `range(&self) -> Option<(u32, u32)>` (low, high), `contains(&self, line: u32) -> bool`, `lines_for(&self, clicked: u32) -> (u32, u32)` (the pick, else `(clicked, clicked)`). Lines are 1-based.
- Produces (`file_menu.rs`):
  - `pub struct MenuContext<'a> { pub root: &'a Path, pub editor: Option<&'a str>, pub claude_ready: bool }`
  - `pub enum Item { Button { label: String, enabled: bool, hint: Option<&'static str>, action: Action }, Separator }`
  - `pub fn tree_items(path: &Path, is_dir: bool, cx: &MenuContext) -> Vec<Item>` — file: Add to Claude, Open in <editor>, Reveal, Separator, Copy path, Copy relative path. Folder: no editor item. Used for file tabs too (`is_dir: false`). No editor → label "Open in editor", greyed, hint "Set editor in Blaze's config.toml".
  - `pub fn code_items(path: &Path, lines: (u32, u32), cx: &MenuContext) -> Vec<Item>` — "Add line N to Claude" / "Add lines A–B to Claude", "Open in <editor> at line A", Separator, Copy path.
  - `pub fn mention(relative: &str, lines: Option<(u32, u32)>) -> String` (copy in Global Constraints).
  - `pub fn show(ui: &mut Ui, items: Vec<Item>, actions: &mut Vec<Action>)` — disabled buttons show the hint on hover; a click pushes the action and closes the menu.
- Produces (`app.rs`): `Action::RevealItem(PathBuf)`, `Action::OpenInEditor(PathBuf, Option<u32>)`, `Action::AddToClaude(String)` (the text to type). `AddToClaude`: if the shown session is live and running *now*, `term.write(text.into_bytes())` (typed, not a bracketed paste, so it behaves like typing `@`) and `focus_terminal = true`; otherwise nothing.
- `text_view(..., picking: Option<Picking<'_>>)` with `pub(crate) struct Picking<'a> { pub pick: &'a mut LinePick, pub menu: &'a MenuContext<'a>, pub actions: &'a mut Vec<Action> }`. With `Some`: a click on a line number calls `pick.click(line, shift)`; picked lines get a `bg_selected` fill; Esc while the code view is hovered or a plain click on the code clears the pick; right-click on a line (the row or its text) opens `code_items(path, pick.lines_for(line), menu)`. egui's text selection on the code must keep working.

- [ ] **Step 1: Write the failing tests**

```rust
// line_pick.rs
#[test] fn clicking_a_line_number_picks_it() { /* click(12,false) → range Some((12,12)) */ }
#[test] fn shift_click_picks_the_range_either_way() { /* click(20,false); click(10,true) → (10,20) */ }
#[test] fn shift_click_with_nothing_picked_picks_one_line() {}
#[test] fn clear_drops_the_pick() {}
#[test] fn menu_lines_use_the_pick_or_the_clicked_line() { /* none → (7,7); pick 10-20 → (10,20) */ }

// file_menu.rs  (labels(items) → Vec<(label, enabled)>; "—" for Separator)
#[test] fn a_files_menu_has_every_item_in_order() {
    // editor Some("VS Code"), claude_ready true →
    // [("Add to Claude",true),("Open in VS Code",true),(reveal_label(),true),("—",_),("Copy path",true),("Copy relative path",true)]
}
#[test] fn a_folders_menu_has_no_editor_item() {}
#[test] fn add_to_claude_is_greyed_without_a_running_session() { /* enabled false, hint "Open a running Claude session first" */ }
#[test] fn without_an_editor_the_item_is_greyed_with_a_hint() { /* "Open in editor", false, "Set editor in Blaze's config.toml" */ }
#[test] fn the_code_menu_names_the_lines() {
    // (12,12) → "Add line 12 to Claude", "Open in VS Code at line 12"; (10,20) → "Add lines 10–20 to Claude", "... at line 10"
    // and the actions: AddToClaude("@src/main.rs lines 10-20 "), OpenInEditor(path, Some(10))
}
#[test] fn mention_cases() {
    assert_eq!(mention("src/main.rs", None), "@src/main.rs ");
    assert_eq!(mention("src/main.rs", Some((12, 12))), "@src/main.rs line 12 ");
    assert_eq!(mention("src/main.rs", Some((10, 20))), "@src/main.rs lines 10-20 ");
    assert_eq!(mention("my docs/a.md", None), "@\"my docs/a.md\" ");
}

// files_panel.rs
#[test] fn picked_lines_are_highlighted() {
    // text_view with a LinePick of 2..=3 over a 5-line file: rect fills with bg_selected on rows 2 and 3 only
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test --workspace file_menu line_pick 2>&1 | tail -20` (two filters: run twice)
Expected: compile errors (modules missing).

- [ ] **Step 3: Implement** `LinePick`, `file_menu`, `OpenFile.pick`, the `Picking` parameter and gutter clicks in `text_view`, the menus in `tree_row`, `CodeTabs::context_menu` and `code_view`, a `MenuContext` built in `files_panel::show` (`claude_ready` = shown session live and running; `editor` = `app.editor` name), and the three actions in `App::apply` (`RevealItem` → `external::reveal_item`; `OpenInEditor` → `editor.open`; `AddToClaude` as above).

- [ ] **Step 4: Run the tests**

Run: `cargo test --workspace 2>&1 | tail -5`
Expected: all pass.

- [ ] **Step 5: Look at it.** Build, start Blaze on a throwaway git repo with made-up files (a `.gitignore` with `dist/`), screenshot only the Blaze window with PrintWindow: the greyed `dist/`. Delete the screenshot. Do not open menus with click tooling; the owner checks the menus by hand.

- [ ] **Step 6: fmt, clippy (all three targets), commit** — `File tree batch: right-click menus with Add to Claude, Open in editor, Reveal`
