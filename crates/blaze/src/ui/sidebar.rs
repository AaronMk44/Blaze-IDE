//! Left column: brand header, PROJECTS, SESSIONS for the active project, totals footer
//! (BLAZE_SPEC.md §4.1).

use std::time::SystemTime;

use egui::{
    Align, Button, CentralPanel, Color32, CursorIcon, Frame, Key, Layout, Margin, Painter, Panel,
    Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};

use blaze_sessions::paths::same_path;

use crate::app::{Action, App};
use crate::config::{Mode, Project, ThemeChoice};
use crate::git::worktree::CantBranch;
use crate::memory::format_memory;
use crate::model::{LiveRef, Row, When, session_rows};
use crate::project_info::display_path;
use crate::theme::*;
use crate::timefmt::{ago_short, local, secs_since, session_when, started};
use crate::ui::branch_dialogs::{FolderMenu, folder_buttons};
use crate::ui::widgets::*;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let panel = Panel::left("sidebar")
        .resizable(true)
        .default_size(app.cfg.ui.left_width)
        .size_range(240.0..=420.0)
        .frame(Frame::new().fill(t.bg_panel))
        .show(ui, |ui| {
            brand(ui);
            mode_switch(app, ui, actions);
            totals(app, ui, actions);
            CentralPanel::default().frame(Frame::new()).show(ui, |ui| {
                if app.cfg.ui.mode == Mode::Ssh {
                    crate::ui::servers::list(app, ui, actions);
                    return;
                }
                projects(app, ui, actions);
                ui.add_space(10.0);
                divider(ui);
                ui.add_space(12.0);
                sessions(app, ui, actions);
            });
        });
    let width = panel.response.rect.width();
    if (width - app.cfg.ui.left_width).abs() > 0.5 {
        app.cfg.ui.left_width = width;
        app.cfg_dirty = true;
    }
}

fn brand(ui: &mut Ui) {
    let t = colors(ui);
    Panel::top("brand")
        .exact_size(44.0)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 0)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                crate::logo::paint_bolt(ui.painter(), rect);
                ui.add_space(2.0);
                ui.label(RichText::new("Blaze").font(strong_font(14.0)).color(t.text));
            });
        });
}

/// The Code | SSH switch under the brand.
fn mode_switch(app: &App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let shown = app.cfg.ui.mode;
    Panel::top("mode")
        .exact_size(40.0)
        .frame(Frame::new().inner_margin(Margin {
            left: 12,
            right: 12,
            top: 0,
            bottom: 8,
        }))
        .show(ui, |ui| switch(ui, shown, actions));
}

/// The two-part toggle; `shown` is the selected part.
fn switch(ui: &mut Ui, shown: Mode, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        RADIUS,
        t.bg_input,
        Stroke::new(1.0, t.border),
        StrokeKind::Inside,
    );
    let half = rect.width() / 2.0;
    for (i, (label, mode)) in [("Code", Mode::Code), ("SSH", Mode::Ssh)]
        .into_iter()
        .enumerate()
    {
        let part = Rect::from_min_size(
            pos2(rect.left() + half * i as f32, rect.top()),
            vec2(half, rect.height()),
        )
        .shrink(3.0);
        let response = ui.interact(part, ui.scope_id().with(("mode", label)), Sense::click());
        let selected = mode == shown;
        if selected {
            painter.rect_filled(part, RADIUS - 2, t.bg_selected);
        } else if response.hovered() {
            painter.rect_filled(part, RADIUS - 2, t.bg_hover);
        }
        let (font, color) = if selected {
            (strong_font(UI_SIZE), t.accent)
        } else {
            (ui_font(UI_SIZE), t.text_muted)
        };
        // Icon, then the label, centered together.
        const ICON: f32 = 13.0;
        const GAP: f32 = 7.0;
        let galley = painter.layout_no_wrap(label.to_owned(), font, color);
        let left = part.center().x - (ICON + GAP + galley.size().x) / 2.0;
        let icon = Rect::from_min_size(pos2(left, part.center().y - ICON / 2.0), vec2(ICON, ICON));
        mode_icon(&painter, mode, icon, color);
        painter.galley(
            pos2(left + ICON + GAP, part.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.clicked() && !selected {
            actions.push(Action::SetMode(mode));
        }
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
}

/// `</>` for Code and a `>_` prompt for SSH, drawn with lines inside `rect`.
fn mode_icon(painter: &Painter, mode: Mode, rect: Rect, color: Color32) {
    let at = |(x, y): (f32, f32)| {
        pos2(
            rect.left() + x * rect.width(),
            rect.top() + y * rect.height(),
        )
    };
    let lines: &[[(f32, f32); 2]] = match mode {
        Mode::Code => &[
            [(0.28, 0.2), (0.02, 0.5)],
            [(0.02, 0.5), (0.28, 0.8)],
            [(0.72, 0.2), (0.98, 0.5)],
            [(0.98, 0.5), (0.72, 0.8)],
            [(0.6, 0.1), (0.4, 0.9)],
        ],
        Mode::Ssh => &[
            [(0.06, 0.2), (0.42, 0.5)],
            [(0.42, 0.5), (0.06, 0.8)],
            [(0.52, 0.86), (0.98, 0.86)],
        ],
    };
    for [a, b] in lines {
        painter.line_segment([at(*a), at(*b)], Stroke::new(1.5, color));
    }
}

/// The footer's count: Claude sessions on the Code side, connected servers on the SSH side.
fn running_text(mode: Mode, count: usize) -> String {
    match (mode, count) {
        (Mode::Code, 0) => "Nothing running".to_owned(),
        (Mode::Code, n) => format!("{n} running"),
        (Mode::Ssh, 0) => "Nothing connected".to_owned(),
        (Mode::Ssh, n) => format!("{n} connected"),
    }
}

fn totals(app: &App, ui: &mut Ui, actions: &mut Vec<Action>) {
    Panel::bottom("totals")
        .exact_size(36.0)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 0)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let ssh = app.cfg.ui.mode == Mode::Ssh;
                let footer = Footer {
                    mode: app.cfg.ui.mode,
                    running: if ssh {
                        app.ssh_connected_count()
                    } else {
                        app.total_running()
                    },
                    waiting: if ssh { 0 } else { app.total_needs_you() },
                    memory: app.memory.bytes(),
                    theme: app.cfg.ui.theme,
                };
                footer_row(ui, &footer, actions);
            });
        });
}

