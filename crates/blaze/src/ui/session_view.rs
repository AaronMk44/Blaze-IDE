//! Center: the selected session's header and terminal, or an empty state
//! (BLAZE_SPEC.md §4.2).

use blaze_term::{FileLinks, LinkTarget, TermFont, Terminal, TerminalView};
use egui::{
    Align, CentralPanel, Frame, Id, Layout, Margin, Panel, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};

use crate::app::{Action, App};
use crate::config::Project;
use crate::files::find::{FindBar, pattern};
use crate::files::listing::from_relative;
use crate::files::project::{ProjectFiles, root_text};
use crate::theme::*;
use crate::ui::branch_dialogs::{folder_buttons, folder_line};
use crate::ui::find_bar::{self, BarEvent, count_text};
use crate::ui::sidebar::{NEW_BRANCH_HOVER, branch_check};
use crate::ui::widgets::*;
use crate::usage_text::{hover, lines, project_line, short};
use blaze_sessions::messages::{FileMatches, MessageHit, Who};

/// The find bar floating over a terminal's top-right corner, this far in.
const BAR_INSET: f32 = 8.0;
/// Its size: what the row (box, count, Aa, up, down, close) needs.
const BAR_SIZE: egui::Vec2 = vec2(430.0, 34.0);
/// A terminal is searched once typing in its bar pauses this long (seconds): a long
/// scrollback takes a while to search.
const TYPE_PAUSE: f64 = 0.15;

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
    let usage = app.usage.get(id).filter(|u| !u.is_empty());
    let cost = usage.and_then(short);
    let sub = header_sub(branch.as_deref(), &short_id, mode, cost.as_deref());
    let folder_menu = app.folder_menu(&project.id, &app.session_folder(&project.id, id));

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
                if let Some(menu) = &folder_menu {
                    let text = format!("⎇ {} ▾", menu.folder.label());
                    ui.menu_button(text, |ui| {
                        if folder_buttons(ui, menu, "Remove folder…", actions) {
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text("This session works in its own branch folder");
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
                let sub_rect = Rect::from_min_size(pos2(x, rest.center().y + 3.0), sub.size());
                painter.galley(sub_rect.min, sub, t.text_faint);
                if let Some(u) = usage {
                    ui.interact(sub_rect, ui.scope_id().with("session_cost"), Sense::hover())
                        .on_hover_text(hover(u));
                }
            });
        });
}

/// The header's grey line: "⎇ main · 1a2b3c4d · running · ≈ $4.10". `cost` is what
/// [`short`] gives: a cost gets "≈", a token count doesn't.
fn header_sub(branch: Option<&str>, short_id: &str, mode: &str, cost: Option<&str>) -> String {
    let mut sub = match branch {
        Some(b) => format!("⎇ {b} · {short_id} · {mode}"),
        None => format!("{short_id} · {mode}"),
    };
    match cost {
        Some(c) if c.contains('$') => sub.push_str(&format!(" · ≈ {c}")),
        Some(c) => sub.push_str(&format!(" · {c}")),
        None => {}
    }
    sub
}

fn body(app: &mut App, ui: &mut Ui, project: &Project, id: &str, actions: &mut Vec<Action>) {
    let has_meta = app.meta(&project.id, id).is_some();
    CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
        terminal_frame_ui(ui, |ui| {
            let Some(i) = app.live_index(id) else {
                let searching = !app.search.trim().is_empty();
                let extra = PaneExtra {
                    usage: app.usage.get(id),
                    matches: app.message_search.found.get(id).filter(|_| searching),
                };
                not_running(ui, id, has_meta, &extra, actions);
                return;
            };
            if !app.live[i].running() {
                ended_banner(ui, id, has_meta, app.live[i].term.exit_code(), actions);
            }
            let modal = app.modal_open();
            let files_key = app.shown_files_key();
            let term = &mut app.live[i].term;
            let wants_focus = app.focus_terminal || ui.ctx().memory(|m| m.focused().is_none());
            let grab = wants_focus
                && !modal
                && app.add.is_none()
                && app.renaming.is_none()
                && app.quick_open.is_none();
            if grab {
                app.focus_terminal = false;
            }
            let files = files_key.as_deref().and_then(|key| app.files.get(key));
            let bar = app.term_find.entry(term.id()).or_default();
            let key = files_key.as_deref();
            show_terminal(ui, term, bar, grab, &app.font, files, key, actions);
        });
    });
}

