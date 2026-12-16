# Parallel Sessions on Separate Branches Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Claude session can run on its own branch in its own folder (a git worktree); its files panel, Git tab, Search, Ctrl+P and new terminals work on that folder; the branch can be merged back or its folder removed safely.

**Architecture:** A new `git::worktree` module reads branch folders from git's files on disk and runs the few git commands (add, merge, remove) synchronously. The sessions worker lists each project's branch folders with its sessions. A new small branches worker runs the git steps off the UI thread. `App` remembers which folder each session runs in, keys the files-panel state by folder, and shows three new dialogs (new branch, merge, remove).

**Tech Stack:** Rust 2024, egui/eframe 0.38, egui_dock 0.23, the installed `git` program, the `ignore` crate (already a dependency).

**Spec:** `docs/superpowers/specs/2026-12-16-parallel-branches-design.md`

## Global Constraints

- Blaze never runs `git branch -D`, `git reset`, or a force push. `git worktree remove --force` runs only when the Remove dialog showed the red "uncommitted changes will be lost" line and the owner clicked its button.
- Never write to `~/.claude`, `~/.ssh`, or any git config (global or the repo's). Tests run git only through the scratch-repo env (own `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CEILING_DIRECTORIES`).
- Branch folders go at `<parent>\<project folder name>.worktrees\<branch>` with `/` → `-`; if taken, `-2`, `-3`…
- Start point is always the project folder's HEAD. Merge target is whatever branch the project folder is on.
- `.worktreeinclude` rule: copy a file only if git ignores it **and** it matches a line of `.worktreeinclude` (gitignore syntax).
- Offered only when the project folder is the main checkout and the top of its repo (`.git` is a folder inside the project folder).
- Branch folders that are Blaze projects of their own are not listed under another project.
- UI copy is exactly the spec's (quoted in each task). Plain words; "(a git worktree)" appears once, in the `⎇+` hover.
- No new shortcut. The palette gets "Session: New on its own branch…" only.
- Repo is public: made-up names only (`shop-app`, `fix-login`, `try-redis`). Never name anything with the word the private-word check bans; use "scratch".
- Commits: "Parallel branches batch: <what>", no Claude attribution of any kind.

## Review Focus

1. A project folder whose path has spaces (`~\Work\shop app`): add, list, merge and remove must all work. → Task 1 test `steps_work_in_a_folder_with_spaces`.
2. Path spelling: git's `gitdir` files use `/` on Windows, Blaze stores canonical paths, Claude records `cwd` as given; a branch session must still be matched to its folder. → Task 3 test `a_session_is_matched_to_its_folder_however_the_path_is_spelled` (Windows only).
3. Branch names with `/` (`feature/login`): the branch keeps the slash, the folder becomes `feature-login`. → Task 1 test `a_slash_in_the_branch_name_becomes_a_dash_in_the_folder`.
4. A branch folder that is also its own Blaze project must not show under the other project too. → Task 2 test `a_branch_folder_that_is_its_own_project_is_not_listed_twice`.
5. Remove while a terminal tab sits in that folder (Windows can't delete a program's current folder): Remove stays greyed. → Task 7 test `tabs_count_the_ones_running_in_a_folder`.

---

### Task 1: Branch folders on disk and the git steps

**Files:**
- Create: `crates/blaze/src/git/worktree.rs` (and `pub mod worktree;` in `crates/blaze/src/git/mod.rs`)
- Modify: `crates/blaze/src/testutil.rs` (gets `GitScratch` and `git_scratch!`, moved out of `workers/git.rs` tests)
- Modify: `crates/blaze/src/workers/git.rs` (tests use the moved helper)

**Interfaces:**
- Consumes: `crate::git::command::git_command(cwd, args, env) -> Command`; `crate::project_info::canonical`.
- Produces:
  ```rust
  pub type Env = [(OsString, OsString)];
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct BranchFolder { pub path: PathBuf, pub branch: Option<String>, pub locked: bool, pub gone: bool }
  impl BranchFolder { pub fn label(&self) -> &str }            // branch, or "(no branch)"
  pub fn branch_folders(project: &Path) -> Vec<BranchFolder>   // reads disk, no git process; sorted by label
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  pub enum CantBranch { NotARepo, NotTop, NotMainCheckout }
  impl CantBranch { pub fn reason(self) -> &'static str }
  pub fn can_branch(project: &Path) -> Result<(), CantBranch>  // reads disk
  pub fn valid_branch_name(name: &str) -> Result<(), &'static str>
  pub fn folder_for(project: &Path, branch: &str) -> Option<PathBuf>
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub struct StartPoint { pub branch: Option<String>, pub commit: String, pub uncommitted: usize, pub has_include: bool }
  pub fn start_point(project: &Path, env: &Env) -> Result<StartPoint, String>
  pub fn add(project: &Path, branch: &str, env: &Env) -> Result<PathBuf, String>
  pub fn copy_included(project: &Path, folder: &Path, env: &Env) -> usize
  #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
  pub struct Counts { pub ahead: usize, pub uncommitted: usize, pub merged: bool }
  pub fn counts(project: &Path, folder: &BranchFolder, env: &Env) -> Counts
  pub fn merge(project: &Path, branch: &str, env: &Env) -> Result<(), String>
  #[derive(Clone, Debug, PartialEq, Eq)]
  pub enum Removed { WithBranch, BranchKept(Option<String>), NoBranch }
  pub fn remove(project: &Path, folder: &BranchFolder, force: bool, env: &Env) -> Result<Removed, String>
  ```
- `crate::testutil::GitScratch { pub dir: TempDir, pub env: Vec<(OsString, OsString)> }` with `new(tag) -> Option<Self>`, `git(&self, cwd, &[&str]) -> String`, `repo(&self, name) -> PathBuf`, `commit_file(&self, repo, file, text, message)`; macro `git_scratch!(tag)` returns from the test with "git isn't installed; skipped" when git is missing. Same behaviour as today's `Scratch`/`scratch!`.

Rules the code follows:
- `branch_folders`: for each `<project>/.git/worktrees/<id>/`: `gitdir` holds `<folder>/.git` (any slash style) → `path` = its parent, canonical when it exists; `HEAD` `ref: refs/heads/<b>` → `branch: Some(b)`, a bare id → `None`; `locked` file present → `locked`; folder missing → `gone`. Empty when `<project>/.git` isn't a folder.
- `can_branch`: `<project>/.git` is a folder → Ok; is a file → `NotMainCheckout`; some parent has `.git` → `NotTop`; none → `NotARepo`.
- Reasons (exact): NotARepo "Needs a Git repo with at least one commit."; NotTop "Only for a project whose folder is the top of its Git repo."; NotMainCheckout "This project is itself a branch folder. Start branches from the main one."
- `valid_branch_name` messages (exact): empty → "Type a branch name."; whitespace → "Branch names can't contain spaces."; anything else git's `check-ref-format --branch` rejects (`..`, `~ ^ : ? * [ \`, leading `-` or `/`, trailing `/`, `.` or `.lock`, `@{`, `//`, a lone `@`, control characters) → "That isn't a name git allows."
- `start_point`: `git log -1 --format=%h %s` (fails → Err "This project has no commits yet. Make one first."), `git branch --show-current` (empty → None), `git status --porcelain` line count, `.worktreeinclude` exists.
- `add`: name valid; `git show-ref --verify --quiet refs/heads/<b>` succeeds → Err "A branch called <b> already exists."; `folder_for` None → Err "Blaze can't make a folder next to this project."; `git worktree add -b <b> <folder> HEAD`; then `copy_included`; Ok(canonical folder). git's own message on any other failure.
- `copy_included`: no `.worktreeinclude` → 0. Else `git ls-files --others --ignored --exclude-standard --directory -z` in the project; each entry that matches the `.worktreeinclude` matcher (`ignore::gitignore::GitignoreBuilder`, `matched_path_or_any_parents`) is copied into the same relative place (folders copied whole). Returns how many entries were copied. Copy errors are skipped, never fatal.
- `counts`: `ahead` = `git rev-list --count HEAD..<branch>` in the project (0 when detached or on error); `uncommitted` = `git status --porcelain` lines in the folder (0 when gone); `merged` = `git merge-base --is-ancestor <branch> HEAD` succeeds (false when detached).
- `merge`: `git merge --no-edit <branch>` in the project; Err(git's message) on conflict or refusal.
- `remove`: gone → `git worktree prune`; else `git worktree remove [--force] <path>`; on Windows retry up to 3 times, 300 ms apart, while it fails and the folder still exists (a watcher handle may still be closing). Then branch: None → `NoBranch`; merged → `git branch -d <b>`: Ok → `WithBranch`, Err(e) → `BranchKept(Some(e))`; not merged → `BranchKept(None)`.

- [ ] **Step 1: Move the scratch-repo helper**

Move `Scratch` and `scratch!` from `workers/git.rs`'s test module to `testutil.rs` as `GitScratch` / `git_scratch!` (make the macro usable crate-wide with `pub(crate) use git_scratch;`). Update `workers/git.rs` tests to use them.

Run: `cargo test -p blaze workers::git`
Expected: PASS, same count as before the move.

- [ ] **Step 2: Write the failing tests** in `git/worktree.rs`

```rust
#[test] fn branch_names_follow_gits_rules() {
    assert_eq!(valid_branch_name(""), Err("Type a branch name."));
    assert_eq!(valid_branch_name("fix login"), Err("Branch names can't contain spaces."));
    for bad in ["a..b", "-x", "x/", "x.lock", "x.", "a@{b", "a//b", "@", "a~b", "a:b"] {
        assert_eq!(valid_branch_name(bad), Err("That isn't a name git allows."), "{bad}");
    }
    for good in ["fix-login", "feature/login", "v2.1"] { assert!(valid_branch_name(good).is_ok()); }
}
#[test] fn the_folder_sits_next_to_the_project_and_gets_a_free_name() {
    // temp/shop-app → temp/shop-app.worktrees/fix-login; create it, ask again → fix-login-2
}
#[test] fn a_slash_in_the_branch_name_becomes_a_dash_in_the_folder() {
    // folder_for(shop-app, "feature/login") ends with "shop-app.worktrees/feature-login"
}
#[test] fn can_branch_only_in_the_main_checkout_top() {
    // scratch repo → Ok; repo/sub → NotTop; a folder made by `git worktree add` → NotMainCheckout;
    // a plain temp folder → NotARepo
}
#[test] fn branch_folders_lists_worktrees_with_their_branches() {
    // repo + commit; git worktree add -b fix-login <f> ; branch_folders(repo) ==
    // [BranchFolder { path: canonical(f), branch: Some("fix-login"), locked: false, gone: false }]
}
#[test] fn a_gone_or_locked_folder_is_marked() {
    // `git worktree lock` one → locked; delete another's folder by hand → gone
}
#[test] fn start_point_reports_the_commit_and_uncommitted_changes() {
    // commit "Add cart page", leave 2 untracked files → branch Some("main"),
    // commit starts with a short id and ends with "Add cart page", uncommitted 2, has_include false
}
#[test] fn start_point_says_when_there_is_no_commit() {
    // fresh repo → Err("This project has no commits yet. Make one first.")
}
#[test] fn add_makes_the_branch_and_folder_from_head() {
    // add(repo, "fix-login") → folder exists, has the committed file, `git branch --show-current`
    // there says fix-login, and the project folder is still on main
}
#[test] fn add_refuses_an_existing_branch() {
    // git branch fix-login; add → Err("A branch called fix-login already exists.")
}
#[test] fn add_copies_ignored_files_listed_in_worktreeinclude() {
    // .gitignore: ".env\nsecret.txt\n"; .worktreeinclude: ".env\n"; both files exist →
    // new folder has .env with the same text, and no secret.txt
}
#[test] fn counts_ahead_uncommitted_and_merged() {
    // fresh branch → Counts { ahead: 0, uncommitted: 0, merged: true };
    // 3 commits + 2 changed files in the folder → { ahead: 3, uncommitted: 2, merged: false }
}
#[test] fn merge_brings_the_commits_in() { /* branch adds b.txt; merge → b.txt in project */ }
#[test] fn a_conflicting_merge_stops_with_gits_message() {
    // both change a.txt → Err containing "CONFLICT"; project has .git/MERGE_HEAD
}
#[test] fn remove_deletes_a_merged_branch_with_its_folder() { /* → Ok(WithBranch), folder and branch gone */ }
#[test] fn remove_keeps_an_unmerged_branch() { /* 1 commit → Ok(BranchKept(None)), branch still there */ }
#[test] fn remove_refuses_uncommitted_changes_without_force() {
    // changed file → remove(force=false) is Err and folder still there; force=true → Ok, folder gone
}
#[test] fn remove_of_a_gone_folder_prunes() { /* delete folder by hand → Ok, branch_folders empty */ }
#[test] fn steps_work_in_a_folder_with_spaces() {
    // repo named "shop app": add, branch_folders, merge, remove all Ok
}
```

Run: `cargo test -p blaze git::worktree`
Expected: FAIL to compile (functions not defined).

- [ ] **Step 3: Implement the module** as the Interfaces block and rules above say.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze git::worktree`
Expected: PASS (or "git isn't installed; skipped" lines only on a machine without git).

- [ ] **Step 5: Commit** — `Parallel branches batch: branch folders and the git steps`

---

### Task 2: The sessions worker lists branch folders and their sessions

**Files:**
- Modify: `crates/blaze/src/workers/sessions.rs`
- Modify: `crates/blaze/src/app.rs` (`ProjectSessions`, the `Event::Sessions` arm)
- Modify: `crates/blaze/src/model.rs` (`session_rows`, `Row`), `crates/blaze/src/ui/sidebar.rs` (`meta_text`)

**Interfaces:**
- Consumes: `git::worktree::{branch_folders, can_branch, BranchFolder, CantBranch}`.
- Produces:
  - `Event::Sessions { project, sessions, branch, exists, folders: Vec<BranchFolder>, can_branch: Result<(), CantBranch> }`
  - `ProjectSessions { …, pub folders: Vec<BranchFolder>, pub can_branch: Result<(), CantBranch> }` (`can_branch` defaults to `Err(CantBranch::NotARepo)` before the first list)
  - `fn listing(index: &mut SessionIndex, project: &Path, tracked: &[PathBuf]) -> (Vec<SessionMeta>, Vec<BranchFolder>)` in `workers/sessions.rs`: folders = `branch_folders(project)` minus any `same_path` to a tracked project; sessions = the project's own plus each non-gone folder's `list_sessions`, newest first (same order rule as `list_sessions`).
  - `session_rows(sessions, live, query, project_branch, found, folders: &[BranchFolder]) -> Rows`; `Row` gains `pub folder_branch: Option<String>`: the folder's label when the session's `cwd` is a branch folder.
  - `meta_text(branch, own_folder: bool, when, matches)`: `own_folder` puts `⎇ ` before the branch.

- [ ] **Step 1: Write the failing tests**

```rust
// workers/sessions.rs
#[test] fn a_projects_branch_folder_sessions_are_listed_with_it() {
    // temp app/ with .git/worktrees/fix/{gitdir = "<f>/.git" written with '/', HEAD = "ref: refs/heads/fix-login\n"},
    // f/ with a .git file; write_session(root, app, "s1", "main work"); write_session(root, f, "s2", "branch work")
    // Track([app]) → event has 2 sessions and folders[0].branch == Some("fix-login")
}
#[test] fn a_branch_folder_that_is_its_own_project_is_not_listed_twice() {
    // same layout; Track([app, f]) → app's event has folders == [] and only s1
}
// model.rs
#[test] fn rows_mark_sessions_in_a_branch_folder() {
    // a session whose cwd is the folder → row.folder_branch == Some("fix-login"); the other → None
}
// sidebar.rs
#[test] fn a_branch_folder_row_shows_the_branch_mark() {
    assert_eq!(meta_text(Some("fix-login"), true, "today 11:05", 0), "⎇ fix-login · today 11:05");
    assert_eq!(meta_text(Some("main"), false, "today 10:02", 0), "main · today 10:02");
}
```

Run: `cargo test -p blaze sessions:: model:: sidebar::`
Expected: FAIL to compile.

- [ ] **Step 2: Implement** the Interfaces above. `sent` compares the folders and `can_branch` too, so a new folder is sent even when sessions didn't change. The app stores both on `ProjectSessions`; the sidebar passes `folders` to `session_rows` and `row.folder_branch.is_some()` to `meta_text` (showing `folder_branch` as the branch for those rows).

- [ ] **Step 3: Run the tests**

Run: `cargo test -p blaze sessions:: model:: sidebar::`
Expected: PASS.

- [ ] **Step 4: Commit** — `Parallel branches batch: branch folders and their sessions in the list`

---

### Task 3: Sessions and terminals run in their own folder

**Files:**
- Modify: `crates/blaze/src/git/worktree.rs` (`folder_of`)
- Modify: `crates/blaze/src/app.rs` (`Live.folder`, `start`, resume/fork, `spawn_shell`, `session_folder`, `shown_folder`, `running_in_folder`)
- Modify: `crates/blaze/src/shells.rs` (`Tab.folder`, `Tab.branch`, `Tabs::add`, `Tabs::count_in`), `crates/blaze/src/ui/shell_panel.rs` (tab name)

**Interfaces:**
- Produces:
  - `pub fn folder_of(project: &Path, folders: &[BranchFolder], started_in: Option<&Path>, recorded: Option<&Path>) -> PathBuf` in `git/worktree.rs`: `started_in` if Some; else the folder whose path `same_path`s `recorded`; else `project`.
  - `Live { …, pub folder: PathBuf }`.
  - `App::start_in(&mut self, ctx, project_id: &str, folder: PathBuf, launch: Launch)`; `start` becomes `start_in` with the project folder. Resume and Fork use `session_folder`.
  - `pub fn session_folder(&self, project_id: &str, session_id: &str) -> PathBuf` (via `folder_of`).
  - `pub fn shown_folder(&self) -> Option<PathBuf>`: the shown session's folder, else the active project's folder.
  - `pub fn running_in_folder(&self, folder: &Path) -> usize`: running Claude sessions plus running terminal tabs whose folder `same_path`s it.
  - `shells::Tab<T> { pub number, pub term, pub folder: PathBuf, pub branch: Option<String> }`; `Tabs::add(&mut self, term: T, folder: PathBuf, branch: Option<String>) -> usize`; `Tabs::count_in(&self, folder: &Path, running: impl Fn(&T) -> bool) -> usize`.
  - Terminal tab name: "Terminal 2" in the project folder, "Terminal 2 ⎇ fix-login" in a branch folder.

- [ ] **Step 1: Write the failing tests**

```rust
// git/worktree.rs
#[test] fn a_session_runs_where_it_started_else_where_it_was_recorded() {
    // started_in Some(x) → x; recorded == folder path → folder path; recorded elsewhere or None → project
}
#[cfg(windows)] #[test] fn a_session_is_matched_to_its_folder_however_the_path_is_spelled() {
    // folder D:\Work\shop-app.worktrees\fix-login; recorded "d:/work/shop-app.worktrees/fix-login/" → the folder
}
// shells.rs
#[test] fn tabs_remember_their_folder_and_branch() {
    // add(term, f, Some("fix-login")) → tabs[0].folder == f, branch == Some("fix-login")
}
// shell_panel.rs
#[test] fn a_terminal_tab_in_a_branch_folder_names_its_branch() {
    // tab_name(2, Some("fix-login")) == "Terminal 2 ⎇ fix-login"; tab_name(2, None) == "Terminal 2"
}
```

Run: `cargo test -p blaze worktree:: shells:: shell_panel::`
Expected: FAIL to compile.

- [ ] **Step 2: Implement.** `start_in` spawns with `cwd = folder` and stores it on `Live`; the error notice names that folder. `spawn_shell` starts in `shown_folder()` and the new tab gets the folder and its branch (None for the project folder). `running_in` (per project) stays as it is.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p blaze worktree:: shells:: shell_panel::`
Expected: PASS.