/// What the footer shows.
struct Footer {
    mode: Mode,
    running: usize,
    waiting: usize,
    memory: Option<u64>,
    theme: ThemeChoice,
}

/// "2 running · 1 needs you" on the left; the memory readout and the theme button on the
/// right.
fn footer_row(ui: &mut Ui, footer: &Footer, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.spacing_mut().item_spacing.x = 0.0;
    let small = |text: String, color| RichText::new(text).size(SMALL_SIZE).color(color);
    let (running, waiting) = (footer.running, footer.waiting);
    let color = if running == 0 {
        t.text_faint
    } else {
        t.running
    };
    ui.label(small(running_text(footer.mode, running), color));
    if waiting > 0 {
        ui.label(small(" · ".to_owned(), t.text_faint));
        ui.label(small(format!("{waiting} needs you"), t.needs_you));
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        // Same size as the rest of the footer, no padding, so it fits a narrow sidebar.
        let choice = footer.theme;
        let button = egui::Label::new(small(theme_label(choice).to_owned(), t.text_faint))
            .selectable(false)
            .sense(Sense::click());
        if ui
            .add(button)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(theme_tooltip(choice))
            .clicked()
        {
            actions.push(Action::CycleTheme);
        }
        // The memory readout only when it fits. Spaces at the ends of a label vanish in a
        // right-to-left row, so the gaps around the dot are real space.
        if let Some(bytes) = footer.memory {
            let memory = format_memory(bytes);
            let width = |text: &str| {
                let galley =
                    ui.painter()
                        .layout_no_wrap(text.to_owned(), ui_font(SMALL_SIZE), t.text_faint);
                galley.size().x
            };
            const GAP: f32 = 6.0;
            if ui.available_width() >= GAP + width("·") + GAP + width(&memory) + GAP {
                ui.add_space(GAP);
                ui.label(small("·".to_owned(), t.text_faint));
                ui.add_space(GAP);
                ui.label(small(memory, t.text_faint))
                    .on_hover_text("Memory Blaze itself uses (not counting claude)");
            }
        }
    });
}

fn projects(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(16.0);
        ui.label(section_label("Projects", t));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            if plus_button(ui).clicked() {
                actions.push(Action::OpenAddProject);
            }
        });
    });
    ui.add_space(6.0);

    if app.cfg.projects.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(16.0);
            ui.label(
                RichText::new("No projects yet. Click + to add a folder.").color(t.text_faint),
            );
        });
        return;
    }
    let active = app.cfg.ui.active_project.clone();
    for project in app.cfg.projects.clone() {
        let is_active = active.as_deref() == Some(project.id.as_str());
        project_row(app, ui, &project, is_active, actions);
    }
}

