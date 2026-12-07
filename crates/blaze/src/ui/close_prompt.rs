//! "Close Blaze?": asked when the window is closed while sessions are running.

use egui::{Align, Button, Color32, Frame, Id, Layout, Modal, RichText, Stroke, Ui, vec2};

use crate::app::{Action, App};
use crate::theme::*;

const WIDTH: f32 = 400.0;

/// Whether to stop a window close and ask first: a close was asked for, Exit wasn't
/// clicked, and something would end with Blaze.
pub fn hold_close(requested: bool, allowed: bool, running: usize) -> bool {
    requested && !allowed && running > 0
}

/// What closing Blaze would end.
pub fn close_text(claude: usize, ssh: usize) -> String {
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
    let text = close_text(app.total_running(), app.ssh_connected_count());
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
            buttons(ui, focus_keep, actions);
        });
    // Esc or a click outside keeps Blaze open.
    if modal.should_close() {
        actions.push(Action::KeepWorking);
    }
}

/// "Keep working" has the keyboard, so Enter keeps Blaze open; only a click on Exit closes.
fn buttons(ui: &mut Ui, focus_keep: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let exit = Button::new(
            RichText::new("Exit")
                .font(strong_font(UI_SIZE))
                .color(Color32::WHITE),
        )
        .fill(t.error.gamma_multiply(0.85))
        .corner_radius(RADIUS)
        .min_size(vec2(80.0, 34.0));
        if ui.add(exit).clicked() {
            actions.push(Action::ConfirmExit);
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
                buttons(ui, std::mem::take(&mut first), &mut actions)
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
        assert!(hold_close(true, false, 1));
        assert!(!hold_close(true, false, 0), "nothing running: just close");
        assert!(!hold_close(true, true, 3), "Exit was clicked");
        assert!(!hold_close(false, false, 3), "no close asked for");
    }

    #[test]
    fn the_text_says_what_closing_ends() {
        assert_eq!(
            close_text(2, 1),
            "2 Claude sessions are running and 1 SSH server is connected. Closing Blaze ends them all."
        );
        assert_eq!(
            close_text(1, 0),
            "1 Claude session is running. Closing Blaze ends it."
        );
        assert_eq!(
            close_text(0, 2),
            "2 SSH servers are connected. Closing Blaze ends them all."
        );
        assert_eq!(close_text(0, 0), "Nothing is running any more.");
    }
}
