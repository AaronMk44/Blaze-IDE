//! Right column (BLAZE_SPEC.md §4.3): "FILES" header, the project's file tree, and code tabs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use blaze_term::TermFont;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, CentralPanel, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Label,
    Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextFormat, TextWrapMode, Ui,
    WidgetText, pos2, vec2,
};
use egui_dock::tab_viewer::OnCloseResponse;
use egui_dock::{DockArea, TabViewer};

use crate::app::{Action, App};
use crate::config::{Mode, Snippet};
use crate::files::changes::ChangeLog;
use crate::files::find::{FindBar, Found};
use crate::files::highlight::{Span, Token};
use crate::files::line_pick::LinePick;
use crate::files::load::{Content, TextFile, format_size};
use crate::files::project::{Edit, OpenFile, ProjectFiles, Tab as CodeTab};
use crate::files::search::SearchPanel;
use crate::files::tree::{DirListing, Row, RowKind};
use crate::git::state::{GitAction, GitPanel};
use crate::theme::*;
use crate::ui::editor::EditButton;
use crate::ui::file_menu::{self, MenuContext};
use crate::ui::find_bar::{self, BarEvent, count_text};
use crate::ui::widgets::{branch_icon, magnifier, note, note_with, one_line, section_label};
use crate::workers::preview::Want;

const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 16.0;
/// Characters drawn per code line (the rest of a minified line isn't useful to draw).
pub(crate) const MAX_DRAW_CHARS: usize = 2000;
/// Seconds a line stays marked after jumping to it.
const MARK_FADE: f32 = 1.5;

/// Draws the panel. Returns what the visible previews want from the preview helper.
pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) -> Vec<Want> {
    let t = colors(ui);
    let was_open = app.cfg.ui.right_open;
    let project = app.active_project().map(|p| p.id.clone());
    let changed = project.as_deref().map_or(0, |id| app.changed_count(id));
    let files_key = app.shown_files_key();
    // SSH mode shows snippets here instead of files (copied: the panel holds `cfg` mutably).
    let ssh = app.cfg.ui.mode == Mode::Ssh;
    let server = app.active_server().cloned();
    let connected = server.as_ref().is_some_and(|s| app.ssh_running(&s.id));
    let (shared, this): (Vec<Snippet>, Vec<Snippet>) = if ssh {
        let (shared, this) = app.cfg.snippets_for(server.as_ref().map(|s| s.id.as_str()));
        (
            shared.into_iter().cloned().collect(),
            this.into_iter().cloned().collect(),
        )
    } else {
        Default::default()
    };
    let claude_ready = app.shown_live_running().is_some();
    let App {
        cfg,
        files,
        font,
        editor,
        ..
    } = app;
    let editor = editor.as_ref().map(|e| e.name.as_str());
    let files = files_key.as_deref().and_then(|key| files.get_mut(key));
    let branch = files.as_ref().and_then(|pf| pf.git.branch_label());
    let tree_height = &mut cfg.ui.files_tree_height;
    let mut tree_resized = false;
    let mut wants = Vec::new();

    let shown = Panel::right("files")
        .resizable(true)
        .default_size(cfg.ui.right_width)
        .size_range(320.0..=900.0)
        .frame(Frame::new().fill(t.bg_panel_alt))
        .show_collapsible(ui, &mut cfg.ui.right_open, |ui| {
            if ssh {
                let shared: Vec<&Snippet> = shared.iter().collect();
                let this: Vec<&Snippet> = this.iter().collect();
                crate::ui::snippets::panel(ui, &shared, &this, server.as_ref(), connected, actions);
                return;
            }
            header(ui, changed, branch.as_deref(), actions);
            match files {
                Some(pf) => {
                    let root = pf.tree.root.clone();
                    let menu = MenuContext {
                        root: &root,
                        editor,
                        claude_ready,
                    };
                    tree_resized = body(ui, pf, font, tree_height, &menu, actions, &mut wants);
                }
                None => {
                    CentralPanel::default()
                        .frame(Frame::new().inner_margin(24))
                        .show(ui, |ui| note(ui, "Add a project to see its files here."));
                }
            }
        });
    if cfg.ui.right_open != was_open || tree_resized {
        app.cfg_dirty = true;
    }
    if let Some(shown) = shown
        && app.cfg.ui.right_open
    {
        let width = shown.response.rect.width();
        if (width - app.cfg.ui.right_width).abs() > 0.5 && width >= 320.0 {
            app.cfg.ui.right_width = width;
            app.cfg_dirty = true;
        }
    }
    wants
}

/// "FILES", then on the right "N changed by Claude" and the branch. Both open the Git tab.
/// `branch`: None outside a repo (the icon still shows).
fn header(ui: &mut Ui, changed: usize, branch: Option<&str>, actions: &mut Vec<Action>) {
    let t = colors(ui);
    Panel::top("files_header")
        .exact_size(52.0)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 0)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(section_label("Files", t));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if search_button(ui).clicked() {
                        actions.push(Action::FindInFiles);
                    }
                    ui.add_space(4.0);
                    let mut open = branch_button(ui, branch).clicked();
                    if changed > 0 {
                        ui.add_space(10.0);
                        let label = Label::new(
                            RichText::new(format!("{changed} changed by Claude"))
                                .size(SMALL_SIZE)
                                .color(t.running),
                        )
                        .sense(Sense::click());
                        open |= ui
                            .add(label)
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text("Open the Git tab")
                            .clicked();
                    }
                    if open {
                        actions.push(Action::Git(GitAction::Open));
                    }
                });
            });
        });
}

/// A magnifier that opens find in files.
fn search_button(ui: &mut Ui) -> egui::Response {
    let t = colors(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, RADIUS, t.bg_hover);
    }
    magnifier(ui.painter(), rect.center() - vec2(1.5, 1.5), t.text_muted);
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Find in files (Ctrl+Shift+F)")
}

