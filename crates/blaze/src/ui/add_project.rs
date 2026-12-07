//! The Add Project dialog (BLAZE_SPEC.md §5).

use std::path::Path;

use blaze_sessions::HistoryFolder;
use blaze_sessions::paths::same_path;
use egui::{
    Align, Button, Color32, Frame, Id, Key, Layout, Margin, Modal, RichText, ScrollArea, Sense,
    Stroke, Ui, pos2, vec2,
};

use crate::app::{Action, AddProject, App};
use crate::config::Config;
use crate::project_info::{display_path, folder_name};
use crate::theme::*;
use crate::timefmt::{ago_long, secs_since};
use crate::ui::widgets::*;
use crate::workers::sessions::Detected;

const WIDTH: f32 = 556.0; // 600 px dialog minus 2 × 22 px margin

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let picker_open = app.picker_open();
    let App {
        add,
        cfg,
        history,
        home,
        ..
    } = app;
    let Some(add) = add.as_mut() else { return };

    let frame = Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let modal = Modal::new(Id::unique("add-project"))
        .backdrop_color(Color32::from_black_alpha(150))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            title(ui, actions);
            ui.add_space(16.0);
            folder_fields(ui, add, picker_open, actions);
            ui.add_space(14.0);
            detection_box(ui, add, cfg);
            let current = match add.current() {
                Some(Detected::Folder(info)) => Some(info.path.clone()),
                _ => None,
            };
            history_box(
                ui,
                history,
                cfg,
                current.as_deref(),
                home.as_deref(),
                actions,
            );
            ui.add_space(16.0);
            footer(ui, add, cfg, actions);
        });
    if modal.should_close() {
        actions.push(Action::CloseAddProject);
    }
}

fn title(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Add project")
                .font(strong_font(18.0))
                .color(TEXT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if close_button(ui).clicked() {
                actions.push(Action::CloseAddProject);
            }
        });
    });
    ui.add_space(2.0);
    ui.label(
        RichText::new("Pick a folder. Any Claude sessions you've already run there will show up straight away.")
            .color(TEXT_MUTED),
    );
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(strong_font(12.5))
            .color(TEXT_SECONDARY),
    );
    ui.add_space(2.0);
}

fn folder_fields(ui: &mut Ui, add: &mut AddProject, picker_open: bool, actions: &mut Vec<Action>) {
    field_label(ui, "Folder");
    ui.horizontal(|ui| {
        let browse_width = 92.0;
        let field_width = WIDTH - browse_width - ui.spacing().item_spacing.x;
        let folder = text_field(
            ui,
            &mut add.folder,
            mono_font(MONO_SIZE),
            field_width,
            "~/code/my-app",
        );
        if folder.changed() {
            add.folder_edited();
        }
        if add.focus_folder {
            folder.request_focus();
            add.focus_folder = false;
        }
        let browse = ui.add_enabled(
            !picker_open,
            Button::new(RichText::new("Browse…").color(TEXT))
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::new(1.0, BORDER_INPUT))
                .corner_radius(RADIUS)
                .min_size(vec2(browse_width, 34.0)),
        );
        if browse.clicked() {
            actions.push(Action::PickFolder);
        }
    });
    ui.add_space(12.0);
    field_label(ui, "Display name");
    let name = text_field(ui, &mut add.name, ui_font(UI_SIZE), WIDTH, "");
    if name.changed() {
        add.name_edited = true;
    }
}

enum Look {
    Good,
    Neutral,
    Bad,
}

fn detection_box(ui: &mut Ui, add: &AddProject, cfg: &Config) {
    let (look, headline, details): (Look, String, Vec<String>) = match add.current() {
        _ if add.folder.trim().is_empty() => (
            Look::Neutral,
            "Type a folder path, or click Browse…".into(),
            vec![],
        ),
        None => (Look::Neutral, "Checking…".into(), vec![]),
        Some(Detected::Empty) => (
            Look::Neutral,
            "Type a folder path, or click Browse…".into(),
            vec![],
        ),
        Some(Detected::Missing) => (Look::Bad, "Folder doesn't exist".into(), vec![]),
        Some(Detected::NotAFolder) => (Look::Bad, "That's a file, not a folder".into(), vec![]),
        Some(Detected::Folder(info)) => match cfg.find_by_path(&info.path) {
            Some(existing) => (
                Look::Bad,
                format!("Already added as “{}”", existing.name),
                vec![],
            ),
            None => {
                let mut details = vec![match &info.git_branch {
                    Some(branch) => format!("Git repo · ⎇ {branch}"),
                    None => "Not a git repo".to_owned(),
                }];
                if let Some(t) = info.last_activity {
                    details.push(format!("Last session {}", ago_long(secs_since(t))));
                }
                if info.claude_md {
                    details.push("CLAUDE.md present".to_owned());
                }
                match info.sessions {
                    0 => (
                        Look::Neutral,
                        "No Claude sessions here yet".to_owned(),
                        details,
                    ),
                    1 => (
                        Look::Good,
                        "Found 1 Claude session for this folder".to_owned(),
                        details,
                    ),
                    n => (
                        Look::Good,
                        format!("Found {n} Claude sessions for this folder"),
                        details,
                    ),
                }
            }
        },
    };
    let (fill, border, color) = match look {
        Look::Good => (OK_FILL, OK_BORDER, RUNNING),
        Look::Neutral => (BG_PANEL_ALT, BORDER, TEXT_SECONDARY),
        Look::Bad => (BAD_FILL, BAD_BORDER, ERROR),
    };
    let indent = if matches!(look, Look::Good) {
        22.0
    } else {
        0.0
    };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if matches!(look, Look::Good) {
                    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                    check_mark(ui.painter(), rect.center(), RUNNING);
                }
                ui.label(
                    RichText::new(headline)
                        .font(strong_font(UI_SIZE))
                        .color(color),
                );
            });
            if !details.is_empty() {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal_wrapped(|ui| {
                    // Keep the row as tall as the text, not a full button height.
                    ui.spacing_mut().interact_size.y = 0.0;
                    ui.add_space(indent);
                    ui.spacing_mut().item_spacing.x = 22.0;
                    for d in details {
                        ui.label(RichText::new(d).size(12.0).color(TEXT_MUTED));
                    }
                });
            }
        });
}

