//! Discover and parse Claude Code sessions stored under `~/.claude/projects`.
//!
//! Read-only: nothing here ever writes to `~/.claude`.
//!
//! ```no_run
//! use blaze_sessions::{SessionIndex, default_projects_dir};
//! let mut index = SessionIndex::new(default_projects_dir().unwrap());
//! for s in index.list_sessions(std::path::Path::new(r"C:\code\my-app")) {
//!     println!("{}  {}", s.id, s.title);
//! }
//! ```

mod index;
pub mod messages;
pub mod paths;
pub mod prices;
mod record;
mod session;
pub mod time;
pub mod usage;

pub use index::{HistoryFolder, SessionIndex, default_projects_dir};
pub use session::{SessionMeta, read_session};
pub use usage::{SessionCount, Usage};