/// The branch icon and the branch's name, as one button.
fn branch_button(ui: &mut Ui, branch: Option<&str>) -> egui::Response {
    let t = colors(ui);
    const ICON: f32 = 14.0;
    let label = branch.map(|b| one_line(ui, b, mono_font(SMALL_SIZE), t.text_secondary, 160.0));
    let width = ICON + label.as_ref().map_or(0.0, |g| 6.0 + g.size().x);
    let (rect, response) = ui.allocate_exact_size(vec2(width + 8.0, 26.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, RADIUS, t.bg_hover);
    }
    let left = rect.left() + 4.0;
    let icon = Rect::from_min_size(pos2(left, rect.center().y - ICON / 2.0), vec2(ICON, ICON));
    branch_icon(painter, icon, t.text_muted);
    if let Some(label) = label {
        let at = pos2(left + ICON + 6.0, rect.center().y - label.size().y / 2.0);
        painter.galley(at, label, t.text_secondary);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Open the Git tab")
}

/// Tree on top, tabs below. Returns true if the tree's height changed.
fn body(
    ui: &mut Ui,
    pf: &mut ProjectFiles,
    font: &TermFont,
    tree_height: &mut f32,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
    wants: &mut Vec<Want>,
) -> bool {
    let selected = pf.active_file();
    let max = (ui.available_height() - 120.0).max(80.0);
    let tree = Panel::top("files_tree")
        .resizable(true)
        .default_size(tree_height.clamp(80.0, max))
        .size_range(80.0..=max)
        .frame(Frame::new())
        .show(ui, |ui| {
            // A top panel takes its content's height; fill it so "Loading…" doesn't shrink it.
            ui.set_min_height(ui.max_rect().height());
            tree(ui, pf, selected.as_deref(), menu, actions);
        });
    let height = tree.response.rect.height();
    let resized = (height - *tree_height).abs() > 0.5;
    if resized {
        *tree_height = height;
    }
    CentralPanel::default()
        .frame(Frame::new())
        .show(ui, |ui| tabs(ui, pf, font, menu, actions, wants));
    resized
}

// ----- Tree -----

fn tree(
    ui: &mut Ui,
    pf: &ProjectFiles,
    selected: Option<&Path>,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
) {
    match pf.tree.root_listing() {
        None | Some(DirListing::Loading) => return note(ui, "Loading files…"),
        Some(DirListing::Failed(e)) => return note(ui, &format!("Couldn't read this folder: {e}")),
        Some(DirListing::Ready(entries)) if entries.is_empty() => {
            return note(ui, "This folder is empty.");
        }
        Some(DirListing::Ready(_)) => {}
    }
    let rows = pf.tree.rows();
    ui.add_space(6.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical()
        .id_salt("files_tree_scroll")
        .auto_shrink(false)
        .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for row in &rows[range] {
                tree_row(ui, row, &pf.changes, menu, selected, actions);
            }
        });
}

fn tree_row(
    ui: &mut Ui,
    row: &Row,
    changes: &ChangeLog,
    menu: &MenuContext,
    selected: Option<&Path>,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let x = rect.left() + 12.0 + row.depth as f32 * INDENT;
    let painter = ui.painter().clone();
    let (entry, expanded) = match &row.kind {
        RowKind::Error(e) => {
            let text = one_line(ui, e, ui_font(SMALL_SIZE), t.error, rect.right() - x - 28.0);
            painter.galley(
                pos2(x + 16.0, rect.center().y - text.size().y / 2.0),
                text,
                t.error,
            );
            return;
        }
        RowKind::Entry { entry, expanded } => (entry, *expanded),
    };
    let is_selected = selected == Some(entry.path.as_path());
    if is_selected {
        painter.rect_filled(rect, 0, t.bg_selected);
    } else if response.hovered() {
        painter.rect_filled(rect, 0, t.bg_hover);
    }
    if entry.is_dir {
        chevron(&painter, pos2(x + 5.0, rect.center().y), expanded, t);
    }
    let changed = !entry.is_dir && changes.is_changed(&entry.path);
    let right = rect.right() - if changed { 34.0 } else { 12.0 };
    // Ignored files stay greyed when selected, so they're always told apart.
    let color = if entry.ignored {
        t.text_faint
    } else if is_selected {
        t.text
    } else {
        t.text_secondary
    };
    let name = one_line(
        ui,
        &entry.name,
        mono_font(MONO_SIZE),
        color,
        right - x - 16.0,
    );
    painter.galley(
        pos2(x + 16.0, rect.center().y - name.size().y / 2.0),
        name,
        color,
    );
    if changed {
        painter.text(
            pos2(rect.right() - 16.0, rect.center().y),
            Align2::RIGHT_CENTER,
            "M",
            mono_font(MONO_SIZE),
            t.running,
        );
    }

    if response.clicked() {
        actions.push(if entry.is_dir {
            Action::ToggleDir(entry.path.clone())
        } else {
            Action::OpenFile(entry.path.clone())
        });
    }
    response.context_menu(|ui| {
        let items = file_menu::tree_items(&entry.path, entry.is_dir, menu);
        file_menu::show(ui, items, actions);
    });
}

/// "›" when closed, "⌄" when open, drawn with lines.
pub(crate) fn chevron(painter: &egui::Painter, c: egui::Pos2, open: bool, t: &Colors) {
    let stroke = Stroke::new(1.3, t.text_faint);
    let points = if open {
        [
            c + vec2(-3.5, -1.5),
            c + vec2(0.0, 2.0),
            c + vec2(3.5, -1.5),
        ]
    } else {
        [
            c + vec2(-1.5, -3.5),
            c + vec2(2.0, 0.0),
            c + vec2(-1.5, 3.5),
        ]
    };
    painter.line_segment([points[0], points[1]], stroke);
    painter.line_segment([points[1], points[2]], stroke);
}

// ----- Tabs -----

fn tabs(
    ui: &mut Ui,
    pf: &mut ProjectFiles,
    font: &TermFont,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
    wants: &mut Vec<Want>,
) {
    let t = colors(ui);
    if pf.dock.iter_all_tabs().next().is_none() {
        return note(ui, "Click a file in the tree to open it here.");
    }
    let active = pf.dock.find_active_focused().map(|(_, tab)| tab.clone());
    let mut viewer = CodeTabs {
        open: &mut pf.open,
        git: &mut pf.git,
        search: &mut pf.search,
        root: &pf.tree.root,
        menu,
        font,
        active: active.as_ref(),
        active_rect: None,
        close: Vec::new(),
        actions,
        wants,
    };
    DockArea::new(&mut pf.dock)
        .id(Id::unique("code_tabs"))
        .style(dock_style(ui.style(), t))
        .show_add_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_inside(ui, &mut viewer);

    // 2 px accent line on top of the active tab.
    if let Some(rect) = viewer.active_rect {
        let bar = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + 2.0));
        ui.painter().rect_filled(bar, 0, t.accent);
    }
    let close = std::mem::take(&mut viewer.close);
    for tab in close {
        if pf.request_close(&tab)
            && let Some(at) = pf.dock.find_tab(&tab)
        {
            pf.dock.remove_tab(at);
        }
    }
    pf.forget_closed();
}

