# Parallel sessions on separate branches — design (Batch G)

Date: 2026-12-16. Status: draft, waiting for the owner's approval.

## Why

Blaze already lets several Claude sessions run in one project at once, but they all work in
the same folder. When two of them edit at the same time:

- one can overwrite the other's files, or build on a half-written file;
- their changes end up mixed in one `git diff`, so you can't review or undo one without the
  other;
- you can't try two ideas side by side and keep the better one.

This batch gives a session **its own branch in its own folder** (a git worktree: a second
checkout of the same repo that shares its history). Each session then edits only its own
copy. When it's done, you merge its branch back, or throw it away.

Success: start two sessions on two branches, let both work at once, see each one's files and
changes on their own, merge one back into `main`, and remove the other, all without leaving
Blaze and without losing work by accident.

## What you get

1. **Start one.** "New session on its own branch…" (project screen button, the `⎇+` button next
   to `+ New` in the sidebar, the project's right-click menu, and the command palette) opens
   a small dialog:

   ```
   New session on its own branch
     Branch name   [ fix-login                 ]
     Starts from   main in shop-app, at its last commit (a1b2c3d Add cart page)
     Folder        ~\Work\shop-app.worktrees\fix-login
     ! 3 uncommitted changes in shop-app stay there; the new branch won't have them.
     Ignored files like .env aren't copied. List the ones you need in .worktreeinclude.
                                                [Cancel]  [Start session]
   ```

   Blaze makes the branch and folder, then starts Claude in that folder.

2. **See which is which.** In the sidebar, a session in a branch folder shows `⎇` before its
   branch on the grey line (`⎇ fix-login · today 11:05`). Sessions in the project's own folder
   keep today's line (`main · today 10:02`). The session header shows a `⎇ fix-login ▾`
   button whose menu has "New session here", "Merge into main…" and "Remove folder…"; the
   session's right-click menu in the sidebar has the same three.

3. **Files follow the session.** While a branch session is shown, the files panel, Git tab,
   Search tab and Ctrl+P all work on that branch's folder. The FILES header already shows the
   branch, so it reads `⎇ fix-login`. You review and commit that branch's changes in its own
   Git tab, the same way you do today.

4. **The project screen lists the branch folders.** It shows when no session is picked, and
   now also when you click the project's row while it is already the open project (running
   sessions keep running; click a session to go back to it). This is the way to reach a
   branch folder that has no sessions.

   ```
   Branches with their own folder
     ⎇ fix-login    2 sessions · 3 commits not in main · 2 uncommitted
                    [New session here]  [Merge into main…]  [Remove…]
     ⎇ try-redis    no sessions · nothing new
                    [New session here]  [Remove…]
   ```

5. **Merge back.** "Merge into main…" asks first:

   ```
   Merge fix-login into main?
     Its 3 commits go into main in shop-app (git merge fix-login).
     ! 2 uncommitted changes in fix-login won't be included. Commit them first to include them.
     ! Claude is working in shop-app's own folder; the merge changes files under it.
                                                [Cancel]  [Merge]
   ```

   If git stops with conflicts, the project folder's Git tab shows them, with Abort, as it
   does for a pull today.

6. **Remove.** "Remove…" asks first, and says exactly what goes:

   ```
   Remove the fix-login folder?
     Deletes ~\Work\shop-app.worktrees\fix-login. Its 2 sessions leave Blaze's list
     (their history stays in Claude's files).
     The branch fix-login is merged, so it is deleted too.
       — or —  The branch fix-login keeps its 3 commits. Only the folder goes.
     ! 2 uncommitted changes will be lost.
     Ignored files in the folder (like .env) are deleted too.
                                                [Cancel]  [Remove]
   ```

## Approaches