/// A terminal whose links work: Ctrl+click opens web links in the browser and project
/// files in a code tab. Used for Claude's terminal and the plain ones under it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_terminal(
    ui: &mut Ui,
    term: &mut Terminal,
    bar: &mut FindBar,
    grab: bool,
    font: &TermFont,
    files: Option<&ProjectFiles>,
    files_key: Option<&str>,
    actions: &mut Vec<Action>,
) -> Response {
    let now = ui.input(|i| i.time);
    // The bar's Enter, Shift+Enter and Esc first, so they never reach the program. Before
    // the terminal takes the keyboard (`grab`): egui lets go of it on Esc, and the terminal
    // would then take it and read the Esc.
    let early = find_bar::take_keys(ui, bar);
    apply_find(term, bar, early, now);
    if grab || early == Some(BarEvent::Close) {
        ui.memory_mut(|m| m.request_focus(TerminalView::id(term)));
    }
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

    if bar.open {
        let rect = response.rect;
        let width = BAR_SIZE.x.min(rect.width() - 2.0 * BAR_INSET).max(0.0);
        let area = Rect::from_min_size(
            pos2(rect.right() - BAR_INSET - width, rect.top() + BAR_INSET),
            vec2(width, BAR_SIZE.y),
        );
        let waiting = bar.pending.is_some() && !term.searching();
        let count = if bar.query.is_empty() || waiting {
            String::new()
        } else if !term.searching() {
            "Bad search".into()
        } else {
            let status = term.search_status();
            count_text(status.current, status.total, status.capped)
        };
        let event = terminal_find(ui, area, bar, &count, response.id);
        apply_find(term, bar, event, now);
    }
    if let Some(at) = bar.pending {
        let wait = at + TYPE_PAUSE - now;
        if wait <= 0.0 {
            search_again(term, bar);
        } else {
            ui.ctx().request_repaint_after_secs(wait as f32);
        }
    }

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
    if let Some(key) = files_key
        && ui.input(|i| i.modifiers.command)
        && response.contains_pointer()
    {
        actions.push(Action::WantFileIndex(key.to_owned()));
    }
    response
}

/// A terminal's find bar, floating in `area`. On Close the keyboard goes back to the
/// terminal (`term_id`).
fn terminal_find(
    ui: &mut Ui,
    area: Rect,
    bar: &mut FindBar,
    count: &str,
    term_id: Id,
) -> Option<BarEvent> {
    let t = colors(ui);
    let event = ui
        .scope_builder(UiBuilder::new().max_rect(area), |ui| {
            Frame::new()
                .fill(t.bg_panel)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(RADIUS)
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| find_bar::show(ui, bar, count))
                .inner
        })
        .inner;
    if event == Some(BarEvent::Close) {
        ui.memory_mut(|m| m.request_focus(term_id));
    }
    event
}

/// Do what the find bar asked of its terminal. Typing searches once it pauses (see
/// [`TYPE_PAUSE`]); Enter or an arrow before then searches at once.
fn apply_find(term: &mut Terminal, bar: &mut FindBar, event: Option<BarEvent>, now: f64) {
    match event {
        Some(BarEvent::Edited) => bar.pending = Some(now),
        Some(step @ (BarEvent::Next | BarEvent::Prev)) => {
            if bar.pending.is_some() {
                search_again(term, bar);
            } else {
                term.search_step(step == BarEvent::Next);
            }
        }
        Some(BarEvent::Close) => {
            bar.pending = None;
            let _ = term.set_search(None);
        }
        None => {}
    }
}

