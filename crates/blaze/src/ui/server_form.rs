//! The Add/Edit server dialog (SSH mode).

use egui::{
    Align, Button, Frame, Id, Key, Layout, Margin, Modal, Response, RichText, Stroke, TextEdit, Ui,
    vec2,
};

use crate::app::{Action, App};
use crate::ssh::form::ServerForm;
use crate::ssh::secret;
use crate::theme::*;
use crate::ui::widgets::*;

const WIDTH: f32 = 420.0;
const PORT_WIDTH: f32 = 90.0;

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(form) = app.server_form.as_mut() else {
        return;
    };
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let modal = Modal::new(Id::unique("server-form"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            title(ui, form.editing.is_some(), actions);
            ui.add_space(16.0);
            fields(ui, form);
            if let Some(error) = &form.error {
                ui.add_space(10.0);
                ui.label(RichText::new(error).color(t.error));
            }
            ui.add_space(16.0);
            footer(ui, actions);
        });
    if modal.should_close() {
        actions.push(Action::CloseServerForm);
    }
}

fn title(ui: &mut Ui, editing: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.horizontal(|ui| {
        let text = if editing { "Edit server" } else { "Add server" };
        ui.label(RichText::new(text).font(strong_font(18.0)).color(t.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if close_button(ui).clicked() {
                actions.push(Action::CloseServerForm);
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

fn fields(ui: &mut Ui, form: &mut ServerForm) {
    let t = colors(ui);
    field_label(ui, "Name");
    let name = text_field(ui, &mut form.name, ui_font(UI_SIZE), WIDTH, "web-01");
    if form.focus_name {
        name.request_focus();
        form.focus_name = false;
    }
    ui.add_space(12.0);
    let gap = ui.spacing().item_spacing.x;
    let host_width = WIDTH - PORT_WIDTH - gap;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(host_width);
            field_label(ui, "Host");
            text_field(
                ui,
                &mut form.host,
                mono_font(MONO_SIZE),
                host_width,
                "203.0.113.10",
            );
        });
        ui.vertical(|ui| {
            ui.set_width(PORT_WIDTH);
            field_label(ui, "Port");
            text_field(ui, &mut form.port, mono_font(MONO_SIZE), PORT_WIDTH, "22");
        });
    });
    ui.add_space(12.0);
    field_label(ui, "User");
    text_field(ui, &mut form.user, mono_font(MONO_SIZE), WIDTH, "deploy");
    if !secret::SUPPORTED {
        return;
    }
    ui.add_space(12.0);
    field_label(ui, "Password");
    password_field(ui, &mut form.password);
    ui.add_space(4.0);
    let hint = if form.has_saved {
        "A password is saved. Type a new one to replace it."
    } else {
        "Optional. Kept in Windows Credential Manager."
    };
    ui.label(RichText::new(hint).size(SMALL_SIZE).color(t.text_faint));
    if form.has_saved {
        ui.add_space(6.0);
        checkbox(ui, &mut form.clear_saved, "Remove the saved password");
    }
}

/// Like [`text_field`], with the typing hidden.
fn password_field(ui: &mut Ui, text: &mut String) -> Response {
    let t = colors(ui);
    ui.add(
        TextEdit::singleline(text)
            .password(true)
            .font(ui_font(UI_SIZE))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin::symmetric(12, 9))
            .desired_width(WIDTH),
    )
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
        if ui.add(save).clicked() {
            submit = true;
        }
        if text_button(ui, "Cancel", t.text_secondary).clicked() {
            actions.push(Action::CloseServerForm);
        }
    });
    if ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if submit {
        actions.push(Action::SaveServer);
    }
}