fn history_box(
    ui: &mut Ui,
    history: &[HistoryFolder],
    cfg: &Config,
    current: Option<&Path>,
    home: Option<&Path>,
    actions: &mut Vec<Action>,
) {
    let rows: Vec<&HistoryFolder> = history
        .iter()
        .filter(|f| f.exists && cfg.find_by_path(&f.path).is_none())
        .filter(|f| !current.is_some_and(|c| same_path(c, &f.path)))
        .collect();
    if rows.is_empty() {
        return;
    }
    ui.add_space(14.0);
    Frame::new()
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            Frame::new()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.label(section_label(
                        "Other folders with Claude history",
                        colors(ui),
                    ));
                });
            ScrollArea::vertical().max_height(162.0).show(ui, |ui| {
                // Rows sit flush; the dividers separate them. (3 rows = exactly 162 px, no scrollbar.)
                ui.spacing_mut().item_spacing.y = 0.0;
                for folder in rows {
                    divider(ui);
                    history_row(ui, folder, home, actions);
                }
            });
        });
}

fn history_row(
    ui: &mut Ui,
    folder: &HistoryFolder,
    home: Option<&Path>,
    actions: &mut Vec<Action>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let button_rect = egui::Rect::from_min_size(
        pos2(rect.right() - 12.0 - 52.0, rect.center().y - 14.0),
        vec2(52.0, 28.0),
    );
    let add = ui.put(
        button_rect,
        Button::new(RichText::new("Add").color(TEXT))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, BORDER_INPUT))
            .corner_radius(RADIUS),
    );
    if add.clicked() {
        actions.push(Action::AddProject {
            path: folder.path.clone(),
            name: folder_name(&folder.path),
            start_session: false,
        });
    }
    let width = button_rect.left() - 12.0 - (rect.left() + 12.0);
    let path = one_line(
        ui,
        &display_path(&folder.path, home),
        mono_font(MONO_SIZE),
        TEXT,
        width,
    );
    ui.painter()
        .galley(pos2(rect.left() + 12.0, rect.top() + 9.0), path, TEXT);
    let sessions = match folder.session_count {
        1 => "1 session".to_owned(),
        n => format!("{n} sessions"),
    };
    let meta = format!(
        "{sessions} · {}",
        ago_long(secs_since(folder.last_activity))
    );
    let meta = one_line(ui, &meta, ui_font(SMALL_SIZE), TEXT_FAINT, width);
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.top() + 29.0),
        meta,
        TEXT_FAINT,
    );
}

fn footer(ui: &mut Ui, add: &mut AddProject, cfg: &Config, actions: &mut Vec<Action>) {
    let ready = add.ready(cfg).map(|info| info.path.clone());
    let mut submit = false;
    ui.horizontal(|ui| {
        checkbox(
            ui,
            &mut add.start_session,
            "Start a new Claude session after adding",
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let fill = if ready.is_some() {
                ACCENT
            } else {
                ACCENT.gamma_multiply(0.45)
            };
            let button = Button::new(
                RichText::new("Add project")
                    .font(strong_font(UI_SIZE))
                    .color(ON_ACCENT),
            )
            .fill(fill)
            .corner_radius(RADIUS)
            .min_size(vec2(110.0, 34.0));
            if ui.add_enabled(ready.is_some(), button).clicked() {
                submit = true;
            }
            if text_button(ui, "Cancel", TEXT_SECONDARY).clicked() {
                actions.push(Action::CloseAddProject);
            }
        });
    });
    if ready.is_some() && ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if submit && let Some(path) = ready {
        actions.push(Action::AddProject {
            path,
            name: add.name.clone(),
            start_session: add.start_session,
        });
    }
}
