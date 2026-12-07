//! The Add/Edit snippet dialog (SSH mode).

use egui::{
    Align, Button, ComboBox, Frame, Id, Key, Layout, Margin, Modal, RichText, Stroke, TextEdit, Ui,
    vec2,
};

use crate::app::{Action, App};
use crate::config::Server;
use crate::ssh::form::SnippetForm;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 480.0;
const ALL: &str = "All servers";

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let App {
        snippet_form, cfg, ..
    } = app;
    let Some(form) = snippet_form.as_mut() else {
        return;
    };
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let modal = Modal::new(Id::unique("snippet-form"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            title(ui, form.editing.is_some(), actions);
            ui.add_space(16.0);
            fields(ui, form, &cfg.servers);
            if let Some(error) = &form.error {
                ui.add_space(10.0);
                ui.label(RichText::new(error).color(t.error));
            }
            ui.add_space(16.0);
            footer(ui, actions);
        });
    if modal.should_close() {
        actions.push(Action::CloseSnippetForm);
    }
}

fn title(ui: &mut Ui, editing: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.horizontal(|ui| {
        let text = if editing {
            "Edit snippet"
        } else {
            "Add snippet"
        };
        ui.label(RichText::new(text).font(strong_font(18.0)).color(t.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if close_button(ui).clicked() {
                actions.push(Action::CloseSnippetForm);
            }
        });
    });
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

fn fields(ui: &mut Ui, form: &mut SnippetForm, servers: &[Server]) {
    let t = colors(ui);
    field_label(ui, "Name");
    let name = text_field(ui, &mut form.name, ui_font(UI_SIZE), WIDTH, "Disk space");
    if form.focus_name {
        name.request_focus();
        form.focus_name = false;
    }
    ui.add_space(12.0);
    field_label(ui, "Command");
    ui.add(
        TextEdit::multiline(&mut form.command)
            .font(mono_font(MONO_SIZE))
            .hint_text(RichText::new("df -h").color(t.text_faint))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin::symmetric(12, 9))
            .desired_rows(6)
            .desired_width(WIDTH),
    );
    ui.add_space(12.0);
    field_label(ui, "For");
    let shown = form
        .server
        .as_deref()
        .and_then(|id| servers.iter().find(|s| s.id == id))
        .map_or(ALL, |s| s.name.as_str());
    ComboBox::from_id_salt("snippet-for")
        .selected_text(shown)
        .width(WIDTH)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut form.server, None, ALL);
            for s in servers {
                ui.selectable_value(&mut form.server, Some(s.id.clone()), &s.name);
            }
        });
}

fn footer(ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let mut submit = false;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let save = Button::new(
            RichText::new("Save")
                .font(strong_font(UI_SIZE))
                .color(t.on_accent),
        )
        .fill(t.accent)
        .corner_radius(RADIUS)
        .min_size(vec2(90.0, 34.0));
        if ui.add(save).on_hover_text("Ctrl+Enter").clicked() {
            submit = true;
        }
        if text_button(ui, "Cancel", t.text_secondary).clicked() {
            actions.push(Action::CloseSnippetForm);
        }
    });
    // Enter adds a line to the command; Ctrl+Enter saves.
    if ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if submit {
        actions.push(Action::SaveSnippet);
    }
}