- [ ] **Step 4: Commit** — `Parallel branches batch: sessions and terminals start in their own folder`

---

### Task 4: The files panel follows the shown session's folder

**Files:**
- Modify: `crates/blaze/src/app.rs` (every `self.files` use: lines around 536, 622, 886–928, 946–985, 1263–1281, 1568–1579, 1759–1811, 1863, `files_for_root`)
- Modify: `crates/blaze/src/ui/files_panel.rs:67`, `crates/blaze/src/ui/session_view.rs` (51, 208), `crates/blaze/src/ui/quick_open.rs` / search as they look up the active project's files

**Interfaces:**
- Produces:
  - `pub fn files_key(project_id: &str, project: &Path, folder: &Path) -> String` (free fn in `app.rs`): `project_id` when `same_path(folder, project)`, else `format!("{project_id}|{}", normalize(folder))`.
  - `pub fn shown_files_key(&self) -> Option<String>` and `fn active_files(&mut self)` now use it.
  - `files_for_root` finds the `ProjectFiles` whose `tree.root` is `root` (no project lookup).
  - `changed_count(project_id)` uses the shown session's folder; the Git tab's "Claude is working here" count is `running_in_folder(panel root)` (Claude sessions only: pass the Claude count, not terminals).
  - Saved open tabs: only keys without `|` are saved to `cfg.ui.open_tabs`, so branch folders' tabs are not kept between runs.

