//! git's command lines for each button and each read. Names and paths can never be read as
//! options: paths go after `--`, branch and remote names are checked, and commit messages go
//! in on stdin.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use super::parse::{BRANCH_FORMAT, LOG_FORMAT};

/// Which half-done operation to abort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abort {
    Merge,
    Rebase,
}

/// One button's worth of repo change. Paths are relative to the repo's top folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Stage(Vec<String>),
    /// `unborn`: the branch has no commit yet, so there's no HEAD to restore from.
    Unstage {
        paths: Vec<String>,
        unborn: bool,
    },
    /// Tracked files go back to their staged version; untracked files are deleted.
    Discard {
        tracked: Vec<String>,
        untracked: Vec<String>,
    },
    Commit(String),
    Fetch,
    Pull,
    /// `new_upstream`: (remote, branch) on a branch's first push.
    Push {
        new_upstream: Option<(String, String)>,
    },
    /// A local branch.
    Switch(String),
    /// A remote branch, e.g. "origin/feature": makes the local branch and follows it.
    Track(String),
    /// A new branch from the current commit.
    Create(String),
    Abort(Abort),
}

impl Op {
    /// Shown while it runs.
    pub fn label(&self) -> &'static str {
        match self {
            Op::Stage(_) => "Staging…",
            Op::Unstage { .. } => "Unstaging…",
            Op::Discard { .. } => "Discarding…",
            Op::Commit(_) => "Committing…",
            Op::Fetch => "Checking the remote…",
            Op::Pull => "Pulling…",
            Op::Push { .. } => "Pushing…",
            Op::Switch(_) | Op::Track(_) | Op::Create(_) => "Switching…",
            Op::Abort(_) => "Aborting…",
        }
    }
}

/// Which diff to show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffOf {
    Unstaged(String),
    /// `old_path` is set for a staged rename, so the diff is against the old name.
    Staged {
        path: String,
        old_path: Option<String>,
    },
    /// A new file git doesn't have: Blaze reads it itself.
    Untracked(String),
    /// A file a merge or rebase stopped on: the file as it is now (with git's markers)
    /// against the last commit. (Plain `git diff` gives a combined diff Blaze can't show.)
    Conflict(String),
    InCommit {
        id: String,
        path: String,
        old_path: Option<String>,
    },
}

impl DiffOf {
    /// The file, from the top of the repo.
    pub fn path(&self) -> &str {
        match self {
            DiffOf::Unstaged(path) | DiffOf::Untracked(path) | DiffOf::Conflict(path) => path,
            DiffOf::Staged { path, .. } | DiffOf::InCommit { path, .. } => path,
        }
    }
}

/// Commits per History page.
pub const LOG_PAGE: usize = 100;

/// Refuses a branch or remote name git could read as an option, or that can't be a name:
/// empty, starting with `-`, or with whitespace or control characters.
pub fn plain_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Type a branch name.".into());
    }
    if name.starts_with('-') {
        return Err(format!("A branch name can't start with '-': {name}"));
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("A branch name can't have spaces: {name}"));
    }
    Ok(())
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

/// `parts`, then `--`, then `paths`.
/// The paths come on stdin ([`op_stdin`]), one after another with a NUL between: hundreds
/// of them would pass Windows' 32,000-character command line, and none is read as an option.
fn paths_from_stdin(parts: &[&str]) -> Vec<String> {
    let mut args = strings(parts);
    args.extend(strings(&["--pathspec-from-file=-", "--pathspec-file-nul"]));
    args
}

/// git's arguments for `op` (for Discard, the tracked part only). Err if a branch or remote
/// name fails [`plain_name`].
pub fn op_args(op: &Op) -> Result<Vec<String>, String> {
    Ok(match op {
        Op::Stage(_) => paths_from_stdin(&["add"]),
        Op::Unstage { unborn: false, .. } => paths_from_stdin(&["restore", "--staged"]),
        Op::Unstage { unborn: true, .. } => paths_from_stdin(&["rm", "--cached", "--quiet"]),
        Op::Discard { .. } => paths_from_stdin(&["restore"]),
        Op::Commit(_) => strings(&["commit", "-F", "-"]),
        Op::Fetch => strings(&["fetch", "--prune", "--quiet"]),
        Op::Pull => strings(&["pull", "--no-edit"]),
        Op::Push { new_upstream: None } => strings(&["push"]),
        Op::Push {
            new_upstream: Some((remote, branch)),
        } => {
            plain_name(remote)?;
            plain_name(branch)?;
            strings(&["push", "-u", remote, branch])
        }
        Op::Switch(name) => {
            plain_name(name)?;
            strings(&["switch", name])
        }
        Op::Track(name) => {
            plain_name(name)?;
            strings(&["switch", "--track", name])
        }
        Op::Create(name) => {
            plain_name(name)?;
            strings(&["switch", "-c", name])
        }
        Op::Abort(Abort::Merge) => strings(&["merge", "--abort"]),
        Op::Abort(Abort::Rebase) => strings(&["rebase", "--abort"]),
    })
}

