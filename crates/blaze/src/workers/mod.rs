//! Background threads. The UI never reads or writes files itself (BLAZE_SPEC.md §7.6):
//! it sends commands here and gets events back.

pub mod config_writer;
pub mod files;
pub mod folder_picker;
// The files panel starts using it in the next commits.
#[allow(dead_code)]
pub mod preview;
pub mod sessions;