- [ ] **Step 1: Write the failing test**

```rust
#[test] fn files_state_is_kept_per_folder() {
    let p = Path::new("/w/shop-app");
    assert_eq!(files_key("p1", p, p), "p1");
    assert_eq!(files_key("p1", p, Path::new("/w/shop-app/")), "p1");
    let k = files_key("p1", p, Path::new("/w/shop-app.worktrees/fix-login"));
    assert!(k.starts_with("p1|") && k.ends_with("fix-login"));
}
```

Run: `cargo test -p blaze files_state_is_kept_per_folder`
Expected: FAIL to compile.

- [ ] **Step 2: Implement.** `prepare_files` builds its roots as `(key, folder)`: the shown folder, plus each running session's folder; watching works on those folders as today. Every place that took the active project's id to reach `self.files` takes `shown_files_key()` instead; places that need a specific root (events from the files and git workers) use `files_for_root`. Removing a project drops every key that starts with its id.

- [ ] **Step 3: Run the test and the whole suite**

Run: `cargo test -p blaze files_state_is_kept_per_folder` then `cargo test --workspace`
Expected: PASS; no other test changes.

- [ ] **Step 4: Commit** — `Parallel branches batch: the files panel follows the session's folder`

---

### Task 5: The branches worker and "New session on its own branch"

