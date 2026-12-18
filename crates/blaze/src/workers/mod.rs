//! Background threads. The UI never reads or writes files itself (BLAZE_SPEC.md §7.6):
//! it sends commands here and gets events back.

pub mod config_writer;
pub mod files;
pub mod folder_picker;
pub mod git;
pub mod local_models;
pub mod ports;
pub mod preview;
pub mod sessions;