fn project_row(
    app: &mut App,
    ui: &mut Ui,
    project: &Project,
    active: bool,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let rect = outer.shrink2(vec2(8.0, 1.0));

    if let Some((id, text)) = &mut app.renaming
        && id == &project.id
    {
        let edit = ui.put(
            rect,
            TextEdit::singleline(text)
                .font(ui_font(UI_SIZE))
                .text_color(t.text)
                .background_color(t.bg_input)
                .margin(Margin::symmetric(10, 6)),
        );
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            actions.push(Action::CancelRename);
        } else if edit.lost_focus() {
            actions.push(Action::FinishRename {
                id: id.clone(),
                name: text.clone(),
            });
        } else if !edit.has_focus() {
            edit.request_focus();
        }
        return;
    }

    let response = ui.interact(
        rect,
        ui.scope_id().with(("project", &project.id)),
        Sense::click(),
    );
    let painter = ui.painter();
    row_background(painter, rect, active, response.hovered(), t);

    // Badge on the right: "needs you", else "N running", else how long ago the last
    // session was active.
    let running = app.running_in(&project.id);
    let missing = app.is_missing(&project.id);
    let (badge, color) = if app.needs_you_in(&project.id) > 0 {
        ("needs you".to_owned(), t.needs_you)
    } else if missing && running == 0 {
        ("folder gone".to_owned(), t.error)
    } else if running > 0 {
        (format!("{running} running"), t.running)
    } else if let Some(at) = app.last_activity(&project.id) {
        (ago_short(secs_since(at)), t.text_faint)
    } else {
        (String::new(), t.text_faint)
    };
    let badge = painter.layout_no_wrap(badge, ui_font(SMALL_SIZE), color);
    let badge_pos = pos2(
        rect.right() - 10.0 - badge.size().x,
        rect.center().y - badge.size().y / 2.0,
    );
    let mut used = badge.size().x + 10.0;
    if running > 0 {
        dot(painter, pos2(badge_pos.x - 8.0, rect.center().y), color);
        used += 12.0;
    }
    painter.galley(badge_pos, badge, color);

    let (font, color) = match (active, missing) {
        (true, false) => (strong_font(UI_SIZE), t.text),
        (true, true) => (strong_font(UI_SIZE), t.text_muted),
        (false, false) => (ui_font(UI_SIZE), t.text_secondary),
        (false, true) => (ui_font(UI_SIZE), t.text_faint),
    };
    let name = one_line(
        ui,
        &project.name,
        font,
        color,
        rect.width() - 12.0 - used - 12.0,
    );
    painter.galley(
        pos2(rect.left() + 12.0, rect.center().y - name.size().y / 2.0),
        name,
        color,
    );

    if response.clicked() {
        actions.push(project_click(&project.id, active));
    }
    response.context_menu(|ui| {
        if ui.button("Rename").clicked() {
            actions.push(Action::StartRename(project.id.clone()));
            ui.close();
        }
        if ui.button("Reveal in file manager").clicked() {
            actions.push(Action::RevealProject(project.id.clone()));
            ui.close();
        }
        let can_branch = branch_check(app, &project.id);
        let branch = ui.add_enabled(
            can_branch.is_ok(),
            Button::new("New session on its own branch…"),
        );
        let branch = match can_branch {
            Ok(()) => branch.on_hover_text(NEW_BRANCH_HOVER),
            Err(why) => branch.on_disabled_hover_text(why.reason()),
        };
        if branch.clicked() {
            actions.push(Action::OpenNewBranch(project.id.clone()));
            ui.close();
        }
        let block = remove_block(running, app.unsaved_in_project(&project.id));
        let remove = ui
            .add_enabled(block.is_none(), Button::new("Remove from Blaze"))
            .on_disabled_hover_text(block.unwrap_or_default())
            .on_hover_text("Blaze forgets the project. No files are deleted.");
        if remove.clicked() {
            actions.push(Action::RemoveProject(project.id.clone()));
            ui.close();
        }
    });
    response.on_hover_text(display_path(&project.path, app.home.as_deref()));
}

/// Why "Remove from Blaze" is greyed, if it is: running sessions, then unsaved files.
pub fn remove_block(running: usize, unsaved: usize) -> Option<&'static str> {
    if running > 0 {
        Some("Stop its running sessions first")
    } else if unsaved > 0 {
        Some("Save or close its unsaved files first")
    } else {
        None
    }
}