**Files:**
- Create: `crates/blaze/src/workers/branches.rs` (and `pub mod branches;` in `workers/mod.rs`)
- Create: `crates/blaze/src/ui/branch_dialogs.rs` (and `pub mod branch_dialogs;` in `ui/mod.rs`)
- Modify: `crates/blaze/src/app.rs` (worker, `new_branch` state, actions, `modal_open`), `crates/blaze/src/ui/sidebar.rs` (`⎇+` button, project right-click item)

**Interfaces:**
- Consumes: Task 1's `start_point`, `add`, `counts`, `merge`, `remove`; Task 3's `start_in`.
- Produces:
  ```rust
  // workers/branches.rs — one thread, commands in order
  pub enum Cmd {
      Check { project: PathBuf },
      Add { project: PathBuf, branch: String },
      Counts { project: PathBuf, folders: Vec<BranchFolder> },
      Merge { project: PathBuf, branch: String },
      Remove { project: PathBuf, folder: BranchFolder, force: bool },
  }
  pub enum Event {
      Checked { project: PathBuf, result: Result<StartPoint, String> },
      Added { project: PathBuf, result: Result<PathBuf, String> },
      Counted { project: PathBuf, counts: Vec<(PathBuf, Counts)> },
      Merged { project: PathBuf, branch: String, result: Result<(), String> },
      Removed { project: PathBuf, folder: BranchFolder, result: Result<Removed, String> },
  }
  pub struct BranchWorker { pub tx: Sender<Cmd>, pub rx: Receiver<Event> }
  pub fn spawn(ctx: egui::Context) -> BranchWorker;
  pub(crate) fn spawn_with(ctx: egui::Context, env: Vec<(OsString, OsString)>) -> BranchWorker;

  // ui/branch_dialogs.rs
  pub struct NewBranch { pub project: String, pub name: String, pub start: Option<Result<StartPoint, String>>, pub busy: bool, pub error: Option<String> }
  pub fn start_lines(project_name: &str, start: &StartPoint) -> Vec<(String, bool)> // (text, warn)
  pub fn show_new_branch(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>)
  ```
  - New `Action`s: `OpenNewBranch(String /*project id*/)`, `StartBranch { project: String, branch: String }`, `CloseNewBranch`, `NewSessionIn { project: String, folder: PathBuf }`.
  - `App::new_branch: Option<NewBranch>`; `modal_open()` is also true while it is open.

