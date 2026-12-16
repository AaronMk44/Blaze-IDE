//! Runs the branch-folder git steps (see `git::worktree`) on a background thread, one after
//! another, so the UI never waits on git.

use std::ffi::OsString;
use std::path::PathBuf;

use crossbeam_channel::{Receiver, Sender};

use crate::git::worktree::{self, BranchFolder, Counts, Removed, StartPoint};

pub enum Cmd {
    /// Where a new branch would start (for the dialog).
    Check {
        project: PathBuf,
    },
    Add {
        project: PathBuf,
        branch: String,
    },
    Counts {
        project: PathBuf,
        folders: Vec<BranchFolder>,
    },
    Merge {
        project: PathBuf,
        branch: String,
    },
    Remove {
        project: PathBuf,
        folder: BranchFolder,
        force: bool,
    },
}

#[derive(Debug)]
pub enum Event {
    Checked {
        project: PathBuf,
        result: Result<StartPoint, String>,
    },
    Added {
        project: PathBuf,
        result: Result<PathBuf, String>,
    },
    Counted {
        counts: Vec<(PathBuf, Counts)>,
    },
    Merged {
        project: PathBuf,
        branch: String,
        result: Result<(), String>,
        /// It stopped with conflicts (the project folder is mid-merge).
        conflict: bool,
    },
    Removed {
        folder: BranchFolder,
        result: Result<Removed, String>,
    },
}

pub struct BranchWorker {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

pub fn spawn(ctx: egui::Context) -> BranchWorker {
    spawn_with(ctx, Vec::new())
}

/// Like [`spawn`], with extra environment for every git it runs (tests use it to keep git
/// away from the owner's settings).
pub(crate) fn spawn_with(ctx: egui::Context, env: Vec<(OsString, OsString)>) -> BranchWorker {
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<Cmd>();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    std::thread::Builder::new()
        .name("blaze-branches".into())
        .spawn(move || {
            for cmd in cmd_rx {
                if event_tx.send(run(cmd, &env)).is_ok() {
                    ctx.request_repaint();
                }
            }
        })
        .expect("start the branches thread");
    BranchWorker {
        tx: cmd_tx,
        rx: event_rx,
    }
}

fn run(cmd: Cmd, env: &[(OsString, OsString)]) -> Event {
    match cmd {
        Cmd::Check { project } => Event::Checked {
            result: worktree::start_point(&project, env),
            project,
        },
        Cmd::Add { project, branch } => Event::Added {
            result: worktree::add(&project, &branch, env),
            project,
        },
        Cmd::Counts { project, folders } => Event::Counted {
            counts: folders
                .iter()
                .map(|f| (f.path.clone(), worktree::counts(&project, f, env)))
                .collect(),
        },
        Cmd::Merge { project, branch } => {
            let result = worktree::merge(&project, &branch, env);
            Event::Merged {
                conflict: result.is_err() && project.join(".git").join("MERGE_HEAD").exists(),
                result,
                project,
                branch,
            }
        }
        Cmd::Remove {
            project,
            folder,
            force,
        } => Event::Removed {
            result: worktree::remove(&project, &folder, force, env),
            folder,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git_scratch;
    use std::time::Duration;

    fn next(w: &BranchWorker) -> Event {
        w.rx.recv_timeout(Duration::from_secs(20))
            .expect("an event in time")
    }

    #[test]
    fn the_worker_checks_then_adds_a_branch() {
        let sc = git_scratch!("branches-add");
        let repo = sc.repo("shop-app");
        sc.commit_file(&repo, "a.txt", "one\n", "Add cart page");
        let w = spawn_with(egui::Context::default(), sc.env.clone());
        w.tx.send(Cmd::Check {
            project: repo.clone(),
        })
        .unwrap();
        match next(&w) {
            Event::Checked { project, result } => {
                assert_eq!(project, repo);
                assert_eq!(result.unwrap().branch.as_deref(), Some("main"));
            }
            other => panic!("{other:?}"),
        }
        w.tx.send(Cmd::Add {
            project: repo.clone(),
            branch: "fix-login".into(),
        })
        .unwrap();
        match next(&w) {
            Event::Added {
                result: Ok(folder), ..
            } => assert!(folder.join("a.txt").exists()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_merge_conflict_is_reported_as_one() {
        let sc = git_scratch!("branches-conflict");
        let repo = sc.repo("shop-app");
        sc.commit_file(&repo, "a.txt", "one\n", "Add cart page");
        let folder = crate::git::worktree::add(&repo, "fix-login", &sc.env).unwrap();
        sc.commit_file(&folder, "a.txt", "two\n", "Fix login");
        sc.commit_file(&repo, "a.txt", "three\n", "Change cart");
        let w = spawn_with(egui::Context::default(), sc.env.clone());
        w.tx.send(Cmd::Merge {
            project: repo.clone(),
            branch: "fix-login".into(),
        })
        .unwrap();
        match next(&w) {
            Event::Merged {
                result: Err(_),
                conflict,
                ..
            } => assert!(conflict),
            other => panic!("{other:?}"),
        }
        sc.git(&repo, &["merge", "--abort"]);
        w.tx.send(Cmd::Merge {
            project: repo,
            branch: "no-such-branch".into(),
        })
        .unwrap();
        match next(&w) {
            Event::Merged {
                result: Err(_),
                conflict,
                ..
            } => assert!(!conflict),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_worker_reports_git_errors() {
        let sc = git_scratch!("branches-err");
        let repo = sc.repo("shop-app");
        sc.commit_file(&repo, "a.txt", "one\n", "Add cart page");
        sc.git(&repo, &["branch", "fix-login"]);
        let w = spawn_with(egui::Context::default(), sc.env.clone());
        w.tx.send(Cmd::Add {
            project: repo,
            branch: "fix-login".into(),
        })
        .unwrap();
        match next(&w) {
            Event::Added { result: Err(e), .. } => {
                assert_eq!(e, "A branch called fix-login already exists.")
            }
            other => panic!("{other:?}"),
        }
    }
}
