//! The Git tab's plain logic: reading git's output, building its command lines and the
//! panel's state. Nothing here runs git or draws; `workers::git` runs it, `ui` draws.

pub mod command;
pub mod parse;
pub mod state;