Exact copy:
- Title "New session on its own branch"; labels "Branch name", "Starts from", "Folder"; buttons "Cancel", "Start session" (greyed while the name is invalid, while `start` is not `Ok`, or while busy); the name's error shows under the field.
- `start_lines`: "Starts from main in shop-app, at its last commit (a1b2c3d Add cart page)" (no branch: "Starts from shop-app's current commit (a1b2c3d Add cart page)"); when uncommitted > 0 a warn line "3 uncommitted changes in shop-app stay there; the new branch won't have them." ("1 uncommitted change in shop-app stays there; the new branch won't have it." for one); when `!has_include` the line "Ignored files like .env aren't copied. List the ones you need in .worktreeinclude."
- Folder line: `folder_for` shown with `display_path` (`~` for home), updated as the name changes.
- Sidebar: a `⎇+` button right of `+ New`, hover "New session on its own branch: its own folder and branch (a git worktree), so it can't overwrite another session's files"; greyed with `CantBranch::reason` as the hover when `can_branch` is Err. Project right-click: "New session on its own branch…", same greying.

Flow: `OpenNewBranch` opens the dialog and sends `Check`; `Checked` fills `start`. `StartBranch` sets busy and sends `Add`; `Added(Ok(folder))` closes the dialog, re-sends `Track` to the sessions worker, and calls `start_in(project, folder, Launch::new_session())`; `Added(Err(e))` shows `e` in the dialog and clears busy. `NewSessionIn` calls `start_in` with that folder.