/// A code tab's title: `● main.rs` while it has unsaved changes.
pub fn tab_title(name: &str, dirty: bool) -> String {
    if dirty {
        format!("● {name}")
    } else {
        name.to_owned()
    }
}

struct CodeTabs<'a> {
    open: &'a mut HashMap<PathBuf, OpenFile>,
    git: &'a mut GitPanel,
    search: &'a mut SearchPanel,
    root: &'a Path,
    menu: &'a MenuContext<'a>,
    font: &'a TermFont,
    /// The tab in front of the focused part.
    active: Option<&'a CodeTab>,
    active_rect: Option<Rect>,
    /// Middle-clicked tabs.
    close: Vec<CodeTab>,
    actions: &'a mut Vec<Action>,
    /// What the visible previews want from the preview helper.
    wants: &'a mut Vec<Want>,
}

impl TabViewer for CodeTabs<'_> {
    type Tab = CodeTab;

    fn id(&mut self, tab: &mut CodeTab) -> Id {
        Id::unique(("code_tab", &*tab))
    }

    fn title(&mut self, tab: &mut CodeTab) -> WidgetText {
        let name = match tab {
            CodeTab::File(path) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let dirty = self
                    .open
                    .get(path.as_path())
                    .is_some_and(OpenFile::is_dirty);
                tab_title(&name, dirty)
            }
            CodeTab::Git => "Git".to_owned(),
            CodeTab::Search => "Search".to_owned(),
            CodeTab::Diff => self.git.diff_title(),
        };
        RichText::new(name).size(MONO_SIZE).into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut CodeTab) {
        match tab {
            CodeTab::File(path) => code_view(
                ui,
                path,
                self.open.get_mut(path.as_path()),
                self.wants,
                self.font,
                self.menu,
                self.actions,
            ),
            CodeTab::Git => {
                let mut git = Vec::new();
                let unsaved = self.open.values().filter(|f| f.is_dirty()).count();
                crate::ui::git_tab::show(ui, self.git, unsaved, &mut git);
                self.actions.extend(git.into_iter().map(Action::Git));
            }
            CodeTab::Diff => crate::ui::diff_view::show(ui, self.git.shown.as_ref()),
            CodeTab::Search => {
                crate::ui::search_tab::show(ui, self.root, self.search, self.actions);
            }
        }
    }

    /// The tab's close button: a file with unsaved changes asks first.
    fn on_close(&mut self, tab: &mut CodeTab) -> OnCloseResponse {
        let CodeTab::File(path) = tab else {
            return OnCloseResponse::Close;
        };
        if self
            .open
            .get_mut(path.as_path())
            .is_none_or(OpenFile::may_close)
        {
            OnCloseResponse::Close
        } else {
            OnCloseResponse::Focus
        }
    }

    fn on_tab_button(&mut self, tab: &mut CodeTab, response: &egui::Response) {
        if response.middle_clicked() {
            self.close.push(tab.clone());
        }
        if self.active == Some(&*tab) {
            self.active_rect = Some(response.rect);
        }
        // Bringing an editing tab to the front gives its editor the keyboard.
        if response.clicked()
            && let CodeTab::File(path) = tab
            && let Some(ed) = self
                .open
                .get_mut(path.as_path())
                .and_then(OpenFile::editing)
        {
            ed.focus = true;
        }
        if let CodeTab::File(path) = tab
            && response.hovered()
        {
            let path = path.strip_prefix(self.root).unwrap_or(path);
            response.clone().on_hover_text(path.display().to_string());
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut CodeTab, _path: egui_dock::NodePath) {
        let CodeTab::File(path) = tab else {
            return;
        };
        let items = file_menu::tree_items(path, false, self.menu);
        file_menu::show(ui, items, self.actions);
    }

    fn allowed_in_windows(&self, _tab: &mut CodeTab) -> bool {
        false
    }

    fn scroll_bars(&self, _tab: &CodeTab) -> [bool; 2] {
        [false, false] // every tab scrolls itself
    }
}

fn dock_style(base: &egui::Style, t: &Colors) -> egui_dock::Style {
    let mut s = egui_dock::Style::from_egui(base);
    s.dock_area_padding = None;
    s.main_surface_border_stroke = Stroke::NONE;
    s.main_surface_border_rounding = CornerRadius::ZERO;

    s.tab_bar.bg_fill = t.bg_panel_alt;
    s.tab_bar.height = 34.0;
    s.tab_bar.hline_color = t.border;
    s.tab_bar.corner_radius = CornerRadius::ZERO;
    s.tab_bar.fill_tab_bar = false;

    let tab = |bg: Color32, text: Color32| egui_dock::TabInteractionStyle {
        bg_fill: bg,
        text_color: text,
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::ZERO,
    };
    s.tab.active = tab(t.bg_panel, t.text);
    s.tab.focused = tab(t.bg_panel, t.text);
    s.tab.active_with_kb_focus = tab(t.bg_panel, t.text);
    s.tab.focused_with_kb_focus = tab(t.bg_panel, t.text);
    s.tab.inactive = tab(t.bg_panel_alt, t.text_muted);
    s.tab.inactive_with_kb_focus = tab(t.bg_panel_alt, t.text_muted);
    s.tab.hovered = tab(t.bg_hover, t.text);
    s.tab.hline_below_active_tab_name = false;
    s.tab.tab_body.bg_fill = t.bg_panel;
    s.tab.tab_body.stroke = Stroke::NONE;
    s.tab.tab_body.corner_radius = CornerRadius::ZERO;
    s.tab.tab_body.inner_margin = Margin::ZERO;

    s.buttons.close_tab_color = t.text_faint;
    s.buttons.close_tab_active_color = t.text;
    s.buttons.close_tab_bg_fill = t.bg_hover;

    s.separator.color_idle = t.border;
    s.separator.color_hovered = t.border_input;
    s.separator.color_dragged = t.accent;
    s.overlay.selection_color = t.accent.gamma_multiply(0.25);
    s
}

