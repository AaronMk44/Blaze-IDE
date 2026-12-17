//! The Git tab: the branch and the remote buttons on top, then Changes, History or Branches.
//! It draws from `GitPanel` and pushes `GitAction`s; the app runs them.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{
    Align, Align2, Button, Color32, EventFilter, Frame, Id, Key, Label, Layout, Margin, Modifiers,
    Rect, Response, RichText, ScrollArea, Sense, Spinner, Stroke, TextEdit, Ui, UiBuilder, pos2,
    vec2,
};

use crate::git::parse::{Branch, Commit, FileChange, Kind};
use crate::git::state::{GitAction, GitPanel, Pick, RepoState, View};
use crate::theme::*;
use crate::timefmt::ago_short;
use crate::ui::widgets::{
    accent_button, branch_icon, close_button, divider, dot, note, one_line, outlined_button,
    row_background, section_label, text_button,
};
use crate::workers::git::Progress;

const ROW_HEIGHT: f32 = 24.0;
const COMMIT_HEIGHT: f32 = 42.0;
/// Space on the left and right.
const PAD: f32 = 14.0;

/// The commit message box.
fn message_id() -> Id {
    Id::unique("git_commit_message")
}

/// A row in Changes. The id stays the same from frame to frame, so the row keeps the keyboard.
fn change_row_id(staged: bool, path: &str) -> Id {
    Id::unique(("git_change", staged, path))
}

fn commit_file_id(commit: &str, path: &str) -> Id {
    Id::unique(("git_commit_file", commit, path))
}

/// Whether ↑ or ↓ was pressed on a list row last frame: then the row they moved to takes the
/// keyboard, once. (Every frame would take it back from the commit box or the terminal.)
fn keys_id() -> Id {
    Id::unique("git_list_keys")
}

/// The line above the commit box while `n` files have unsaved changes in Blaze.
pub fn unsaved_line(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some(
            "! 1 file has unsaved changes in Blaze. Commit uses what's saved on disk.".to_owned(),
        ),
        n => Some(format!(
            "! {n} files have unsaved changes in Blaze. Commit uses what's saved on disk."
        )),
    }
}

/// The Git tab. `unsaved`: files of this folder with unsaved changes in Blaze.
pub fn show(ui: &mut Ui, panel: &mut GitPanel, unsaved: usize, actions: &mut Vec<GitAction>) {
    match panel.repo {
        RepoState::Loading => return note(ui, "Loading…"),
        RepoState::NotARepo => return note(ui, "This project isn't in a git repository."),
        RepoState::NoGit => {
            return note(
                ui,
                "Blaze needs git for this. Install it from git-scm.com, then reopen this tab.",
            );
        }
        RepoState::Ready { .. } => {}
    }
    Frame::new()
        .inner_margin(Margin {
            left: PAD as i8,
            right: PAD as i8,
            top: 10,
            bottom: 8,
        })
        .show(ui, |ui| {
            top_bar(ui, panel, actions);
            ui.add_space(6.0);
            view_tabs(ui, panel, actions);
        });
    divider(ui);
    message_line(ui, panel, actions);
    if panel.progress != Progress::None {
        banner(ui, panel, actions);
    }
    let follow = ui
        .data_mut(|d| d.remove_temp::<bool>(keys_id()))
        .unwrap_or(false);
    let stepped = match panel.view {
        View::Changes => changes(ui, panel, follow, unsaved, actions),
        View::History => history(ui, panel, follow, actions),
        View::Branches => {
            branches(ui, panel, actions);
            false
        }
    };
    if stepped {
        ui.data_mut(|d| d.insert_temp(keys_id(), true));
    }
}

// ----- Top -----

/// The branch, then Pull, Push and Sync.
fn top_bar(ui: &mut Ui, panel: &GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    let why = match panel.remote_ops() {
        Err(why) => Some(why),
        Ok(()) if !panel.idle() => panel.busy(),
        Ok(()) => None,
    };
    let s = &panel.status;
    let sync = if s.upstream.is_some() && (s.ahead > 0 || s.behind > 0) {
        format!("Sync ↓{} ↑{}", s.behind, s.ahead)
    } else {
        "Sync".to_owned()
    };
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (text, action) in [
                (sync.as_str(), GitAction::Sync),
                ("Push", GitAction::Push),
                ("Pull", GitAction::Pull),
            ] {
                let response = ui
                    .add_enabled_ui(why.is_none(), |ui| outlined_button(ui, text))
                    .inner;
                let response = match why {
                    Some(why) => response.on_disabled_hover_text(why),
                    None => response,
                };
                if response.clicked() {
                    actions.push(action);
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                branch_icon(ui.painter(), icon, t.text_muted);
                let label = panel.branch_label().unwrap_or_default();
                ui.add(
                    Label::new(
                        RichText::new(label)
                            .font(mono_font(MONO_SIZE))
                            .color(t.text),
                    )
                    .truncate(),
                );
            });
        });
    });
}