| | How | Trade-off |
|---|---|---|
| **A (chosen)** | Blaze runs `git worktree add` itself, then starts `claude` in the new folder the way it starts any session. | Blaze picks the starting commit (what you're on now), the folder and the name; works with any Claude Code version; sessions still use Blaze's own `--session-id`, resume and fork. Blaze has to write the merge and remove steps. |
| B | Start Claude with its own `claude --worktree <name>` flag. | Less code, but Claude Code starts the branch from GitHub's default branch (not your current branch) unless a user setting says otherwise, puts the folder inside the repo (`.claude/worktrees/`), and asks "keep or remove?" inside the terminal when Claude exits. Blaze can't control any of that without writing Claude's settings, which it must never do. |
| C | No new feature: make the second checkout by hand and add it as another project. | No code, but the two halves show as unrelated projects, and nothing helps you merge or clean up. |

A is the one that fits Blaze: it keeps Blaze's own session handling and its "never touch
`~/.claude`" rule, and it starts from the branch you're looking at.

## My calls

| Question | Call | Why |
|---|---|---|
| Where the folders go | `<parent>\<project folder name>.worktrees\<branch>` next to the project; `/` in a branch name becomes `-`; if that folder exists, add `-2`, `-3`… | Outside the repo, so the project's file tree, search and `git status` never see a second copy. Visible on disk, short paths. |
| Starting point | Always the project folder's current commit (HEAD), even while a branch session is shown | Branches never stack on each other, so "Merge into main" only ever brings in that branch's own commits. Uncommitted changes stay where they are; the dialog says so. |
| Branch name | Typed by you, no default; checked against git's rules as you type; must not exist yet | A name you chose is one you'll recognise later. Reusing an existing branch is left out (see non-goals). |
| Ignored files (`.env`) | Copy the files that git ignores **and** that match a line in the project's `.worktreeinclude` (gitignore syntax) | Same rule Claude Code uses, so one file serves both. Nothing is copied without that file. |
| Which branch folders show | Every worktree `git worktree list` reports for the project's repo, except the project folder itself and except folders that are Blaze projects of their own, so ones made by hand or by `claude --worktree` show too | They're the same thing; Merge and Remove work on them all. A folder that's already its own project stays there only, so its sessions never show under two projects. |
| Where the feature is offered | Only for a project whose folder is the main checkout (`git rev-parse --git-dir` equals `--git-common-dir`) and the top of its repo, with at least one commit | A project that's a subfolder of a repo would need the same subfolder inside the new checkout; a project that is itself a branch folder would list the main checkout as one of its branches. Both are rare and easy to get wrong. Elsewhere the button is greyed with the reason on hover, and the palette leaves it out. |
| Back to the project screen | Clicking the open project's row again shows the project screen (it un-picks the shown session) | Today nothing un-picks a session, so the branch list would be out of reach. |
| What merges into what | The branch merges into whatever branch the project folder is on now, with `git merge --no-edit <branch>` run in the project folder | Plain git, using your own git settings. If the project folder is not on a branch (detached), Merge is greyed with the reason. |
| Uncommitted changes in the branch folder at merge time | Warn in the merge dialog; don't block | Merging commits is still useful; the warning stops the surprise. |
| What Remove deletes | Always the folder. The branch only when every one of its commits is in the project folder's current branch (Blaze checks with `git merge-base --is-ancestor`, then runs `git branch -d`). An unmerged branch is kept with its commits. If `git branch -d` still refuses (for example a pushed branch whose upstream is behind), the branch is kept and Blaze says so. | Blaze never deletes a commit. The dialog can say in advance whether the branch goes. The only work Remove can lose is uncommitted changes (and ignored files) in the folder, and the dialog says so in red first. |
| Remove while something runs there | Greyed while a Claude session or a terminal tab runs in that folder ("Stop it first") | Deleting a folder under a running program fails on Windows and loses work elsewhere. |
| Folder already deleted by hand | The row says "folder is gone"; Remove then runs `git worktree prune` and the branch rule above | Cleans git's own record so the branch can be used again. |
| Terminal panel | A new terminal tab starts in the shown session's folder; its tab name gets `⎇ branch` when that isn't the project folder | Same "follow the session" rule as the files panel. |
| Command palette | Adds "Session: New on its own branch…" only. Merge and Remove are not in the palette. | Palette rule from Batch F: nothing that changes `main` or deletes things can run from a stray Enter. |
| Words in the UI | "its own branch", "branch folder"; hover text adds "(a git worktree)" once | Plain words first; the git word for people who know it. |
| Shortcut | None new | Ctrl+Shift+N stays "new session in the project folder". |

## Goals, non-goals, anti-goals

**Goals**

- Start a Claude session on a new branch in its own folder, from the sidebar, the project
  screen, a right-click or the palette.
- Each session's files panel, Git tab, Search, Ctrl+P and new terminals work on its own folder.
- Merge a branch back into the project folder's branch; conflicts land in the existing Git tab.
- Remove a branch folder safely.
- Branch folders made outside Blaze show up and work the same.

**Non-goals (not in this batch)**

- Opening an existing branch in a new folder (only new branches).
- Rebase, squash, pull requests, or pushing a branch from the project screen (the branch's
  own Git tab can already push).
- Installing dependencies in the new folder (`npm install` etc.). Claude or you do that.
- Projects that are a subfolder of a repo, SSH mode, and non-git projects.
- Keeping removed folders' sessions in the list.
- Hiding branch folders other tools put inside the project (`claude --worktree` uses
  `.claude/worktrees/`). They show in the file tree as they do today unless `.gitignore`
  lists them, as Claude Code's docs suggest.

**Anti-goals (it's a failure even if it works)**

- Losing a commit. Blaze never runs `git branch -D`, `git reset` or a force push, and never
  removes a folder with uncommitted changes without the red warning first.
- Writing to `~/.claude`, `~/.ssh`, or any git config (global or the repo's).
- A branch folder Blaze made showing up inside the project's own file tree or search.
- Mixing up folders: a session, terminal, Git tab or file tab acting on the wrong folder.

## How it works (for the builder)

**Git steps.** All run with the installed `git` on the git worker, like the Git tab:

- list: `git worktree list --porcelain` in the project folder (path, HEAD, branch, `locked`,
  `prunable`);
- counts for the project screen: commits in the branch not in the target
  (`git rev-list --count <target>..<branch>`) and uncommitted files (`git status --porcelain`
  in the branch folder);
- add: `git worktree add -b <branch> <folder> HEAD`, then copy the `.worktreeinclude` files;
- merge: `git merge --no-edit <branch>` in the project folder;
- remove: `git worktree remove [--force] <folder>` (`--force` only after the red warning),
  then `git branch -d <branch>` only when the branch is merged; `git worktree prune` when the
  folder is already gone.

**Sessions.** Claude Code saves a session under the folder it ran in, so the sessions worker
lists each tracked project's own folder **plus** each of its branch folders (from the list
above), and keeps the branch folders with the project's session list. A session belongs to a
branch folder when its recorded folder (`cwd`) is that folder. Running sessions remember the
folder they started in; resume and fork start in the session's folder.

**Files panel.** Today its state is kept per project. It becomes per folder: the shown
session's folder, or the project folder when no session is shown or the session is in the
project folder. File watching covers the shown folder and the folders of running sessions,
as it covers projects today.

**Merge conflicts.** The Git tab's banner today says "The pull stopped with conflicts…". It
becomes "The merge stopped with conflicts…" when the stop came from a merge.

**Checks before starting a branch.** Name valid for git and not an existing branch; the
project folder is the repo's top folder and has a commit; the folder name is free (or gets
`-2`…). git's own error is shown if `worktree add` still fails.

## Left to the builder

- Exact layout and spacing of the dialogs, rows and the `⎇+` button, using the existing
  widgets and both themes.
- How often branch folders are re-listed (the sessions worker already re-lists on a timer)
  and when the counts refresh.
- How the per-folder files state is keyed, and whether branch folders' open tabs are saved
  between runs.
- How the `.worktreeinclude` match is done (the `ignore` crate is already a dependency).
- README: a feature bullet and a short "Sessions on their own branch" paragraph; the
  no-session screen's hint line mentions it.