/// A click on a project row: the open project's row shows its project screen, another
/// row opens that project.
fn project_click(id: &str, active: bool) -> Action {
    if active {
        Action::ShowProjectScreen(id.to_owned())
    } else {
        Action::SelectProject(id.to_owned())
    }
}

/// Hover text of the buttons that start a session on its own branch.
pub const NEW_BRANCH_HOVER: &str = "New session on its own branch: its own folder and branch (a git worktree), so it can't overwrite another session's files";

/// Whether the project can have branch folders (as of its last listing).
pub fn branch_check(app: &App, project_id: &str) -> Result<(), CantBranch> {
    app.sessions
        .get(project_id)
        .map_or(Err(CantBranch::NotARepo), |s| s.can_branch)
}

fn sessions(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let Some(project) = app.active_project().cloned() else {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(16.0);
            ui.label(RichText::new("Add a project to see its sessions.").color(t.text_faint));
        });
        return;
    };

    ui.horizontal(|ui| {
        ui.add_space(16.0);
        let mut label = section_label(&format!("Sessions · {}", project.name), t);
        label.wrap.max_width = ui.available_width() - 16.0;
        label.wrap.max_rows = 1;
        label.wrap.overflow_character = Some('…');
        ui.label(label);
    });
    ui.add_space(8.0);
    let can_branch = branch_check(app, &project.id);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let new_width = 70.0;
        let branch_width = 36.0;
        let search_width = ui.available_width()
            - new_width
            - branch_width
            - 12.0
            - 2.0 * ui.spacing().item_spacing.x;
        if search_field(ui, &mut app.search, search_width).changed() {
            app.message_search.edited(std::time::Instant::now());
        }
        let new =
            accent_button(ui, "+ New").on_hover_text("Start a new Claude session in this project");
        if new.clicked() {
            actions.push(Action::NewSession);
        }
        let branch = ui
            .add_enabled_ui(can_branch.is_ok(), |ui| outlined_button(ui, "⎇+"))
            .inner;
        let branch = match can_branch {
            Ok(()) => branch.on_hover_text(NEW_BRANCH_HOVER),
            Err(why) => branch.on_disabled_hover_text(why.reason()),
        };
        if branch.clicked() {
            actions.push(Action::OpenNewBranch(project.id.clone()));
        }
    });
    ui.add_space(10.0);

    let data = app.sessions.get(&project.id);
    let live: Vec<LiveRef> = app
        .live
        .iter()
        .filter(|l| l.project == project.id)
        .map(|l| LiveRef {
            id: l.id(),
            running: l.running(),
            needs_you: l.needs_you(),
            finished: l.finished_unseen,
            started: l.started,
            title: &l.title,
            folder_branch: data
                .and_then(|d| d.folders.iter().find(|f| same_path(&f.path, &l.folder)))
                .map(|f| f.label()),
        })
        .collect();
    let rows = session_rows(
        data.map(|d| d.list.as_slice()).unwrap_or(&[]),
        &live,
        &app.search,
        data.and_then(|d| d.branch.as_deref()),
        &app.message_search.found,
        data.map(|d| d.folders.as_slice()).unwrap_or(&[]),
    );
    let loaded = data.is_some_and(|d| d.loaded);
    let selected = app.selected_session(&project.id).map(str::to_owned);

    ScrollArea::vertical()
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            for (label, group) in [("Running", &rows.running), ("Earlier", &rows.earlier)] {
                if group.is_empty() {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(section_label(label, t));
                });
                ui.add_space(2.0);
                for row in group {
                    let menu = row.folder_branch.as_ref().and_then(|_| {
                        app.folder_menu(&project.id, &app.session_folder(&project.id, &row.id))
                    });
                    session_row(
                        ui,
                        row,
                        selected.as_deref() == Some(row.id.as_str()),
                        app.usage.get(&row.id),
                        menu.as_ref(),
                        actions,
                    );
                }
                ui.add_space(10.0);
            }
            if !rows.in_messages.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(section_label("In messages", t));
                });
                ui.add_space(2.0);
                for row in &rows.in_messages {
                    let menu = row.folder_branch.as_ref().and_then(|_| {
                        app.folder_menu(&project.id, &app.session_folder(&project.id, &row.id))
                    });
                    session_row(
                        ui,
                        row,
                        selected.as_deref() == Some(row.id.as_str()),
                        app.usage.get(&row.id),
                        menu.as_ref(),
                        actions,
                    );
                }
                ui.add_space(10.0);
            }
            let searching = app.message_search.busy(&app.search);
            if searching {
                let line = progress_text(app.message_search.done, app.message_search.of);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new(line).size(SMALL_SIZE).color(t.text_faint));
                });
                ui.add_space(6.0);
            }
            let nothing =
                rows.running.is_empty() && rows.earlier.is_empty() && rows.in_messages.is_empty();
            if nothing && !searching {
                let text = if !loaded {
                    "Loading sessions…".to_owned()
                } else if !app.search.trim().is_empty() {
                    format!("No sessions match “{}”.", app.search.trim())
                } else {
                    "No sessions here yet. Start one with + New.".to_owned()
                };
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(16.0);
                    ui.label(RichText::new(text).color(t.text_faint));
                });
            }
        });
}