/// Changes (N) · History · Branches
fn view_tabs(ui: &mut Ui, panel: &GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    let n = panel.status.staged.len() + panel.status.unstaged.len();
    let views = [
        (View::Changes, format!("Changes ({n})")),
        (View::History, "History".to_owned()),
        (View::Branches, "Branches".to_owned()),
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (i, (view, text)) in views.into_iter().enumerate() {
            if i > 0 {
                ui.label(RichText::new("·").color(t.text_faint));
            }
            let on = panel.view == view;
            let (font, color) = if on {
                (strong_font(UI_SIZE), t.text)
            } else {
                (ui_font(UI_SIZE), t.text_muted)
            };
            let response =
                ui.add(Button::new(RichText::new(text).font(font).color(color)).frame(false));
            if on {
                let r = response.rect;
                ui.painter().line_segment(
                    [
                        r.left_bottom() + vec2(4.0, 2.0),
                        r.right_bottom() + vec2(-4.0, 2.0),
                    ],
                    Stroke::new(2.0, t.accent),
                );
            }
            if response.clicked() && !on {
                actions.push(GitAction::View(view));
            }
        }
    });
}

/// What's running, or what git said when something failed.
fn message_line(ui: &mut Ui, panel: &GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    if let Some(label) = panel.busy() {
        Frame::new()
            .inner_margin(Margin::symmetric(PAD as i8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(12.0).color(t.text_muted));
                    ui.label(RichText::new(label).size(SMALL_SIZE).color(t.text_muted));
                });
            });
        divider(ui);
    } else if let Some(error) = &panel.error {
        Frame::new()
            .inner_margin(Margin {
                left: PAD as i8,
                right: 8,
                top: 6,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let width = (ui.available_width() - 30.0).max(60.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(width);
                        ScrollArea::vertical()
                            .id_salt("git_error")
                            .max_height(90.0)
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(error).size(SMALL_SIZE).color(t.error),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                            });
                    });
                    if close_button(ui).on_hover_text("Dismiss").clicked() {
                        actions.push(GitAction::DismissError);
                    }
                });
            });
        divider(ui);
    }
}

/// What the banner says about a merge (a pull's or a branch's) or rebase that stopped.
fn banner_text(progress: Progress) -> &'static str {
    if progress == Progress::Rebase {
        "A rebase stopped part-way. Finish it in the terminal (or ask Claude) — or Abort to go back."
    } else {
        "A merge stopped with conflicts. Fix the files, stage them, then commit — or Abort to go back."
    }
}

/// A pull or merge that stopped part-way, with Abort.
fn banner(ui: &mut Ui, panel: &GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    let text = banner_text(panel.progress);
    Frame::new()
        .fill(t.needs_you.gamma_multiply(0.12))
        .inner_margin(Margin::symmetric(PAD as i8, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - 90.0).max(60.0);
                ui.vertical(|ui| {
                    ui.set_max_width(width);
                    ui.add(Label::new(RichText::new(text).size(SMALL_SIZE).color(t.text)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let abort = ui
                        .add_enabled_ui(panel.idle(), |ui| outlined_button(ui, "Abort"))
                        .inner;
                    if abort.clicked() {
                        actions.push(GitAction::AskAbort);
                    }
                });
            });
        });
    divider(ui);
}

// ----- Changes -----

/// STAGED and CHANGES, with the commit box below. Returns whether ↑ or ↓ was pressed on a row.
fn changes(
    ui: &mut Ui,
    panel: &mut GitPanel,
    follow: bool,
    unsaved: usize,
    actions: &mut Vec<GitAction>,
) -> bool {
    if panel.status.staged.is_empty() && panel.status.unstaged.is_empty() {
        note(ui, "No changes. Everything is committed.");
        return false;
    }
    // The lists take what the commit box leaves: the height it took last frame (gaps
    // included), or a guess at first.
    let box_id = Id::unique("git_commit_box_height");
    let guess = 3.0 * ui.ctx().fonts_mut(|f| f.row_height(&ui_font(UI_SIZE))) + 100.0;
    let box_height = ui.data(|d| d.get_temp::<f32>(box_id)).unwrap_or(guess);
    let gap = ui.spacing().item_spacing.y;
    let list_height = (ui.available_height() - box_height - gap).max(60.0);
    let idle = panel.idle();
    let mut stepped = false;
    let lists = &*panel;
    ScrollArea::vertical()
        .id_salt("git_changes")
        .auto_shrink(false)
        .max_height(list_height)
        .show(ui, |ui| {
            let panel = lists;
            ui.spacing_mut().item_spacing.y = 0.0;
            let staged = &panel.status.staged;
            let unstaged = &panel.status.unstaged;
            if !staged.is_empty() {
                list_heading(ui, &format!("Staged ({})", staged.len()), |ui| {
                    let all = small_button(ui, "− all", idle).on_hover_text("Unstage all");
                    if all.clicked() {
                        actions.push(GitAction::Unstage(paths(staged)));
                    }
                });
                for change in staged {
                    stepped |= change_row(ui, panel, change, true, follow, actions);
                }
            }
            if !unstaged.is_empty() {
                list_heading(ui, &format!("Changes ({})", unstaged.len()), |ui| {
                    let all = small_button(ui, "+ all", idle).on_hover_text("Stage all");
                    if all.clicked() {
                        actions.push(GitAction::Stage(paths(unstaged)));
                    }
                    let discardable = unstaged.iter().any(|c| c.kind != Kind::Conflict);
                    if discardable && small_button(ui, "Discard all", idle).clicked() {
                        actions.push(GitAction::AskDiscard(paths(unstaged)));
                    }
                });
                for change in unstaged {
                    stepped |= change_row(ui, panel, change, false, follow, actions);
                }
            }
            ui.add_space(8.0);
        });
    let top = ui.cursor().top();
    divider(ui);
    Frame::new()
        .inner_margin(Margin::symmetric(PAD as i8, 10))
        .show(ui, |ui| {
            if let Some(line) = unsaved_line(unsaved) {
                let t = colors(ui);
                ui.label(RichText::new(line).color(t.error));
                ui.add_space(6.0);
            }
            commit_box(ui, panel, actions)
        });
    let height = ui.cursor().top() - top;
    ui.data_mut(|d| d.insert_temp(box_id, height));
    stepped
}

