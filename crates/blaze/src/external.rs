//! Starting other programs for files: Explorer / Finder / the file manager.

use std::path::Path;
use std::process::Command;

/// Let a program Blaze starts outlive Blaze (see `blaze_term::end_children_with_this_process`).
pub(crate) fn detach(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Like [`detach`], and on Windows without a console window: an editor started through a
/// `.cmd` file (VS Code's `code.cmd`) would otherwise flash one.
pub(crate) fn detach_quietly(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    detach(command);
}

#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Open a folder in Explorer / Finder / the file manager.
pub fn reveal_folder(path: &Path) {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    let mut command = Command::new(program);
    command.arg(path);
    start(command, path);
}

/// The menu item for [`reveal_item`].
pub fn reveal_label() -> &'static str {
    if cfg!(windows) {
        "Reveal in File Explorer"
    } else if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else {
        "Open Containing Folder"
    }
}

/// Explorer's argument to open `path`'s folder with `path` selected. Explorer doesn't read
/// its command line the usual way, so this is passed as is (`raw_arg`), quotes and all.
#[cfg(windows)]
pub fn select_arg(path: &Path) -> String {
    format!("/select,\"{}\"", path.display())
}

/// Show a file or folder in Explorer / Finder, selected. Linux has no standard way to
/// select it: its folder opens.
pub fn reveal_item(path: &Path) {
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("explorer.exe");
        command.raw_arg(select_arg(path));
        command
    };
    #[cfg(target_os = "macos")]
    let command = {
        let mut command = Command::new("open");
        command.arg("-R").arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = {
        let mut command = Command::new("xdg-open");
        command.arg(path.parent().unwrap_or(path));
        command
    };
    start(command, path);
}

/// Start `command` detached, logging a failure (Explorer's exit code means nothing).
fn start(mut command: Command, path: &Path) {
    detach(&mut command);
    if let Err(e) = command.spawn() {
        log::warn!("couldn't show {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn select_arg_quotes_spaces_and_commas() {
        use std::path::Path;
        assert_eq!(
            select_arg(Path::new(r"C:\a b,c\x.txt")),
            r#"/select,"C:\a b,c\x.txt""#
        );
    }

    #[test]
    fn reveal_label_matches_the_os() {
        let expected = if cfg!(windows) {
            "Reveal in File Explorer"
        } else if cfg!(target_os = "macos") {
            "Reveal in Finder"
        } else {
            "Open Containing Folder"
        };
        assert_eq!(reveal_label(), expected);
    }
}
