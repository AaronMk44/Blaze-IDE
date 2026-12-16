//! Branch folders (git worktrees): second checkouts of a project, each on its own branch,
//! next to the project folder. Listing reads git's own files, so it is cheap enough for every
//! refresh; the steps that change something run the installed git.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use blaze_sessions::paths::same_path;

use crate::git::command::git_command;
use crate::project_info::canonical;

/// Extra environment for every git run (tests keep git away from the owner's settings).
pub type Env = [(OsString, OsString)];

const NO_GIT: &str = "git isn't installed.";
const NO_COMMIT: &str = "This project has no commits yet. Make one first.";

/// One of a project's branch folders, as git records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchFolder {
    pub path: PathBuf,
    /// None when the folder isn't on a branch (detached).
    pub branch: Option<String>,
    /// `git worktree lock` was used on it.
    pub locked: bool,
    /// The folder no longer exists (deleted by hand).
    pub gone: bool,
}

impl BranchFolder {
    pub fn label(&self) -> &str {
        self.branch.as_deref().unwrap_or("(no branch)")
    }
}

/// Every branch folder of the project, from `<project>/.git/worktrees`. Empty when the
/// project isn't a main checkout.
pub fn branch_folders(project: &Path) -> Vec<BranchFolder> {
    let Ok(entries) = fs::read_dir(project.join(".git").join("worktrees")) else {
        return Vec::new();
    };
    let mut folders: Vec<BranchFolder> = entries
        .flatten()
        .filter_map(|entry| {
            let record = entry.path();
            let gitdir = fs::read_to_string(record.join("gitdir")).ok()?;
            let target = PathBuf::from(gitdir.trim());
            // Newer git can write the path relative to the record.
            let target = if target.is_relative() {
                record.join(target)
            } else {
                target
            };
            let folder = target.parent()?.to_path_buf();
            let gone = !folder.is_dir();
            let path = if gone {
                folder
            } else {
                canonical(&folder).unwrap_or(folder)
            };
            let head = fs::read_to_string(record.join("HEAD")).unwrap_or_default();
            let branch = head
                .trim()
                .strip_prefix("ref: refs/heads/")
                .map(str::to_owned);
            Some(BranchFolder {
                path,
                branch,
                locked: record.join("locked").exists(),
                gone,
            })
        })
        .collect();
    folders.sort_by(|a, b| a.label().cmp(b.label()).then_with(|| a.path.cmp(&b.path)));
    folders
}

/// The folder a session works in: where Blaze started it, else its recorded folder when that
/// is one of the branch folders, else the project folder.
pub fn folder_of(
    project: &Path,
    folders: &[BranchFolder],
    started_in: Option<&Path>,
    recorded: Option<&Path>,
) -> PathBuf {
    if let Some(dir) = started_in {
        return dir.to_path_buf();
    }
    recorded
        .and_then(|r| folders.iter().find(|f| same_path(&f.path, r)))
        .map_or_else(|| project.to_path_buf(), |f| f.path.clone())
}

/// Why a project can't have branch folders.
// "CantBranch::NotARepo" reads as a sentence; the shared "Not" is the point.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CantBranch {
    NotARepo,
    NotTop,
    NotMainCheckout,
}

impl CantBranch {
    pub fn reason(self) -> &'static str {
        match self {
            CantBranch::NotARepo => "Needs a Git repo with at least one commit.",
            CantBranch::NotTop => "Only for a project whose folder is the top of its Git repo.",
            CantBranch::NotMainCheckout => {
                "This project is itself a branch folder. Start branches from the main one."
            }
        }
    }
}

/// Branch folders work only from a main checkout's top folder (its `.git` is a folder).
pub fn can_branch(project: &Path) -> Result<(), CantBranch> {
    let dot = project.join(".git");
    if dot.is_dir() {
        Ok(())
    } else if dot.is_file() {
        Err(CantBranch::NotMainCheckout)
    } else if project.ancestors().skip(1).any(|d| d.join(".git").exists()) {
        Err(CantBranch::NotTop)
    } else {
        Err(CantBranch::NotARepo)
    }
}