fn paths(changes: &[FileChange]) -> Vec<String> {
    changes.iter().map(|c| c.path.clone()).collect()
}

/// The message box and `Commit N files`. Ctrl+Enter in the box commits.
fn commit_box(ui: &mut Ui, panel: &mut GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    let id = message_id();
    // Taken before the box sees it, so Ctrl+Enter never types a new line.
    let ctrl_enter = ui.memory(|m| m.has_focus(id))
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
    if ctrl_enter && panel.can_commit() {
        actions.push(GitAction::Commit);
    }
    ui.add(
        TextEdit::multiline(&mut panel.message)
            .id(id)
            .font(ui_font(UI_SIZE))
            .text_color(t.text)
            .hint_text(RichText::new("Commit message (Ctrl+Enter to commit)").color(t.text_faint))
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(8.0);
    // A row just as tall as the button: the box's height is measured each frame.
    let row = vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        let n = panel.status.staged.len();
        let text = if n == 1 {
            "Commit 1 file".to_owned()
        } else {
            format!("Commit {n} files")
        };
        let why = if n == 0 {
            "Stage the files to commit first."
        } else if panel.message.trim().is_empty() {
            "Type a commit message."
        } else if panel.progress == Progress::Rebase {
            "Finish or abort the rebase first."
        } else {
            panel.busy().unwrap_or("")
        };
        let commit = ui
            .add_enabled_ui(panel.can_commit(), |ui| accent_button(ui, &text))
            .inner
            .on_disabled_hover_text(why);
        if commit.clicked() {
            actions.push(GitAction::Commit);
        }
    });
}

/// A file in Changes: its letter, path, and + or −. Returns whether ↑ or ↓ was pressed on it.
fn change_row(
    ui: &mut Ui,
    panel: &GitPanel,
    change: &FileChange,
    staged: bool,
    follow: bool,
    actions: &mut Vec<GitAction>,
) -> bool {
    let selected = matches!(&panel.selected,
        Some(Pick::Change { staged: s, path }) if *s == staged && *path == change.path);
    let idle = panel.idle();
    let button = if staged {
        ("−", "Unstage")
    } else {
        ("+", "Stage")
    };
    let id = change_row_id(staged, &change.path);
    let row = file_row(ui, id, change, selected, follow, 0.0, Some(button), idle);
    let one = || vec![change.path.clone()];
    let flip = || {
        if staged {
            GitAction::Unstage(one())
        } else {
            GitAction::Stage(one())
        }
    };
    if row.button.as_ref().is_some_and(Response::clicked) {
        actions.push(flip());
    }
    if row.response.clicked() {
        actions.push(GitAction::ShowChange {
            staged,
            path: change.path.clone(),
        });
    }
    row.response.context_menu(|ui| {
        if change.kind != Kind::Deleted && ui.button("Open file").clicked() {
            actions.push(GitAction::OpenFile(change.path.clone()));
            ui.close();
        }
        if ui.add_enabled(idle, Button::new(button.1)).clicked() {
            actions.push(flip());
            ui.close();
        }
        if !staged
            && change.kind != Kind::Conflict
            && ui.add_enabled(idle, Button::new("Discard…")).clicked()
        {
            actions.push(GitAction::AskDiscard(one()));
            ui.close();
        }
        if ui.button("Copy path").clicked() {
            actions.push(GitAction::Copy(change.path.clone()));
            ui.close();
        }
    });
    row.keys(ui, actions)
}

struct FileRow {
    response: Response,
    button: Option<Response>,
}