/// One session in the list. Its cost ("$4.10", from `usage`) goes at the right end of the
/// meta line; hovering it shows the breakdown and what the price means.
fn session_row(
    ui: &mut Ui,
    row: &Row,
    selected: bool,
    usage: Option<&blaze_sessions::Usage>,
    folder_menu: Option<&FolderMenu>,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let preview = row
        .preview
        .as_deref()
        .filter(|p| row.running && !p.is_empty());
    let height = if preview.is_some() || row.snippet.is_some() {
        70.0
    } else {
        52.0
    };
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let rect = outer.shrink2(vec2(8.0, 2.0));
    let response = ui.interact(
        rect,
        ui.scope_id().with(("session", &row.id)),
        Sense::click(),
    );

    let painter = ui.painter();
    row_background(painter, rect, selected, response.hovered(), t);
    if selected {
        painter.rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0, t.border_input),
            StrokeKind::Inside,
        );
    }

    let x = rect.left() + 24.0;
    let width = rect.right() - 10.0 - x;
    let mut y = rect.top() + 8.0;
    if row.running {
        let center = pos2(rect.left() + 13.0, y + 8.0);
        if row.needs_you {
            dot(painter, center, t.needs_you);
        } else if row.finished {
            check_mark(painter, center, t.running);
        } else {
            dot(painter, center, t.running);
        }
    }
    let (font, color) = if row.running {
        (strong_font(UI_SIZE), t.text)
    } else {
        (ui_font(UI_SIZE), t.text_secondary)
    };
    painter.galley(
        pos2(x, y),
        one_line(ui, &row.title, font, color, width),
        color,
    );
    y += 19.0;
    if let Some(p) = preview {
        painter.galley(
            pos2(x, y),
            one_line(ui, p, ui_font(12.0), t.text_muted, width),
            t.text_muted,
        );
        y += 18.0;
    } else if let Some((text, ranges)) = &row.snippet {
        let job = snippet_job(text, ranges, t, width);
        painter.galley(pos2(x, y), ui.painter().layout_job(job), t.text_muted);
        y += 18.0;
    }
    let when = match row.when {
        When::Started(at) => started(local(at)),
        When::LastActive(at) => session_when(local(at), local(SystemTime::now())),
    };
    let meta = meta_text(
        row.branch.as_deref(),
        row.folder_branch.is_some(),
        &when,
        row.matches,
    );
    let mut meta_width = width;
    let mut cost_rect = None;
    if let Some((u, cost)) = usage.and_then(|u| Some((u, crate::usage_text::short(u)?))) {
        let galley = painter.layout_no_wrap(cost, ui_font(SMALL_SIZE), t.text_faint);
        let right = x + width;
        meta_width = (width - galley.size().x - 8.0).max(0.0);
        let at = pos2(right - galley.size().x, y + 1.0);
        cost_rect = Some((u, Rect::from_min_size(at, galley.size())));
        painter.galley(at, galley, t.text_faint);
    }
    painter.galley(
        pos2(x, y + 1.0),
        one_line(ui, &meta, ui_font(SMALL_SIZE), t.text_faint, meta_width),
        t.text_faint,
    );

    if let Some((u, rect)) = cost_rect {
        let id = ui.scope_id().with(("session_cost", &row.id));
        ui.interact(rect, id, Sense::hover())
            .on_hover_text(crate::usage_text::hover(u));
    }

    if response.clicked() {
        actions.push(Action::SelectSession(row.id.clone()));
    }
    response.context_menu(|ui| {
        let open = if row.running { "Show" } else { "Resume" };
        if ui.button(open).clicked() {
            actions.push(Action::Resume(row.id.clone()));
            ui.close();
        }
        if ui
            .button("Fork")
            .on_hover_text("Resume a copy under a new session ID")
            .clicked()
        {
            actions.push(Action::Fork(row.id.clone()));
            ui.close();
        }
        if ui.button("Copy session ID").clicked() {
            actions.push(Action::CopyId(row.id.clone()));
            ui.close();
        }
        if row.running && ui.button("Stop").clicked() {
            actions.push(Action::Stop(row.id.clone()));
            ui.close();
        }
        if let Some(menu) = folder_menu {
            ui.separator();
            if folder_buttons(ui, menu, "Remove folder…", actions) {
                ui.close();
            }
        }
    });
}