/// Search the terminal for the bar's text (or stop, for an empty box). A bad pattern shows
/// as "Bad search" in the bar.
pub(crate) fn search_again(term: &mut Terminal, bar: &mut FindBar) {
    bar.pending = None;
    let found = (!bar.query.is_empty()).then(|| pattern(&bar.query, bar.options()));
    let _ = term.set_search(found.as_deref());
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

/// What the "isn't running" pane shows besides its buttons.
#[derive(Default)]
pub(crate) struct PaneExtra<'a> {
    /// What the session used.
    pub usage: Option<&'a blaze_sessions::Usage>,
    /// Its messages that match the sessions search.
    pub matches: Option<&'a FileMatches>,
}

fn not_running(
    ui: &mut Ui,
    id: &str,
    has_meta: bool,
    extra: &PaneExtra<'_>,
    actions: &mut Vec<Action>,
) {
    let top = (ui.available_height() * 0.33 - 60.0).max(24.0);
    let mut list = |ui: &mut Ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(top);
            ui.set_max_width(460.0);
            pane_content(ui, id, has_meta, extra, actions);
            ui.add_space(24.0);
        });
    };
    if extra.matches.is_some_and(|m| !m.hits.is_empty()) {
        ScrollArea::vertical()
            .id_salt(("not_running_pane", id))
            .auto_shrink([false; 2])
            .show(ui, list);
    } else {
        list(ui);
    }
}

/// The pane's text, buttons, usage block and matching messages.
fn pane_content(
    ui: &mut Ui,
    id: &str,
    has_meta: bool,
    extra: &PaneExtra<'_>,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    {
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
        if let Some(u) = extra.usage.filter(|u| !u.is_empty()) {
            ui.add_space(14.0);
            usage_block(ui, u);
        }
        if let Some(m) = extra.matches.filter(|m| !m.hits.is_empty()) {
            ui.add_space(18.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(section_label("Matches", t));
                ui.add_space(4.0);
                for (i, hit) in m.hits.iter().enumerate() {
                    match_item(ui, id, i, hit);
                }
                let more = m.total.saturating_sub(m.hits.len());
                // Fewer kept than the search keeps: a broad search was trimmed to save memory.
                let trimmed = m.hits.len() < m.total.min(blaze_sessions::messages::HITS_KEPT);
                if more > 0 {
                    let text = if trimmed {
                        format!("and {more} more. Search for something longer to list them.")
                    } else {
                        format!("and {more} more")
                    };
                    ui.add_space(4.0);
                    ui.label(RichText::new(text).size(SMALL_SIZE).color(t.text_faint));
                }
            });
        }
    }
}

/// One matching message: who and when, then two lines around the match. A click shows the
/// whole message (as kept by the search); another click folds it again.
fn match_item(ui: &mut Ui, session: &str, index: usize, hit: &MessageHit) {
    let t = colors(ui);
    // The message's own text is in the key, so a new search that puts another message at
    // this place in the list doesn't find it open.
    let key = Id::unique(("blaze_match_open", session, index, &hit.text));
    let open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let width = ui.available_width();
    let pad = 8.0;

    let who = match hit.who {
        Who::You => "You",
        Who::Claude => "Claude",
    };
    let when = hit.at_ms.filter(|ms| *ms >= 0).map(|ms| {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms as u64);
        crate::timefmt::message_when(
            crate::timefmt::local(at),
            crate::timefmt::local(std::time::SystemTime::now()),
        )
    });
    let head = match when {
        Some(w) => format!("{who} · {w}"),
        None => who.to_owned(),
    };
    let head = ui
        .painter()
        .layout_no_wrap(head, ui_font(SMALL_SIZE), t.text_faint);

    let (text, ranges, rows) = if open {
        (hit.text.clone(), hit.ranges.clone(), usize::MAX)
    } else {
        let (cut, moved) = crate::model::snippet(&hit.text, &hit.ranges, 200);
        (cut, moved, 2)
    };
    let mut job =
        egui::text::LayoutJob::simple(text, ui_font(12.5), t.text_secondary, width - pad * 2.0);
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    let marks: Vec<_> = ranges.into_iter().map(|r| (r, t.find_match)).collect();
    crate::ui::files_panel::highlight(&mut job, &marks);
    let body = ui.painter().layout_job(job);

    let height = pad + head.size().y + 3.0 + body.size().y + pad;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let painter = ui.painter();
    row_background(painter, rect, false, response.hovered(), t);
    let x = rect.left() + pad;
    let y = rect.top() + pad;
    painter.galley(pos2(x, y), head.clone(), t.text_faint);
    painter.galley(pos2(x, y + head.size().y + 3.0), body, t.text_secondary);
    let response = response.on_hover_text(if open {
        "Click to fold"
    } else {
        "Click to show the whole message"
    });
    if response.clicked() {
        ui.data_mut(|d| d.insert_temp(key, !open));
    }
}

