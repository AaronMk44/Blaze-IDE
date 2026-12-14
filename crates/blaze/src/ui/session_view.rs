//! Center: the selected session's header and terminal, or an empty state
//! (BLAZE_SPEC.md §4.2).

use blaze_term::{FileLinks, LinkTarget, TermFont, Terminal, TerminalView};
use egui::{
    Align, CentralPanel, Frame, Layout, Margin, Panel, Response, RichText, Sense, Ui, pos2, vec2,
};

use crate::app::{Action, App};
use crate::config::Project;
use crate::files::listing::from_relative;
use crate::files::project::{ProjectFiles, root_text};
use crate::theme::*;
use crate::ui::widgets::*;

pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) {
    if let Some(notice) = app.notice.clone() {
        notice_bar(ui, &notice, actions);
    }
    let Some(project) = app.active_project().cloned() else {
        welcome(ui, actions);
        return;
    };
    // The remembered session may be gone (deleted file, removed project).
    let selected = app
        .selected_session(&project.id)
        .filter(|id| app.live_index(id).is_some() || app.meta(&project.id, id).is_some())
        .map(str::to_owned);
    let live = selected
        .as_deref()
        .is_some_and(|id| app.live_index(id).is_some());
    if app.is_missing(&project.id) && !live {
        missing_folder(app, ui, &project, actions);
        return;
    }
    // The terminal panel goes first: it takes the bottom of what the header and terminal
    // share.
    if app.shells.get(&project.id).is_some_and(|tabs| tabs.open) {
        crate::ui::shell_panel::show(app, ui, &project.id, actions);
    }
    match selected {
        None => no_session(app, ui, &project, actions),
        Some(id) => {
            header(app, ui, &project, &id, actions);
            body(app, ui, &project, &id, actions);
        }
    }
}

pub(crate) fn notice_bar(ui: &mut Ui, text: &str, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Panel::top("notice")
        .frame(
            Frame::new()
                .fill(t.bad_fill)
                .inner_margin(Margin::symmetric(16, 8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        actions.push(Action::DismissNotice);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(text).color(t.error)).wrap());
                    });
                });
            });
        });
}

fn header(app: &App, ui: &mut Ui, project: &Project, id: &str, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let live = app.live_index(id).map(|i| &app.live[i]);
    let meta = app.meta(&project.id, id);
    let running = live.is_some_and(|l| l.running());
    let stopping = live.is_some_and(|l| l.stopping());
    let title = meta
        .map(|m| m.title.clone())
        .or_else(|| live.map(|l| l.title.clone()))
        .unwrap_or_default();
    let branch = meta
        .and_then(|m| m.git_branch.clone())
        .or_else(|| app.sessions.get(&project.id).and_then(|s| s.branch.clone()));
    let mode = match live {
        Some(l) if l.running() => l.launch.mode.label(),
        _ => "not running",
    };
    let short_id: String = id.chars().take(8).collect();
    let sub = match branch {
        Some(b) => format!("⎇ {b} · {short_id} · {mode}"),
        None => format!("{short_id} · {mode}"),
    };

    Panel::top("session_header")
        .exact_size(52.0)
        .frame(Frame::new().fill(t.bg_window).inner_margin(Margin {
            left: 18,
            right: 14,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if stopping {
                    ui.add_enabled(
                        false,
                        egui::Button::new("Stopping…").min_size(vec2(0.0, 30.0)),
                    );
                } else if running {
                    if outlined_button(ui, "Stop").clicked() {
                        actions.push(Action::Stop(id.to_owned()));
                    }
                } else if meta.is_some() && outlined_button(ui, "Resume").clicked() {
                    actions.push(Action::Resume(id.to_owned()));
                }
                if meta.is_some()
                    && outlined_button(ui, "Fork")
                        .on_hover_text("Resume a copy under a new session ID")
                        .clicked()
                {
                    actions.push(Action::Fork(id.to_owned()));
                }
                if outlined_button(ui, ">_")
                    .on_hover_text("Terminal (Ctrl+Shift+`)")
                    .clicked()
                {
                    actions.push(Action::ToggleShells);
                }

                let rest = ui.available_rect_before_wrap();
                let painter = ui.painter();
                let mut x = rest.left();
                if running {
                    let waiting = live.is_some_and(|l| l.needs_you());
                    let color = if waiting { t.needs_you } else { t.running };
                    dot(painter, pos2(x + 3.0, rest.center().y - 8.0), color);
                    x += 14.0;
                }
                let width = rest.right() - 12.0 - x;
                let title = one_line(ui, &title, strong_font(14.0), t.text, width);
                painter.galley(pos2(x, rest.center().y - 17.0), title, t.text);
                let sub = one_line(ui, &sub, mono_font(11.5), t.text_faint, width);
                painter.galley(pos2(x, rest.center().y + 3.0), sub, t.text_faint);
            });
        });
}