/// A row's grey line: "main · today 11:05", with " · 3 matches" when a message search
/// found it.
fn meta_text(branch: Option<&str>, own_folder: bool, when: &str, matches: usize) -> String {
    let mut meta = match branch {
        Some(branch) if own_folder => format!("⎇ {branch} · {when}"),
        Some(branch) => format!("{branch} · {when}"),
        None => when.to_owned(),
    };
    match matches {
        0 => {}
        1 => meta.push_str(" · 1 match"),
        n => meta.push_str(&format!(" · {n} matches")),
    }
    meta
}

/// The line under the session groups while messages are being searched.
fn progress_text(done: usize, of: usize) -> String {
    if of == 0 {
        return "Searching messages…".to_owned();
    }
    format!("Searching messages… {done} of {of}")
}

/// A message snippet on one line: the matches in bold, the rest muted.
fn snippet_job(
    text: &str,
    ranges: &[std::ops::Range<usize>],
    t: &Colors,
    width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat::simple(ui_font(12.0), t.text_muted);
    let bold = egui::TextFormat::simple(strong_font(12.0), t.text);
    let mut at = 0;
    for r in ranges {
        let fits = at <= r.start
            && r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end);
        if !fits {
            continue;
        }
        job.append(&text[at..r.start], 0.0, plain.clone());
        job.append(&text[r.clone()], 0.0, bold.clone());
        at = r.end;
    }
    job.append(&text[at..], 0.0, plain);
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job
}

/// The footer button's text for each setting.
fn theme_label(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "◐ System",
        ThemeChoice::Light => "☀ Light",
        ThemeChoice::Dark => "☾ Dark",
    }
}

