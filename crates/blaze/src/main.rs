//! Blaze: a lightweight native workspace for Claude Code.

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod commands;
mod config;
mod editor;
mod external;
mod files;
mod git;
mod launch;
mod logo;
mod memory;
mod message_search;
mod model;
mod notify;
mod preview;
mod project_info;
mod running;
mod shells;
mod shortcuts;
mod ssh;
mod status;
mod stopper;
mod theme;
mod timefmt;
mod ui;
mod usage_text;
mod workers;

#[cfg(test)]
mod testutil;

use std::sync::Arc;

fn main() -> eframe::Result {
    // ssh started blaze.exe to answer a question (SSH mode); it never opens a window.
    // ssh passes only the question, so the mode comes from the environment Blaze gave ssh.
    if std::env::var_os(ssh::askpass::MODE_VAR).is_some_and(|v| v == "1") {
        std::process::exit(ssh::askpass::run());
    }
    // `blaze --preview-helper` decodes files for the previews; it never opens a window.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == preview::helper::HELPER_FLAG)
    {
        std::process::exit(preview::helper::run_helper());
    }
    // Held to the end of `main` so the installer can see Blaze is open. (Not `let _ =`,
    // which would drop it at once.)
    let running_mark = running::mark(running::MUTEX_NAME);
    if running_mark.is_none() {
        log::warn!("couldn't mark Blaze as running; setup won't know to ask you to close it");
    }
    #[cfg(target_os = "macos")]
    use_login_shell_path();
    forget_parent_claude();
    notify::use_app_id();
    // Killing Blaze must not leave `claude` processes behind.
    if let Err(e) = blaze_term::end_children_with_this_process() {
        log::warn!("programs started by Blaze may outlive it: {e}");
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Blaze")
            .with_app_id("blaze")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1000.0, 640.0])
            .with_icon(Arc::new(logo::icon(256))),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Blaze",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}

/// Finder and the Dock start Blaze.app with a bare PATH (`/usr/bin:/bin:/usr/sbin:/sbin`),
/// which has no `claude`, Homebrew or Node. So take the PATH of the user's login shell, the
/// one a terminal window would have. Started from a terminal (not from the app bundle),
/// Blaze already has that PATH and this does nothing. On any failure PATH stays as it was.
#[cfg(target_os = "macos")]
fn use_login_shell_path() {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// Around the PATH in the shell's output; the shell's start-up files may print too.
    const MARK: &str = "__BLAZE_PATH__";
    /// A start-up file that hangs must not keep Blaze from opening.
    const WAIT: Duration = Duration::from_secs(3);

    let in_app_bundle = std::env::current_exe()
        .is_ok_and(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"));
    if !in_app_bundle {
        return;
    }
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let script = format!("printf '{MARK}%s{MARK}' \"$PATH\"");
    // Login and interactive, so both kinds of start-up file run (~/.zprofile, ~/.zshrc).
    let spawned = Command::new(shell)
        .args(["-ilc", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = spawned else {
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        return;
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output);
        let _ = sender.send(output);
    });
    let output = receiver.recv_timeout(WAIT);
    let _ = child.kill();
    let _ = child.wait();
    let Ok(output) = output else {
        log::warn!("the login shell didn't answer in time; PATH stays as macOS set it");
        return;
    };
    let output = String::from_utf8_lossy(&output);
    let mut parts = output.split(MARK);
    let path = match (parts.next(), parts.next(), parts.next()) {
        (Some(_), Some(path), Some(_)) if !path.is_empty() => path,
        _ => return,
    };
    // SAFETY: called at the start of main; the only other thread is the reader above,
    // which is done (or stuck reading a pipe) and never touches the environment.
    unsafe { std::env::set_var("PATH", path) };
}

/// If Blaze was started from a terminal inside Claude Code, these say "you are running
/// inside Claude Code". The sessions Blaze starts are not nested, so don't pass them on.
/// Settings the user set on purpose (other `CLAUDE_CODE_*` variables) are kept.
fn forget_parent_claude() {
    for name in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SSE_PORT",
    ] {
        // SAFETY: called first thing in main, before any other thread exists.
        unsafe { std::env::remove_var(name) };
    }
}