// ----- Code view -----

fn code_view(
    ui: &mut Ui,
    path: &Path,
    file: Option<&mut OpenFile>,
    wants: &mut Vec<Want>,
    font: &TermFont,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
) {
    let Some(file) = file else {
        return note(ui, "Loading…");
    };
    // Ctrl+F over this tab finds in it, even while a terminal has the keyboard; it is used
    // up so the terminal (drawn after this panel) doesn't also get it.
    if ui.rect_contains_pointer(ui.max_rect())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
    {
        file.open_find();
    }
    // Being edited: the editor, whatever the file's preview.
    if let Edit::On(_) = file.edit {
        return crate::ui::editor::show(ui, path, file, font, menu, actions);
    }
    // Only text has lines to go to; previews ignore the line.
    if !matches!(
        file.content.as_deref(),
        None | Some(Content::Text(_) | Content::Markdown { .. })
    ) {
        file.goto_line = None;
    }
    if let Some(Content::Preview { kind, size, .. }) = file.content.as_deref() {
        let (kind, size) = (*kind, *size);
        let edit = EditButton::new(file, menu.editor, actions);
        return crate::ui::preview::show(ui, path, file, kind, size, wants, font, edit);
    }
    if let Some(Content::Table { .. }) = file.content.as_deref() {
        let edit = EditButton::new(file, menu.editor, actions);
        return crate::ui::preview::table::show(ui, path, file, font, edit);
    }
    if let Some(Content::Markdown { .. }) = file.content.as_deref() {
        return crate::ui::preview::markdown::show(ui, path, file, font, menu, wants, actions);
    }
    // Why the last ✎ Edit (from a menu or the palette) didn't work, under the note.
    let edit_error = (file.edit_error.as_ref()).map(|e| e.hint(menu.editor));
    let more = edit_error.as_deref();
    match file.content.as_deref() {
        None => note(ui, "Loading…"),
        Some(Content::Missing) => note(ui, "This file was deleted."),
        Some(Content::Binary { size }) => {
            note_with(ui, &format!("Binary file — {}", format_size(*size)), more)
        }
        Some(Content::TooLarge { size }) => note_with(
            ui,
            &format!("Too large to show — {}", format_size(*size)),
            more,
        ),
        Some(Content::Error(e)) => note(ui, &format!("Couldn't read this file: {e}")),
        Some(Content::Preview { .. } | Content::Table { .. } | Content::Markdown { .. }) => {} // drawn above
        Some(Content::Text(_)) => {
            let tab = ui.max_rect();
            text_tab(ui, path, file, font, menu, actions);
            // ✎ Edit floats at the top right, clear of the scroll bar.
            let corner = Rect::from_min_max(
                pos2(tab.left(), tab.top() + 6.0),
                pos2(tab.right() - 18.0, tab.top() + 28.0),
            );
            let mut corner_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(corner)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            EditButton::new(file, menu.editor, actions).show(&mut corner_ui, path);
        }
    }
}

/// A file's text as the code tab: line numbers, line picking and the right-click menu, and
/// a jump to `goto_line` with its fading mark. Draws nothing for a file without text.
pub(crate) fn text_tab(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    font: &TermFont,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
) {
    let Some(content) = file.content.clone() else {
        return;
    };
    let Some(text) = content.text() else {
        return;
    };
    let jump = file.goto_line.take();
    if let Some(line) = jump {
        file.mark = Some((line, std::time::Instant::now()));
    }
    let mark = file.mark.and_then(|(line, since)| {
        let left = 1.0 - since.elapsed().as_secs_f32() / MARK_FADE;
        (left > 0.0).then_some((line, left))
    });
    if mark.is_some() {
        ui.ctx().request_repaint();
    } else {
        file.mark = None;
    }
    let picking = Picking {
        pick: &mut file.pick,
        menu,
        actions,
    };
    text_view(
        ui,
        path,
        text,
        file.spans.as_deref(),
        font,
        jump,
        mark,
        Some(picking),
        Some((&mut file.find, &mut file.found)),
    );
}

/// Scroll offset that shows `line` (1-based) a third of the way down a view `view_h` tall.
/// A line past the end shows the end; an empty file counts as one line.
pub(crate) fn jump_offset(line: u32, lines: usize, row_h: f32, view_h: f32) -> f32 {
    let line = (line as usize).clamp(1, lines.max(1));
    ((line - 1) as f32 * row_h - view_h / 3.0).max(0.0)
}

/// Scroll offset that brings `line` (1-based) into a view `view_h` tall now scrolled to
/// `offset`: None when the whole line is already in view, else as [`jump_offset`].
pub(crate) fn reveal_offset(
    line: u32,
    lines: usize,
    row_h: f32,
    view_h: f32,
    offset: f32,
) -> Option<f32> {
    let top = (line.max(1) - 1) as f32 * row_h;
    let shown = top >= offset && top + row_h <= offset + view_h;
    (!shown).then(|| jump_offset(line, lines, row_h, view_h))
}

/// Give parts of `job` (byte ranges in its text) a background color, splitting its
/// sections where needed. Ranges off the text or off a character boundary are skipped.
pub(crate) fn highlight(job: &mut LayoutJob, marks: &[(std::ops::Range<usize>, Color32)]) {
    let text = &job.text;
    let fits = |r: &std::ops::Range<usize>| {
        r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end)
    };
    let marks: Vec<_> = marks.iter().filter(|(r, _)| fits(r)).cloned().collect();
    if marks.is_empty() {
        return;
    }
    let mut cuts: Vec<usize> = job
        .sections
        .iter()
        .flat_map(|s| [s.byte_range.start.0, s.byte_range.end.0])
        .chain(marks.iter().flat_map(|(r, _)| [r.start, r.end]))
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut sections = Vec::with_capacity(cuts.len());
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let Some(section) = job
            .sections
            .iter()
            .find(|s| s.byte_range.start.0 <= a && a < s.byte_range.end.0)
        else {
            continue;
        };
        let mut piece = section.clone();
        if a != section.byte_range.start.0 {
            piece.leading_space = 0.0;
        }
        piece.byte_range = egui::text::ByteIndex(a)..egui::text::ByteIndex(b);
        if let Some((_, color)) = marks.iter().find(|(r, _)| r.start <= a && a < r.end) {
            piece.format.background = *color;
        }
        sections.push(piece);
    }
    job.sections = sections;
}