/// The usage block: cost and tokens, tokens by kind, cost by model. Hover explains the price.
fn usage_block(ui: &mut Ui, u: &blaze_sessions::Usage) {
    let t = colors(ui);
    let block = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, line) in lines(u).into_iter().enumerate() {
            let color = if i == 0 {
                t.text_secondary
            } else {
                t.text_faint
            };
            ui.add(
                egui::Label::new(RichText::new(line).size(SMALL_SIZE).color(color))
                    .selectable(false),
            );
        }
    });
    ui.interact(
        block.response.rect,
        ui.scope_id().with("usage_block"),
        Sense::hover(),
    )
    .on_hover_text(hover(u));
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
            if let Some(ps) = app.sessions.get(&project.id) {
                let mut total = blaze_sessions::Usage::default();
                let mut counted = 0;
                for u in ps.list.iter().filter_map(|s| app.usage.get(&s.id)) {
                    total.add(u);
                    counted += 1;
                }
                if let Some(line) = project_line(ps.list.len(), counted, &total) {
                    ui.add_space(6.0);
                    let label = ui.label(RichText::new(line).size(SMALL_SIZE).color(t.text_faint));
                    if counted == ps.list.len() && !total.is_empty() {
                        label.on_hover_text(hover(&total));
                    }
                }
            }
            ui.add_space(14.0);
            if accent_button(ui, "+ New session").clicked() {
                actions.push(Action::NewSession);
            }
            if let Err(e) = &app.claude {
                ui.add_space(10.0);
                ui.label(RichText::new(e).color(t.error));
            }
            branch_folders(app, ui, project, actions);
            ui.add_space(22.0);
            shortcut_hints(ui);
            ui.add_space(14.0);
            ui.label(
                RichText::new("Right-click a session to fork it or copy its ID. Running sessions keep running when you switch. Use ⎇+ to give a session its own branch and folder.")
                    .size(SMALL_SIZE)
                    .color(t.text_faint),
            );
        });
    });
}