/// git's rules for a branch name (`git check-ref-format --branch`), in plain words.
pub fn valid_branch_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("Type a branch name.");
    }
    if name.chars().any(char::is_whitespace) {
        return Err("Branch names can't contain spaces.");
    }
    let bad = name == "@"
        || name == "HEAD"
        || name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("@{")
        || name.contains("//")
        || name
            .chars()
            .any(|c| c.is_control() || "~^:?*[\\".contains(c))
        || name
            .split('/')
            .any(|part| part.starts_with('.') || part.ends_with(".lock"));
    if bad {
        Err("That isn't a name git allows.")
    } else {
        Ok(())
    }
}

/// `<parent>/<project folder name>.worktrees/<branch>`, `/` turned into `-`, with `-2`, `-3`…
/// when that folder is taken. None for a project at the top of a drive.
pub fn folder_for(project: &Path, branch: &str) -> Option<PathBuf> {
    let name = project.file_name()?.to_string_lossy().into_owned();
    let base = project.parent()?.join(format!("{name}.worktrees"));
    let slug = branch.replace(['/', '\\'], "-");
    let first = base.join(&slug);
    if !first.exists() {
        return Some(first);
    }
    (2..)
        .map(|n| base.join(format!("{slug}-{n}")))
        .find(|p| !p.exists())
}

/// Where a new branch starts: the project folder's last commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPoint {
    /// The project folder's branch (None when detached).
    pub branch: Option<String>,
    /// Short id and subject: "a1b2c3d Add cart page".
    pub commit: String,
    /// Uncommitted files in the project folder (they stay there).
    pub uncommitted: usize,
    /// The project has a `.worktreeinclude`.
    pub has_include: bool,
}

pub fn start_point(project: &Path, env: &Env) -> Result<StartPoint, String> {
    let commit = match run(project, &["log", "-1", "--format=%h %s"], env) {
        Ok(out) if !out.trim().is_empty() => out.trim().to_owned(),
        Err(e) if e == NO_GIT => return Err(e),
        _ => return Err(NO_COMMIT.into()),
    };
    let branch = run(project, &["branch", "--show-current"], env)
        .ok()
        .map(|o| o.trim().to_owned())
        .filter(|b| !b.is_empty());
    Ok(StartPoint {
        branch,
        commit,
        uncommitted: uncommitted(project, env),
        has_include: project.join(".worktreeinclude").is_file(),
    })
}

/// Makes the branch and its folder from the project folder's HEAD, copies the
/// `.worktreeinclude` files, and returns the folder.
pub fn add(project: &Path, branch: &str, env: &Env) -> Result<PathBuf, String> {
    valid_branch_name(branch).map_err(str::to_owned)?;
    let exists = run(
        project,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
        env,
    );
    if exists.is_ok() {
        return Err(format!("A branch called {branch} already exists."));
    }
    let folder = folder_for(project, branch)
        .ok_or_else(|| "Blaze can't make a folder next to this project.".to_owned())?;
    run(
        project,
        // --no-track: the new branch follows nothing, whatever branch.autoSetupMerge says,
        // so git writes nothing into the repo's config.
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            branch,
            &git_path(&folder),
            "HEAD",
        ],
        env,
    )?;
    copy_included(project, &folder, env);
    Ok(canonical(&folder).unwrap_or(folder))
}

/// Copies what git ignores and `.worktreeinclude` lists (gitignore syntax) into `folder`.
/// Returns how many files or folders were copied; a copy that fails is skipped.
pub fn copy_included(project: &Path, folder: &Path, env: &Env) -> usize {
    let include = project.join(".worktreeinclude");
    if !include.is_file() {
        return 0;
    }
    let mut builder = ignore::gitignore::GitignoreBuilder::new(project);
    if let Some(e) = builder.add(&include) {
        log::info!(".worktreeinclude has a line that can't be read: {e}");
    }
    let Ok(matcher) = builder.build() else {
        return 0;
    };
    let args = [
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
        "-z",
    ];
    let Ok(out) = run(project, &args, env) else {
        return 0;
    };
    out.split('\0')
        .filter(|entry| !entry.is_empty())
        .filter(|entry| {
            let is_dir = entry.ends_with('/');
            let rel = Path::new(entry.trim_end_matches('/'));
            matcher.matched_path_or_any_parents(rel, is_dir).is_ignore()
        })
        .filter(|entry| {
            let rel = Path::new(entry.trim_end_matches('/'));
            copy_all(&project.join(rel), &folder.join(rel)).is_ok()
        })
        .count()
}

