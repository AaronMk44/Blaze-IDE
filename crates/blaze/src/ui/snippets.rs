//! Right panel in SSH mode: snippets for every server, then the shown server's own.

use egui::{
    Align, Button, CentralPanel, Frame, Layout, Margin, Panel, RichText, ScrollArea, Sense, Ui,
    pos2, vec2,
};

use crate::app::Action;
use crate::config::{Server, Snippet};
use crate::theme::*;
use crate::ui::widgets::*;

const ROW_HEIGHT: f32 = 48.0;
const RUN_WIDTH: f32 = 52.0;

/// The command's first non-blank line, with " …" when more lines follow.
pub fn preview(command: &str) -> String {
    let mut lines = command.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.to_owned()
    }
}

pub fn panel(
    ui: &mut Ui,
    shared: &[&Snippet],
    this: &[&Snippet],
    server: Option<&Server>,
    connected: bool,
    actions: &mut Vec<Action>,
) {
    header(ui, actions);
    let t = colors(ui);
    // Why Run is greyed out, when it is.
    let blocked = match server {
        None => Some("Pick a server first.".to_owned()),
        Some(_) if connected => None,
        Some(s) => Some(format!("Connect to {} first.", s.name)),
    };
    CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin::symmetric(8, 4)))
        .show(ui, |ui| {
            if shared.is_empty() && this.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("No snippets yet. Add one with +.").color(t.text_faint));
                });
                return;
            }
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !shared.is_empty() {
                        group_label(ui, "All servers", None);
                        for s in shared {
                            snippet_row(ui, s, blocked.as_deref(), actions);
                        }
                    }
                    if let Some(server) = server {
                        ui.add_space(10.0);
                        group_label(ui, "This server ·", Some(&server.name));
                        if this.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Nothing for this server yet.")
                                        .color(t.text_faint),
                                );
                            });
                        }
                        for s in this {
                            snippet_row(ui, s, blocked.as_deref(), actions);
                        }
                    }
                });
        });
}

fn header(ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Panel::top("snippets_header")
        .exact_size(52.0)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 0)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(section_label("Snippets", t));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if plus_button(ui).on_hover_text("Add a snippet").clicked() {
                        actions.push(Action::OpenSnippetForm(None));
                    }
                });
            });
        });
}

/// A group heading; the server's name keeps its own letter case.
fn group_label(ui: &mut Ui, text: &str, name: Option<&str>) {
    let t = colors(ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(section_label(text, t));
        if let Some(name) = name {
            ui.label(
                RichText::new(name)
                    .font(strong_font(11.0))
                    .color(t.text_faint),
            );
        }
    });
    ui.add_space(4.0);
}

/// Name above the start of the command, Run on the right. `blocked` says why Run is off.
fn snippet_row(ui: &mut Ui, s: &Snippet, blocked: Option<&str>, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let response = ui.interact(rect, ui.scope_id().with(("snippet", &s.id)), Sense::click());
    row_background(ui.painter(), rect, false, response.hovered(), t);

    let run_rect = egui::Rect::from_center_size(
        pos2(rect.right() - 10.0 - RUN_WIDTH / 2.0, rect.center().y),
        vec2(RUN_WIDTH, 28.0),
    );
    let text_width = run_rect.left() - 10.0 - (rect.left() + 10.0);
    let name = one_line(ui, &s.name, strong_font(UI_SIZE), t.text, text_width);
    let command = one_line(
        ui,
        &preview(&s.command),
        mono_font(SMALL_SIZE),
        t.text_faint,
        text_width,
    );
    let painter = ui.painter();
    painter.galley(pos2(rect.left() + 10.0, rect.top() + 7.0), name, t.text);
    painter.galley(
        pos2(rect.left() + 10.0, rect.top() + 27.0),
        command,
        t.text_faint,
    );

    let run = Button::new(
        RichText::new("Run")
            .font(strong_font(UI_SIZE))
            .color(t.text),
    )
    .fill(t.bg_input)
    .corner_radius(RADIUS);
    let run = ui
        .put(run_rect, |ui: &mut Ui| {
            ui.add_enabled(blocked.is_none(), run)
        })
        .on_disabled_hover_text(blocked.unwrap_or_default());
    if run.clicked() {
        actions.push(Action::RunSnippet(s.id.clone()));
    }

    response.context_menu(|ui| {
        if ui.button("Edit").clicked() {
            actions.push(Action::OpenSnippetForm(Some(s.id.clone())));
            ui.close();
        }
        if ui.button("Remove").clicked() {
            actions.push(Action::RemoveSnippet(s.id.clone()));
            ui.close();
        }
    });
    response.on_hover_text(RichText::new(&s.command).font(mono_font(SMALL_SIZE)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_cases() {
        assert_eq!(preview("df -h"), "df -h");
        assert_eq!(preview("\n  cd /srv\n./deploy.sh\n"), "cd /srv …");
        assert_eq!(preview("docker ps\n\n"), "docker ps");
    }
}