impl FileRow {
    /// ↑ and ↓ while this row has the keyboard. Returns whether one was pressed.
    fn keys(&self, ui: &Ui, actions: &mut Vec<GitAction>) -> bool {
        if !self.response.has_focus() {
            return false;
        }
        // Keep the arrows: without this they'd move the keyboard to another widget.
        let filter = EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(self.response.id, filter));
        let (down, up) = ui.input(|i| (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp)));
        if down {
            actions.push(GitAction::Step(1));
        }
        if up {
            actions.push(GitAction::Step(-1));
        }
        down || up
    }
}

/// A file row: the change's letter and path, and an optional small button on the right
/// (+ or −). A click gives the row the keyboard; when ↑/↓ select another row, that row
/// takes it the next frame (`follow`).
#[allow(clippy::too_many_arguments)]
fn file_row(
    ui: &mut Ui,
    id: Id,
    change: &FileChange,
    selected: bool,
    follow: bool,
    indent: f32,
    button: Option<(&str, &str)>,
    enabled: bool,
) -> FileRow {
    let t = colors(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    // Every row is still a widget, so a row scrolled out of view keeps the keyboard.
    let response = ui.interact(rect, id, Sense::click());
    if response.clicked() {
        response.request_focus();
    } else if selected && follow && !response.has_focus() {
        response.request_focus();
        response.scroll_to_me(None);
    }
    if !ui.is_rect_visible(rect) {
        return FileRow {
            response,
            button: None,
        };
    }
    let painter = ui.painter().clone();
    row_background(&painter, rect, selected, response.hovered(), t);
    let y = rect.center().y;
    let x = rect.left() + PAD + indent;
    painter.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        change.kind.letter().to_string(),
        mono_font(MONO_SIZE),
        letter_color(change.kind, t),
    );
    let right = rect.right() - PAD - if button.is_some() { 26.0 } else { 0.0 };
    let color = if selected { t.text } else { t.text_secondary };
    let name = one_line(
        ui,
        &change.path,
        mono_font(MONO_SIZE),
        color,
        right - x - 18.0,
    );
    painter.galley(pos2(x + 18.0, y - name.size().y / 2.0), name, color);
    let button = button.map(|(symbol, hover)| {
        let at = Rect::from_center_size(pos2(rect.right() - PAD - 10.0, y), vec2(22.0, 20.0));
        ui.scope_builder(UiBuilder::new().max_rect(at), |ui| {
            ui.add_enabled(
                enabled,
                Button::new(
                    RichText::new(symbol)
                        .font(mono_font(MONO_SIZE))
                        .color(t.text_muted),
                )
                .frame(false)
                .min_size(at.size()),
            )
        })
        .inner
        .on_hover_text(hover)
    });
    FileRow { response, button }
}

fn letter_color(kind: Kind, t: &Colors) -> Color32 {
    match kind {
        Kind::Modified => t.needs_you,
        Kind::Added | Kind::Untracked => t.running,
        Kind::Deleted | Kind::Conflict => t.error,
        Kind::Renamed => t.accent,
    }
}

/// A list's heading ("STAGED (1)") with its buttons on the right.
fn list_heading(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui)) {
    let t = colors(ui);
    ui.add_space(4.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(PAD);
            ui.label(section_label(title, t));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(PAD - 6.0);
                buttons(ui);
            });
        },
    );
}

fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let t = colors(ui);
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(text).size(SMALL_SIZE).color(t.text_muted)).frame(false),
    )
}

// ----- History -----

/// The branch's commits, newest first. Returns whether ↑ or ↓ was pressed on a file row.
fn history(ui: &mut Ui, panel: &GitPanel, follow: bool, actions: &mut Vec<GitAction>) -> bool {
    if panel.log.is_empty() {
        let text = if panel.status.head.is_none() {
            "No commits yet."
        } else {
            "Loading…"
        };
        note(ui, text);
        return false;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut stepped = false;
    ScrollArea::vertical()
        .id_salt("git_history")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for commit in &panel.log {
                let open = panel.open_commit.as_deref() == Some(commit.id.as_str());
                let unpushed = panel.unpushed.contains(&commit.id);
                commit_row(ui, commit, unpushed, open, now, actions);
                if open {
                    stepped |= commit_details(ui, panel, commit, follow, actions);
                }
            }
            if !panel.log_done {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    if outlined_button(ui, "Load more").clicked() {
                        actions.push(GitAction::LoadMore);
                    }
                });
                ui.add_space(8.0);
            }
        });
    stepped
}

