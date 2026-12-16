//! The question asked before a risky git command (discard, abort, switch while Claude works).
//! Cancel is the default: Enter, Space, Esc and a click outside all cancel.

use egui::{Align, Button, Color32, Frame, Id, Label, Layout, Modal, RichText, Stroke, Ui, vec2};

use crate::git::state::Confirm;
use crate::theme::*;

const WIDTH: f32 = 400.0;

/// Some(true): the risky button was clicked. Some(false): Cancel, Esc, Enter or Space (Cancel
/// has the keyboard), or a click outside. None: no answer yet.
pub fn show(ctx: &egui::Context, confirm: &mut Confirm) -> Option<bool> {
    show_question(
        ctx,
        &confirm.title,
        &confirm.text,
        &confirm.risky,
        &mut confirm.focus_cancel,
    )
}

/// The same dialog for any question (the Dev servers tab asks before it stops a program).
/// `focus_cancel`: give Cancel the keyboard this frame; it is cleared here.
pub fn show_question(
    ctx: &egui::Context,
    title: &str,
    text: &str,
    risky: &str,
    focus_cancel: &mut bool,
) -> Option<bool> {
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let focus_cancel = std::mem::take(focus_cancel);
    let mut answer = None;
    let modal = Modal::new(Id::unique("git-confirm"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.label(RichText::new(title).font(strong_font(18.0)).color(t.text));
            ui.add_space(10.0);
            ui.add(Label::new(RichText::new(text).color(t.text_muted)).wrap());
            ui.add_space(18.0);
            answer = buttons(ui, focus_cancel, risky);
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(false);
    }
    answer
}

/// Cancel has the keyboard, so Enter and Space cancel; only a click on the risky button goes
/// ahead.
fn buttons(ui: &mut Ui, focus_cancel: bool, risky: &str) -> Option<bool> {
    let t = colors(ui);
    let mut answer = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let go = Button::new(
            RichText::new(risky)
                .font(strong_font(UI_SIZE))
                .color(Color32::WHITE),
        )
        .fill(t.error.gamma_multiply(0.85))
        .corner_radius(RADIUS)
        .min_size(vec2(80.0, 34.0));
        if ui.add(go).clicked() {
            answer = Some(true);
        }
        let cancel = ui.add(
            Button::new(RichText::new("Cancel").color(t.text).font(ui_font(UI_SIZE)))
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, t.border_input))
                .corner_radius(RADIUS)
                .min_size(vec2(80.0, 34.0)),
        );
        if focus_cancel {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
    });
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::command::Op;
    use egui::{Key, Pos2, Rect, vec2};

    fn key(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 300.0))),
            events,
            ..Default::default()
        }
    }

    /// Draw the buttons for two frames (Cancel takes the keyboard in the first), pressing
    /// `pressed` in the second.
    fn press(pressed: Key) -> Option<bool> {
        let ctx = egui::Context::default();
        let mut answer = None;
        let mut first = true;
        for events in [vec![], vec![key(pressed)]] {
            ctx.run_ui(input(events), |ui| {
                if let Some(a) = buttons(ui, std::mem::take(&mut first), "Discard") {
                    answer = Some(a);
                }
            })
            .textures_delta
            .clear();
        }
        answer
    }

    #[test]
    fn enter_and_space_cancel() {
        assert_eq!(press(Key::Enter), Some(false));
        assert_eq!(press(Key::Space), Some(false));
    }

    #[test]
    fn escape_cancels_the_dialog() {
        let ctx = egui::Context::default();
        let mut confirm = Confirm {
            title: "Discard changes".into(),
            text: "Discard changes to login.rs? This can't be undone.".into(),
            risky: "Discard".into(),
            ops: vec![Op::Fetch],
            focus_cancel: true,
        };
        let mut answers = Vec::new();
        for events in [vec![], vec![key(Key::Escape)]] {
            ctx.run_pass(input(events), |ctx| answers.push(show(ctx, &mut confirm)))
                .textures_delta
                .clear();
        }
        assert_eq!(answers, vec![None, Some(false)]);
        assert!(!confirm.focus_cancel, "Cancel takes the keyboard once");
    }
}