- [ ] **Step 1: Write the failing tests**

```rust
// workers/branches.rs (git_scratch! repo, worker from spawn_with)
#[test] fn the_worker_checks_then_adds_a_branch() {
    // Check → Checked Ok(start.branch == Some("main")); Add "fix-login" → Added Ok(folder) and folder exists
}
#[test] fn the_worker_reports_git_errors() { /* Add an existing branch → Added Err("A branch called …") */ }
// ui/branch_dialogs.rs
#[test] fn the_dialog_says_where_the_branch_starts() {
    let s = StartPoint { branch: Some("main".into()), commit: "a1b2c3d Add cart page".into(), uncommitted: 3, has_include: false };
    let lines = start_lines("shop-app", &s);
    assert_eq!(lines[0], ("Starts from main in shop-app, at its last commit (a1b2c3d Add cart page)".into(), false));
    assert_eq!(lines[1], ("3 uncommitted changes in shop-app stay there; the new branch won't have them.".into(), true));
    assert_eq!(lines[2].0, "Ignored files like .env aren't copied. List the ones you need in .worktreeinclude.");
}
#[test] fn a_clean_project_with_worktreeinclude_gets_one_line() { /* uncommitted 0, has_include true → 1 line */ }
#[test] fn one_uncommitted_change_is_singular() {
    // uncommitted 1 → lines[1].0 == "1 uncommitted change in shop-app stays there; the new branch won't have it."
}
```

Run: `cargo test -p blaze branches:: branch_dialogs::`
Expected: FAIL to compile.