fn body(app: &mut App, ui: &mut Ui, project: &Project, id: &str, actions: &mut Vec<Action>) {
    let has_meta = app.meta(&project.id, id).is_some();
    CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
        terminal_frame_ui(ui, |ui| {
            let Some(i) = app.live_index(id) else {
                not_running(ui, id, has_meta, actions);
                return;
            };
            if !app.live[i].running() {
                ended_banner(ui, id, has_meta, app.live[i].term.exit_code(), actions);
            }
            let modal = app.modal_open();
            let term = &mut app.live[i].term;
            let wants_focus = app.focus_terminal || ui.ctx().memory(|m| m.focused().is_none());
            if wants_focus
                && !modal
                && app.add.is_none()
                && app.renaming.is_none()
                && app.quick_open.is_none()
            {
                ui.ctx()
                    .memory_mut(|m| m.request_focus(TerminalView::id(term)));
                app.focus_terminal = false;
            }
            let files = app.files.get(&project.id);
            show_terminal(ui, term, &app.font, files, &project.id, actions);
        });
    });
}

/// A terminal whose links work: Ctrl+click opens web links in the browser and project
/// files in a code tab. Used for Claude's terminal and the plain ones under it.
pub(crate) fn show_terminal(
    ui: &mut Ui,
    term: &mut Terminal,
    font: &TermFont,
    files: Option<&ProjectFiles>,
    project_id: &str,
    actions: &mut Vec<Action>,
) -> Response {
    // Paths count as links only once the project's file list is known.
    let root = files.map(|pf| pf.tree.root.clone());
    let index = files.and_then(|pf| pf.index.clone());
    let root_text = root.as_deref().map(root_text);
    let find = |path: &str| index.as_ref().and_then(|all| all.find(path));
    let mut view = TerminalView::new(term, font);
    if let Some(root) = root_text.as_deref()
        && index.is_some()
    {
        view = view.file_links(FileLinks { root, find: &find });
    }
    let response = view.show(ui);

    match term.take_link_click() {
        Some(LinkTarget::Web(url)) => actions.push(Action::OpenWeb(url)),
        Some(LinkTarget::File(file)) => {
            if let Some(root) = &root {
                let path = from_relative(root, &file.path);
                actions.push(Action::OpenFileAt(path, file.line));
            }
        }
        None => {}
    }
    // Holding Ctrl over the terminal: make sure the file list is there and fresh.
    if ui.input(|i| i.modifiers.command) && response.contains_pointer() {
        actions.push(Action::WantFileIndex(project_id.to_owned()));
    }
    response
}

/// "Session ended — Resume", above the kept terminal contents.
fn ended_banner(
    ui: &mut Ui,
    id: &str,
    has_meta: bool,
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
                ui.label(RichText::new(format!("Session ended{code} —")).color(t.text_muted));
                if has_meta {
                    if ui.link(RichText::new("Resume").color(t.accent)).clicked() {
                        actions.push(Action::Resume(id.to_owned()));
                    }
                } else if ui
                    .link(RichText::new("Start a new session").color(t.accent))
                    .clicked()
                {
                    actions.push(Action::NewSession);
                }
            });
        });
    ui.add_space(6.0);
}

fn not_running(ui: &mut Ui, id: &str, has_meta: bool, actions: &mut Vec<Action>) {
    let t = colors(ui);
    centered(ui, |ui| {
        ui.label(
            RichText::new("This session isn't running.")
                .font(strong_font(15.0))
                .color(t.text),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("Resume it to pick up where you left off, or fork a copy.")
                .color(t.text_faint),
        );
        ui.add_space(14.0);
        if has_meta {
            if accent_button(ui, "Resume session").clicked() {
                actions.push(Action::Resume(id.to_owned()));
            }
            ui.add_space(4.0);
            if text_button(ui, "Fork a copy", t.text_secondary).clicked() {
                actions.push(Action::Fork(id.to_owned()));
            }
        }
    });
}

fn no_session(app: &App, ui: &mut Ui, project: &Project, actions: &mut Vec<Action>) {
    let t = colors(ui);
    CentralPanel::default().frame(Frame::new().fill(t.bg_window)).show(ui, |ui| {
        centered(ui, |ui| {
            ui.label(RichText::new(&project.name).font(strong_font(18.0)).color(t.text));
            ui.add_space(4.0);
            let count = app.sessions.get(&project.id).map(|s| s.list.len()).unwrap_or(0);
            let hint = match count {
                0 => "No Claude sessions here yet.".to_owned(),
                1 => "Pick the session on the left to resume it, or start a new one.".to_owned(),
                n => format!("Pick one of the {n} sessions on the left to resume it, or start a new one."),
            };
            ui.label(RichText::new(hint).color(t.text_faint));
            ui.add_space(14.0);
            if accent_button(ui, "+ New session").clicked() {
                actions.push(Action::NewSession);
            }
            if let Err(e) = &app.claude {
                ui.add_space(10.0);
                ui.label(RichText::new(e).color(t.error));
            }
            ui.add_space(22.0);
            shortcut_hints(ui);
            ui.add_space(14.0);
            ui.label(
                RichText::new("Right-click a session to fork it or copy its ID. Running sessions keep running when you switch.")
                    .size(SMALL_SIZE)
                    .color(t.text_faint),
            );
        });
    });
}