/// The marks for line `line` (0-based): every hit on it, the current one stronger.
pub(crate) fn line_marks(
    found: &Found,
    line: usize,
    t: &Colors,
) -> Vec<(std::ops::Range<usize>, Color32)> {
    let first = found.hits.partition_point(|(l, _)| *l < line);
    found.hits[first..]
        .iter()
        .take_while(|(l, _)| *l == line)
        .enumerate()
        .map(|(k, (_, range))| {
            let color = if found.current == Some(first + k) {
                t.find_current
            } else {
                t.find_match
            };
            (range.clone(), color)
        })
        .collect()
}

/// The find bar over a file's text: finds again when the text or the query changed, and
/// moves between matches. Returns the line (1-based) to bring into view.
pub(crate) fn find_strip(
    ui: &mut Ui,
    file: &TextFile,
    bar: &mut FindBar,
    found: &mut Found,
) -> Option<u32> {
    let t = colors(ui);
    let mut moved = found.refresh(file, bar);
    let count = if bar.query.is_empty() {
        String::new()
    } else {
        count_text(found.current, found.hits.len(), found.capped)
    };
    let event = Frame::new()
        .fill(t.bg_panel)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            find_bar::show(ui, bar, &count)
        })
        .inner;
    match event {
        Some(BarEvent::Edited) => moved |= found.refresh(file, bar),
        Some(BarEvent::Next) => {
            found.step(true);
            moved = true;
        }
        Some(BarEvent::Prev) => {
            found.step(false);
            moved = true;
        }
        Some(BarEvent::Close) | None => {}
    }
    if moved {
        // The count above is a frame behind.
        ui.ctx().request_repaint();
        found.current_line()
    } else {
        None
    }
}

/// Picking lines by their numbers, and the right-click menu on lines (see [`text_view`]).
pub(crate) struct Picking<'a> {
    pub pick: &'a mut LinePick,
    pub menu: &'a MenuContext<'a>,
    pub actions: &'a mut Vec<Action>,
}

/// A file's text with line numbers. `jump`: scroll to this line now. `mark`: (line, strength
/// from 1 to 0) to highlight a line that was just jumped to. `picking`: click line numbers
/// to pick lines (Shift+click for a range; Esc or a click on the code clears), and
/// right-click a line for its menu. Text selection works either way. `find`: the file's
/// find bar (drawn on top while open) and what it found (highlighted).
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_view(
    ui: &mut Ui,
    path: &Path,
    file: &TextFile,
    spans: Option<&Vec<Vec<Span>>>,
    font: &TermFont,
    jump: Option<u32>,
    mark: Option<(u32, f32)>,
    mut picking: Option<Picking<'_>>,
    find: Option<(&mut FindBar, &mut Found)>,
) {
    let t = colors(ui);
    let mut reveal = None;
    let mut found = match find {
        Some((bar, found)) if bar.open => {
            reveal = find_strip(ui, file, bar, found);
            // Closed this frame (Esc): no highlights.
            bar.open.then_some(found)
        }
        _ => None,
    };
    let mono = mono_font(MONO_SIZE);
    let (char_w, line_h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&mono, '0'), f.row_height(&mono)));
    let row_h = (line_h + 5.0).round();
    let digits = file.lines.len().to_string().len().max(2);
    let gutter = 16.0 + digits as f32 * char_w + 16.0;
    let code_w = file.longest.min(MAX_DRAW_CHARS) as f32 * char_w + 24.0;
    let fonts = code_fonts(font);

    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = ScrollArea::both()
        .id_salt(("code", path))
        .auto_shrink(false);
    if let Some(line) = jump {
        let y = jump_offset(line, file.lines.len(), row_h, ui.available_height());
        area = area.scroll_offset(vec2(0.0, y));
    }
    // A match the find bar moved to, out of view last frame.
    let reveal_id = Id::unique(("code-reveal", path));
    if let Some(y) = ui.data_mut(|d| d.remove_temp::<f32>(reveal_id)) {
        area = area.vertical_scroll_offset(y);
    }
    let output = area.show_rows(ui, row_h, file.lines.len(), |ui, range| {
        if let Some(found) = found.as_deref_mut() {
            found.top = range.start;
        }
        let middle = (range.start + range.end) / 2 + 1;
        crate::ui::editor::note_middle_line(ui.ctx(), path, middle as u32);
        let width = (gutter + code_w).max(ui.available_width());
        ui.set_min_width(width);
        // Esc clears picked lines when the pointer is over the code, and is used up: the
        // terminal (drawn after this panel) would pass it on and stop Claude.
        let visible = ui.max_rect().intersect(ui.clip_rect());
        if let Some(p) = picking.as_mut()
            && p.pick.range().is_some()
            && ui.rect_contains_pointer(visible)
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            p.pick.clear();
        }
        for i in range {
            let line = i as u32 + 1;
            let sense = if picking.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (rect, row) = ui.allocate_exact_size(vec2(width, row_h), sense);
            if let Some((marked, strength)) = mark
                && line == marked
            {
                let fill = t.accent.gamma_multiply(0.3 * strength);
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            if picking.as_ref().is_some_and(|p| p.pick.contains(line)) {
                ui.painter().rect_filled(rect, 0.0, t.bg_selected);
            }
            ui.painter().text(
                pos2(rect.left() + gutter - 16.0, rect.center().y),
                Align2::RIGHT_CENTER,
                (i + 1).to_string(),
                mono.clone(),
                t.code_gutter,
            );
            let line_spans = spans.and_then(|s| s.get(i)).map(Vec::as_slice);
            let mut job = line_job(file.line(i), line_spans, &fonts, t);
            if let Some(found) = found.as_deref() {
                highlight(&mut job, &line_marks(found, i, t));
            }
            let code = Rect::from_min_max(pos2(rect.left() + gutter, rect.top()), rect.max);
            let text = code_line(ui, code, job);
            let Some(p) = picking.as_mut() else {
                continue;
            };
            // On top of the row, so it gets the line numbers' clicks.
            let numbers = Rect::from_min_size(rect.min, vec2(gutter, row_h));
            let number = ui
                .interact(
                    numbers,
                    ui.scope_id().with(("line_number", i)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if number.clicked() {
                p.pick.click(line, ui.input(|i| i.modifiers.shift));
            } else if row.clicked() || text.clicked() {
                p.pick.clear();
            }
            let lines = p.pick.lines_for(line);
            for response in [&number, &row, &text] {
                response.context_menu(|ui| {
                    let items = file_menu::code_items(path, lines, p.menu);
                    file_menu::show(ui, items, p.actions);
                });
            }
        }
    });
    if let Some(line) = reveal
        && let Some(y) = reveal_offset(
            line,
            file.lines.len(),
            row_h,
            output.inner_rect.height(),
            output.state.clamped_offset().y,
        )
    {
        ui.data_mut(|d| d.insert_temp(reveal_id, y));
        ui.ctx().request_repaint();
    }
}

/// One line of code, selectable, at the left of `rect`.
fn code_line(ui: &mut Ui, rect: Rect, job: LayoutJob) -> egui::Response {
    // Not `ui.put`: that centers the text in the rect.
    let layout = Layout::left_to_right(Align::Center);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        ui.add(
            Label::new(job)
                .wrap_mode(TextWrapMode::Extend)
                .selectable(true),
        )
    })
    .inner
}

