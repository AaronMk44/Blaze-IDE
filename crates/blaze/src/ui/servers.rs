//! Left column in SSH mode: the SERVERS list.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui, pos2, vec2};

use crate::app::{Action, App};
use crate::config::Server;
use crate::theme::*;
use crate::ui::widgets::*;

/// Two lines: the name, then the host.
const ROW_HEIGHT: f32 = 46.0;

pub fn list(app: &App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.label(section_label("Servers", t));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            if plus_button(ui).on_hover_text("Add a server").clicked() {
                actions.push(Action::OpenServerForm(None));
            }
        });
    });
    ui.add_space(6.0);

    if app.cfg.servers.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(16.0);
            ui.label(RichText::new("No servers yet. Add one with +.").color(t.text_faint));
        });
        return;
    }
    let active = app.cfg.ui.active_server.as_deref();
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for server in &app.cfg.servers {
                let selected = active == Some(server.id.as_str());
                server_row(ui, server, selected, app.ssh_running(&server.id), actions);
            }
        });
}

/// The name, with the host on a second line; a green dot when connected.
fn server_row(
    ui: &mut Ui,
    server: &Server,
    selected: bool,
    connected: bool,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let rect = outer.shrink2(vec2(8.0, 1.0));
    let response = ui.interact(
        rect,
        ui.scope_id().with(("server", &server.id)),
        Sense::click(),
    );
    let painter = ui.painter();
    row_background(painter, rect, selected, response.hovered(), t);

    let left = rect.left() + 12.0;
    let x = if connected { left + 14.0 } else { left };
    let name_y = rect.top() + 7.0;
    // The name gets the whole row width; only a name wider than the sidebar is cut.
    let width = rect.right() - 10.0 - x;
    let (font, color) = if selected {
        (strong_font(UI_SIZE), t.text)
    } else {
        (ui_font(UI_SIZE), t.text_secondary)
    };
    let name = one_line(ui, &server.name, font, color, width);
    if connected {
        dot(
            painter,
            pos2(left + 3.0, name_y + name.size().y / 2.0),
            t.running,
        );
    }
    painter.galley(pos2(x, name_y), name, color);
    let host = one_line(ui, &server.host, mono_font(SMALL_SIZE), t.text_faint, width);
    painter.galley(pos2(x, rect.top() + 27.0), host, t.text_faint);

    if response.clicked() {
        actions.push(Action::SelectServer(server.id.clone()));
    }
    response.context_menu(|ui| {
        if connected {
            if ui.button("Disconnect").clicked() {
                actions.push(Action::DisconnectServer(server.id.clone()));
                ui.close();
            }
        } else if ui.button("Connect").clicked() {
            actions.push(Action::ConnectServer(server.id.clone()));
            ui.close();
        }
        if ui.button("Edit").clicked() {
            actions.push(Action::OpenServerForm(Some(server.id.clone())));
            ui.close();
        }
        let remove = ui
            .button("Remove")
            .on_hover_text("Blaze forgets the server, its saved password and its own snippets.");
        if remove.clicked() {
            actions.push(Action::RemoveServer(server.id.clone()));
            ui.close();
        }
    });
    response.on_hover_text(format!(
        "{}
{}@{}:{}",
        server.name, server.user, server.host, server.port
    ));
}
