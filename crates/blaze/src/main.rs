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
