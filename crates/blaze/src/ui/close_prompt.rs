//! "Close Blaze?": asked when the window is closed while sessions are running or files
//! have unsaved changes.

use egui::{Align, Button, Color32, Frame, Id, Layout, Modal, RichText, Stroke, Ui, vec2};

use crate::app::{Action, App};
use crate::theme::*;

const WIDTH: f32 = 400.0;

/// Whether to stop a window close and ask first: a close was asked for, Exit wasn't
/// clicked, and something would end with Blaze or files would lose their changes. `unsaved`
/// counts those files; it's only called once a close is asked for.
pub fn hold_close(
    requested: bool,
    allowed: bool,
    running: usize,
    unsaved: impl FnOnce() -> usize,
) -> bool {
    requested && !allowed && (running > 0 || unsaved() > 0)
}

/// After "Save all and exit": close once nothing is saving and nothing is unsaved.
pub fn exit_now(waiting: bool, saving: usize, unsaved: usize) -> bool {
    waiting && saving == 0 && unsaved == 0
}

/// What closing Blaze would end, then the files (names) that have unsaved changes.
pub fn close_text(claude: usize, ssh: usize, unsaved: &[String]) -> String {
    let files = unsaved_text(unsaved);
    if claude + ssh == 0
        && let Some(files) = files
    {
        return files;
    }
    let running = running_text(claude, ssh);
    match files {
        Some(files) => format!("{running}\n\n{files}"),
        None => running,
    }
}

/// "2 files have unsaved changes: main.rs, Cargo.toml." — three names at most.
fn unsaved_text(names: &[String]) -> Option<String> {
    const SHOWN: usize = 3;
    let mut list = names
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > SHOWN {
        list = format!("{list} and {} more", names.len() - SHOWN);
    }
    match names.len() {
        0 => None,
        1 => Some(format!("1 file has unsaved changes: {list}.")),
        n => Some(format!("{n} files have unsaved changes: {list}.")),
    }
}

fn running_text(claude: usize, ssh: usize) -> String {
    let mut parts = Vec::new();
    match claude {
        0 => {}
        1 => parts.push("1 Claude session is running".to_owned()),
        n => parts.push(format!("{n} Claude sessions are running")),
    }
    match ssh {
        0 => {}
        1 => parts.push("1 SSH server is connected".to_owned()),
        n => parts.push(format!("{n} SSH servers are connected")),
    }
    let ending = match claude + ssh {
        0 => return "Nothing is running any more.".to_owned(),
        1 => "Closing Blaze ends it.",
        _ => "Closing Blaze ends them all.",
    };
    format!("{}. {ending}", parts.join(" and "))
}

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    if !app.close_prompt {
        return;
    }
    let unsaved = app.unsaved_names();
    let text = close_text(app.total_running(), app.ssh_connected_count(), &unsaved);
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let focus_keep = std::mem::take(&mut app.focus_keep_working);
    let modal = Modal::new(Id::unique("close-prompt"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.label(
                RichText::new("Close Blaze?")
                    .font(strong_font(18.0))
                    .color(t.text),
            );
            ui.add_space(10.0);
            ui.label(RichText::new(text).color(t.text_muted));
            ui.add_space(18.0);
            buttons(ui, focus_keep, !unsaved.is_empty(), actions);
        });
    // Esc or a click outside keeps Blaze open.
    if modal.should_close() {
        actions.push(Action::KeepWorking);
    }
}

