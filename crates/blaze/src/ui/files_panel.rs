//! Right column (BLAZE_SPEC.md §4.3): "FILES" header, the project's file tree, and code tabs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use blaze_term::TermFont;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, CentralPanel, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Label,
    Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextFormat, TextWrapMode, Ui,
    WidgetText, pos2, vec2,
};
use egui_dock::{DockArea, TabViewer};

use crate::app::{Action, App};
use crate::config::{Mode, Snippet};
use crate::files::changes::ChangeLog;
use crate::files::highlight::{Span, Token};
use crate::files::load::{Content, TextFile, format_size};
use crate::files::project::{OpenFile, ProjectFiles, Tab as CodeTab};
use crate::files::tree::{DirListing, Row, RowKind};
use crate::git::state::{GitAction, GitPanel};
use crate::ports::model::groups;
use crate::ports::state::{PortsAction, PortsPanel};
use crate::theme::*;
use crate::ui::widgets::{branch_icon, note, one_line, section_label};
use crate::workers::preview::Want;

const ROW_HEIGHT: f32 = 24.0;
const INDENT: f32 = 16.0;
/// Characters drawn per code line (the rest of a minified line isn't useful to draw).
const MAX_DRAW_CHARS: usize = 2000;
/// Seconds a line stays marked after jumping to it.
const MARK_FADE: f32 = 1.5;

/// Draws the panel. Returns what the visible previews want from the preview helper.
pub fn show(app: &mut App, ui: &mut Ui, actions: &mut Vec<Action>) -> Vec<Want> {
    let t = colors(ui);
    let was_open = app.cfg.ui.right_open;
    let project = app.active_project().map(|p| p.id.clone());
    let changed = project.as_deref().map_or(0, |id| app.changed_count(id));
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
    // The Dev servers tab sorts programs by project (copied: the panel holds `cfg` mutably).
    let projects: Vec<(String, PathBuf)> = app
        .cfg
        .projects
        .iter()
        .map(|p| (p.name.clone(), p.path.clone()))
        .collect();
    let App {
        cfg,
        files,
        font,
        ports,
        ..
    } = app;
    let mut servers = Servers {
        panel: ports,
        projects: &projects,
    };
    let files = project.as_deref().and_then(|id| files.get_mut(id));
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
                    tree_resized =
                        body(ui, pf, font, &mut servers, tree_height, actions, &mut wants)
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

/// What the Dev servers tab draws from.
struct Servers<'a> {
    panel: &'a mut PortsPanel,
    /// Every project: (name, folder).
    projects: &'a [(String, PathBuf)],
}

/// "FILES", then on the right "Servers" (opens the Dev servers tab), "N changed by Claude"
/// and the branch. The last two open the Git tab.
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
                    ui.add_space(10.0);
                    let servers = Label::new(
                        RichText::new("Servers")
                            .size(SMALL_SIZE)
                            .color(t.text_muted),
                    )
                    .sense(Sense::click());
                    if ui
                        .add(servers)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text("Dev servers: every program listening on a port")
                        .clicked()
                    {
                        actions.push(Action::Ports(PortsAction::Open));
                    }
                });
            });
        });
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
    servers: &mut Servers,
    tree_height: &mut f32,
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
            tree(ui, pf, selected.as_deref(), actions);
        });
    let height = tree.response.rect.height();
    let resized = (height - *tree_height).abs() > 0.5;
    if resized {
        *tree_height = height;
    }
    CentralPanel::default()
        .frame(Frame::new())
        .show(ui, |ui| tabs(ui, pf, font, servers, actions, wants));
    resized
}

// ----- Tree -----

fn tree(ui: &mut Ui, pf: &ProjectFiles, selected: Option<&Path>, actions: &mut Vec<Action>) {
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
                tree_row(ui, row, &pf.changes, &pf.tree.root, selected, actions);
            }
        });
}