/// The keyboard shortcuts, one per line.
fn shortcut_hints(ui: &mut Ui) {
    let t = colors(ui);
    let ctrl = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    let rows = [
        (format!("{ctrl}N"), "new session"),
        (format!("{ctrl}P"), "find a file"),
        (format!("{ctrl}1…9"), "switch project"),
        (format!("{ctrl}B"), "show or hide files"),
        (format!("{ctrl}W"), "close the code tab"),
        (format!("{ctrl}`"), "show or hide the terminal panel"),
        (
            format!("{ctrl}Shift+[ ]"),
            "previous / next running session",
        ),
    ];
    for (keys, what) in rows {
        let mut job = egui::text::LayoutJob::default();
        let key_format = egui::TextFormat::simple(mono_font(SMALL_SIZE), t.text_secondary);
        job.append(&keys, 0.0, key_format);
        let text_format = egui::TextFormat::simple(ui_font(SMALL_SIZE), t.text_faint);
        job.append(what, 8.0, text_format);
        ui.label(job);
    }
    if !cfg!(target_os = "macos") {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Inside a terminal add Shift (Ctrl+Shift+N, P, B, W, `): the terminal uses the Ctrl ones.")
                .size(SMALL_SIZE)
                .color(t.text_faint),
        );
    }
}

/// The project's folder was deleted or moved.
fn missing_folder(app: &App, ui: &mut Ui, project: &Project, actions: &mut Vec<Action>) {
    let t = colors(ui);
    CentralPanel::default().frame(Frame::new().fill(t.bg_window)).show(ui, |ui| {
        centered(ui, |ui| {
            ui.label(RichText::new(&project.name).font(strong_font(18.0)).color(t.text));
            ui.add_space(4.0);
            ui.label(RichText::new("This project's folder is gone.").color(t.error));
            ui.add_space(8.0);
            let path = crate::project_info::display_path(&project.path, app.home.as_deref());
            ui.label(RichText::new(path).font(mono_font(MONO_SIZE)).color(t.text_secondary));
            ui.add_space(8.0);
            ui.label(
                RichText::new("It was deleted, moved or renamed, or its drive isn't connected. Blaze looks again every 30 seconds. Your Claude sessions are untouched.")
                    .color(t.text_faint),
            );
            ui.add_space(16.0);
            if app.running_in(&project.id) == 0
                && outlined_button(ui, "Remove from Blaze")
                    .on_hover_text("Blaze forgets the project. No files are deleted.")
                    .clicked()
            {
                actions.push(Action::RemoveProject(project.id.clone()));
            }
        });
    });
}

fn welcome(ui: &mut Ui, actions: &mut Vec<Action>) {
    let t = colors(ui);
    CentralPanel::default().frame(Frame::new().fill(t.bg_window)).show(ui, |ui| {
        centered(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            crate::logo::paint_bolt(ui.painter(), rect);
            ui.add_space(10.0);
            ui.label(RichText::new("Welcome to Blaze").font(strong_font(20.0)).color(t.text));
            ui.add_space(4.0);
            ui.label(
                RichText::new("Add a project folder. Any Claude sessions you've already run there show up straight away.")
                    .color(t.text_faint),
            );
            ui.add_space(16.0);
            if accent_button(ui, "+ Add project").clicked() {
                actions.push(Action::OpenAddProject);
            }
        });
    });
}

/// Content centered in the available space, about a third of the way down.
pub(crate) fn centered(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.33 - 60.0).max(24.0));
        ui.set_max_width(460.0);
        add(ui);
    });
}

/// The terminal's dark frame: always the dark style, whatever the window's theme.
pub(crate) fn terminal_frame_ui(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        use_dark(ui);
        let t = colors(ui);
        Frame::new()
            .fill(t.bg_terminal)
            .inner_margin(Margin {
                left: 14,
                right: 6,
                top: 8,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                add(ui)
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{has_fill, has_text_color, shapes};
    use egui::ThemePreference;

    #[test]
    fn the_welcome_screen_follows_the_theme() {
        for (pref, set) in [
            (ThemePreference::Light, &LIGHT),
            (ThemePreference::Dark, &DARK),
        ] {
            let s = shapes(pref, |ui| welcome(ui, &mut Vec::new()));
            assert!(has_fill(&s, set.bg_window), "{pref:?}");
            assert!(has_text_color(&s, set.text), "{pref:?}");
        }
    }

    #[test]
    fn the_terminal_frame_stays_dark_in_a_light_window() {
        let s = shapes(ThemePreference::Light, |ui| {
            terminal_frame_ui(ui, |ui| not_running(ui, "id", true, &mut Vec::new()));
        });
        assert!(has_fill(&s, DARK.bg_terminal));
        assert!(has_text_color(&s, DARK.text)); // "This session isn't running."
        assert!(has_fill(&s, DARK.accent)); // the Resume button
        assert!(
            !has_text_color(&s, LIGHT.text),
            "light text inside the dark frame"
        );
    }
}