/// "Keep working" has the keyboard, so Enter keeps Blaze open; only a click on Exit closes.
/// With `unsaved` files: Keep working, Save all and exit, Exit without saving.
fn buttons(ui: &mut Ui, focus_keep: bool, unsaved: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let exit = Button::new(
            RichText::new(if unsaved {
                "Exit without saving"
            } else {
                "Exit"
            })
            .font(strong_font(UI_SIZE))
            .color(Color32::WHITE),
        )
        .fill(t.error.gamma_multiply(0.85))
        .corner_radius(RADIUS)
        .min_size(vec2(80.0, 34.0));
        if ui.add(exit).clicked() {
            actions.push(Action::ConfirmExit);
        }
        if unsaved {
            let save = Button::new(
                RichText::new("Save all and exit")
                    .font(strong_font(UI_SIZE))
                    .color(t.on_accent),
            )
            .fill(t.accent)
            .corner_radius(RADIUS)
            .min_size(vec2(80.0, 34.0));
            if ui.add(save).clicked() {
                actions.push(Action::SaveAllAndExit);
            }
        }
        let keep = ui.add(
            Button::new(
                RichText::new("Keep working")
                    .color(t.text)
                    .font(ui_font(UI_SIZE)),
            )
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, t.border_input))
            .corner_radius(RADIUS)
            .min_size(vec2(0.0, 34.0)),
        );
        if focus_keep {
            keep.request_focus();
        }
        if keep.clicked() {
            actions.push(Action::KeepWorking);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw the buttons for two frames, pressing `key` in the second.
    fn press(key: egui::Key) -> Vec<Action> {
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(600.0, 200.0),
            )),
            events,
            ..Default::default()
        };
        let mut first = true;
        for events in [
            vec![],
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        ] {
            ctx.run_ui(input(events), |ui| {
                buttons(ui, std::mem::take(&mut first), false, &mut actions)
            })
            .textures_delta
            .clear();
        }
        actions
    }

    #[test]
    fn enter_keeps_blaze_open() {
        assert!(matches!(press(egui::Key::Enter)[..], [Action::KeepWorking]));
        assert!(matches!(press(egui::Key::Space)[..], [Action::KeepWorking]));
    }

    #[test]
    fn the_close_is_held_only_while_something_runs() {
        assert!(hold_close(true, false, 1, || 0));
        assert!(
            !hold_close(true, false, 0, || 0),
            "nothing running: just close"
        );
        assert!(!hold_close(true, true, 3, || 0), "Exit was clicked");
        assert!(!hold_close(false, false, 3, || 0), "no close asked for");
    }

    #[test]
    fn the_window_waits_for_unsaved_files() {
        assert!(hold_close(true, false, 0, || 1));
        assert!(!hold_close(true, false, 0, || 0));
        assert!(
            !hold_close(true, true, 0, || 2),
            "Exit without saving was clicked"
        );
    }

    #[test]
    fn unsaved_files_are_counted_only_when_a_close_is_asked_for() {
        // It runs every frame: looking through every open file waits for a close.
        let counted = std::cell::Cell::new(0);
        let count = || {
            counted.set(counted.get() + 1);
            1
        };
        hold_close(false, false, 0, count);
        hold_close(true, true, 0, count);
        assert_eq!(counted.get(), 0);
        assert!(hold_close(true, false, 0, count));
        assert_eq!(counted.get(), 1);
    }

    #[test]
    fn close_text_lists_unsaved_files() {
        let names = |n: usize| -> Vec<String> {
            ["main.rs", "Cargo.toml", "c.rs", "d.rs", "e.rs"][..n]
                .iter()
                .map(|s| s.to_string())
                .collect()
        };
        assert_eq!(
            close_text(0, 0, &names(1)),
            "1 file has unsaved changes: main.rs."
        );
        assert_eq!(
            close_text(0, 0, &names(2)),
            "2 files have unsaved changes: main.rs, Cargo.toml."
        );
        assert_eq!(
            close_text(0, 0, &names(5)),
            "5 files have unsaved changes: main.rs, Cargo.toml, c.rs and 2 more."
        );
        assert_eq!(
            close_text(1, 0, &names(2)),
            "1 Claude session is running. Closing Blaze ends it.\n\n2 files have unsaved changes: main.rs, Cargo.toml."
        );
    }

    #[test]
    fn exit_waits_for_saves() {
        assert!(exit_now(true, 0, 0));
        assert!(!exit_now(true, 1, 1), "still saving");
        assert!(!exit_now(true, 0, 1), "a file is still unsaved");
        assert!(!exit_now(false, 0, 0), "not waiting to exit");
    }

    #[test]
    fn unsaved_files_offer_save_all_and_exit() {
        use crate::testutil::{frame_at, ready_ctx, text_center};
        let (ctx, _font) = ready_ctx();
        let mut actions = Vec::new();
        let shapes = frame_at(&ctx, 1.0, vec![], |ui| {
            buttons(ui, false, true, &mut actions);
        });
        for label in ["Keep working", "Save all and exit", "Exit without saving"] {
            assert!(text_center(&shapes, label).is_some(), "{label}");
        }
        assert!(text_center(&shapes, "Exit").is_none());
    }

    #[test]
    fn the_text_says_what_closing_ends() {
        assert_eq!(
            close_text(2, 1, &[]),
            "2 Claude sessions are running and 1 SSH server is connected. Closing Blaze ends them all."
        );
        assert_eq!(
            close_text(1, 0, &[]),
            "1 Claude session is running. Closing Blaze ends it."
        );
        assert_eq!(
            close_text(0, 2, &[]),
            "2 SSH servers are connected. Closing Blaze ends them all."
        );
        assert_eq!(close_text(0, 0, &[]), "Nothing is running any more.");
    }
}
