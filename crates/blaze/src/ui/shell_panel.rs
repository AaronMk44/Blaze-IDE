//! The terminal panel under Claude's terminal: plain shells in the project folder, in tabs.

use egui::{Frame, Margin, Panel, RichText, Stroke, Ui, vec2};

use crate::app::{Action, App};
use crate::shells::{MIN_HEIGHT, links_key, panel_height, shell_takes_keys};
use crate::theme::*;
use crate::ui::session_view::{show_terminal, terminal_frame_ui};
use crate::ui::widgets::*;

/// Draw the project's terminal panel at the bottom of the center area. Call before the
/// center's other panels.
pub fn show(app: &mut App, ui: &mut Ui, project_id: &str, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let available = ui.available_height();
    let busy =
        app.modal_open() || app.add.is_some() || app.renaming.is_some() || app.quick_open.is_some();
    // The shell gets the keyboard when asked, or back after a dialog or menu if it had it.
    let give_back = app.focus_terminal || ui.ctx().memory(|m| m.focused().is_none());
    let focus = !busy && shell_takes_keys(app.focus_shell, app.keys_in_shell, give_back);
    if focus {
        app.focus_shell = false;
        app.focus_terminal = false;
    }
    let saved = app.cfg.ui.shell_height;
    let shown_key = app.shown_files_key();
    let project_path = (app.cfg.project(project_id))
        .map(|p| p.path.clone())
        .unwrap_or_default();
    let App {
        shells,
        files,
        font,
        term_find,
        ..
    } = app;
    let Some(tabs) = shells.get_mut(project_id) else {
        return;
    };
    // The tallest it may be: whatever leaves Claude's terminal its room.
    let most = panel_height(f32::MAX, available);
    let shown = Panel::bottom("shells")
        .resizable(true)
        .default_size(panel_height(saved, available))
        .size_range(MIN_HEIGHT..=most)
        .frame(Frame::new().fill(t.bg_window))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            ui.painter()
                .hline(rect.x_range(), rect.top(), Stroke::new(1.0, t.border));
            let labels: Vec<String> = (0..tabs.tabs.len()).map(|i| tabs.label(i)).collect();
            tab_strip(ui, &labels, tabs.active, actions);
            let index = tabs.active;
            let Some(tab) = tabs.active_mut() else {
                return;
            };
            let key = links_key(project_id, &project_path, &tab.folder, shown_key.as_deref());
            let files = key.as_deref().and_then(|key| files.get(key));
            terminal_frame_ui(ui, |ui| {
                if !tab.term.is_running() {
                    ended_bar(ui, index, actions);
                }
                let bar = term_find.entry(tab.term.id()).or_default();
                show_terminal(
                    ui,
                    &mut tab.term,
                    bar,
                    focus,
                    font,
                    files,
                    key.as_deref(),
                    actions,
                );
            });
        });
    let height = shown.response.rect.height();
    if (height - app.cfg.ui.shell_height).abs() > 0.5 {
        app.cfg.ui.shell_height = height;
        app.cfg_dirty = true;
    }
}

/// "Terminal 1 ×  Terminal 2 ×  +": click a tab to show it, × to close it, + for a new one.
pub fn tab_strip(ui: &mut Ui, labels: &[String], active: usize, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Frame::new()
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, label) in labels.iter().enumerate() {
                    let selected = i == active;
                    let color = if selected { t.text } else { t.text_muted };
                    let text = RichText::new(label).font(ui_font(UI_SIZE)).color(color);
                    let tab = ui.add(
                        egui::Button::new(text)
                            .selected(selected)
                            .frame_when_inactive(false)
                            .min_size(vec2(0.0, 24.0)),
                    );
                    if tab.clicked() {
                        actions.push(Action::SelectShell(i));
                    }
                    if close_button(ui)
                        .on_hover_text("Close this terminal")
                        .clicked()
                    {
                        actions.push(Action::CloseShell(i));
                    }
                    ui.add_space(6.0);
                }
                if plus_button(ui).on_hover_text("New terminal").clicked() {
                    actions.push(Action::NewShell);
                }
            });
        });
}

/// "Ended — Restart", above an ended shell's kept output.
pub fn ended_bar(ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Frame::new()
        .fill(t.banner)
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Ended —").color(t.text_muted));
                if ui.link(RichText::new("Restart").color(t.accent)).clicked() {
                    actions.push(Action::RestartShell(index));
                }
            });
        });
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{line_count, shapes};

    fn texts(shapes: &[egui::Shape]) -> Vec<String> {
        let mut out = Vec::new();
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(inner) => out.extend(texts(inner)),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn the_tab_strip_shows_each_terminal_and_the_add_button() {
        let labels = ["Terminal 1".to_owned(), "Terminal 2".to_owned()];
        let mut t = None;
        let drawn = shapes(egui::ThemePreference::Dark, |ui| {
            t = Some(colors(ui));
            tab_strip(ui, &labels, 1, &mut Vec::new());
        });
        let t = t.unwrap();
        let texts = texts(&drawn);
        assert!(texts.contains(&labels[0]), "{texts:?}");
        assert!(texts.contains(&labels[1]), "{texts:?}");
        // The shared widgets draw "+" with two strokes and each tab's "×" with two more.
        assert_eq!(line_count(&drawn, t.text_secondary), 2);
        assert_eq!(line_count(&drawn, t.text_faint), 4);
    }

    #[test]
    fn an_ended_shell_offers_restart() {
        let drawn = shapes(egui::ThemePreference::Dark, |ui| {
            ended_bar(ui, 0, &mut Vec::new());
        });
        let texts = texts(&drawn);
        assert!(texts.iter().any(|s| s.starts_with("Ended")), "{texts:?}");
        assert!(texts.contains(&"Restart".to_owned()), "{texts:?}");
    }
}