- [ ] **Step 2: Implement** the worker, the dialog (a `Modal` like `ui/server_form.rs`, Esc = Cancel, Enter = Start session when allowed), the actions and the two sidebar entry points.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p blaze branches:: branch_dialogs:: sidebar::`
Expected: PASS.

- [ ] **Step 4: Commit** — `Parallel branches batch: start a session on its own branch`

---

### Task 6: The project screen lists branch folders; reaching it and the branch menus

**Files:**
- Modify: `crates/blaze/src/ui/session_view.rs` (`no_session` section, header `⎇` menu), `crates/blaze/src/ui/sidebar.rs` (project row click, session right-click), `crates/blaze/src/ui/branch_dialogs.rs` (row text), `crates/blaze/src/app.rs` (counts, `ShowProjectScreen`)

**Interfaces:**
- Consumes: Task 2's `ProjectSessions.folders`; Task 5's worker `Counts`/`Counted`, `NewSessionIn`, `OpenNewBranch`.
- Produces:
  - `pub fn folder_line(sessions: usize, counts: Option<&Counts>, target: Option<&str>, gone: bool) -> String` in `branch_dialogs.rs`.
  - `App::branch_counts: HashMap<PathBuf, Counts>` (by folder path), refreshed by sending `Counts` when the project screen shows a project whose `ProjectSessions.stamp` differs from the last one counted.
  - `Action::ShowProjectScreen(String)`: removes the project's `active_session` entry (saved config); running sessions keep running.
  - `Action::AskMerge { project: String, folder: PathBuf }`, `Action::AskRemove { project: String, folder: PathBuf }` (handled in Task 7; this task only pushes them).

Exact copy:
- Section title "Branches with their own folder"; a row: `⎇ fix-login` then `folder_line(...)`; buttons "New session here", "Merge into main…" (target = the project's branch), "Remove…".
- `folder_line`: "2 sessions · 3 commits not in main · 2 uncommitted"; "no sessions · nothing new"; "1 session · 1 commit not in main"; while counts aren't in yet: "2 sessions"; gone: "folder is gone" (then only "Remove…").
- "New session here" greyed when gone. "Merge into main…" only when the branch is Some and `ahead > 0`; greyed with hover "The project folder isn't on a branch." when the project's branch is None. "Remove…" greyed with hover "Stop it first" while `running_in_folder > 0`.
- Under the section, "+ New session on its own branch…" (greyed with the reason like the sidebar button).
- Header: when the shown session's folder is a branch folder, a `⎇ fix-login ▾` menu button with "New session here", "Merge into main…", "Remove folder…" (same greying). The sidebar session right-click menu gets the same three items for rows with `folder_branch`.
- Project row: a click on the row of the project that is already open pushes `ShowProjectScreen(id)`; on any other row, `SelectProject(id)` as today.

- [ ] **Step 1: Write the failing tests**

```rust
// branch_dialogs.rs
#[test] fn a_folder_row_says_what_is_in_it() {
    let c = Counts { ahead: 3, uncommitted: 2, merged: false };
    assert_eq!(folder_line(2, Some(&c), Some("main"), false), "2 sessions · 3 commits not in main · 2 uncommitted");
    assert_eq!(folder_line(0, Some(&Counts { merged: true, ..Default::default() }), Some("main"), false), "no sessions · nothing new");
    assert_eq!(folder_line(1, Some(&Counts { ahead: 1, ..Default::default() }), Some("main"), false), "1 session · 1 commit not in main");
    assert_eq!(folder_line(2, None, Some("main"), false), "2 sessions");
    assert_eq!(folder_line(2, None, Some("main"), true), "folder is gone");
}
// sidebar.rs (testutil::click on the project row)
#[test] fn clicking_the_open_project_shows_its_project_screen() {
    // active row → ShowProjectScreen(id); another row → SelectProject(other)
}
```

Run: `cargo test -p blaze branch_dialogs:: sidebar::`
Expected: FAIL.

- [ ] **Step 2: Implement** the section, the header menu, the right-click items, the counts request and `ShowProjectScreen`.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p blaze branch_dialogs:: sidebar:: session_view::`
Expected: PASS.

- [ ] **Step 4: Commit** — `Parallel branches batch: branch folders on the project screen and in menus`

---

### Task 7: Merge and Remove

**Files:**
- Modify: `crates/blaze/src/ui/branch_dialogs.rs` (texts, `BranchConfirm`), `crates/blaze/src/app.rs` (`AskMerge`, `AskRemove`, worker events, clean-up), `crates/blaze/src/ui/git_tab.rs` (banner text), `crates/blaze/src/shells.rs` (test only)

**Interfaces:**
- Consumes: Task 5 worker `Merge`/`Remove` and their events; Task 6 actions; `ui::confirm::show(ctx, &mut Confirm)` with a `Confirm { ops: vec![], .. }` (only title, text, risky, focus_cancel are used).
- Produces:
  ```rust
  pub enum BranchAsk { Merge, Remove { force: bool } }
  pub struct BranchConfirm { pub project: String, pub folder: BranchFolder, pub ask: BranchAsk, pub confirm: Confirm }
  pub fn merge_text(branch: &str, target: &str, project_name: &str, counts: &Counts, claude_in_project: bool) -> String
  pub fn remove_text(folder: &BranchFolder, shown_path: &str, sessions: usize, counts: &Counts) -> String
  pub fn remove_button(counts: &Counts) -> &'static str
  ```
  `App::branch_confirm: Option<BranchConfirm>`; `modal_open()` is also true while it is open.