/// The code font in its three styles.
pub(crate) struct CodeFonts {
    pub(crate) regular: FontId,
    bold: FontId,
    italic: FontId,
}

pub(crate) fn code_fonts(font: &TermFont) -> CodeFonts {
    CodeFonts {
        regular: mono_font(MONO_SIZE),
        bold: FontId::new(MONO_SIZE, font.bold.clone()),
        italic: FontId::new(MONO_SIZE, font.italic.clone()),
    }
}

/// One line of code, coloured by its spans (byte offsets in the line).
pub(crate) fn line_job(
    line: &str,
    spans: Option<&[Span]>,
    fonts: &CodeFonts,
    t: &Colors,
) -> LayoutJob {
    let line = match line.char_indices().nth(MAX_DRAW_CHARS) {
        Some((cut, _)) => &line[..cut],
        None => line,
    };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for span in spans.unwrap_or_default() {
        let (start, end) = (span.start as usize, (span.end as usize).min(line.len()));
        // Colors from before a reload can be off for a moment; skip what doesn't fit.
        if start < at
            || start >= end
            || !line.is_char_boundary(start)
            || !line.is_char_boundary(end)
        {
            continue;
        }
        if start > at {
            job.append(&line[at..start], 0.0, format(Token::Plain, fonts, t));
        }
        job.append(&line[start..end], 0.0, format(span.token, fonts, t));
        at = end;
    }
    if at < line.len() || job.sections.is_empty() {
        job.append(&line[at..], 0.0, format(Token::Plain, fonts, t));
    }
    job
}

