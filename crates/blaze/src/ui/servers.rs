//! Left column in SSH mode: the SERVERS list.

use egui::{Align, Button, Layout, RichText, ScrollArea, Sense, Ui, pos2, vec2};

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
        for item in menu(connected) {
            let id = server.id.clone();
            let (clicked, action) = match item {
                Item::Connect => (ui.button("Connect").clicked(), Action::ConnectServer(id)),
                Item::Disconnect => (
                    ui.button("Disconnect").clicked(),
                    Action::DisconnectServer(id),
                ),
                Item::Edit => (
                    ui.button("Edit").clicked(),
                    Action::OpenServerForm(Some(id)),
                ),
                Item::Remove { enabled } => (
                    ui.add_enabled(enabled, Button::new("Remove"))
                        .on_disabled_hover_text("Disconnect first")
                        .on_hover_text(
                            "Blaze forgets the server, its saved password and its own snippets.",
                        )
                        .clicked(),
                    Action::RemoveServer(id),
                ),
            };
            if clicked {
                actions.push(action);
                ui.close();
            }
        }
    });
    response.on_hover_text(format!(
        "{}\n{}@{}:{}",
        server.name, server.user, server.host, server.port
    ));
}

/// One entry in a server's right-click menu.
#[derive(Debug, PartialEq, Eq)]
enum Item {
    Connect,
    Disconnect,
    Edit,
    Remove { enabled: bool },
}

/// A server's right-click menu. Remove is off while connected (like Remove for a project
/// with running sessions): it would end the session and drop the password and snippets.
fn menu(connected: bool) -> [Item; 3] {
    let first = if connected {
        Item::Disconnect
    } else {
        Item::Connect
    };
    [
        first,
        Item::Edit,
        Item::Remove {
            enabled: !connected,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Remove ends the session and drops the saved password and the server's snippets,
    /// so a misclick next to Edit must not do that to a live session.
    #[test]
    fn remove_is_off_while_connected() {
        assert_eq!(
            menu(true),
            [
                Item::Disconnect,
                Item::Edit,
                Item::Remove { enabled: false }
            ]
        );
        assert_eq!(
            menu(false),
            [Item::Connect, Item::Edit, Item::Remove { enabled: true }]
        );
    }
}
