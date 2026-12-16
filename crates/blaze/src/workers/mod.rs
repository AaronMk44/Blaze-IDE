//! Background threads. The UI never reads or writes files itself (BLAZE_SPEC.md §7.6):
//! it sends commands here and gets events back.

pub mod branches;
pub mod config_writer;
pub mod files;
pub mod folder_picker;
pub mod git;
pub mod preview;
pub mod search;
pub mod session_search;
pub mod sessions;
pub mod usage;