Exact copy:
- Merge: title "Merge fix-login into main?"; text lines, joined with blank lines: "Its 3 commits go into main in shop-app (git merge fix-login)." ("Its 1 commit goes …"); when uncommitted > 0: "2 uncommitted changes in fix-login won't be included. Commit them first to include them."; when Claude runs in the project folder: "Claude is working in shop-app's own folder; the merge changes files under it."; button "Merge".
- Remove: title "Remove the fix-login folder?"; "Deletes ~\Work\shop-app.worktrees\fix-login. Its 2 sessions leave Blaze's list (their history stays in Claude's files)." (no sessions: just "Deletes <path>."); then "The branch fix-login is merged, so it is deleted too." when `merged`, else "The branch fix-login keeps its 3 commits. Only the folder goes."; when uncommitted > 0: "2 uncommitted changes will be lost."; then "Ignored files in the folder (like .env) are deleted too."; gone folder: "The folder is already gone. Blaze tidies git's record of it." plus the branch line. Button: `remove_button` → "Remove and lose changes" when uncommitted > 0 (sets `force`), else "Remove". Detached folder: no branch line.
- Results (notice bar): "Merged fix-login into main."; conflict: "The merge stopped with conflicts. Fix them in the project's Git tab, or Abort there." and Blaze shows the project screen (`ShowProjectScreen`) with the right panel open on the Git tab; other git errors: git's message. Removed: "Removed the fix-login folder." plus " The branch was deleted too." / " The branch fix-login keeps its commits." / " The branch fix-login was kept: <git's message>".
- Git tab banner for `Progress::Merge` becomes "A merge stopped with conflicts. Fix the files, stage them, then commit — or Abort to go back." (a pull's conflict is a merge too, so one text covers both).

Order for Remove (Windows can't delete a watched folder): on confirm, un-pick the shown session if it is in that folder, drop that folder's files state and branch counts, run `prepare_files()` so the watch list drops it, then send `Remove`. After `Removed(Ok)`: re-send `Track`, close ended Live entries in that folder.

- [ ] **Step 1: Write the failing tests**

```rust
// branch_dialogs.rs
#[test] fn the_merge_question_warns_about_uncommitted_work_and_claude() {
    let c = Counts { ahead: 3, uncommitted: 2, merged: false };
    let t = merge_text("fix-login", "main", "shop-app", &c, true);
    assert!(t.starts_with("Its 3 commits go into main in shop-app (git merge fix-login)."));
    assert!(t.contains("2 uncommitted changes in fix-login won't be included. Commit them first to include them."));
    assert!(t.contains("Claude is working in shop-app's own folder; the merge changes files under it."));
    assert!(!merge_text("fix-login", "main", "shop-app", &Counts { ahead: 1, ..Default::default() }, false).contains("Claude"));
}
#[test] fn the_remove_question_says_what_goes() {
    // merged, clean, 2 sessions → contains "Its 2 sessions leave Blaze's list", "is merged, so it is deleted too",
    //   no "will be lost"; remove_button == "Remove"
    // unmerged ahead 3, uncommitted 2 → "keeps its 3 commits. Only the folder goes." and "2 uncommitted changes will be lost.";
    //   remove_button == "Remove and lose changes"
    // gone → starts with "The folder is already gone."
}
// shells.rs
#[test] fn tabs_count_the_ones_running_in_a_folder() {
    // tabs in f (running), f (ended), project (running) → count_in(f, running) == 1
}
// git_tab.rs
#[test] fn the_conflict_banner_names_a_merge() { /* banner text for Progress::Merge starts with "A merge stopped" */ }
```

Run: `cargo test -p blaze branch_dialogs:: shells:: git_tab::`
Expected: FAIL.

- [ ] **Step 2: Implement** the texts, the confirm handling (`ui::confirm::show` each frame while `branch_confirm` is Some; true → send the command; false → close), the event handling and clean-up above.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p blaze branch_dialogs:: shells:: git_tab::`
Expected: PASS.

- [ ] **Step 4: Commit** — `Parallel branches batch: merge a branch back and remove its folder`

---

### Task 8: Command palette, README and hints

**Files:**
- Modify: `crates/blaze/src/commands.rs`, `crates/blaze/src/app.rs` (`situation()`), `crates/blaze/src/ui/session_view.rs` (no-session hint line), `README.md`

**Interfaces:**
- Consumes: `ProjectSessions.can_branch`, `Action::OpenNewBranch`.
- Produces: `Situation { …, pub can_branch: bool }` (Code mode, active project not missing, `can_branch.is_ok()`); command id `"session-new-branch"`, label "Session: New on its own branch…", actions `[OpenNewBranch(project id)]`; `takes_keyboard(OpenNewBranch) == true`.

- [ ] **Step 1: Write the failing test**

```rust
#[test] fn a_branch_session_can_start_from_the_palette_only_where_allowed() {
    assert!(has(&Situation { can_branch: true, ..full() }, "Session: New on its own branch…"));
    assert!(!has(&Situation { can_branch: false, ..full() }, "Session: New on its own branch…"));
    assert!(takes_keyboard(&Action::OpenNewBranch("p1".into())));
}
```

(`full()` sets `can_branch: true`.) The existing "nothing ends or deletes" test must still pass: no Merge or Remove entry.

Run: `cargo test -p blaze commands::`
Expected: FAIL.

- [ ] **Step 2: Implement** the entry; set `can_branch` in `situation()`. README: a feature bullet ("Sessions on their own branch: …") and a short "Sessions on their own branch" paragraph (start, files follow the session, merge back, remove; `.worktreeinclude`; where folders go). No-session screen: the small grey line gains "Use ⎇+ to give a session its own branch and folder."

- [ ] **Step 3: Run the tests, then the full checks**

Run: `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (and with `--target x86_64-unknown-linux-gnu`, `--target aarch64-apple-darwin`)
Expected: all pass, clippy clean on 3 targets.

- [ ] **Step 4: Commit** — `Parallel branches batch: palette entry and README`
