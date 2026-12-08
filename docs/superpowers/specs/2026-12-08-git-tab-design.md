# Git tab: review, commit, push and branches in Blaze — design

Status: approved by the owner (2026-12-08). Checked by a builder read-through; its one
question (keep the list in sight next to the diff) answered by the owner: list on top, diff
below.

## Why

Blaze is where the owner works with Claude on code. Claude changes files; today, seeing
exactly what changed, committing it and pushing it means leaving Blaze for another tool. The
Git tab brings that into the same window, next to the files: see what changed (as diffs),
stage, commit, push, pull, and move between branches. (Claude's reading of why; the owner
asked for the features, not in these words.)

## What the owner gets

- **The git icon** (owner's choice: in the FILES header). On the right of the FILES header,
  after "N changed by Claude": a small branch icon (painted with lines, like the Code | SSH
  icons) and the current branch name, e.g. `⎇ main`. It is there in Code mode whenever the
  project is in a git repo, even with no changes.
  - Clicking it opens the Git tab, or brings it to the front.
  - Clicking "N changed by Claude" does the same (owner's request).
  - Not in a git repo: the icon shows with no branch name; the Git tab explains (below).
  - Detached HEAD: the label shows the short commit, e.g. `⎇ a1b2c3d`.
- **The Git tab** (owner's request: a tab named "Git" in the code-tabs area, where file
  previews show). One Git tab per project, next to the file tabs. Close it like a file tab.
  Blaze remembers it was open, like file tabs (Claude's call).
  - **Top bar:** the branch name, then `Pull`, `Push` and `Sync` buttons. Sync shows how far
    the branch is behind and ahead of its remote branch, e.g. `Sync ↓2 ↑1`.
  - **Three views** under the top bar: `Changes (N)` · `History` · `Branches`. It opens on
    Changes.
  - **A message line** under the top bar for what git said when something failed
    (e.g. a rejected push), in red, with × to dismiss. While a command runs, the line says
    what it's doing ("Pushing…") and the buttons that would clash are greyed out.
- **Changes view.**
  - Two lists, as in VS Code: STAGED (what the next commit takes) and CHANGES (everything
    else git sees: modified, new, deleted, renamed, and files with conflicts). Each row: a
    letter for the kind of change (M, A, D, R, U for new untracked, ! for a conflict) and
    the path, relative to the repo's top folder.
  - `+` on a row stages that file; `−` on a staged row unstages it. `+ all` and `− all` on
    the list headings. Whole files only, no line-by-line staging (Claude's call, owner
    agreed).
  - **Discard** (owner's choice: yes, with a confirm). On each CHANGES row and as
    `Discard all` on the CHANGES heading. It puts the file back to its staged version (or
    the last commit if nothing is staged); a new untracked file is deleted. Staged changes
    are never discarded (unstage first). Every discard asks first, e.g. "Discard changes to
    login.rs? This can't be undone." / "Delete notes.md? Git doesn't have it, so this can't
    be undone." / "Discard all 4 changes? This can't be undone." The dialog's default
    button is Cancel; Enter and Esc cancel (like "Close Blaze?").
  - **Clicking a row** shows that file's diff in the Diff tab (below). Right-click a row:
    Open file (the normal code tab), Stage/Unstage, Discard, Copy path.
  - **Commit box** under the lists: a message box (several lines allowed) and a
    `Commit N files` button. Ctrl+Enter in the box commits. The button is greyed out with
    nothing staged or an empty message. Blaze never writes the message (owner agreed).
  - **Signed commits.** If git is set to sign commits (gpg or SSH signing), Blaze's
    commits are signed the same way. When signing needs a passphrase, the signing
    program's own window asks for it; the message line says "Committing…" until it's done. A failed
    signing shows git's message, and the message box keeps its text.
  - Empty: "No changes. Everything is committed."
- **History view.** The current branch's commits, newest first, 100 at a time with
  `Load more` at the bottom. Each row: the first line of the message, then the short hash,
  author and how long ago. Commits not pushed yet get a small `↑`.
  - Clicking a commit opens it in place: the full message and the list of files it changed
    (letter + path). Clicking a file shows that file's change in that commit in the Diff
    tab (owner's choice: diffs for past commits too).
  - Right-click a commit: Copy hash.
- **Branches view.**
  - LOCAL: every local branch, the current one marked with a dot, each with `↓n ↑n` against
    its remote branch when it has one. REMOTE: the remote branches, by remote (e.g.
    `origin/main`), without `origin/HEAD`.
  - **Switch** (owner's choice): clicking a local branch switches to it. Clicking a remote
    branch with no local branch of the same name makes that local branch, set to follow the
    remote one, and switches to it.
  - **New branch** (owner's choice): `+ New branch` asks for a name and makes it from the
    current commit, then switches to it.
  - **Warning while Claude works** (owner's choice): if a Claude session is running in this
    project, switching or making a branch first asks "Claude is working in this project.
    Switching branches changes its files. Switch anyway?" (default: Cancel).
  - Uncommitted changes go along with the switch when git allows it. When git refuses
    (they'd be overwritten), the message line shows git's reason and nothing changes.
- **The Diff tab** (Claude's call, owner agreed: one reused tab). One tab named
  `Diff: <file name>`. Each click on a file shows that file's diff in it, replacing the last
  one, so clicking through 20 files doesn't open 20 tabs. Close it like any tab.
  - **List on top, diff below** (owner's choice, so the list never goes out of sight). The
    first click on a file splits the code-tabs area: the tabs that were there (Git and any
    file tabs) stay on top, and the Diff tab opens in a new part below, with a line between
    them that can be dragged. It starts at about 40% top, 60% bottom (Claude's call).
    Later clicks reuse the Diff tab where it is; if the owner dragged it somewhere else,
    it stays there. Closing it removes the bottom part; the next click splits again.
  - **↑ and ↓** move through the list that was clicked last (Changes, or an opened
    commit's files) and show each file's diff below, while that list has the keyboard
    (clicking a row gives it the keyboard; clicking the terminal takes it back).
  - The split isn't saved: after a restart the Diff tab is gone and the next click splits
    again (Claude's call).
  - One column (Claude's call, owner agreed: the right panel is too narrow for side by
    side): removed lines on a faint red background with `−`, added lines on a faint green
    background with `+`, unchanged lines plain. Two line-number columns (old, new). Each
    part of the file that changed starts with a faint separator line.
  - A heading line says what is shown: "Unstaged changes", "Staged changes", "New file", or
    "In a1b2c3d · Fix the login redirect". A renamed file shows "old → new".
  - Binary files: "Binary file changed". Very long diffs stop after 20,000 lines with a note
    (Claude's call).
  - Text is selectable, like the code view. No syntax colors in diffs (Claude's call).
- **Pull, Push, Sync.**
  - **Pull** runs `git pull` with the owner's own git settings (merge or rebase, whatever
    they set). A merge it makes uses git's default message; no editor ever opens.
  - **Push** pushes the current branch. A branch that has never been pushed is pushed to
    the repo's remote (`origin`, or the only remote if there's just one) and set to follow
    it, so the next Push and Pull just work (owner agreed).
  - **Sync** = Pull, then Push (owner agreed), stopping if the pull fails.
  - Never a force push.
  - **Checking the remote:** Blaze fetches when the Git tab opens and before Pull and Sync,
    not on a timer (Claude's call, owner agreed). If the fetch fails (offline, login
    needed), the counts stay as they were and the message line says the remote couldn't be
    reached; nothing else stops working.
  - **Logins:** git uses whatever login the owner already has (Git Credential Manager, SSH
    keys). If git needs a login it can't get without a terminal, the command fails with
    git's message instead of hanging. Git Credential Manager may open its own login window;
    Blaze waits for it.
  - **No time limits** on git commands (Claude's call): a login or signing window may be
    waiting for the owner. The message line says what's running until git finishes.
- **Conflicts and half-done pulls.** If a pull stops with conflicts, the files show with
  `!` in CHANGES, and a banner says "The pull stopped with conflicts. Fix the files, stage
  them, then commit — or Abort to go back." (Claude's call.)
  - During a merge, staging and Commit work as usual and finish the merge.
  - During a rebase (owner's git set to rebase on pull), Commit, Pull, Push, Sync and
    switching are greyed out; the owner finishes the rebase outside Blaze or asks Claude,
    or clicks Abort.
  - Abort asks first ("Abort the pull? Your files go back to how they were before it.";
    default Cancel), then runs `git merge --abort` or `git rebase --abort`.
- **When it can't work.**
  - Project not in a git repo: the Git tab says "This project isn't in a git repository."
    No `git init` button (non-goal).
  - git not installed: "Blaze needs git for this. Install it from git-scm.com, then reopen
    this tab."
  - Repo with no remote: Pull, Push and Sync are greyed out, with the tooltip "This repo has
    no remote."
- **Live.** The Git tab and the branch name stay current without a refresh button: Blaze
  reads git's state again after each of its own git commands, when files in the project
  change, and when git's own files change (so a commit, pull or branch switch Claude makes
  in its terminal shows up within about a second).
- **SSH mode** is unchanged: the right panel shows snippets there, and the Git tab is a
  Code-mode thing.

```
┌ FILES        3 changed by Claude   ⎇ main ┐   ← click either to open the Git tab
│ (file tree)                                │
├────────────────────────────────────────────┤
│ [ Git ] [ main.rs ]                        │
│ ⎇ main        [Pull]  [Push]  [Sync ↓2 ↑1] │
│ Changes (4)  ·  History  ·  Branches       │
│ STAGED (1)                        [− all]  │
│ ▶ M src/login.rs                       −   │
│ CHANGES (3)              [Discard all] [+ all]
│   M src/main.rs                        +   │
│   U docs/notes.md                      +   │
│   D old.txt                            +   │
│ ┌ Commit message ────────────────────────┐ │
│ │ Fix the login redirect                 │ │
│ └────────────────────────────────────────┘ │
│                          [Commit 1 file]   │
├──────────── drag to resize ────────────────┤
│ [ Diff: login.rs ]                         │
│ Staged changes                             │
│  12  12   fn login() {                     │
│  13     − let url = "/home";               │
│      13 + let url = next_url();            │
└────────────────────────────────────────────┘
```

## Goals, non-goals, anti-goals

- **Goals:** see what changed in a project as diffs, before and after committing; stage,
  commit, pull, push and sync without leaving Blaze; see, switch and make branches; throw
  away a bad change on purpose.
- **Non-goals:**
  - Staging or discarding part of a file (lines or hunks).
  - Deleting, renaming, merging or rebasing branches; stash; tags; amending a commit;
    cherry-pick; reset; blame.
  - Resolving conflicts inside Blaze (the owner edits the files or asks Claude).
  - `git init`, clone, adding or editing remotes.
  - Writing commit messages for the owner.
  - Side-by-side diffs; syntax colors in diffs.
  - A graph of branches in History.
  - Fetching on a timer.
- **Anti-goals** (failures even if it "works"):
  - Losing work without a confirm: no discard, abort or delete without asking first, and
    never `reset --hard`, `clean`, `checkout -f` or a force push.
  - A branch name, file path or commit message turning into a git option (a branch named
    `-D` or a file named `--force` must be refused or passed safely, never run as an
    option).
  - Blaze handling, storing or logging a password or token; Blaze writing to `~/.ssh`,
    `~/.claude` or the owner's git settings.
  - A git command freezing Blaze's window, or an editor or console window popping up.
  - Blaze's background reads getting in the way of git commands Claude runs at the same
    time (lock errors in Claude's terminal).
  - Typing in the commit box or the branch-name box going to the terminal instead.

## Approaches considered

- **How Blaze talks to git** (owner's choice):
  1. **Chosen: run the owner's installed `git` program** in the background and read its
     output. Push and pull use the login the owner already has (Git Credential Manager,
     SSH keys), so Blaze never handles a password, and everything behaves exactly as git
     in a terminal would. VS Code works this way. Needs git installed (the tab says so if
     it isn't).
  2. **A git library inside Blaze** (libgit2 or gitoxide). No git program needed, but push
     and pull would need their own login handling and couldn't use the owner's saved
     GitHub login, and the macOS and Linux builds get harder. Not chosen.
  3. **A library for reading, git for push and pull.** Two ways of doing git to keep in
     step, for little gain. Not chosen.
- **Diffs** (owner's choice): diffs for uncommitted files and for past commits, over diffs
  for uncommitted files only, or no diffs.
- **Branches** (owner's choice): see, switch and create, over see only.
- **Icon place** (owner's choice): the FILES header, over the session header or the project
  row.
- **Discard** (owner's choice): included, with a confirm, over no discard.

## How it's built

- **A git worker** (a new background worker, like the files and preview workers; the UI
  never runs git itself). It takes commands and sends results back as events.
  - Runs `git` from PATH, with the repo's top folder as the working folder.
  - Every command: no console window (Windows), `GIT_TERMINAL_PROMPT=0` (fail instead of
    waiting for a typed login), an editor that does nothing (`GIT_EDITOR` set so no editor
    can open), and output read as UTF-8.
  - Background reads (status, log, branches, diffs) use `--no-optional-locks` so they
    don't take git's lock while Claude runs git in its terminal.
  - Output read from git's machine-readable forms, not its human text: `status
    --porcelain=v2 -z --branch`, `log` with a format using NUL separators,
    `for-each-ref`, `diff` / `show` in unified form.
  - Paths always go after `--`. Branch names are checked with
    `git check-ref-format --branch` and a name starting with `-` is refused before any
    command runs. Commit messages go in on stdin (`git commit -F -`), never on the command
    line.
  - One command that changes the repo at a time per repo; reads can wait behind it.
  - Blaze's log gets the git command's name and exit code, not git's output (it can hold
    remote addresses with tokens).
- **Which repo.** The project folder's repo, found with git itself
  (`rev-parse --show-toplevel` and `--git-dir`), so worktrees and submodules work. A
  project inside a bigger repo shows the whole repo's changes (that's what a commit takes),
  with paths from the repo's top folder.
- **Staying live.** The files watcher today drops everything under `.git`. It passes on a
  separate "git changed" event when git's own state files change (HEAD, index, refs,
  MERGE_HEAD, rebase folders), so the git worker reads status again. Work-tree changes the
  watcher already reports also trigger a re-read. Re-reads are bunched (about 300 ms) so a
  burst of changes costs one `git status`.
- **Commands per action** (the shape, not every flag):
  - stage: `git add -- <paths>`; unstage: `git restore --staged -- <paths>`.
  - discard (tracked): `git restore -- <paths>`; discard (untracked): delete the file.
  - commit: `git commit -F -`.
  - fetch: `git fetch --prune` (quiet); pull: `git pull --no-edit`; push: `git push`, or
    `git push -u <remote> <branch>` the first time.
  - switch: `git switch <branch>`; remote branch: `git switch --track <remote>/<branch>`;
    new: `git switch -c <name>`.
  - abort: `git merge --abort` / `git rebase --abort`.
- **Tabs.** The code-tabs area holds file tabs today. It becomes able to hold three kinds:
  a file, the Git tab, and the Diff tab. Saved open tabs keep loading as before; the Git
  tab is saved as one more flag (Claude's call); the Diff tab isn't saved. The
  list-on-top, diff-below split uses the tab area's own split (egui_dock splits a part
  of the area in two), so the dragged line and tab dragging work as they already do.
- **Dialogs.** The discard, abort and switch-while-Claude-works confirms are modals like
  "Close Blaze?": the safe button has the keyboard, the risky one needs a click.
- **README.** A short "Git tab" section: what it does, that it uses your installed git and
  login, that Discard can't be undone.

## Checks

- Tests:
  - Reading git's output: status (modified, new, deleted, renamed, untracked, conflicted,
    staged and unstaged at once, ahead/behind, no upstream, detached HEAD), log (messages
    with several lines and odd characters), branches, and diffs (line numbers, added and
    removed lines, several changed parts, renames, binary, new file).
  - The command line for each action: paths after `--`; a branch named `-x` refused; the
    commit message on stdin only; first push sets the remote branch; never `--force`.
  - Against real temporary repos made with git in the test (skipped with a note if git
    isn't installed): stage, unstage, commit, discard (tracked and untracked), make and
    switch branches, a refused switch, and pull, push and sync against a second local repo
    acting as the remote (no network). A pull with a conflict shows `!` files and Abort
    puts things back.
  - The watcher passes on "git changed" for `.git/HEAD` and `.git/index` but still hides
    `.git` from the file tree and the "changed by Claude" count.
  - The confirms: Enter and Esc cancel; only a click on the risky button acts.
  - The Git tab and Diff tab sit in the code tabs; saved tabs from older versions still
    load.
  - The first diff click splits the tab area with the Diff tab below; later clicks reuse
    it and don't split again; closing it removes the bottom part; ↑/↓ move through the
    list and change the diff.
- The owner checks by hand: push and pull against GitHub with their login; a signed
  commit (gpg's passphrase window); switching branches with a Claude session running (the
  warning); discarding a file; reading diffs with the list above; a commit Claude makes in
  its terminal showing up in History.

## Left to the builder

- The exact look of the icon, the top bar, the rows, the Diff tab colors and separators
  (following Blaze's style and both themes).
- How long-running commands show progress beyond the message line text.
- Relative-date wording in History ("2h", "3 days ago").
- Whether stage/unstage of a single file waits for the next status or updates the lists
  at once.