/// What git reads on stdin for `op`: the paths, or the commit message.
pub fn op_stdin(op: &Op) -> Option<String> {
    match op {
        Op::Stage(paths) | Op::Unstage { paths, .. } | Op::Discard { tracked: paths, .. } => {
            Some(paths.join("\0"))
        }
        Op::Commit(message) => Some(message.clone()),
        _ => None,
    }
}

/// Reads never take git's lock, so they don't trip up git commands Claude runs meanwhile.
fn read(parts: &[&str]) -> Vec<String> {
    let mut args = strings(&["--no-optional-locks"]);
    args.extend(strings(parts));
    args
}

pub fn status_args() -> Vec<String> {
    read(&[
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--untracked-files=all",
    ])
}

/// One page of the current branch's history, newest first.
pub fn log_args(skip: usize) -> Vec<String> {
    let format = format!("--format={LOG_FORMAT}");
    let max = format!("--max-count={LOG_PAGE}");
    let skip = format!("--skip={skip}");
    read(&["log", "-z", &format, &max, &skip, "HEAD", "--"])
}

/// Commits on this branch that its remote branch doesn't have yet.
pub fn unpushed_args() -> Vec<String> {
    strings(&["rev-list", "@{upstream}..HEAD"])
}

/// Run with `LC_ALL=C`, so "ahead" and "behind" come out in English.
pub fn branches_args() -> Vec<String> {
    let format = format!("--format={BRANCH_FORMAT}");
    read(&["for-each-ref", &format, "refs/heads", "refs/remotes"])
}

pub fn remotes_args() -> Vec<String> {
    strings(&["remote"])
}

/// The files a commit changed (against its first parent for a merge).
pub fn commit_files_args(id: &str) -> Vec<String> {
    read(&[
        "show",
        "--diff-merges=first-parent",
        "--name-status",
        "-z",
        "-M",
        "--format=",
        id,
    ])
}

/// None for an untracked file: Blaze reads the file itself.
pub fn diff_args(of: &DiffOf) -> Option<Vec<String>> {
    let base = ["diff", "--no-color", "--no-ext-diff", "-M"];
    Some(match of {
        DiffOf::Unstaged(path) => {
            let mut args = read(&base);
            args.extend(strings(&["--", path]));
            args
        }
        DiffOf::Conflict(path) => {
            let mut args = read(&base);
            args.extend(strings(&["HEAD", "--", path]));
            args
        }
        DiffOf::Staged { path, old_path } => {
            let mut args = read(&base);
            args.extend(strings(&["--cached", "--"]));
            args.extend(old_path.iter().cloned());
            args.push(path.clone());
            args
        }
        DiffOf::Untracked(_) => return None,
        DiffOf::InCommit { id, path, old_path } => {
            let mut args = read(&[
                "show",
                "--no-color",
                "--no-ext-diff",
                "--diff-merges=first-parent",
                "-M",
                "--format=",
                id,
                "--",
            ]);
            args.extend(old_path.iter().cloned());
            args.push(path.clone());
            args
        }
    })
}

/// The repo's top folder, its git folder, and the git folder it shares with other worktrees
/// (the same folder outside a worktree), each on a line.
pub fn repo_args() -> Vec<String> {
    strings(&[
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--absolute-git-dir",
        "--git-common-dir",
    ])
}