/// What the next click does.
fn theme_tooltip(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "Follows your system setting. Click for Light.",
        ThemeChoice::Light => "Always light. Click for Dark.",
        ThemeChoice::Dark => "Always dark. Click to follow your system.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each half has a painted icon (`</>` and `>_`) in its label's color.
    #[test]
    fn clicking_the_open_project_shows_its_project_screen() {
        assert_eq!(
            project_click("p1", true),
            Action::ShowProjectScreen("p1".into())
        );
        assert_eq!(
            project_click("p2", false),
            Action::SelectProject("p2".into())
        );
    }

    #[test]
    fn a_branch_folder_row_shows_the_branch_mark() {
        assert_eq!(
            meta_text(Some("fix-login"), true, "today 11:05", 0),
            "⎇ fix-login · today 11:05"
        );
        assert_eq!(
            meta_text(Some("main"), false, "today 10:02", 0),
            "main · today 10:02"
        );
    }

    #[test]
    fn the_switch_has_an_icon_on_each_side() {
        for pref in [egui::ThemePreference::Light, egui::ThemePreference::Dark] {
            for shown in [Mode::Code, Mode::Ssh] {
                let mut t = None;
                let shapes = crate::testutil::shapes(pref, |ui| {
                    t = Some(colors(ui));
                    ui.set_width(276.0);
                    switch(ui, shown, &mut Vec::new());
                });
                let t = t.unwrap();
                let selected = crate::testutil::line_count(&shapes, t.accent);
                let other = crate::testutil::line_count(&shapes, t.text_muted);
                // </> is 5 strokes, >_ is 3.
                let (want_selected, want_other) = match shown {
                    Mode::Code => (5, 3),
                    Mode::Ssh => (3, 5),
                };
                assert_eq!(
                    (selected, other),
                    (want_selected, want_other),
                    "{pref:?} {shown:?}"
                );
            }
        }
    }

    #[test]
    fn a_finished_session_shows_a_check_not_a_dot() {
        use crate::testutil::{circle_count, line_count};
        for (finished, want_dots, want_lines) in [(false, 1, 0), (true, 0, 2)] {
            let row = Row {
                id: "a".into(),
                title: "Fix retries".into(),
                preview: None,
                branch: None,
                when: When::Started(std::time::SystemTime::now()),
                running: true,
                needs_you: false,
                finished,
                matches: 0,
                snippet: None,
                folder_branch: None,
            };
            let mut t = None;
            let shapes = crate::testutil::shapes(egui::ThemePreference::Dark, |ui| {
                t = Some(colors(ui));
                ui.set_width(276.0);
                session_row(ui, &row, false, None, None, &mut Vec::new());
            });
            let t = t.unwrap();
            assert_eq!(circle_count(&shapes, t.running), want_dots, "{finished}");
            assert_eq!(line_count(&shapes, t.running), want_lines, "{finished}");
        }
    }

    #[test]
    fn footer_counts_what_is_shown() {
        assert_eq!(running_text(Mode::Code, 0), "Nothing running");
        assert_eq!(running_text(Mode::Code, 2), "2 running");
        assert_eq!(running_text(Mode::Ssh, 0), "Nothing connected");
        assert_eq!(running_text(Mode::Ssh, 1), "1 connected");
    }

    #[test]
    fn the_theme_button_cycles_system_light_dark() {
        let order: Vec<_> = std::iter::successors(Some(ThemeChoice::System), |t| Some(t.next()))
            .take(4)
            .collect();
        assert_eq!(
            order,
            [
                ThemeChoice::System,
                ThemeChoice::Light,
                ThemeChoice::Dark,
                ThemeChoice::System
            ]
        );
        assert_eq!(theme_label(ThemeChoice::System), "◐ System");
        assert_eq!(theme_label(ThemeChoice::Light), "☀ Light");
        assert_eq!(theme_label(ThemeChoice::Dark), "☾ Dark");
    }

    #[test]
    fn the_bundled_fonts_draw_the_theme_symbols() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        // The fonts take effect from the next frame.
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        for symbol in ["◐", "☀", "☾"] {
            let found = ctx.fonts_mut(|f| f.has_glyphs(&ui_font(SMALL_SIZE), symbol));
            assert!(found, "{symbol}");
        }
    }

    /// The footer's texts (ink bounds) drawn in a `width`-wide row, left to right.
    fn footer_texts(footer: &Footer, width: f32) -> Vec<(String, egui::Rect)> {
        let area = egui::Rect::from_min_size(egui::pos2(16.0, 0.0), vec2(width, 36.0));
        let shapes = crate::testutil::shapes(egui::ThemePreference::Light, |ui| {
            let layout = Layout::left_to_right(Align::Center);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(layout), |ui| {
                footer_row(ui, footer, &mut Vec::new());
            });
        });
        let mut texts: Vec<(String, egui::Rect)> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect();
        texts.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        for (text, rect) in &texts {
            assert!(
                rect.left() >= area.left() - 0.5 && rect.right() <= area.right() + 0.5,
                "{text:?} at {rect:?} is outside {area:?}"
            );
        }
        for pair in texts.windows(2) {
            let ((a, ra), (b, rb)) = (&pair[0], &pair[1]);
            assert!(
                rb.left() - ra.right() >= 2.0,
                "{a:?} and {b:?} touch: {ra:?} {rb:?}"
            );
        }
        texts
    }

    #[test]
    fn the_footer_fits_a_narrow_sidebar() {
        const MB: u64 = 1024 * 1024;
        // The narrowest sidebar (240) less its margins, with everything busy.
        let busy = Footer {
            mode: Mode::Code,
            running: 12,
            waiting: 3,
            memory: Some(1023 * MB),
            theme: ThemeChoice::System,
        };
        footer_texts(&busy, 208.0);
        // The default width (300) has room for the memory readout.
        let idle = Footer {
            mode: Mode::Code,
            running: 0,
            waiting: 0,
            memory: Some(1023 * MB),
            theme: ThemeChoice::System,
        };
        let texts = footer_texts(&idle, 268.0);
        assert!(texts.iter().any(|(t, _)| t == "1023 MB"), "{texts:?}");
        // The SSH side's count fits too.
        let ssh = Footer {
            mode: Mode::Ssh,
            running: 12,
            waiting: 0,
            memory: Some(1023 * MB),
            theme: ThemeChoice::System,
        };
        let texts = footer_texts(&ssh, 208.0);
        assert!(texts.iter().any(|(t, _)| t == "12 connected"), "{texts:?}");
    }

    /// An Earlier row with branch "main", drawn 276 wide. Returns the painted texts (text,
    /// ink bounds) and the row's right edge.
    /// Opus 5.5 at $4.10.
    fn some_usage() -> blaze_sessions::Usage {
        use blaze_sessions::prices::Tokens;
        use blaze_sessions::usage::ModelTotals;
        let totals = ModelTotals {
            tokens: Tokens {
                input: 1_000,
                ..Tokens::default()
            },
            cost: 4.10,
            priced: true,
        };
        blaze_sessions::Usage {
            models: [("Opus 5.5".to_owned(), totals)].into(),
        }
    }

    fn earlier_row() -> Row {
        Row {
            id: "a".into(),
            title: "Fix retries".into(),
            preview: None,
            branch: Some("main".into()),
            when: When::LastActive(std::time::SystemTime::now()),
            running: false,
            needs_you: false,
            finished: false,
            matches: 0,
            snippet: None,
            folder_branch: None,
        }
    }

    #[test]
    fn the_row_cost_says_on_hover_what_the_price_means() {
        let u = some_usage();
        let row = earlier_row();
        let (ctx, _) = crate::testutil::ready_ctx();
        let mut draw = |ui: &mut Ui| {
            ui.set_width(276.0);
            session_row(ui, &row, false, Some(&u), None, &mut Vec::new());
        };
        let shown = crate::testutil::frame_at(&ctx, 1.0, Vec::new(), &mut draw);
        let at = crate::testutil::text_center(&shown, "$4.10").expect("the cost");
        crate::testutil::frame_at(&ctx, 2.0, vec![egui::Event::PointerMoved(at)], &mut draw);
        crate::testutil::frame_at(&ctx, 4.0, Vec::new(), &mut draw);
        let hovered = crate::testutil::frame_at(&ctx, 6.0, Vec::new(), &mut draw);
        let tip = crate::testutil::flat_shapes(&hovered).into_iter().any(
            |s| matches!(s, egui::Shape::Text(t) if t.galley.text().contains("at API prices")),
        );
        assert!(tip, "a tooltip explains the cost");
    }

    fn earlier_row_texts(
        usage: Option<&blaze_sessions::Usage>,
    ) -> (Vec<(String, egui::Rect)>, f32) {
        let row = Row {
            id: "a".into(),
            title: "Fix retries".into(),
            preview: None,
            branch: Some("main".into()),
            when: When::LastActive(std::time::SystemTime::now()),
            running: false,
            needs_you: false,
            finished: false,
            matches: 0,
            snippet: None,
            folder_branch: None,
        };
        let mut right = 0.0;
        let shapes = crate::testutil::shapes(egui::ThemePreference::Dark, |ui| {
            ui.set_width(276.0);
            right = ui.max_rect().right() - 8.0;
            session_row(ui, &row, false, usage, None, &mut Vec::new());
        });
        let texts = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect();
        (texts, right)
    }

    #[test]
    fn the_cost_sits_right_aligned_on_the_meta_line() {
        let u = some_usage();
        let (texts, right) = earlier_row_texts(Some(&u));
        let (_, cost) = texts.iter().find(|(t, _)| t == "$4.10").expect("the cost");
        let (_, meta) = texts
            .iter()
            .find(|(t, _)| t.starts_with("main · "))
            .expect("the meta line");
        assert!(right - cost.right() <= 12.0, "{cost:?} vs {right}");
        assert!(
            (cost.center().y - meta.center().y).abs() <= 2.0,
            "{cost:?} {meta:?}"
        );
        assert!(meta.right() < cost.left(), "{meta:?} runs into {cost:?}");
    }

    #[test]
    fn no_cost_draws_no_cost_text() {
        let (texts, _) = earlier_row_texts(None);
        assert!(texts.iter().all(|(t, _)| !t.starts_with('$')), "{texts:?}");
    }

    #[test]
    fn the_progress_line_shows_while_searching() {
        assert_eq!(progress_text(40, 120), "Searching messages… 40 of 120");
        // Before the search starts (typing pause), no count.
        assert_eq!(progress_text(0, 0), "Searching messages…");
    }

    #[test]
    fn a_message_row_names_its_match_count() {
        assert_eq!(
            meta_text(Some("main"), false, "today 11:05", 3),
            "main · today 11:05 · 3 matches"
        );
        assert!(meta_text(Some("main"), false, "today 11:05", 1).ends_with("· 1 match"));
        assert_eq!(meta_text(None, false, "today 11:05", 0), "today 11:05");
    }

    #[test]
    fn remove_is_blocked_by_unsaved_files() {
        assert_eq!(
            remove_block(0, 1),
            Some("Save or close its unsaved files first")
        );
        assert_eq!(remove_block(1, 1), Some("Stop its running sessions first"));
        assert_eq!(remove_block(0, 0), None);
    }
}
