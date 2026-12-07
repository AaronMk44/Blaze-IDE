//! Left column in SSH mode: the SERVERS list.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Ui, pos2, vec2};

use crate::app::{Action, App};
use crate::config::Server;
use crate::theme::*;
use crate::ui::widgets::*;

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

/// Name on the left, host on the right; a green dot when connected.
fn server_row(
    ui: &mut Ui,
    server: &Server,
    selected: bool,
    connected: bool,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let rect = outer.shrink2(vec2(8.0, 1.0));
    let response = ui.interact(
        rect,
        ui.scope_id().with(("server", &server.id)),
        Sense::click(),
    );
    let painter = ui.painter();
    row_background(painter, rect, selected, response.hovered(), t);

    let mut x = rect.left() + 12.0;
    if connected {
        dot(painter, pos2(x + 3.0, rect.center().y), t.running);
        x += 14.0;
    }
    let host = one_line(
        ui,
        &server.host,
        mono_font(SMALL_SIZE),
        t.text_faint,
        rect.width() * 0.5,
    );
    let host_x = rect.right() - 10.0 - host.size().x;
    let (font, color) = if selected {
        (strong_font(UI_SIZE), t.text)
    } else {
        (ui_font(UI_SIZE), t.text_secondary)
    };
    let name = one_line(ui, &server.name, font, color, host_x - 10.0 - x);
    painter.galley(pos2(x, rect.center().y - name.size().y / 2.0), name, color);
    painter.galley(
        pos2(host_x, rect.center().y - host.size().y / 2.0),
        host,
        t.text_faint,
    );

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
    response.on_hover_text(format!("{}@{}:{}", server.user, server.host, server.port));
}