pub(crate) fn format(token: Token, fonts: &CodeFonts, t: &Colors) -> TextFormat {
    let (color, font) = match token {
        Token::Plain => (t.text, &fonts.regular),
        Token::Comment => (t.code_comment, &fonts.regular),
        Token::String => (t.code_string, &fonts.regular),
        Token::Number => (t.code_number, &fonts.regular),
        Token::Keyword => (t.code_keyword, &fonts.regular),
        Token::Type => (t.code_type, &fonts.regular),
        Token::Function => (t.code_function, &fonts.regular),
        Token::Meta => (t.text_muted, &fonts.regular),
        Token::Heading => (t.accent, &fonts.bold),
        Token::Emphasis => (t.text, &fonts.italic),
        Token::Strong => (t.text, &fonts.bold),
        Token::Invalid => (t.error, &fonts.regular),
    };
    TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::text_file;

    #[test]
    fn code_lines_start_at_the_left_edge() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 20.0));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let job = LayoutJob::simple_singleline(
                "fn main() {}".into(),
                FontId::monospace(12.0),
                Color32::WHITE,
            );
            code_line(ui, rect, job);
        });
        output.textures_delta.clear(); // no painter here
        let text = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.visual_bounding_rect()),
                _ => None,
            })
            .expect("the line was painted");
        assert!((text.left() - rect.left()).abs() < 1.0, "text at {text:?}");
    }

    #[test]
    fn ignored_entries_are_drawn_in_the_faint_color() {
        use crate::files::listing::Entry;
        use crate::testutil::{has_text_color, shapes};
        use egui::ThemePreference;

        let root = Path::new("/p");
        let entry = |ignored| Entry {
            name: "app.log".into(),
            path: root.join("app.log"),
            is_dir: false,
            ignored,
        };
        let drawn = |entry: &Entry, selected: bool| {
            let row = Row {
                depth: 0,
                kind: RowKind::Entry {
                    entry,
                    expanded: false,
                },
            };
            let selected = selected.then_some(entry.path.as_path());
            let menu = MenuContext {
                root,
                editor: None,
                claude_ready: false,
            };
            shapes(ThemePreference::Dark, |ui| {
                let mut actions = Vec::new();
                tree_row(
                    ui,
                    &row,
                    &ChangeLog::default(),
                    &menu,
                    selected,
                    &mut actions,
                );
            })
        };
        let (ignored, plain) = (entry(true), entry(false));
        for selected in [false, true] {
            let faint = |e| has_text_color(&drawn(e, selected), DARK.text_faint);
            assert!(faint(&ignored), "ignored, selected: {selected}");
            assert!(!faint(&plain), "not ignored, selected: {selected}");
        }
    }

    /// Draw a five-line file with `pick`, the pointer over it and Esc pressed. Returns
    /// whether Esc is still there for what's drawn after (the terminal).
    fn press_esc_over_code(pick: &mut LinePick) -> bool {
        use crate::testutil::TempDir;
        use crate::ui::file_menu::MenuContext;

        let dir = TempDir::new("code-esc");
        let path = dir.path().join("five.txt");
        std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();
        let Content::Text(file) = crate::files::load::load(&path) else {
            panic!("not text");
        };
        let ctx = egui::Context::default();
        let font = install_fonts(&ctx);
        apply_style(&ctx, egui::ThemePreference::Dark);
        let input = |events| egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input(Vec::new()), |_| {}).textures_delta.clear();
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let events = vec![egui::Event::PointerMoved(pos2(200.0, 20.0)), esc];
        let menu = MenuContext {
            root: dir.path(),
            editor: None,
            claude_ready: true,
        };
        let mut esc_left = false;
        let mut out = ctx.run_ui(input(events), |ui| {
            let mut actions = Vec::new();
            let picking = Picking {
                pick: &mut *pick,
                menu: &menu,
                actions: &mut actions,
            };
            text_view(
                ui,
                &path,
                &file,
                None,
                &font,
                None,
                None,
                Some(picking),
                None,
            );
            esc_left = ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        out.textures_delta.clear();
        esc_left
    }

    #[test]
    fn esc_clears_picked_lines_and_is_used_up() {
        // Esc also stops Claude: clearing a pick mustn't send it on to the terminal.
        let mut pick = LinePick::default();
        pick.click(2, false);
        let esc_left = press_esc_over_code(&mut pick);
        assert_eq!(pick.range(), None, "the pick is cleared");
        assert!(!esc_left, "Esc went on to the terminal");
    }

    #[test]
    fn esc_with_no_picked_lines_is_left_for_the_terminal() {
        let mut pick = LinePick::default();
        assert!(press_esc_over_code(&mut pick));
    }

    #[test]
    fn picked_lines_are_highlighted() {
        use crate::files::line_pick::LinePick;
        use crate::testutil::{TempDir, fill_count, shapes};
        use crate::ui::file_menu::MenuContext;
        use egui::ThemePreference;

        let dir = TempDir::new("code-pick");
        let path = dir.path().join("five.txt");
        std::fs::write(&path, "a\nb\nc\nd\ne\n").unwrap();
        let Content::Text(file) = crate::files::load::load(&path) else {
            panic!("not text");
        };
        let font = install_fonts(&egui::Context::default());
        let menu = MenuContext {
            root: dir.path(),
            editor: None,
            claude_ready: false,
        };
        let drawn = |pick: &mut LinePick| {
            shapes(ThemePreference::Dark, |ui| {
                let mut actions = Vec::new();
                let picking = Picking {
                    pick: &mut *pick,
                    menu: &menu,
                    actions: &mut actions,
                };
                text_view(
                    ui,
                    &path,
                    &file,
                    None,
                    &font,
                    None,
                    None,
                    Some(picking),
                    None,
                );
            })
        };
        let mut none = LinePick::default();
        assert_eq!(fill_count(&drawn(&mut none), DARK.bg_selected), 0);
        let mut two = LinePick::default();
        two.click(2, false);
        two.click(3, true);
        assert_eq!(fill_count(&drawn(&mut two), DARK.bg_selected), 2);
    }

    #[test]
    fn the_code_view_uses_the_themes_code_colors() {
        use crate::files::highlight::Highlighter;
        use crate::testutil::{TempDir, has_text_color, shapes};
        use egui::ThemePreference;

        // One file, highlighted once, drawn in Light then Dark with the same spans.
        let dir = TempDir::new("code-colors");
        let path = dir.path().join("main.rs");
        std::fs::write(&path, "let s = \"hi\";\n").unwrap();
        let Content::Text(file) = crate::files::load::load(&path) else {
            panic!("not text");
        };
        let spans = Highlighter::new()
            .highlight(&path, &file, &|| false)
            .expect("rust is highlighted");
        let font = install_fonts(&egui::Context::default());
        for (pref, set) in [
            (ThemePreference::Light, &LIGHT),
            (ThemePreference::Dark, &DARK),
        ] {
            let s = shapes(pref, |ui| {
                text_view(
                    ui,
                    &path,
                    &file,
                    Some(&spans),
                    &font,
                    None,
                    None,
                    None,
                    None,
                )
            });
            assert!(has_text_color(&s, set.code_gutter), "{pref:?} gutter");
            assert!(has_text_color(&s, set.code_string), "{pref:?} string");
        }
    }

    #[test]
    fn jumping_scrolls_to_the_line_and_marks_it() {
        use crate::testutil::{TempDir, has_fill, shapes};
        use egui::{Shape, ThemePreference};

        fn has_line(shapes: &[Shape], line: &str) -> bool {
            shapes.iter().any(|s| match s {
                Shape::Vec(inner) => has_line(inner, line),
                Shape::Text(t) => t.galley.text() == line,
                _ => false,
            })
        }

        let dir = TempDir::new("code-jump");
        let path = dir.path().join("long.txt");
        let text: String = (1..=300).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, text).unwrap();
        let Content::Text(file) = crate::files::load::load(&path) else {
            panic!("not text");
        };
        let font = install_fonts(&egui::Context::default());
        let drawn = |jump, mark| {
            shapes(ThemePreference::Dark, |ui| {
                text_view(ui, &path, &file, None, &font, jump, mark, None, None)
            })
        };

        let top = drawn(None, None);
        assert!(has_line(&top, "line 1") && !has_line(&top, "line 200"));
        let jumped = drawn(Some(200), Some((200, 1.0)));
        assert!(has_line(&jumped, "line 200"), "line 200 not in view");
        assert!(
            has_fill(&jumped, DARK.accent.gamma_multiply(0.3)),
            "no mark"
        );
    }

    #[test]
    fn jump_offset_puts_the_line_a_third_down() {
        assert_eq!(jump_offset(1, 100, 20.0, 300.0), 0.0);
        assert_eq!(jump_offset(100, 200, 20.0, 300.0), 1880.0);
        // Past the end: the last line.
        assert_eq!(jump_offset(500, 200, 20.0, 300.0), 3880.0);
        assert_eq!(jump_offset(5, 0, 20.0, 300.0), 0.0);
        assert_eq!(jump_offset(0, 10, 20.0, 300.0), 0.0);
    }

    fn sections(job: &LayoutJob) -> Vec<(&str, Color32)> {
        job.sections
            .iter()
            .map(|s| {
                let range = s.byte_range.start.0..s.byte_range.end.0;
                (&job.text[range], s.format.background)
            })
            .collect()
    }

    #[test]
    fn highlight_splits_sections_and_sets_backgrounds() {
        let mut job = LayoutJob::single_section("let needle = 1;".into(), TextFormat::default());
        highlight(&mut job, &[(4..10, Color32::RED)]);
        assert_eq!(
            sections(&job),
            [
                ("let ", Color32::TRANSPARENT),
                ("needle", Color32::RED),
                (" = 1;", Color32::TRANSPARENT)
            ]
        );
    }

    #[test]
    fn highlight_ignores_ranges_past_the_text() {
        let mut job = LayoutJob::single_section("é x".into(), TextFormat::default());
        highlight(&mut job, &[(1..2, Color32::RED), (3..9, Color32::RED)]);
        assert_eq!(sections(&job), [("é x", Color32::TRANSPARENT)]);
    }

    #[test]
    fn reveal_only_scrolls_when_the_line_is_out_of_view() {
        assert_eq!(reveal_offset(5, 100, 20.0, 400.0, 0.0), None);
        assert_eq!(
            reveal_offset(50, 100, 20.0, 400.0, 0.0),
            Some(jump_offset(50, 100, 20.0, 400.0))
        );
        assert_eq!(reveal_offset(50, 100, 20.0, 400.0, 900.0), None);
    }

    #[test]
    fn an_open_bar_highlights_matches_and_the_current_one() {
        let file = text_file("a needle\nneedle b");
        let (ctx, font) = crate::testutil::ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let path = PathBuf::from("/p/a.txt");
        let mut bar = crate::files::find::FindBar::default();
        bar.query = "needle".into();
        bar.open_now();
        let mut found = crate::files::find::Found::default();
        let shapes = crate::testutil::frame_at(&ctx, 1.0, vec![], |ui| {
            text_view(
                ui,
                &path,
                &file,
                None,
                &font,
                None,
                None,
                None,
                Some((&mut bar, &mut found)),
            )
        });
        let backgrounds: Vec<Color32> = crate::testutil::flat_shapes(&shapes)
            .into_iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => {
                    Some(t.galley.job.sections.iter().map(|s| s.format.background))
                }
                _ => None,
            })
            .flatten()
            .collect();
        assert!(backgrounds.contains(&DARK.find_match), "no match colour");
        assert!(
            backgrounds.contains(&DARK.find_current),
            "no current colour"
        );
    }

    #[test]
    fn ctrl_f_over_a_code_tab_opens_its_bar_and_is_used_up() {
        let (ctx, font) = crate::testutil::ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let root = PathBuf::from("/p");
        let path = root.join("a.txt");
        let mut file = OpenFile {
            content: Some(std::sync::Arc::new(Content::Text(text_file("a needle")))),
            ..Default::default()
        };
        let menu = MenuContext {
            root: &root,
            editor: None,
            claude_ready: false,
        };
        let (mut wants, mut actions) = (Vec::new(), Vec::new());
        let ctrl_f = egui::Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let mut left = true;
        let events = vec![egui::Event::PointerMoved(pos2(400.0, 400.0)), ctrl_f];
        crate::testutil::frame_at(&ctx, 1.0, events, |ui| {
            code_view(
                ui,
                &path,
                Some(&mut file),
                &mut wants,
                &font,
                &menu,
                &mut actions,
            );
            left = ui.input(|i| i.key_pressed(egui::Key::F));
        });
        assert!(file.find.open);
        assert!(!left, "Ctrl+F went on to the terminal");
    }

    #[test]
    fn a_failed_edit_on_a_tab_without_text_says_why() {
        use crate::files::edit_text::CantEdit;
        let (ctx, font) = crate::testutil::ready_ctx();
        let root = PathBuf::from("/p");
        let path = root.join("app.exe");
        let menu = MenuContext {
            root: &root,
            editor: Some("VS Code"),
            claude_ready: false,
        };
        let draw = |content: Content, cant: CantEdit| {
            let mut file = OpenFile {
                content: Some(std::sync::Arc::new(content)),
                edit_error: Some(cant),
                ..Default::default()
            };
            let (mut wants, mut actions) = (Vec::new(), Vec::new());
            crate::testutil::frame_at(&ctx, 1.0, vec![], |ui| {
                code_view(
                    ui,
                    &path,
                    Some(&mut file),
                    &mut wants,
                    &font,
                    &menu,
                    &mut actions,
                );
            })
        };
        let shapes = draw(Content::Binary { size: 2048 }, CantEdit::Binary);
        assert!(
            crate::testutil::text_center(&shapes, "Blaze can only edit text.").is_some(),
            "binary"
        );
        let shapes = draw(
            Content::TooLarge { size: 9 << 20 },
            CantEdit::TooLarge(9 << 20),
        );
        assert!(
            crate::testutil::text_center(
                &shapes,
                "Too large to edit in Blaze (over 1 MB). Use Open in VS Code."
            )
            .is_some(),
            "too large"
        );
    }

    fn header_texts(branch: Option<&str>) -> Vec<String> {
        fn texts(shapes: &[egui::Shape], out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(inner) => texts(inner, out),
                    _ => {}
                }
            }
        }
        let mut actions = Vec::new();
        let painted = crate::testutil::shapes(egui::ThemePreference::Dark, |ui| {
            header(ui, 0, branch, &mut actions)
        });
        let mut out = Vec::new();
        texts(&painted, &mut out);
        out
    }

    #[test]
    fn the_header_shows_the_branch() {
        let texts = header_texts(Some("main"));
        assert!(texts.contains(&"main".to_owned()), "{texts:?}");
        assert!(texts.contains(&"FILES".to_owned()), "{texts:?}");
    }

    #[test]
    fn the_header_search_button_opens_find_in_files() {
        let (ctx, _font) = crate::testutil::ready_ctx();
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let mut actions = Vec::new();
        let shapes =
            crate::testutil::frame_at(&ctx, 1.0, vec![], |ui| header(ui, 0, None, &mut actions));
        let center = crate::testutil::flat_shapes(&shapes)
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Circle(c) if c.radius == crate::ui::widgets::MAGNIFIER_RADIUS => {
                    Some(c.center)
                }
                _ => None,
            })
            .expect("the magnifier is drawn");
        crate::testutil::click(&ctx, center, |ui| header(ui, 0, None, &mut actions));
        assert!(
            actions.iter().any(|a| matches!(a, Action::FindInFiles)),
            "no FindInFiles"
        );
    }

    #[test]
    fn the_header_has_no_label_outside_a_repo() {
        assert_eq!(header_texts(None), vec!["FILES".to_owned()]);
    }

    #[test]
    fn an_unsaved_tab_has_a_dot() {
        assert_eq!(tab_title("main.rs", true), "● main.rs");
        assert_eq!(tab_title("main.rs", false), "main.rs");
    }
}
