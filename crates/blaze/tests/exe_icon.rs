//! The built blaze.exe carries the bolt icon (Explorer, the Start menu and the uninstall
//! entry read it from the file).
#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows_sys::Win32::UI::Shell::ExtractIconExW;

/// How many icons the file at `path` holds.
fn icons_in(path: &str) -> u32 {
    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain([0]).collect();
    // Index -1 with no output arrays returns the count.
    unsafe { ExtractIconExW(wide.as_ptr(), -1, null_mut(), null_mut(), 0) }
}

#[test]
fn the_exe_carries_the_blaze_icon() {
    let count = icons_in(env!("CARGO_BIN_EXE_blaze"));
    assert!(count >= 1, "blaze.exe has no icon resource");
}