/// `git` with `args`, run in `top`: no typed logins (fail instead of waiting), no editor, no
/// console window on Windows, and paths are names, never patterns (`a[1].txt` is one file).
/// `extra_env` is added last (tests keep git away from the owner's settings with it).
pub fn git_command(top: &Path, args: &[String], extra_env: &[(OsString, OsString)]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(top)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_MERGE_AUTOEDIT", "no")
        .env("GIT_EDITOR", "true")
        .env("GIT_LITERAL_PATHSPECS", "1");
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn paths_go_on_stdin_never_the_command_line() {
        fn with(parts: &[&'static str]) -> Vec<&'static str> {
            [parts, &["--pathspec-from-file=-", "--pathspec-file-nul"]].concat()
        }
        let stage = Op::Stage(s(&["-rf", "a b.txt"]));
        assert_eq!(op_args(&stage).unwrap(), s(&with(&["add"])));
        assert_eq!(op_stdin(&stage).as_deref(), Some("-rf\0a b.txt"));
        let unstage = Op::Unstage {
            paths: s(&["a"]),
            unborn: false,
        };
        assert_eq!(
            op_args(&unstage).unwrap(),
            s(&with(&["restore", "--staged"]))
        );
        let unstage_new = Op::Unstage {
            paths: s(&["a"]),
            unborn: true,
        };
        assert_eq!(
            op_args(&unstage_new).unwrap(),
            s(&with(&["rm", "--cached", "--quiet"]))
        );
        let discard = Op::Discard {
            tracked: s(&["a", "c"]),
            untracked: s(&["b"]),
        };
        assert_eq!(op_args(&discard).unwrap(), s(&with(&["restore"])));
        assert_eq!(op_stdin(&discard).as_deref(), Some("a\0c"));
    }

    #[test]
    fn the_commit_message_never_goes_on_the_command_line() {
        let commit = Op::Commit("Fix \"it\" --amend".into());
        assert_eq!(op_args(&commit).unwrap(), s(&["commit", "-F", "-"]));
        assert_eq!(op_stdin(&commit).as_deref(), Some("Fix \"it\" --amend"));
    }

    #[test]
    fn branch_and_remote_names_cant_be_options() {
        for bad in ["", "-D", "--force", "a b", "a\tb", "a\u{7}b"] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
            assert!(op_args(&Op::Switch(bad.into())).is_err());
            assert!(op_args(&Op::Create(bad.into())).is_err());
        }
        assert!(plain_name("feature/login-2").is_ok());
        assert!(
            op_args(&Op::Push {
                new_upstream: Some(("-x".into(), "main".into()))
            })
            .is_err()
        );
        assert_eq!(
            op_args(&Op::Switch("feature".into())).unwrap(),
            s(&["switch", "feature"])
        );
        assert_eq!(
            op_args(&Op::Track("origin/feature".into())).unwrap(),
            s(&["switch", "--track", "origin/feature"])
        );
        assert_eq!(
            op_args(&Op::Create("feature".into())).unwrap(),
            s(&["switch", "-c", "feature"])
        );
    }

    #[test]
    fn remote_commands_and_never_force() {
        assert_eq!(
            op_args(&Op::Fetch).unwrap(),
            s(&["fetch", "--prune", "--quiet"])
        );
        assert_eq!(op_args(&Op::Pull).unwrap(), s(&["pull", "--no-edit"]));
        assert_eq!(
            op_args(&Op::Push { new_upstream: None }).unwrap(),
            s(&["push"])
        );
        assert_eq!(
            op_args(&Op::Push {
                new_upstream: Some(("origin".into(), "feature".into()))
            })
            .unwrap(),
            s(&["push", "-u", "origin", "feature"])
        );
        assert_eq!(
            op_args(&Op::Abort(Abort::Merge)).unwrap(),
            s(&["merge", "--abort"])
        );
        assert_eq!(
            op_args(&Op::Abort(Abort::Rebase)).unwrap(),
            s(&["rebase", "--abort"])
        );
        let all = [
            Op::Stage(s(&["a"])),
            Op::Commit("m".into()),
            Op::Fetch,
            Op::Pull,
            Op::Push { new_upstream: None },
            Op::Switch("x".into()),
            Op::Abort(Abort::Merge),
        ];
        for op in &all {
            let args = op_args(op).unwrap();
            assert!(
                !args
                    .iter()
                    .any(|a| a == "-f" || a.starts_with("--force") || a == "--hard"),
                "{op:?}"
            );
        }
    }

    #[test]
    fn reads_never_take_gits_lock() {
        let diffs = [
            DiffOf::Unstaged("a".into()),
            DiffOf::Staged {
                path: "a".into(),
                old_path: None,
            },
            DiffOf::InCommit {
                id: "abc".into(),
                path: "a".into(),
                old_path: None,
            },
        ];
        let mut reads = vec![
            status_args(),
            log_args(0),
            branches_args(),
            commit_files_args("abc"),
        ];
        reads.extend(diffs.iter().map(|d| diff_args(d).unwrap()));
        for args in reads {
            assert_eq!(args[0], "--no-optional-locks", "{args:?}");
        }
        assert_eq!(
            status_args(),
            s(&[
                "--no-optional-locks",
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all"
            ])
        );
        assert_eq!(
            diff_args(&DiffOf::Staged {
                path: "a b".into(),
                old_path: None,
            })
            .unwrap(),
            s(&[
                "--no-optional-locks",
                "diff",
                "--no-color",
                "--no-ext-diff",
                "-M",
                "--cached",
                "--",
                "a b"
            ])
        );
        assert_eq!(diff_args(&DiffOf::Untracked("n.txt".into())), None);
        let page2 = log_args(100);
        assert!(
            page2.contains(&"--skip=100".to_string())
                && page2.contains(&"--max-count=100".to_string())
        );
        let renamed = diff_args(&DiffOf::InCommit {
            id: "abc".into(),
            path: "new.rs".into(),
            old_path: Some("old.rs".into()),
        })
        .unwrap();
        assert!(renamed.ends_with(&s(&["abc", "--", "old.rs", "new.rs"])));
    }

    #[test]
    fn git_runs_without_prompts_or_editors() {
        let cmd = git_command(Path::new("."), &s(&["status"]), &[]);
        let env: Vec<_> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned())))
            .collect();
        for (k, v) in [
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_MERGE_AUTOEDIT", "no"),
            ("GIT_EDITOR", "true"),
            ("GIT_LITERAL_PATHSPECS", "1"),
        ] {
            assert!(env.contains(&(k.into(), Some(v.into()))), "{k}");
        }
        assert_eq!(cmd.get_program(), "git");
    }
}
