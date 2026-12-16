//! The Git tab's plain logic: reading git's output, building its command lines and the
//! panel's state. Nothing here draws, and only `worktree` runs git (the branch-folder steps,
//! called from `workers::branches`); `workers::git` runs the Git tab's commands.

pub mod command;
pub mod parse;
pub mod state;
pub mod worktree;
