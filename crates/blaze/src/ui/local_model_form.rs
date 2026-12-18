//! The Local model dialog: the model server's address and the model to use on it.

use egui::{
    Align, Button, Frame, Id, Key, Label, Layout, Modal, RichText, ScrollArea, Stroke, Ui, vec2,
};

use crate::app::{Action, App};
use crate::engine::{DEFAULT_URL, LocalModelForm, SANDBOX};
use crate::local_words::short_count;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 440.0;
const FIND_WIDTH: f32 = 110.0;
/// The list of models scrolls past this height.
const LIST_HEIGHT: f32 = 132.0;
const CONTEXT_WIDTH: f32 = 150.0;

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(form) = app.local_form.as_mut() else {
        return;
    };
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let modal = Modal::new(Id::unique("local-model-form"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Local model")
                        .font(strong_font(18.0))
                        .color(t.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        actions.push(Action::CloseLocalModel);
                    }
                });
            });
            ui.add_space(8.0);
            ui.add(
                Label::new(
                    RichText::new(
                        "Sessions can run on a model on your own computer (with Ollama) instead of Claude. \
                         With one set up, Blaze asks where to run every session you start, resume or fork.",
                    )
                    .color(t.text_muted),
                )
                .wrap(),
            );
            ui.add_space(16.0);
            fields(ui, form, actions);
            if let Some(error) = &form.error {
                ui.add_space(10.0);
                ui.add(Label::new(RichText::new(error).color(t.error)).wrap());
            }
            ui.add_space(16.0);
            footer(ui, form.saved, actions);
        });
    if modal.should_close() {
        actions.push(Action::CloseLocalModel);
    }
}

fn field_label(ui: &mut Ui, text: &str) {
    let t = colors(ui);
    ui.label(
        RichText::new(text)
            .font(strong_font(12.5))
            .color(t.text_secondary),
    );
    ui.add_space(2.0);
}

fn fields(ui: &mut Ui, form: &mut LocalModelForm, actions: &mut Vec<Action>) {
    let t = colors(ui);
    field_label(ui, "Server address");
    let address = text_field(ui, &mut form.url, mono_font(MONO_SIZE), WIDTH, DEFAULT_URL);
    if address.changed() {
        // The list was another address's.
        form.found = None;
        form.asking = None;
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Ollama's address. Leave it as it is when Ollama runs on this computer.")
            .size(SMALL_SIZE)
            .color(t.text_faint),
    );
    ui.add_space(12.0);

    field_label(ui, "Model");
    let gap = ui.spacing().item_spacing.x;
    let model_width = WIDTH - FIND_WIDTH - gap;
    ui.horizontal(|ui| {
        let model = text_field(
            ui,
            &mut form.model,
            mono_font(MONO_SIZE),
            model_width,
            "flint-1.1",
        );
        if form.focus_model {
            model.request_focus();
            form.focus_model = false;
        }
        let asking = form.asking.is_some();
        let text = if asking { "Looking…" } else { "Find models" };
        let find = Button::new(RichText::new(text).color(t.text).font(ui_font(UI_SIZE)))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, t.border_input))
            .corner_radius(RADIUS)
            .min_size(vec2(FIND_WIDTH, 34.0));
        if ui.add_enabled(!asking, find).clicked() {
            actions.push(Action::FindLocalModels);
        }
    });
    found_models(ui, form);
    ui.add_space(12.0);

    field_label(ui, "Context size (tokens)");
    text_field(
        ui,
        &mut form.context,
        mono_font(MONO_SIZE),
        CONTEXT_WIDTH,
        "not known",
    );
    ui.add_space(4.0);
    ui.add(
        Label::new(
            RichText::new(
                "How much the model reads at once. Find models fills it in. Sessions are told, \
                 so they tidy up a long conversation in time.",
            )
            .size(SMALL_SIZE)
            .color(t.text_faint),
        )
        .wrap(),
    );
    ui.add_space(14.0);
    checkbox(
        ui,
        &mut form.hands_off,
        "Ask fewer questions in local sessions",
    );
    ui.add_space(4.0);
    ui.add(
        Label::new(
            RichText::new(hands_off_text(SANDBOX))
                .size(SMALL_SIZE)
                .color(t.text_faint),
        )
        .wrap(),
    );
}

