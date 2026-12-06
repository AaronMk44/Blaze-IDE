//! Blaze: a lightweight native workspace for Claude Code.

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod files;
mod launch;
mod logo;
mod memory;
mod model;
// Built up over several commits; the files panel uses all of it at the end.
#[allow(dead_code)]
mod preview;
mod project_info;
mod shortcuts;
mod status;
mod stopper;
mod theme;
mod timefmt;
mod ui;
mod workers;

#[cfg(test)]
mod testutil;

use std::sync::Arc;

fn main() -> eframe::Result {
    // `blaze --preview-helper` decodes files for the previews; it never opens a window.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == preview::helper::HELPER_FLAG)
    {
        std::process::exit(preview::helper::run_helper());
    }
    forget_parent_claude();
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