fn tree_row(
    ui: &mut Ui,
    row: &Row,
    changes: &ChangeLog,
    root: &Path,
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
    let color = if is_selected {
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
        if ui.button("Copy path").clicked() {
            actions.push(Action::CopyText(entry.path.display().to_string()));
            ui.close();
        }
        if let Ok(rel) = entry.path.strip_prefix(root)
            && ui.button("Copy relative path").clicked()
        {
            actions.push(Action::CopyText(rel.display().to_string()));
            ui.close();
        }
    });
}

/// "›" when closed, "⌄" when open, drawn with lines.
fn chevron(painter: &egui::Painter, c: egui::Pos2, open: bool, t: &Colors) {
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
    servers: &mut Servers,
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
        ports: &mut *servers.panel,
        projects: servers.projects,
        root: &pf.tree.root,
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
        if let Some(at) = pf.dock.find_tab(&tab) {
            pf.dock.remove_tab(at);
        }
    }
    pf.forget_closed();
}

struct CodeTabs<'a> {
    open: &'a mut HashMap<PathBuf, OpenFile>,
    git: &'a mut GitPanel,
    /// The Dev servers tab's state.
    ports: &'a mut PortsPanel,
    /// Every project: (name, folder).
    projects: &'a [(String, PathBuf)],
    root: &'a Path,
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
            CodeTab::File(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            CodeTab::Git => "Git".to_owned(),
            CodeTab::Diff => self.git.diff_title(),
            CodeTab::Ports => "Dev servers".to_owned(),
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
            ),
            CodeTab::Git => {
                let mut git = Vec::new();
                crate::ui::git_tab::show(ui, self.git, &mut git);
                self.actions.extend(git.into_iter().map(Action::Git));
            }
            CodeTab::Diff => crate::ui::diff_view::show(ui, self.git.shown.as_ref()),
            CodeTab::Ports => {
                // Being drawn is what keeps the ports being read.
                self.ports.seen(Instant::now());
                let rows = self.ports.rows.as_deref().unwrap_or_default();
                let groups = groups(rows, self.projects, Some(self.root));
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                let mut asked = Vec::new();
                crate::ui::ports_tab::show(ui, self.ports, &groups, now, &mut asked);
                self.actions.extend(asked.into_iter().map(Action::Ports));
            }
        }
    }

    fn on_tab_button(&mut self, tab: &mut CodeTab, response: &egui::Response) {
        if response.middle_clicked() {
            self.close.push(tab.clone());
        }
        if self.active == Some(&*tab) {
            self.active_rect = Some(response.rect);
        }
        if let CodeTab::File(path) = tab
            && response.hovered()
        {
            let path = path.strip_prefix(self.root).unwrap_or(path);
            response.clone().on_hover_text(path.display().to_string());
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut CodeTab, _path: egui_dock::NodePath) {
        let CodeTab::File(tab) = tab else {
            return;
        };
        if ui.button("Copy path").clicked() {
            self.actions
                .push(Action::CopyText(tab.display().to_string()));
            ui.close();
        }
        if let Ok(rel) = tab.strip_prefix(self.root)
            && ui.button("Copy relative path").clicked()
        {
            self.actions
                .push(Action::CopyText(rel.display().to_string()));
            ui.close();
        }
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
) {
    let Some(file) = file else {
        return note(ui, "Loading…");
    };
    // Only text has lines to go to; previews ignore the line.
    if !matches!(file.content.as_deref(), None | Some(Content::Text(_))) {
        file.goto_line = None;
    }
    if let Some(Content::Preview { kind, size, .. }) = file.content.as_deref() {
        let (kind, size) = (*kind, *size);
        return crate::ui::preview::show(ui, path, file, kind, size, wants, font);
    }
    if let Some(Content::Table { .. }) = file.content.as_deref() {
        return crate::ui::preview::table::show(ui, path, file, font);
    }
    match file.content.as_deref() {
        None => note(ui, "Loading…"),
        Some(Content::Missing) => note(ui, "This file was deleted."),
        Some(Content::Binary { size }) => {
            note(ui, &format!("Binary file — {}", format_size(*size)))
        }
        Some(Content::TooLarge { size }) => {
            note(ui, &format!("Too large to show — {}", format_size(*size)))
        }
        Some(Content::Error(e)) => note(ui, &format!("Couldn't read this file: {e}")),
        Some(Content::Preview { .. } | Content::Table { .. }) => {} // drawn above
        Some(Content::Text(text)) => {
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
            text_view(ui, path, text, file.spans.as_deref(), font, jump, mark);
        }
    }
}

/// Scroll offset that shows `line` (1-based) a third of the way down a view `view_h` tall.
/// A line past the end shows the end; an empty file counts as one line.
fn jump_offset(line: u32, lines: usize, row_h: f32, view_h: f32) -> f32 {
    let line = (line as usize).clamp(1, lines.max(1));
    ((line - 1) as f32 * row_h - view_h / 3.0).max(0.0)
}

/// A file's text with line numbers. `jump`: scroll to this line now. `mark`: (line, strength
/// from 1 to 0) to highlight a line that was just jumped to.
pub(crate) fn text_view(
    ui: &mut Ui,
    path: &Path,
    file: &TextFile,
    spans: Option<&Vec<Vec<Span>>>,
    font: &TermFont,
    jump: Option<u32>,
    mark: Option<(u32, f32)>,
) {
    let t = colors(ui);
    let mono = mono_font(MONO_SIZE);
    let (char_w, line_h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&mono, '0'), f.row_height(&mono)));
    let row_h = (line_h + 5.0).round();
    let digits = file.lines.len().to_string().len().max(2);
    let gutter = 16.0 + digits as f32 * char_w + 16.0;
    let code_w = file.longest.min(MAX_DRAW_CHARS) as f32 * char_w + 24.0;
    let fonts = CodeFonts {
        regular: mono.clone(),
        bold: FontId::new(MONO_SIZE, font.bold.clone()),
        italic: FontId::new(MONO_SIZE, font.italic.clone()),
    };

    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = ScrollArea::both()
        .id_salt(("code", path))
        .auto_shrink(false);
    if let Some(line) = jump {
        let y = jump_offset(line, file.lines.len(), row_h, ui.available_height());
        area = area.scroll_offset(vec2(0.0, y));
    }
    area.show_rows(ui, row_h, file.lines.len(), |ui, range| {
        let width = (gutter + code_w).max(ui.available_width());
        ui.set_min_width(width);
        for i in range {
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
            if let Some((line, strength)) = mark
                && i + 1 == line as usize
            {
                let fill = t.accent.gamma_multiply(0.3 * strength);
                ui.painter().rect_filled(rect, 0.0, fill);
            }
            ui.painter().text(
                pos2(rect.left() + gutter - 16.0, rect.center().y),
                Align2::RIGHT_CENTER,
                (i + 1).to_string(),
                mono.clone(),
                t.code_gutter,
            );
            let line_spans = spans.and_then(|s| s.get(i)).map(Vec::as_slice);
            let job = line_job(file.line(i), line_spans, &fonts, t);
            let code = Rect::from_min_max(pos2(rect.left() + gutter, rect.top()), rect.max);
            code_line(ui, code, job);
        }
    });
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

struct CodeFonts {
    regular: FontId,
    bold: FontId,
    italic: FontId,
}

fn line_job(line: &str, spans: Option<&[Span]>, fonts: &CodeFonts, t: &Colors) -> LayoutJob {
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

fn format(token: Token, fonts: &CodeFonts, t: &Colors) -> TextFormat {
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
                text_view(ui, &path, &file, Some(&spans), &font, None, None)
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
                text_view(ui, &path, &file, None, &font, jump, mark)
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
    fn the_header_has_no_branch_label_outside_a_repo() {
        assert_eq!(
            header_texts(None),
            vec!["FILES".to_owned(), "Servers".to_owned()]
        );
    }

    #[test]
    fn the_header_always_has_the_servers_button() {
        for branch in [None, Some("main")] {
            let texts = header_texts(branch);
            assert!(texts.contains(&"Servers".to_owned()), "{texts:?}");
        }
    }
}