/// What ticking the box does, on a computer with or without Claude Code's sandbox.
fn hands_off_text(sandbox: bool) -> &'static str {
    if sandbox {
        "File edits run without asking, and so do commands, which are kept inside the project \
         folder. You are still asked the first time a command reaches a website, and when one \
         needs to leave the project folder. Nothing checks whether a step is wise: Claude's \
         auto mode can't run on a local model."
    } else {
        "File edits run without asking. Other commands still ask: on Windows nothing can keep \
         them inside the project folder. Claude's auto mode can't run on a local model."
    }
}

/// What "Find models" came back with.
fn found_models(ui: &mut Ui, form: &mut LocalModelForm) {
    let t = colors(ui);
    match &form.found {
        None => {}
        Some(Err(why)) => {
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new(why).color(t.error)).wrap());
        }
        Some(Ok(models)) if models.is_empty() => {
            ui.add_space(8.0);
            ui.add(
                Label::new(
                    RichText::new(
                        "The server has no models yet. Download one in a terminal, for example: ollama pull flint-1.1",
                    )
                    .color(t.text_muted),
                )
                .wrap(),
            );
        }
        Some(Ok(models)) => {
            ui.add_space(8.0);
            ui.label(
                RichText::new("On the server. Click one to use it:")
                    .size(SMALL_SIZE)
                    .color(t.text_faint),
            );
            ui.add_space(2.0);
            let mut picked = None;
            ScrollArea::vertical()
                .max_height(LIST_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for model in models {
                        let chosen = form.model.trim() == model.name;
                        let color = if chosen { t.accent } else { t.text };
                        let row = Button::new(
                            RichText::new(found_text(&model.name, model.context))
                                .font(mono_font(MONO_SIZE))
                                .color(color),
                        )
                        .frame(false)
                        .min_size(vec2(0.0, 24.0));
                        if ui.add(row).clicked() {
                            picked = Some(model.clone());
                        }
                    }
                });
            if let Some(model) = picked {
                form.pick(&model);
            }
        }
    }
}

/// A model in the list: its name, and how much it reads when the server said.
fn found_text(name: &str, context: Option<u32>) -> String {
    match context {
        Some(tokens) => format!("{name} · {} tokens", short_count(tokens)),
        None => name.to_owned(),
    }
}

fn footer(ui: &mut Ui, saved: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let mut submit = false;
    ui.horizontal(|ui| {
        if saved
            && text_button(ui, "Turn off", t.text_secondary)
                .on_hover_text("Stop offering a local model. Sessions start on Claude again.")
                .clicked()
        {
            actions.push(Action::TurnOffLocalModel);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let save = Button::new(
                RichText::new("Save")
                    .font(strong_font(UI_SIZE))
                    .color(t.on_accent),
            )
            .fill(t.accent)
            .corner_radius(RADIUS)
            .min_size(vec2(90.0, 34.0));
            if ui.add(save).clicked() {
                submit = true;
            }
            if text_button(ui, "Cancel", t.text_secondary).clicked() {
                actions.push(Action::CloseLocalModel);
            }
        });
    });
    if ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if submit {
        actions.push(Action::SaveLocalModel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hands_off_text_says_what_still_asks() {
        assert!(hands_off_text(true).contains("first time a command reaches a website"));
        assert!(hands_off_text(false).contains("Other commands still ask"));
        for text in [hands_off_text(true), hands_off_text(false)] {
            assert!(text.contains("auto mode can't run on a local model"));
        }
    }

    #[test]
    fn a_found_model_shows_its_context_size_when_known() {
        assert_eq!(
            found_text("flint-1.1", Some(262_144)),
            "flint-1.1 · 262k tokens"
        );
        assert_eq!(found_text("odd", None), "odd");
    }
}