/// The subject, then `short · author · ago`; `↑` when it isn't pushed yet.
fn commit_row(
    ui: &mut Ui,
    commit: &Commit,
    unpushed: bool,
    open: bool,
    now: i64,
    actions: &mut Vec<GitAction>,
) {
    let t = colors(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), COMMIT_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().clone();
    row_background(&painter, rect, open, response.hovered(), t);
    let x = rect.left() + PAD;
    let right = rect.right() - PAD - if unpushed { 18.0 } else { 0.0 };
    let subject = one_line(ui, &commit.subject, ui_font(UI_SIZE), t.text, right - x);
    painter.galley(pos2(x, rect.top() + 5.0), subject, t.text);
    let ago = ago_short((now - commit.time).max(0) as u64);
    let meta = format!("{} · {} · {ago}", commit.short, commit.author);
    let meta = one_line(ui, &meta, ui_font(SMALL_SIZE), t.text_muted, right - x);
    painter.galley(
        pos2(x, rect.bottom() - 5.0 - meta.size().y),
        meta,
        t.text_muted,
    );
    if unpushed {
        painter.text(
            pos2(rect.right() - PAD, rect.center().y),
            Align2::RIGHT_CENTER,
            "↑",
            ui_font(UI_SIZE),
            t.accent,
        );
    }
    if response.clicked() {
        actions.push(GitAction::ToggleCommit(commit.id.clone()));
    }
    response.context_menu(|ui| {
        if ui.button("Copy hash").clicked() {
            actions.push(GitAction::Copy(commit.id.clone()));
            ui.close();
        }
    });
}

/// An opened commit: the rest of its message and the files it changed.
fn commit_details(
    ui: &mut Ui,
    panel: &GitPanel,
    commit: &Commit,
    follow: bool,
    actions: &mut Vec<GitAction>,
) -> bool {
    let t = colors(ui);
    let inset = Margin {
        left: PAD as i8 + 4,
        right: PAD as i8,
        top: 4,
        bottom: 4,
    };
    let faint = |ui: &mut Ui, text: &str| {
        Frame::new().inner_margin(inset).show(ui, |ui| {
            ui.label(RichText::new(text).size(SMALL_SIZE).color(t.text_faint));
        });
    };
    if !commit.body.is_empty() {
        Frame::new().inner_margin(inset).show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(&commit.body)
                        .size(SMALL_SIZE)
                        .color(t.text_secondary),
                )
                .wrap()
                .selectable(true),
            );
        });
    }
    let mut stepped = false;
    match panel.commit_files.get(&commit.id) {
        None => faint(ui, "Loading…"),
        Some(files) if files.is_empty() => faint(ui, "No file changes."),
        Some(files) => {
            for file in files {
                let selected = matches!(&panel.selected,
                    Some(Pick::CommitFile { id, path }) if *id == commit.id && *path == file.path);
                let id = commit_file_id(&commit.id, &file.path);
                let row = file_row(ui, id, file, selected, follow, 12.0, None, true);
                if row.response.clicked() {
                    actions.push(GitAction::ShowCommitFile {
                        id: commit.id.clone(),
                        path: file.path.clone(),
                    });
                }
                row.response.context_menu(|ui| {
                    if ui.button("Copy path").clicked() {
                        actions.push(GitAction::Copy(file.path.clone()));
                        ui.close();
                    }
                });
                stepped |= row.keys(ui, actions);
            }
        }
    }
    ui.add_space(6.0);
    stepped
}

// ----- Branches -----

/// `+ New branch`, then LOCAL and REMOTE branches. A click switches.
fn branches(ui: &mut Ui, panel: &mut GitPanel, actions: &mut Vec<GitAction>) {
    let t = colors(ui);
    let can = panel.can_switch();
    let why = if panel.progress != Progress::None {
        "Finish or abort the pull first."
    } else {
        panel.busy().unwrap_or("")
    };
    Frame::new()
        .inner_margin(Margin::symmetric(PAD as i8, 8))
        .show(ui, |ui| {
            new_branch(ui, &mut panel.new_branch, can, why, actions)
        });
    let panel = &*panel;
    let locals: HashSet<&str> = panel
        .branches
        .iter()
        .filter(|b| !b.remote)
        .map(|b| b.name.as_str())
        .collect();
    ScrollArea::vertical()
        .id_salt("git_branches")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            list_heading(ui, "Local", |_| {});
            if locals.is_empty() {
                Frame::new()
                    .inner_margin(Margin::symmetric(PAD as i8, 4))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("No branches yet.")
                                .size(SMALL_SIZE)
                                .color(t.text_faint),
                        );
                    });
            }
            for branch in panel.branches.iter().filter(|b| !b.remote) {
                branch_row(ui, branch, None, can, why, actions);
            }
            if panel.branches.iter().any(|b| b.remote) {
                list_heading(ui, "Remote", |_| {});
                for branch in panel.branches.iter().filter(|b| b.remote) {
                    let local = branch.name.split_once('/').map_or("", |(_, b)| b);
                    let has_local = locals.contains(local).then_some(local);
                    branch_row(ui, branch, has_local, can, why, actions);
                }
            }
            ui.add_space(8.0);
        });
}