/// Copies a file, or a folder and everything in it. Links are skipped.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from, to).map(|_| ())
    }
}

/// What the project screen and the dialogs say about a branch folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Commits in the branch that the project folder's branch doesn't have.
    pub ahead: usize,
    /// Uncommitted files in the branch folder.
    pub uncommitted: usize,
    /// Every commit of the branch is in the project folder's branch.
    pub merged: bool,
    /// The project folder is on no branch (detached), so nothing can merge into it.
    pub project_detached: bool,
}

pub fn counts(project: &Path, folder: &BranchFolder, env: &Env) -> Counts {
    let uncommitted = if folder.gone {
        0
    } else {
        uncommitted(&folder.path, env)
    };
    let Some(branch) = &folder.branch else {
        return Counts {
            uncommitted,
            ..Counts::default()
        };
    };
    let range = format!("HEAD..refs/heads/{branch}");
    let ahead = run(project, &["rev-list", "--count", &range, "--"], env)
        .ok()
        .and_then(|out| out.trim().parse().ok())
        .unwrap_or(0);
    Counts {
        ahead,
        uncommitted,
        merged: is_merged(project, branch, env),
        project_detached: !on_branch(project, env),
    }
}

/// The project folder is on a branch (not a detached HEAD).
fn on_branch(project: &Path, env: &Env) -> bool {
    run(project, &["symbolic-ref", "-q", "HEAD"], env).is_ok()
}

/// Every commit of `branch` is in the project folder's branch. Never true while the
/// project folder is detached: its commit isn't on a branch, so it keeps nothing safe.
fn is_merged(project: &Path, branch: &str, env: &Env) -> bool {
    if !on_branch(project, env) {
        return false;
    }
    let branch = format!("refs/heads/{branch}");
    run(
        project,
        &["merge-base", "--is-ancestor", &branch, "HEAD"],
        env,
    )
    .is_ok()
}

fn uncommitted(folder: &Path, env: &Env) -> usize {
    run(
        folder,
        // New files count whatever status.showUntrackedFiles says: Remove would lose them.
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=normal",
        ],
        env,
    )
    .map(|out| out.lines().filter(|l| !l.is_empty()).count())
    .unwrap_or(0)
}

/// `git merge --no-edit <branch>` in the project folder. Err holds git's message (a conflict
/// says "CONFLICT").
pub fn merge(project: &Path, branch: &str, env: &Env) -> Result<(), String> {
    if !on_branch(project, env) {
        return Err(
            "The project folder isn't on a branch, so there's nothing to merge into.".to_owned(),
        );
    }
    run(project, &["merge", "--no-edit", branch], env).map(|_| ())
}

/// What happened to the branch when its folder was removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Removed {
    /// It was merged, so it was deleted too.
    WithBranch,
    /// It keeps its commits; Some(git's message) when `git branch -d` refused.
    BranchKept(Option<String>),
    /// The folder wasn't on a branch.
    NoBranch,
}

/// Removes the folder (`force` also drops uncommitted changes), then deletes the branch only
/// when every commit of it is in the project folder's branch. Never deletes a commit.
pub fn remove(
    project: &Path,
    folder: &BranchFolder,
    force: bool,
    env: &Env,
) -> Result<Removed, String> {
    if folder.gone {
        run(project, &["worktree", "prune"], env)?;
    } else {
        remove_folder(project, folder, force, env)?;
    }
    let Some(branch) = &folder.branch else {
        return Ok(Removed::NoBranch);
    };
    if !is_merged(project, branch, env) {
        return Ok(Removed::BranchKept(None));
    }
    match run(project, &["branch", "-d", branch], env) {
        Ok(_) => Ok(Removed::WithBranch),
        Err(e) => Ok(Removed::BranchKept(Some(e))),
    }
}

