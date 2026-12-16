//! Center in SSH mode: the selected server's terminal, or what to do next.

use blaze_term::{LinkTarget, TerminalView};
use egui::{Align, CentralPanel, Frame, Layout, Margin, Panel, RichText, Ui, pos2};

use crate::app::{Action, App};
use crate::config::Server;
use crate::theme::*;
use crate::ui::session_view::{centered, notice_bar, terminal_frame_ui};
use crate::ui::widgets::*;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    if let Some(notice) = app.notice.clone() {
        notice_bar(ui, &notice, actions);
    }
    let Some(server) = app.active_server().cloned() else {
        no_server(ui, actions);
        return;
    };
    let Some(i) = app.ssh_index(&server.id) else {
        not_connected(ui, &server, actions);
        return;
    };
    header(ui, &server, app.ssh[i].running(), actions);
    body(app, ui, &server, i, actions);
}

fn no_server(ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    CentralPanel::default()
        .frame(Frame::new().fill(t.bg_window))
        .show(ui, |ui| {
            centered(ui, |ui| {
                ui.label(
                    RichText::new("Pick a server on the left, or add one with +.")
                        .color(t.text_faint),
                );
                ui.add_space(14.0);
                if accent_button(ui, "Add server").clicked() {
                    actions.push(Action::OpenServerForm(None));
                }
            });
        });
}

fn not_connected(ui: &mut Ui, server: &Server, actions: &mut Vec<Action>) {
    let t = colors(ui);
    CentralPanel::default()
        .frame(Frame::new().fill(t.bg_window))
        .show(ui, |ui| {
            centered(ui, |ui| {
                ui.label(
                    RichText::new(&server.name)
                        .font(strong_font(15.0))
                        .color(t.text),
                );
                ui.add_space(4.0);
                ui.label(RichText::new("Not connected.").color(t.text_faint));
                ui.add_space(14.0);
                if accent_button(ui, "Connect").clicked() {
                    actions.push(Action::ConnectServer(server.id.clone()));
                }
            });
        });
}

/// Name and `user@host:port`, with Disconnect or Connect on the right.
fn header(ui: &mut Ui, server: &Server, running: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Panel::top("ssh_header")
        .exact_size(52.0)
        .frame(Frame::new().fill(t.bg_window).inner_margin(Margin {
            left: 18,
            right: 14,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if running {
                    if outlined_button(ui, "Disconnect").clicked() {
                        actions.push(Action::DisconnectServer(server.id.clone()));
                    }
                } else if outlined_button(ui, "Connect").clicked() {
                    actions.push(Action::ConnectServer(server.id.clone()));
                }
                let rest = ui.available_rect_before_wrap();
                let painter = ui.painter();
                let mut x = rest.left();
                if running {
                    dot(painter, pos2(x + 3.0, rest.center().y - 8.0), t.running);
                    x += 14.0;
                }
                let width = rest.right() - 12.0 - x;
                let title = one_line(ui, &server.name, strong_font(14.0), t.text, width);
                painter.galley(pos2(x, rest.center().y - 17.0), title, t.text);
                let sub = format!("{}@{}:{}", server.user, server.host, server.port);
                let sub = one_line(ui, &sub, mono_font(11.5), t.text_faint, width);
                painter.galley(pos2(x, rest.center().y + 3.0), sub, t.text_faint);
            });
        });
}

fn body(app: &mut App, ui: &mut Ui, server: &Server, i: usize, actions: &mut Vec<Action>) {
    CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
        terminal_frame_ui(ui, |ui| {
            if !app.ssh[i].running() {
                disconnected_banner(ui, server, app.ssh[i].term.exit_code(), actions);
            }
            let modal = app.modal_open();
            let term = &mut app.ssh[i].term;
            let wants_focus = app.focus_terminal || ui.ctx().memory(|m| m.focused().is_none());
            let busy = modal
                || app.server_form.is_some()
                || app.snippet_form.is_some()
                || app.quick_open.is_some();
            if wants_focus && !busy {
                ui.ctx()
                    .memory_mut(|m| m.request_focus(TerminalView::id(term)));
                app.focus_terminal = false;
            }
            // Web links only: project file links don't apply to a server.
            TerminalView::new(term, &app.font).show(ui);
            if let Some(LinkTarget::Web(url)) = term.take_link_click() {
                actions.push(Action::OpenWeb(url));
            }
        });
    });
}

/// "Disconnected — Reconnect", above the kept terminal text.
fn disconnected_banner(
    ui: &mut Ui,
    server: &Server,
    exit_code: Option<i32>,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    Frame::new()
        .fill(t.banner)
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let code = exit_code
                    .filter(|c| *c != 0)
                    .map(|c| format!(" (exit code {c})"))
                    .unwrap_or_default();
                ui.label(RichText::new(format!("Disconnected{code} —")).color(t.text_muted));
                if ui
                    .link(RichText::new("Reconnect").color(t.accent))
                    .clicked()
                {
                    actions.push(Action::ConnectServer(server.id.clone()));
                }
            });
        });
    ui.add_space(6.0);
}