/// `+ New branch`, or the name box with Create and Cancel.
fn new_branch(
    ui: &mut Ui,
    name: &mut Option<String>,
    can: bool,
    why: &str,
    actions: &mut Vec<GitAction>,
) {
    let id = Id::unique("git_new_branch");
    let Some(text) = name else {
        ui.data_mut(|d| d.remove::<bool>(id));
        let start = ui
            .add_enabled_ui(can, |ui| outlined_button(ui, "+ New branch"))
            .inner
            .on_disabled_hover_text(why);
        if start.clicked() {
            actions.push(GitAction::StartNewBranch);
        }
        return;
    };
    // The box takes the keyboard when it opens.
    let fresh = ui.data_mut(|d| {
        let seen = d.get_temp::<bool>(id).unwrap_or(false);
        d.insert_temp(id, true);
        !seen
    });
    let t = colors(ui);
    ui.horizontal(|ui| {
        let field = ui.add(
            TextEdit::singleline(text)
                .id(id.with("field"))
                .font(mono_font(MONO_SIZE))
                .text_color(t.text)
                .hint_text(RichText::new("New branch name").color(t.text_faint))
                .desired_width((ui.available_width() - 150.0).max(80.0)),
        );
        if fresh {
            field.request_focus();
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if field.lost_focus() && enter {
            actions.push(GitAction::CreateBranch);
        } else if field.lost_focus() && escape {
            actions.push(GitAction::CancelNewBranch);
        }
        if text_button(ui, "Cancel", t.text_muted).clicked() {
            actions.push(GitAction::CancelNewBranch);
        }
        let create = ui
            .add_enabled_ui(can && !text.trim().is_empty(), |ui| {
                accent_button(ui, "Create")
            })
            .inner;
        if create.clicked() {
            actions.push(GitAction::CreateBranch);
        }
    });
}

/// A branch: a dot on the current one, `↓n ↑n` against its remote branch. `has_local`: for a
/// remote branch, the local branch of the same name, if there is one.
fn branch_row(
    ui: &mut Ui,
    branch: &Branch,
    has_local: Option<&str>,
    can: bool,
    why: &str,
    actions: &mut Vec<GitAction>,
) {
    let t = colors(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let painter = ui.painter().clone();
    let clickable = !branch.current && can;
    row_background(&painter, rect, false, response.hovered() && clickable, t);
    let x = rect.left() + PAD;
    let y = rect.center().y;
    if branch.current {
        dot(&painter, pos2(x + 3.0, y), t.accent);
    }
    let counts = branch
        .upstream
        .as_ref()
        .map(|_| format!("↓{} ↑{}", branch.behind, branch.ahead));
    let right = rect.right() - PAD - if counts.is_some() { 64.0 } else { 0.0 };
    let color = if branch.current {
        t.text
    } else {
        t.text_secondary
    };
    let name = one_line(
        ui,
        &branch.name,
        mono_font(MONO_SIZE),
        color,
        right - x - 14.0,
    );
    painter.galley(pos2(x + 14.0, y - name.size().y / 2.0), name, color);
    if let Some(counts) = counts {
        painter.text(
            pos2(rect.right() - PAD, y),
            Align2::RIGHT_CENTER,
            counts,
            ui_font(SMALL_SIZE),
            t.text_muted,
        );
    }
    if branch.current {
        return;
    }
    let hover = match (can, branch.remote, has_local) {
        (false, ..) => why.to_owned(),
        (true, false, _) => "Switch to this branch".to_owned(),
        (true, true, Some(local)) => format!("Switch to {local}"),
        (true, true, None) => format!(
            "Make a local branch that follows {}, and switch to it",
            branch.name
        ),
    };
    if response.on_hover_text(hover).clicked() && can {
        actions.push(if branch.remote {
            GitAction::Track(branch.name.clone())
        } else {
            GitAction::Switch(branch.name.clone())
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::git::parse::{FileChange, Kind, Status};
    use crate::git::state::{GitAction, GitPanel, Pick, View};
    use crate::testutil::shapes;
    use crate::workers::git::{Event, NoRepo, Progress};
    use egui::{Key, Modifiers, Pos2, Rect, vec2};

    #[test]
    fn the_conflict_banner_names_a_merge() {
        assert!(banner_text(Progress::Merge).starts_with("A merge stopped"));
        assert!(banner_text(Progress::Rebase).starts_with("A rebase stopped"));
    }

    fn texts(shapes: &[egui::Shape]) -> Vec<(String, Pos2)> {
        let mut out = Vec::new();
        for shape in shapes {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos)),
                egui::Shape::Vec(inner) => out.extend(texts(inner)),
                _ => {}
            }
        }
        out
    }

    fn y_of(texts: &[(String, Pos2)], want: &str) -> f32 {
        texts
            .iter()
            .find(|(t, _)| t == want)
            .unwrap_or_else(|| panic!("{want:?} not in {texts:?}"))
            .1
            .y
    }

    fn change(path: &str, kind: Kind) -> FileChange {
        FileChange {
            path: path.into(),
            old_path: None,
            kind,
        }
    }

    fn panel(status: Status) -> GitPanel {
        let mut p = GitPanel::new(PathBuf::from("proj"));
        p.apply(Event::Status {
            root: PathBuf::from("proj"),
            top: PathBuf::from("proj"),
            status,
            remotes: vec!["origin".into()],
            progress: Progress::None,
        });
        p
    }

    fn on_main() -> Status {
        Status {
            branch: Some("main".into()),
            head: Some("abcdef1234567890abcdef1234567890abcdef12".into()),
            upstream: Some("origin/main".into()),
            ..Default::default()
        }
    }

    fn draw(p: &mut GitPanel) -> Vec<(String, Pos2)> {
        let mut actions = Vec::new();
        texts(&shapes(egui::ThemePreference::Dark, |ui| {
            show(ui, p, 0, &mut actions)
        }))
    }

    /// Draws for two frames with `focus` given the keyboard in the first, and `key` pressed
    /// in the second. Returns what was asked for.
    fn press(p: &mut GitPanel, focus: egui::Id, key: Key, modifiers: Modifiers) -> Vec<GitAction> {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut actions = frame(&ctx, p, Some(focus), vec![]);
        actions.extend(frame(&ctx, p, None, vec![key_down(key, modifiers)]));
        actions
    }

    fn key_down(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn changes_lists_staged_then_unstaged_with_letters() {
        let mut st = on_main();
        st.staged = vec![change("src/login.rs", Kind::Modified)];
        st.unstaged = vec![change("docs/notes.md", Kind::Untracked)];
        let mut p = panel(st);
        let painted = draw(&mut p);
        for want in [
            "M",
            "src/login.rs",
            "U",
            "docs/notes.md",
            "Changes (2)",
            "main",
        ] {
            assert!(
                painted.iter().any(|(t, _)| t == want),
                "{want} in {painted:?}"
            );
        }
        assert!(y_of(&painted, "STAGED (1)") < y_of(&painted, "src/login.rs"));
        assert!(y_of(&painted, "src/login.rs") < y_of(&painted, "CHANGES (1)"));
        assert!(y_of(&painted, "CHANGES (1)") < y_of(&painted, "docs/notes.md"));
        assert!(
            painted.iter().any(|(t, _)| t == "Commit 1 file"),
            "{painted:?}"
        );

        let mut clean = panel(on_main());
        let painted = draw(&mut clean);
        assert!(
            painted
                .iter()
                .any(|(t, _)| t == "No changes. Everything is committed.")
        );
    }

    #[test]
    fn ctrl_enter_in_the_message_commits() {
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let mut st = on_main();
        st.staged = vec![change("src/login.rs", Kind::Modified)];
        let mut p = panel(st);
        p.message = "Fix the login redirect".into();
        assert_eq!(
            press(&mut p, message_id(), Key::Enter, ctrl),
            vec![GitAction::Commit]
        );
        assert_eq!(p.message, "Fix the login redirect", "no new line typed");

        p.message.clear();
        assert_eq!(press(&mut p, message_id(), Key::Enter, ctrl), vec![]);
    }

    #[test]
    fn arrow_keys_step_while_a_row_has_the_keyboard() {
        let mut st = on_main();
        st.staged = vec![change("a.rs", Kind::Modified)];
        st.unstaged = vec![change("b.rs", Kind::Modified)];
        let mut p = panel(st);
        p.selected = Some(Pick::Change {
            staged: true,
            path: "a.rs".into(),
        });
        let row = change_row_id(true, "a.rs");
        assert_eq!(
            press(&mut p, row, Key::ArrowDown, Modifiers::NONE),
            vec![GitAction::Step(1)]
        );
        assert_eq!(
            press(&mut p, row, Key::ArrowUp, Modifiers::NONE),
            vec![GitAction::Step(-1)]
        );
        // The commit box keeps its arrows.
        assert_eq!(
            press(&mut p, message_id(), Key::ArrowDown, Modifiers::NONE),
            vec![]
        );
    }

    /// One frame: `focus` (if any) is given the keyboard first, then `events` arrive.
    fn frame(
        ctx: &egui::Context,
        p: &mut GitPanel,
        focus: Option<egui::Id>,
        events: Vec<egui::Event>,
    ) -> Vec<GitAction> {
        let mut actions = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            if let Some(focus) = focus {
                ui.memory_mut(|m| m.request_focus(focus));
            }
            show(ui, p, 0, &mut actions)
        })
        .textures_delta
        .clear();
        actions
    }

    fn two_rows() -> GitPanel {
        let mut st = on_main();
        st.staged = vec![change("a.rs", Kind::Modified)];
        st.unstaged = vec![change("b.rs", Kind::Modified)];
        let mut p = panel(st);
        p.selected = Some(Pick::Change {
            staged: true,
            path: "a.rs".into(),
        });
        p
    }

    #[test]
    fn the_commit_box_keeps_the_keyboard_after_a_row_had_it() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut p = two_rows();
        frame(&ctx, &mut p, Some(change_row_id(true, "a.rs")), vec![]);
        frame(&ctx, &mut p, Some(message_id()), vec![]);
        frame(&ctx, &mut p, None, vec![egui::Event::Text("Fix it".into())]);
        assert_eq!(p.message, "Fix it");
        assert!(ctx.memory(|m| m.has_focus(message_id())));
    }

    #[test]
    fn after_an_arrow_the_next_row_takes_the_keyboard() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut p = two_rows();
        frame(&ctx, &mut p, Some(change_row_id(true, "a.rs")), vec![]);
        let down = key_down(Key::ArrowDown, Modifiers::NONE);
        let asked = frame(&ctx, &mut p, None, vec![down]);
        assert_eq!(asked, vec![GitAction::Step(1)]);
        // What the app does with Step(1).
        p.selected = Some(Pick::Change {
            staged: false,
            path: "b.rs".into(),
        });
        frame(&ctx, &mut p, None, vec![]);
        assert!(ctx.memory(|m| m.has_focus(change_row_id(false, "b.rs"))));
    }

    #[test]
    fn outside_a_repo_or_without_git_it_says_so() {
        for (why, text) in [
            (NoRepo::NotARepo, "This project isn't in a git repository."),
            (
                NoRepo::NoGit,
                "Blaze needs git for this. Install it from git-scm.com, then reopen this tab.",
            ),
        ] {
            let mut p = GitPanel::new(PathBuf::from("proj"));
            p.apply(Event::NoRepo {
                root: PathBuf::from("proj"),
                why,
            });
            let painted = draw(&mut p);
            assert!(
                painted.iter().any(|(t, _)| t == text),
                "{text} in {painted:?}"
            );
        }
    }

    #[test]
    fn an_empty_history_says_so() {
        let unborn = Status {
            branch: Some("main".into()),
            head: None,
            ..Default::default()
        };
        let mut p = panel(unborn);
        p.view = View::History;
        let painted = draw(&mut p);
        assert!(
            painted.iter().any(|(t, _)| t == "No commits yet."),
            "{painted:?}"
        );
        assert!(painted.iter().any(|(t, _)| t == "main"));
    }

    /// Thousands of changed files (an unignored build folder) or loaded commits: only the
    /// rows in view are drawn.
    #[test]
    fn only_the_rows_in_view_are_drawn() {
        let mut st = on_main();
        st.unstaged = (0..2000)
            .map(|i| change(&format!("build/f{i}.o"), Kind::Untracked))
            .collect();
        let mut p = panel(st);
        let painted = draw(&mut p);
        let rows = painted
            .iter()
            .filter(|(t, _)| t.starts_with("build/"))
            .count();
        assert!((5..100).contains(&rows), "{rows} rows drawn");

        let commits = (0..2000)
            .map(|i| crate::git::parse::Commit {
                id: format!("{i:040x}"),
                short: format!("{i:07x}"),
                author: "Test".into(),
                time: 0,
                subject: format!("Commit {i}"),
                body: String::new(),
            })
            .collect();
        p.apply(Event::Log {
            root: PathBuf::from("proj"),
            skip: 0,
            commits,
            unpushed: Default::default(),
        });
        p.view = View::History;
        let painted = draw(&mut p);
        let rows = painted
            .iter()
            .filter(|(t, _)| t.starts_with("Commit "))
            .count();
        assert!((5..100).contains(&rows), "{rows} commits drawn");
    }

    #[test]
    fn the_commit_button_fits_in_the_tab() {
        let mut st = on_main();
        st.staged = vec![change("src/login.rs", Kind::Modified)];
        st.unstaged = vec![change("docs/notes.md", Kind::Untracked)];
        let mut p = panel(st);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            ..Default::default()
        };
        // A bad first frame (the tab still being laid out) left a wrong height behind: the
        // next frames must measure the real one.
        ctx.data_mut(|d| d.insert_temp(Id::unique("git_commit_box_height"), 300.0_f32));
        let mut actions = Vec::new();
        let mut last = Vec::new();
        for _ in 0..4 {
            let mut out = ctx.run_ui(input(), |ui| show(ui, &mut p, 0, &mut actions));
            out.textures_delta.clear();
            last = out.shapes.into_iter().map(|s| s.shape).collect();
        }
        let button = last
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == "Commit 1 file" => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("the commit button's text");
        // The button is 32 px tall around its text: all of it shows.
        let bottom = button.center().y + 16.0;
        assert!(bottom <= 600.0, "button ends at {bottom}");
        // And it sits right under the three-line message box, with no gap.
        let hint = last
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text().starts_with("Commit message") => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("the message box's hint");
        let below = button.center().y - hint.top();
        assert!(below < 100.0, "button is {below} px under the box's top");
    }

    #[test]
    fn commit_warns_about_unsaved_files() {
        assert_eq!(unsaved_line(0), None);
        assert_eq!(
            unsaved_line(1).as_deref(),
            Some("! 1 file has unsaved changes in Blaze. Commit uses what's saved on disk.")
        );
        assert_eq!(
            unsaved_line(2).as_deref(),
            Some("! 2 files have unsaved changes in Blaze. Commit uses what's saved on disk.")
        );
    }
}