/// The project screen's "Branches with their own folder" section, then the button that
/// makes one.
fn branch_folders(app: &App, ui: &mut Ui, project: &Project, actions: &mut Vec<Action>) {
    let t = colors(ui);
    let Some(ps) = app.sessions.get(&project.id) else {
        return;
    };
    if !ps.folders.is_empty() {
        ui.add_space(22.0);
        ui.label(section_label("Branches with their own folder", t));
        ui.add_space(6.0);
        for folder in &ps.folders {
            let Some(menu) = app.folder_menu(&project.id, &folder.path) else {
                continue;
            };
            let line = folder_line(
                app.sessions_in_folder(&project.id, &folder.path),
                app.branch_counts.get(&folder.path),
                ps.branch.as_deref(),
                folder.gone,
            );
            Frame::new()
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(RADIUS)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("⎇ {}", folder.label()))
                                .font(mono_font(MONO_SIZE))
                                .color(t.text),
                        );
                        let color = if folder.gone { t.error } else { t.text_faint };
                        ui.label(RichText::new(line).size(SMALL_SIZE).color(color));
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        folder_buttons(ui, &menu, "Remove…", actions);
                    });
                });
            ui.add_space(6.0);
        }
    }
    ui.add_space(10.0);
    let can_branch = branch_check(app, &project.id);
    let button = ui
        .add_enabled_ui(can_branch.is_ok(), |ui| {
            outlined_button(ui, "+ New session on its own branch…")
        })
        .inner;
    let button = match can_branch {
        Ok(()) => button.on_hover_text(NEW_BRANCH_HOVER),
        Err(why) => button.on_disabled_hover_text(why.reason()),
    };
    if button.clicked() {
        actions.push(Action::OpenNewBranch(project.id.clone()));
    }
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
        (
            format!("{ctrl}Shift+P"),
            "command palette: every action by name",
        ),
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
            RichText::new("Inside a terminal add Shift (Ctrl+Shift+N, B, W, `): the terminal uses the Ctrl ones. Ctrl+Shift+P works everywhere.")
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
            let unsaved = app.unsaved_in_project(&project.id);
            if crate::ui::sidebar::remove_block(app.running_in(&project.id), unsaved).is_none()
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
// One match in a line is the usual case here, not a mistaken range.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::testutil::{has_fill, has_text_color, shapes};
    use egui::ThemePreference;

    #[test]
    fn the_key_list_names_the_command_palette() {
        let drawn = shapes(ThemePreference::Dark, shortcut_hints);
        let texts: Vec<String> = crate::testutil::flat_shapes(&drawn)
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|t| t.ends_with("command palette: every action by name")),
            "{texts:?}"
        );
        // Ctrl+Shift+P no longer finds a file from a terminal.
        assert!(!texts.iter().any(|t| t.contains("N, P, B")), "{texts:?}");
    }

    /// A terminal whose program has already ended.
    fn ended_terminal(ctx: &egui::Context) -> Terminal {
        let (program, args) = if cfg!(windows) {
            ("cmd.exe", ["/c", "exit"])
        } else {
            ("sh", ["-c", "true"])
        };
        let options = blaze_term::TerminalOptions {
            program: Some(program.into()),
            args: args.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let term = Terminal::spawn(ctx, options).expect("spawn");
        let start = std::time::Instant::now();
        while term.is_running() && start.elapsed() < std::time::Duration::from_secs(15) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        term
    }

    /// One frame of a terminal with its find bar. Like Claude's terminal, it takes the
    /// keyboard whenever nothing has it. Returns whether `key` was left for others.
    fn terminal_frame(
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        term: &mut Terminal,
        bar: &mut FindBar,
        key: egui::Key,
    ) -> bool {
        let font = TermFont::default();
        let mut actions = Vec::new();
        let mut left = true;
        crate::testutil::frame_at(ctx, time, events, |ui| {
            let grab = ui.memory(|m| m.focused().is_none());
            show_terminal(ui, term, bar, grab, &font, None, None, &mut actions);
            left = ui.input(|i| i.key_pressed(key));
        });
        left
    }

    #[test]
    fn ctrl_over_a_terminal_asks_for_its_own_folders_file_list() {
        let (ctx, font) = crate::testutil::ready_ctx();
        let mut term = ended_terminal(&ctx);
        let mut bar = FindBar::default();
        let key = "p1|/w/shop-app.worktrees/fix-login";
        let mut actions = Vec::new();
        let ctrl = egui::Event::ModifiersChanged(egui::Modifiers::COMMAND);
        let moved = egui::Event::PointerMoved(egui::pos2(400.0, 400.0));
        for (time, events) in [(1.0, vec![ctrl, moved]), (1.1, vec![])] {
            let input = egui::RawInput {
                time: Some(time),
                events,
                ..crate::testutil::tab_input()
            };
            ctx.run_ui(input, |ui| {
                show_terminal(
                    ui,
                    &mut term,
                    &mut bar,
                    false,
                    &font,
                    None,
                    Some(key),
                    &mut actions,
                );
            })
            .textures_delta
            .clear();
        }
        assert!(
            actions.contains(&Action::WantFileIndex(key.into())),
            "{actions:?}"
        );
    }

    #[test]
    fn esc_in_a_terminal_bar_is_used_up_when_the_terminal_takes_the_keys() {
        let (ctx, _font) = crate::testutil::ready_ctx();
        let mut term = ended_terminal(&ctx);
        let mut bar = FindBar::default();
        bar.query = "x".into();
        bar.open_now();
        let esc = egui::Key::Escape;
        terminal_frame(&ctx, 1.0, vec![], &mut term, &mut bar, esc);
        let press = egui::Event::Key {
            key: esc,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let left = terminal_frame(&ctx, 1.1, vec![press], &mut term, &mut bar, esc);
        assert!(!bar.open, "the bar is still open");
        assert!(!left, "Esc went on to the terminal");
        assert!(ctx.memory(|m| m.has_focus(TerminalView::id(&term))));
    }

    #[test]
    fn a_terminal_bar_searches_once_typing_pauses() {
        let (ctx, _font) = crate::testutil::ready_ctx();
        let mut term = ended_terminal(&ctx);
        let mut bar = FindBar::default();
        bar.open_now();
        let key = egui::Key::Enter;
        terminal_frame(&ctx, 1.0, vec![], &mut term, &mut bar, key);
        let typed = vec![egui::Event::Text("x".into())];
        terminal_frame(&ctx, 1.1, typed, &mut term, &mut bar, key);
        assert!(!term.searching(), "searched on the keystroke");
        terminal_frame(&ctx, 1.6, vec![], &mut term, &mut bar, key);
        assert!(term.searching(), "never searched");
    }

    #[test]
    fn esc_in_a_terminal_bar_gives_the_keys_back() {
        let (ctx, _font) = crate::testutil::ready_ctx();
        crate::theme::apply_style(&ctx, ThemePreference::Dark);
        let term_id = egui::Id::unique("a terminal");
        let mut bar = crate::files::find::FindBar::default();
        bar.query = "needle".into();
        bar.open_now();
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let mut esc_left = true;
        let mut frame = |events, bar: &mut crate::files::find::FindBar, time| {
            crate::testutil::frame_at(&ctx, time, events, |ui| {
                // Stands in for the terminal widget, so its id stays alive.
                ui.interact(area, term_id, egui::Sense::click() | egui::Sense::FOCUSABLE);
                terminal_find(ui, area, bar, "", term_id);
                esc_left = ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        };
        frame(vec![], &mut bar, 1.0);
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![esc], &mut bar, 1.1);
        assert!(!bar.open);
        assert!(
            ctx.memory(|m| m.has_focus(term_id)),
            "the terminal has the keys"
        );
        assert!(!esc_left, "Esc reached the terminal");
    }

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
            terminal_frame_ui(ui, |ui| {
                not_running(ui, "id", true, &PaneExtra::default(), &mut Vec::new())
            });
        });
        assert!(has_fill(&s, DARK.bg_terminal));
        assert!(has_text_color(&s, DARK.text)); // "This session isn't running."
        assert!(has_fill(&s, DARK.accent)); // the Resume button
        assert!(
            !has_text_color(&s, LIGHT.text),
            "light text inside the dark frame"
        );
    }

    /// Opus 5.5 at $4.10, 2.4M tokens.
    fn some_usage() -> blaze_sessions::Usage {
        use blaze_sessions::prices::Tokens;
        use blaze_sessions::usage::ModelTotals;
        let totals = ModelTotals {
            tokens: Tokens {
                input: 120_000,
                output: 80_000,
                cache_write_5m: 300_000,
                cache_write_1h: 0,
                cache_read: 1_900_000,
                web_searches: 0,
            },
            cost: 4.10,
            priced: true,
        };
        blaze_sessions::Usage {
            models: [("Opus 5.5".to_owned(), totals)].into(),
        }
    }

    fn pane_texts(extra: &PaneExtra<'_>) -> Vec<String> {
        let s = shapes(ThemePreference::Light, |ui| {
            terminal_frame_ui(ui, |ui| not_running(ui, "id", true, extra, &mut Vec::new()));
        });
        crate::testutil::flat_shapes(&s)
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_pane_shows_the_usage_block() {
        let u = some_usage();
        let texts = pane_texts(&PaneExtra {
            usage: Some(&u),
            matches: None,
        });
        let want = crate::usage_text::lines(&u);
        assert!(texts.contains(&want[0]), "{texts:?}");
        assert!(texts.contains(&want[1]), "{texts:?}");
    }

    #[test]
    fn the_pane_without_usage_shows_no_block() {
        let texts = pane_texts(&PaneExtra::default());
        assert!(
            texts.iter().all(|t| !t.contains("at API prices")),
            "{texts:?}"
        );
    }

    #[test]
    fn the_header_line_names_the_cost() {
        assert_eq!(
            header_sub(Some("main"), "1a2b3c4d", "running", Some("$4.10")),
            "⎇ main · 1a2b3c4d · running · ≈ $4.10"
        );
        assert_eq!(
            header_sub(None, "1a2b3c4d", "not running", Some("2.4M tokens")),
            "1a2b3c4d · not running · 2.4M tokens"
        );
        assert_eq!(
            header_sub(Some("main"), "1a2b3c4d", "running", None),
            "⎇ main · 1a2b3c4d · running"
        );
    }

    fn hit(who: blaze_sessions::messages::Who, text: &str) -> blaze_sessions::messages::MessageHit {
        let at = text.find("bug").expect("a bug in the text");
        blaze_sessions::messages::MessageHit {
            who,
            at_ms: None,
            text: text.to_owned(),
            ranges: vec![at..at + 3],
        }
    }

    fn texts_of(shapes: &[egui::Shape]) -> Vec<String> {
        crate::testutil::flat_shapes(shapes)
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    fn pane_with(m: &FileMatches) -> impl FnMut(&mut Ui) + '_ {
        move |ui: &mut Ui| {
            let extra = PaneExtra {
                usage: None,
                matches: Some(m),
            };
            terminal_frame_ui(ui, |ui| {
                not_running(ui, "id", true, &extra, &mut Vec::new())
            });
        }
    }

    #[test]
    fn the_pane_lists_matching_messages() {
        use blaze_sessions::messages::Who;
        let m = FileMatches {
            hits: vec![
                hit(Who::You, "please fix the bug"),
                hit(Who::Claude, "found the bug in retry"),
            ],
            total: 2,
        };
        let s = shapes(ThemePreference::Dark, pane_with(&m));
        let texts = texts_of(&s);
        assert!(texts.iter().any(|t| t == "You"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Claude"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "MATCHES"), "{texts:?}");
        let mut find_match = None;
        let _ = shapes(ThemePreference::Dark, |ui| {
            terminal_frame_ui(ui, |ui| find_match = Some(colors(ui).find_match));
        });
        let marked = crate::testutil::flat_shapes(&s)
            .into_iter()
            .any(|s| match s {
                egui::Shape::Text(t) => t
                    .galley
                    .job
                    .sections
                    .iter()
                    .any(|sec| sec.format.background == find_match.unwrap()),
                _ => false,
            });
        assert!(marked, "a match is highlighted");
    }

    #[test]
    fn more_than_fifty_matches_says_how_many_more() {
        use blaze_sessions::messages::Who;
        let m = FileMatches {
            hits: (0..50)
                .map(|i| hit(Who::You, &format!("bug {i}")))
                .collect(),
            total: 62,
        };
        // The whole list, unclipped (in the pane it scrolls; the end is below the fold).
        let extra = PaneExtra {
            usage: None,
            matches: Some(&m),
        };
        let s = shapes(ThemePreference::Dark, |ui| {
            ui.set_clip_rect(Rect::EVERYTHING);
            pane_content(ui, "id", true, &extra, &mut Vec::new());
        });
        let texts = texts_of(&s);
        assert!(texts.iter().any(|t| t == "and 12 more"), "{texts:?}");
    }

    #[test]
    fn a_session_trimmed_for_memory_says_to_narrow_the_search() {
        use blaze_sessions::messages::Who;
        let m = FileMatches {
            hits: vec![hit(Who::You, "bug 0")],
            total: 30,
        };
        let texts = texts_of(&shapes(ThemePreference::Dark, pane_with(&m)));
        assert!(
            texts
                .iter()
                .any(|t| t == "and 29 more. Search for something longer to list them."),
            "{texts:?}"
        );
    }

    #[test]
    fn each_session_pane_scrolls_on_its_own() {
        use blaze_sessions::messages::Who;
        let m = FileMatches {
            hits: vec![hit(Who::You, "a bug")],
            total: 1,
        };
        let (ctx, _) = crate::testutil::ready_ctx();
        for (i, id) in ["a", "b"].into_iter().enumerate() {
            crate::testutil::frame_at(&ctx, 1.0 + i as f64, Vec::new(), |ui| {
                let extra = PaneExtra {
                    usage: None,
                    matches: Some(&m),
                };
                terminal_frame_ui(ui, |ui| not_running(ui, id, true, &extra, &mut Vec::new()));
            });
        }
        let states = ctx.data(|d| d.count::<egui::containers::scroll_area::State>());
        assert_eq!(states, 2, "one scroll position per session");
    }

    #[test]
    fn an_opened_match_does_not_open_another_message_in_its_place() {
        use blaze_sessions::messages::Who;
        let first = "first line\nthe old bug";
        let other = "other line\na new bug";
        let old = FileMatches {
            hits: vec![hit(Who::You, first)],
            total: 1,
        };
        let new = FileMatches {
            hits: vec![hit(Who::You, other)],
            total: 1,
        };
        let (ctx, _) = crate::testutil::ready_ctx();
        let mut draw = pane_with(&old);
        let shown = crate::testutil::frame_at(&ctx, 1.0, Vec::new(), &mut draw);
        let (cut, _) = crate::model::snippet(first, &old.hits[0].ranges, 200);
        let at = crate::testutil::text_center(&shown, &cut).expect("the snippet");
        crate::testutil::click(&ctx, at, &mut draw);
        let open = crate::testutil::frame_at(&ctx, 5.0, Vec::new(), &mut draw);
        assert!(texts_of(&open).iter().any(|t| t == first), "opened");

        // A new search puts another message at the same place in the list.
        let after = crate::testutil::frame_at(&ctx, 6.0, Vec::new(), pane_with(&new));
        assert!(!texts_of(&after).iter().any(|t| t == other), "not opened");
    }

    #[test]
    fn clicking_a_match_opens_the_whole_message() {
        use blaze_sessions::messages::Who;
        let whole = "first line\nsecond line with the bug in it";
        let m = FileMatches {
            hits: vec![hit(Who::Claude, whole)],
            total: 1,
        };
        let (ctx, _) = crate::testutil::ready_ctx();
        let mut draw = pane_with(&m);
        let before = crate::testutil::frame_at(&ctx, 1.0, Vec::new(), &mut draw);
        assert!(!texts_of(&before).iter().any(|t| t == whole));
        let (cut, _) = crate::model::snippet(whole, &m.hits[0].ranges, 200);
        let at = crate::testutil::text_center(&before, &cut).expect("the snippet");

        crate::testutil::click(&ctx, at, &mut draw);
        let open = crate::testutil::frame_at(&ctx, 5.0, Vec::new(), &mut draw);
        assert!(texts_of(&open).iter().any(|t| t == whole), "opened");

        let at = crate::testutil::text_center(&open, whole).unwrap();
        crate::testutil::click(&ctx, at, &mut draw);
        let closed = crate::testutil::frame_at(&ctx, 9.0, Vec::new(), &mut draw);
        assert!(
            !texts_of(&closed).iter().any(|t| t == whole),
            "closed again"
        );
    }
}