/// `git worktree remove` the folder. On Windows a program (a file watcher closing, a shell)
/// can hold it open a moment: then git may fail to delete it yet drop its record of it,
/// after its own check that nothing would be lost. Blaze then finishes deleting it.
fn remove_folder(
    project: &Path,
    folder: &BranchFolder,
    force: bool,
    env: &Env,
) -> Result<(), String> {
    let path = git_path(&folder.path);
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&path);
    let mut last = match run(project, &args, env) {
        Ok(_) => return Ok(()),
        Err(e) => e,
    };
    if !(cfg!(windows) && held(&last)) {
        return Err(last);
    }
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let listed = (branch_folders(project).iter()).any(|f| same_path(&f.path, &folder.path));
        let result = if listed {
            run(project, &args, env).map(|_| ())
        } else {
            match fs::remove_dir_all(&folder.path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        };
        match result {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
    }
    Err(format!(
        "A program still has {path} open, so it wasn't deleted. Close it, then delete the folder yourself. ({last})"
    ))
}

/// git failed because something else had the folder open.
fn held(message: &str) -> bool {
    [
        "Permission denied",
        "Invalid argument",
        "Directory not empty",
        "used by another",
    ]
    .iter()
    .any(|m| message.contains(m))
}

/// A path as git likes it: no `\\?\` prefix (spelling and case kept).
fn git_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

/// Runs git in `cwd`; Err holds git's message (stderr, then stdout).
fn run(cwd: &Path, args: &[&str], env: &Env) -> Result<String, String> {
    let owned: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let cwd = PathBuf::from(git_path(cwd));
    let mut cmd = git_command(&cwd, &owned, env);
    cmd.stdin(Stdio::null());
    let out = cmd.output().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            NO_GIT.to_owned()
        } else {
            format!("Couldn't start git: {e}")
        }
    })?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let code = out.status.code().unwrap_or(-1);
    let name = args.iter().find(|a| !a.starts_with('-')).unwrap_or(&"");
    log::info!("git {name} exited with {code}");
    let parts: Vec<String> = [&out.stderr, &out.stdout]
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    Err(if parts.is_empty() {
        format!("git exited with code {code}")
    } else {
        parts.join("\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_info::canonical;
    use crate::testutil::{GitScratch, TempDir, git_scratch};
    use std::fs;

    /// A repo with one commit ("Add cart page").
    fn shop(sc: &GitScratch, name: &str) -> PathBuf {
        let repo = sc.repo(name);
        sc.commit_file(&repo, "a.txt", "one\n", "Add cart page");
        repo
    }

    /// The project's only branch folder.
    fn only(repo: &Path) -> BranchFolder {
        let mut list = branch_folders(repo);
        assert_eq!(list.len(), 1, "{list:?}");
        list.remove(0)
    }

    #[test]
    fn a_session_runs_where_it_started_else_where_it_was_recorded() {
        let project = Path::new("/w/shop-app");
        let f = BranchFolder {
            path: PathBuf::from("/w/shop-app.worktrees/fix-login"),
            branch: Some("fix-login".into()),
            locked: false,
            gone: false,
        };
        let folders = [f.clone()];
        let x = Path::new("/elsewhere");
        assert_eq!(folder_of(project, &folders, Some(x), Some(&f.path)), x);
        assert_eq!(folder_of(project, &folders, None, Some(&f.path)), f.path);
        let other = Path::new("/w/other");
        assert_eq!(folder_of(project, &folders, None, Some(other)), project);
        assert_eq!(folder_of(project, &folders, None, None), project);
    }

    #[cfg(windows)]
    #[test]
    fn a_session_is_matched_to_its_folder_however_the_path_is_spelled() {
        let f = BranchFolder {
            path: PathBuf::from(r"D:\Work\shop-app.worktrees\fix-login"),
            branch: Some("fix-login".into()),
            locked: false,
            gone: false,
        };
        let recorded = Path::new("d:/work/shop-app.worktrees/fix-login/");
        let project = Path::new(r"D:\Work\shop-app");
        assert_eq!(
            folder_of(project, std::slice::from_ref(&f), None, Some(recorded)),
            f.path
        );
    }

    #[test]
    fn branch_names_follow_gits_rules() {
        assert_eq!(valid_branch_name(""), Err("Type a branch name."));
        assert_eq!(
            valid_branch_name("fix login"),
            Err("Branch names can't contain spaces.")
        );
        for bad in [
            "a..b", "-x", "x/", "x.lock", "x.", "a@{b", "a//b", "@", "a~b", "a:b", "HEAD", "a/.b",
        ] {
            assert_eq!(
                valid_branch_name(bad),
                Err("That isn't a name git allows."),
                "{bad}"
            );
        }
        for good in ["fix-login", "feature/login", "v2.1"] {
            assert!(valid_branch_name(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn the_folder_sits_next_to_the_project_and_gets_a_free_name() {
        let t = TempDir::new("wt-folder");
        let project = t.path().join("shop-app");
        fs::create_dir_all(&project).unwrap();
        let first = folder_for(&project, "fix-login").unwrap();
        assert_eq!(first, t.path().join("shop-app.worktrees").join("fix-login"));
        fs::create_dir_all(&first).unwrap();
        assert_eq!(
            folder_for(&project, "fix-login").unwrap(),
            t.path().join("shop-app.worktrees").join("fix-login-2")
        );
    }

    #[test]
    fn a_slash_in_the_branch_name_becomes_a_dash_in_the_folder() {
        let t = TempDir::new("wt-slash");
        let project = t.path().join("shop-app");
        assert_eq!(
            folder_for(&project, "feature/login").unwrap(),
            t.path().join("shop-app.worktrees").join("feature-login")
        );
    }

    #[test]
    fn can_branch_only_in_the_main_checkout_top() {
        let sc = git_scratch!("wt-can");
        let repo = shop(&sc, "shop-app");
        assert_eq!(can_branch(&repo), Ok(()));
        let sub = repo.join("web");
        fs::create_dir_all(&sub).unwrap();
        assert_eq!(can_branch(&sub), Err(CantBranch::NotTop));
        let other = sc.dir.path().join("other");
        sc.git(
            &repo,
            &["worktree", "add", "-q", "-b", "x", other.to_str().unwrap()],
        );
        assert_eq!(can_branch(&other), Err(CantBranch::NotMainCheckout));
        let plain = sc.dir.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        assert_eq!(can_branch(&plain), Err(CantBranch::NotARepo));
    }

    #[test]
    fn branch_folders_lists_worktrees_with_their_branches() {
        let sc = git_scratch!("wt-list");
        let repo = shop(&sc, "shop-app");
        assert!(branch_folders(&repo).is_empty());
        let f = sc.dir.path().join("shop-app.worktrees").join("fix-login");
        sc.git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "fix-login",
                f.to_str().unwrap(),
            ],
        );
        assert_eq!(
            branch_folders(&repo),
            vec![BranchFolder {
                path: canonical(&f).unwrap(),
                branch: Some("fix-login".into()),
                locked: false,
                gone: false,
            }]
        );
    }

    #[test]
    fn a_gone_or_locked_folder_is_marked() {
        let sc = git_scratch!("wt-marks");
        let repo = shop(&sc, "shop-app");
        let a = sc.dir.path().join("a");
        let b = sc.dir.path().join("b");
        for (dir, branch) in [(&a, "aa"), (&b, "bb")] {
            sc.git(
                &repo,
                &["worktree", "add", "-q", "-b", branch, dir.to_str().unwrap()],
            );
        }
        sc.git(&repo, &["worktree", "lock", a.to_str().unwrap()]);
        fs::remove_dir_all(&b).unwrap();
        let list = branch_folders(&repo);
        let find = |name: &str| list.iter().find(|f| f.label() == name).unwrap();
        assert!(find("aa").locked && !find("aa").gone);
        assert!(find("bb").gone && !find("bb").locked);
    }

    #[test]
    fn start_point_reports_the_commit_and_uncommitted_changes() {
        let sc = git_scratch!("wt-start");
        let repo = shop(&sc, "shop-app");
        fs::write(repo.join("b.txt"), "x").unwrap();
        fs::write(repo.join("c.txt"), "x").unwrap();
        let s = start_point(&repo, &sc.env).unwrap();
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert!(s.commit.ends_with(" Add cart page"), "{}", s.commit);
        assert_eq!(s.uncommitted, 2);
        assert!(!s.has_include);
    }

    #[test]
    fn start_point_says_when_there_is_no_commit() {
        let sc = git_scratch!("wt-nocommit");
        let repo = sc.repo("shop-app");
        assert_eq!(
            start_point(&repo, &sc.env),
            Err("This project has no commits yet. Make one first.".into())
        );
    }

    #[test]
    fn add_makes_the_branch_and_folder_from_head() {
        let sc = git_scratch!("wt-add");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        let expected = sc.dir.path().join("shop-app.worktrees").join("fix-login");
        assert_eq!(folder, canonical(&expected).unwrap());
        assert_eq!(fs::read_to_string(folder.join("a.txt")).unwrap(), "one\n");
        assert_eq!(
            sc.git(&folder, &["branch", "--show-current"]).trim(),
            "fix-login"
        );
        assert_eq!(sc.git(&repo, &["branch", "--show-current"]).trim(), "main");
    }

    #[test]
    fn add_refuses_an_existing_branch() {
        let sc = git_scratch!("wt-exists");
        let repo = shop(&sc, "shop-app");
        sc.git(&repo, &["branch", "fix-login"]);
        assert_eq!(
            add(&repo, "fix-login", &sc.env),
            Err("A branch called fix-login already exists.".into())
        );
    }

    #[test]
    fn add_copies_ignored_files_listed_in_worktreeinclude() {
        let sc = git_scratch!("wt-include");
        let repo = shop(&sc, "shop-app");
        sc.commit_file(&repo, ".gitignore", ".env\nsecret.txt\n", "Ignore");
        sc.commit_file(&repo, ".worktreeinclude", ".env\n", "Include");
        fs::write(repo.join(".env"), "KEY=1\n").unwrap();
        fs::write(repo.join("secret.txt"), "s").unwrap();
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        assert_eq!(fs::read_to_string(folder.join(".env")).unwrap(), "KEY=1\n");
        assert!(!folder.join("secret.txt").exists());
    }

    #[test]
    fn counts_ahead_uncommitted_and_merged() {
        let sc = git_scratch!("wt-counts");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        assert_eq!(
            counts(&repo, &only(&repo), &sc.env),
            Counts {
                ahead: 0,
                uncommitted: 0,
                merged: true,
                project_detached: false,
            }
        );
        for i in 0..3 {
            sc.commit_file(&folder, &format!("n{i}.txt"), "x", "work");
        }
        fs::write(folder.join("a.txt"), "changed\n").unwrap();
        fs::write(folder.join("new.txt"), "x").unwrap();
        assert_eq!(
            counts(&repo, &only(&repo), &sc.env),
            Counts {
                ahead: 3,
                uncommitted: 2,
                merged: false,
                project_detached: false,
            }
        );
    }

    #[test]
    fn merge_brings_the_commits_in() {
        let sc = git_scratch!("wt-merge");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        sc.commit_file(&folder, "b.txt", "b\n", "Add b");
        merge(&repo, "fix-login", &sc.env).unwrap();
        assert_eq!(fs::read_to_string(repo.join("b.txt")).unwrap(), "b\n");
    }

    #[test]
    fn a_conflicting_merge_stops_with_gits_message() {
        let sc = git_scratch!("wt-conflict");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        sc.commit_file(&folder, "a.txt", "branch\n", "Branch edit");
        sc.commit_file(&repo, "a.txt", "main\n", "Main edit");
        let err = merge(&repo, "fix-login", &sc.env).unwrap_err();
        assert!(err.contains("CONFLICT"), "{err}");
        assert!(repo.join(".git").join("MERGE_HEAD").exists());
    }

    #[test]
    fn remove_deletes_a_merged_branch_with_its_folder() {
        let sc = git_scratch!("wt-rm-merged");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        assert_eq!(
            remove(&repo, &only(&repo), false, &sc.env),
            Ok(Removed::WithBranch)
        );
        assert!(!folder.exists());
        assert!(branch_folders(&repo).is_empty());
        assert!(
            sc.git(&repo, &["branch", "--list", "fix-login"])
                .trim()
                .is_empty()
        );
    }

    #[test]
    fn remove_keeps_an_unmerged_branch() {
        let sc = git_scratch!("wt-rm-kept");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        sc.commit_file(&folder, "b.txt", "b\n", "Add b");
        assert_eq!(
            remove(&repo, &only(&repo), false, &sc.env),
            Ok(Removed::BranchKept(None))
        );
        assert!(!folder.exists());
        assert!(
            sc.git(&repo, &["branch", "--list", "fix-login"])
                .contains("fix-login")
        );
    }

    #[test]
    fn remove_refuses_uncommitted_changes_without_force() {
        let sc = git_scratch!("wt-rm-dirty");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        fs::write(folder.join("a.txt"), "changed\n").unwrap();
        assert!(remove(&repo, &only(&repo), false, &sc.env).is_err());
        assert!(folder.join("a.txt").exists());
        assert_eq!(
            remove(&repo, &only(&repo), true, &sc.env),
            Ok(Removed::WithBranch)
        );
        assert!(!folder.exists());
    }

    #[test]
    fn remove_of_a_gone_folder_prunes() {
        let sc = git_scratch!("wt-rm-gone");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        fs::remove_dir_all(&folder).unwrap();
        let gone = only(&repo);
        assert!(gone.gone);
        assert_eq!(
            remove(&repo, &gone, false, &sc.env),
            Ok(Removed::WithBranch)
        );
        assert!(branch_folders(&repo).is_empty());
    }

    #[test]
    fn steps_work_in_a_folder_with_spaces() {
        let sc = git_scratch!("wt-spaces");
        let repo = shop(&sc, "shop app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        assert!(folder.parent().unwrap().ends_with("shop app.worktrees"));
        sc.commit_file(&folder, "b.txt", "b\n", "Add b");
        assert_eq!(only(&repo).path, folder);
        merge(&repo, "fix-login", &sc.env).unwrap();
        assert!(repo.join("b.txt").exists());
        assert_eq!(
            remove(&repo, &only(&repo), false, &sc.env),
            Ok(Removed::WithBranch)
        );
        assert!(!folder.exists());
    }

    #[test]
    fn a_detached_project_folder_never_merges_or_deletes_the_branch() {
        let sc = git_scratch!("wt-detached");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        sc.commit_file(&folder, "b.txt", "b\n", "Fix login");
        // The project folder sits on the branch's commit, but on no branch.
        sc.git(
            &repo,
            &["checkout", "-q", "--detach", "refs/heads/fix-login"],
        );
        let c = counts(&repo, &only(&repo), &sc.env);
        assert!(c.project_detached && !c.merged, "{c:?}");
        let refused = merge(&repo, "fix-login", &sc.env).unwrap_err();
        assert_eq!(
            refused,
            "The project folder isn't on a branch, so there's nothing to merge into."
        );
        assert_eq!(
            remove(&repo, &only(&repo), false, &sc.env),
            Ok(Removed::BranchKept(None))
        );
        sc.git(
            &repo,
            &["show-ref", "--verify", "--quiet", "refs/heads/fix-login"],
        );
    }

    #[test]
    fn new_files_count_whatever_the_status_setting() {
        let sc = git_scratch!("wt-untracked");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        // The owner's own setting, here in the scratch repo: status hides new files.
        sc.git(&repo, &["config", "status.showUntrackedFiles", "no"]);
        fs::write(folder.join("new.txt"), "new\n").unwrap();
        assert_eq!(counts(&repo, &only(&repo), &sc.env).uncommitted, 1);
    }

    #[test]
    fn a_new_branch_follows_nothing() {
        let sc = git_scratch!("wt-notrack");
        let repo = shop(&sc, "shop-app");
        sc.git(&repo, &["config", "branch.autoSetupMerge", "always"]);
        add(&repo, "fix-login", &sc.env).unwrap();
        let config = fs::read_to_string(repo.join(".git").join("config")).unwrap();
        assert!(!config.contains("fix-login"), "{config}");
    }

    /// Windows: git can drop its record of the folder, then fail to delete the folder
    /// because a program still has it open. Remove finishes once the program lets go.
    #[cfg(windows)]
    #[test]
    fn remove_finishes_once_a_held_folder_is_let_go() {
        let sc = git_scratch!("wt-held");
        let repo = shop(&sc, "shop-app");
        let folder = add(&repo, "fix-login", &sc.env).unwrap();
        // A program whose current folder is the branch folder, for about a second.
        let mut holder = std::process::Command::new("cmd")
            .args(["/c", "ping", "-n", "2", "127.0.0.1"])
            .current_dir(&folder)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let removed = remove(&repo, &only(&repo), false, &sc.env);
        let _ = holder.wait();
        assert_eq!(removed, Ok(Removed::WithBranch));
        assert!(!folder.exists());
        assert!(branch_folders(&repo).is_empty());
    }
}
