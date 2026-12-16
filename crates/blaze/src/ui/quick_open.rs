//! The Ctrl+P / Ctrl+Shift+P box: find a file in the active project by typing part of its
//! name, or, after `>`, run any command that can run now by typing part of its name.

use std::sync::Arc;

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    Align2, Frame, Id, Key, Margin, Modal, Modifiers, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Ui, pos2, vec2,
};

use crate::app::{Action, App};
use crate::commands::{Entry, Run};
use crate::config::Mode;
use crate::files::fuzzy::{Hit, rank};
use crate::files::listing::{AllFiles, from_relative};
use crate::theme::*;
use crate::ui::widgets::*;

/// Most files shown.
const LIMIT: usize = 50;
/// Most commands shown (all of them, in practice).
const COMMAND_LIMIT: usize = 200;
const WIDTH: f32 = 600.0;
const ROW_HEIGHT: f32 = 30.0;
const VISIBLE_ROWS: f32 = 12.0;
/// A query starting with this lists commands.
const SIGN: char = '>';

/// Which list the box shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Files,
    Commands,
}

pub struct QuickOpen {
    /// The project whose files are listed: none in SSH mode or with no project picked.
    /// The files-panel state it lists (a `files_key`), when there is one.
    pub project: Option<String>,
    pub query: String,
    pub selected: usize,
    pub hits: Vec<Hit>,
    /// The commands that match, as indexes into the list `show` was given.
    pub command_hits: Vec<Hit>,
    /// The query and list `hits` came from, to rank again only when one changes.
    ranked: Option<(String, Arc<AllFiles>)>,
    /// The query, labels and ids `command_hits` came from.
    ranked_commands: Option<Ranked>,
    /// The list ranked last, to start at the top when it changes.
    shown: Page,
    /// The query was set here, not typed: put the text cursor at its end.
    cursor_to_end: bool,
    /// The selection moved with the keyboard; scroll it into view.
    moved: bool,
}

impl QuickOpen {
    pub fn new(project: Option<String>, page: Page) -> Self {
        Self {
            project,
            query: start_query(page),
            selected: 0,
            hits: Vec::new(),
            command_hits: Vec::new(),
            ranked: None,
            ranked_commands: None,
            shown: page,
            cursor_to_end: true,
            moved: false,
        }
    }

    /// Commands when the query starts with `>`, else files.
    pub fn page(&self) -> Page {
        if self.query.starts_with(SIGN) {
            Page::Commands
        } else {
            Page::Files
        }
    }

    /// The key of `page` was pressed in the open box. True: that list was showing, so the
    /// box closes. Else the box now shows it, with nothing typed.
    pub fn switch(&mut self, page: Page) -> bool {
        if self.page() == page {
            return true;
        }
        self.query = start_query(page);
        self.selected = 0;
        self.cursor_to_end = true;
        false
    }

    /// Start at the top of a list the box just switched to (typed or by key).
    fn follow_page(&mut self) {
        let page = self.page();
        if page != self.shown {
            self.shown = page;
            self.selected = 0;
            self.ranked = None;
            self.ranked_commands = None;
        }
    }

    /// Rank the files again if the query or the list changed.
    pub fn refresh(&mut self, index: Option<&Arc<AllFiles>>) {
        let Some(index) = index else { return };
        let same = self
            .ranked
            .as_ref()
            .is_some_and(|(q, list)| *q == self.query && Arc::ptr_eq(list, index));
        if same {
            return;
        }
        self.hits = rank(&self.query, &index.files, LIMIT);
        self.selected = 0;
        self.ranked = Some((self.query.clone(), index.clone()));
    }

    /// Rank the commands by the text after `>`. A new query starts at the top. When only the
    /// list changed (a session ended, Git got busy), the selection stays on the command it
    /// was on, or inside the list if that command is gone.
    pub fn refresh_commands(&mut self, entries: &[Entry]) {
        let labels: Vec<String> = entries.iter().map(|e| e.label.clone()).collect();
        let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
        let last = self.ranked_commands.as_ref();
        let same_query = last.is_some_and(|r| r.query == self.query);
        if same_query && last.is_some_and(|r| r.labels == labels && r.ids == ids) {
            return;
        }
        let was_on = last
            .filter(|_| same_query)
            .and_then(|r| {
                let hit = self.command_hits.get(self.selected)?;
                r.ids.get(hit.index)
            })
            .cloned();
        let typed = self.query.strip_prefix(SIGN).unwrap_or(&self.query).trim();
        self.command_hits = rank(typed, &labels, COMMAND_LIMIT);
        self.selected = match was_on {
            None => 0,
            Some(id) => (self.command_hits.iter())
                .position(|h| ids[h.index] == id)
                .unwrap_or_else(|| self.selected.min(self.command_hits.len().saturating_sub(1))),
        };
        self.ranked_commands = Some(Ranked {
            query: self.query.clone(),
            labels,
            ids,
        });
    }

    fn step(&mut self, down: bool) {
        let len = match self.page() {
            Page::Files => self.hits.len(),
            Page::Commands => self.command_hits.len(),
        };
        if len == 0 {
            return;
        }
        self.selected = if down {
            (self.selected + 1).min(len - 1)
        } else {
            self.selected.saturating_sub(1)
        };
        self.moved = true;
    }
}

/// What a ranking of the commands was made from.
struct Ranked {
    query: String,
    labels: Vec<String>,
    ids: Vec<String>,
}

fn start_query(page: Page) -> String {
    match page {
        Page::Files => String::new(),
        Page::Commands => SIGN.to_string(),
    }
}

/// Whether a key may open the box on `page`. Files need Code mode and a project with a files
/// panel; commands open everywhere.
pub fn opens(page: Page, mode: Mode, has_files: bool) -> bool {
    page == Page::Commands || (mode == Mode::Code && has_files)
}

/// The keys the list handles this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListKeys {
    pub up: bool,
    pub down: bool,
    pub enter: bool,
    pub escape: bool,
}

/// Take the list's keys out of the input before the text field (or a terminal) sees them.
pub fn take_list_keys(ctx: &egui::Context) -> ListKeys {
    ctx.input_mut(|i| ListKeys {
        up: i.consume_key(Modifiers::NONE, Key::ArrowUp),
        down: i.consume_key(Modifiers::NONE, Key::ArrowDown),
        enter: i.consume_key(Modifiers::NONE, Key::Enter),
        escape: i.consume_key(Modifiers::NONE, Key::Escape),
    })
}

fn query_id() -> Id {
    Id::unique("quick-open-query")
}

/// The text field. It keeps the keyboard while the box is open.
fn query_field(ui: &mut Ui, open: &mut QuickOpen) {
    let t = colors(ui);
    let id = query_id();
    if std::mem::take(&mut open.cursor_to_end) {
        // egui keeps a field's cursor between uses: one left before the `>` would put typed
        // letters in front of it.
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let end = CCursor::new(open.query.chars().count());
        state.cursor.set_char_range(Some(CCursorRange::one(end)));
        state.store(ui.ctx(), id);
    }
    let edit = ui.add(
        TextEdit::singleline(&mut open.query)
            .id(id)
            .hint_text("Go to file… type part of its name, or > for commands")
            .font(ui_font(14.0))
            .text_color(t.text)
            .background_color(t.bg_input)
            .margin(Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY),
    );
    if !edit.has_focus() {
        edit.request_focus();
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, entries: &[Entry], actions: &mut Vec<Action>) {
    let App {
        quick_open, files, ..
    } = app;
    let Some(open) = quick_open.as_mut() else {
        return;
    };
    let pf = open.project.as_deref().and_then(|id| files.get(id));
    let root = pf.map(|pf| pf.tree.root.clone());
    let index = pf.and_then(|pf| pf.index.clone());
    let rank_now = |open: &mut QuickOpen| {
        open.follow_page();
        match open.page() {
            Page::Files => open.refresh(index.as_ref()),
            Page::Commands => open.refresh_commands(entries),
        }
    };
    rank_now(open);

    let keys = take_list_keys(ctx);
    if keys.escape {
        actions.push(Action::CloseQuickOpen);
        return;
    }
    if keys.up || keys.down {
        open.step(keys.down);
    }
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(10)
        .shadow(ctx.global_style().visuals.window_shadow);
    let area =
        Modal::default_area(Id::unique("quick-open")).anchor(Align2::CENTER_TOP, vec2(0.0, 72.0));
    let modal = Modal::new(Id::unique("quick-open"))
        .area(area)
        .backdrop_color(t.backdrop_soft)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            query_field(ui, open);
            // Rank again with what was typed this frame, so the list and Enter match it.
            rank_now(open);
            ui.add_space(6.0);
            match open.page() {
                Page::Files => {
                    let (Some(root), Some(index)) = (&root, &index) else {
                        let text = if root.is_some() {
                            "Listing files…"
                        } else {
                            "Pick a project to find its files."
                        };
                        return note(ui, text);
                    };
                    let chosen = |hit: &Hit| from_relative(root, &index.files[hit.index]);
                    let picked = if keys.enter {
                        open.hits.get(open.selected).cloned()
                    } else {
                        None
                    };
                    if let Some(hit) = picked {
                        actions.push(Action::OpenFile(chosen(&hit)));
                        actions.push(Action::CloseQuickOpen);
                        return;
                    }
                    if index.files.is_empty() {
                        note(ui, "This project has no files.");
                    } else if open.hits.is_empty() {
                        note(ui, &format!("No files match “{}”.", open.query.trim()));
                    } else {
                        if let Some(i) = results(ui, open, index) {
                            actions.push(Action::OpenFile(chosen(&open.hits[i])));
                            actions.push(Action::CloseQuickOpen);
                        }
                        footer(ui, index);
                    }
                }
                Page::Commands => {
                    let mut picked = if keys.enter {
                        open.command_hits.get(open.selected).map(|h| h.index)
                    } else {
                        None
                    };
                    if open.command_hits.is_empty() {
                        let typed = open.query.strip_prefix(SIGN).unwrap_or(&open.query);
                        note(ui, &format!("No commands match “{}”.", typed.trim()));
                    } else {
                        if let Some(i) = command_rows(ui, open, entries) {
                            picked = Some(open.command_hits[i].index);
                        }
                        command_footer(ui);
                    }
                    if let Some(entry) = picked.and_then(|i| entries.get(i)) {
                        match &entry.run {
                            Run::GoToFile => {
                                open.switch(Page::Files);
                            }
                            Run::Actions(list) => actions.push(Action::RunCommand {
                                id: entry.id.clone(),
                                actions: list.clone(),
                            }),
                        }
                    }
                }
            }
        });
    if modal.should_close() {
        actions.push(Action::CloseQuickOpen);
    }
}

fn note(ui: &mut Ui, text: &str) {
    let t = colors(ui);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(text).color(t.text_faint));
    });
    ui.add_space(6.0);
}

/// The file rows. Returns the row clicked, if any.
fn results(ui: &mut Ui, open: &mut QuickOpen, list: &AllFiles) -> Option<usize> {
    let t = colors(ui);
    let mut clicked = None;
    let moved = std::mem::take(&mut open.moved);
    ScrollArea::vertical()
        .max_height(ROW_HEIGHT * VISIBLE_ROWS)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, hit) in open.hits.iter().enumerate() {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
                let selected = i == open.selected;
                row_background(ui.painter(), rect, selected, response.hovered(), t);
                let job = row_text(
                    &list.files[hit.index],
                    &hit.positions,
                    rect.width() - 20.0,
                    t,
                );
                let galley = ui.painter().layout_job(job);
                let y = rect.center().y - galley.size().y / 2.0;
                ui.painter()
                    .galley(pos2(rect.left() + 10.0, y), galley, t.text);
                if selected && moved {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(i);
                }
            }
        });
    clicked
}

/// The command rows: the label (matched letters in bold), and at the right the shortcut or
/// "needs you". Returns the row clicked (an index into `command_hits`), if any.
fn command_rows(ui: &mut Ui, open: &mut QuickOpen, entries: &[Entry]) -> Option<usize> {
    let t = colors(ui);
    let mut clicked = None;
    let moved = std::mem::take(&mut open.moved);
    ScrollArea::vertical()
        .id_salt("quick-open-commands")
        .max_height(ROW_HEIGHT * VISIBLE_ROWS)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, hit) in open.command_hits.iter().enumerate() {
                let Some(entry) = entries.get(hit.index) else {
                    continue;
                };
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
                let selected = i == open.selected;
                row_background(ui.painter(), rect, selected, response.hovered(), t);
                // The right side first, so the label knows how much room it has.
                let right = if entry.needs_you {
                    Some(("needs you", t.needs_you))
                } else {
                    entry.keys.as_deref().map(|k| (k, t.text_faint))
                };
                let mut label_end = rect.right() - 10.0;
                if let Some((text, color)) = right {
                    let galley =
                        ui.painter()
                            .layout_no_wrap(text.to_owned(), ui_font(SMALL_SIZE), color);
                    let size = galley.size();
                    let at = pos2(rect.right() - 10.0 - size.x, rect.center().y - size.y / 2.0);
                    label_end = at.x - 16.0;
                    ui.painter().galley(at, galley, color);
                }
                let width = (label_end - rect.left() - 10.0).max(0.0);
                let job = label_text(&entry.label, &hit.positions, width, t);
                let galley = ui.painter().layout_job(job);
                let y = rect.center().y - galley.size().y / 2.0;
                ui.painter()
                    .galley(pos2(rect.left() + 10.0, y), galley, t.text);
                if selected && moved {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(i);
                }
            }
        });
    clicked
}

/// A command's label with the matched letters in the accent color, cut to one line.
fn label_text(label: &str, positions: &[usize], max_width: f32, t: &Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (i, c) in label.chars().enumerate() {
        let format = if positions.contains(&i) {
            TextFormat::simple(strong_font(UI_SIZE), t.accent)
        } else {
            TextFormat::simple(ui_font(UI_SIZE), t.text)
        };
        job.append(&c.to_string(), 0.0, format);
    }
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('…');
    job
}

/// "main.rs   src/app" with the matched letters in the accent color, cut to one line.
fn row_text(path: &str, positions: &[usize], max_width: f32, t: &Colors) -> LayoutJob {
    let chars: Vec<char> = path.chars().collect();
    let name_start = chars.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    let mut parts = vec![(name_start..chars.len(), t.text, UI_SIZE)];
    if name_start > 0 {
        parts.push((0..name_start - 1, t.text_faint, SMALL_SIZE));
    }
    let mut job = LayoutJob::default();
    for (n, (range, color, size)) in parts.into_iter().enumerate() {
        if n > 0 {
            job.append("   ", 0.0, TextFormat::simple(ui_font(size), color));
        }
        for i in range {
            let format = if positions.contains(&i) {
                TextFormat::simple(strong_font(size), t.accent)
            } else {
                TextFormat::simple(ui_font(size), color)
            };
            job.append(&chars[i].to_string(), 0.0, format);
        }
    }
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.overflow_character = Some('…');
    job
}

fn footer(ui: &mut Ui, list: &AllFiles) {
    let count = list.files.len();
    let mut text = format!("{count} files · ↑↓ to move · Enter to open · Esc to close");
    if list.truncated {
        text = format!("Only the first {count} files are searched · Enter to open");
    }
    footer_line(ui, &text);
}

fn command_footer(ui: &mut Ui) {
    footer_line(
        ui,
        "↑↓ to move · Enter to run · Esc to close · Delete the > to find a file",
    );
}

fn footer_line(ui: &mut Ui, text: &str) {
    let t = colors(ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(text).size(SMALL_SIZE).color(t.text_faint));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Run;
    use crate::testutil::{flat_shapes, has_text_color, shapes, text_center};
    use std::path::Path;

    fn list(files: &[&str]) -> Arc<AllFiles> {
        Arc::new(AllFiles {
            files: files.iter().map(|f| f.to_string()).collect(),
            truncated: false,
        })
    }

    #[test]
    fn relative_paths_use_the_platform_separator() {
        let root = Path::new("project");
        assert_eq!(
            from_relative(root, "src/ui/view.rs"),
            root.join("src").join("ui").join("view.rs")
        );
    }

    #[test]
    fn results_follow_the_query_and_reset_the_selection() {
        let files = list(&["src/main.rs", "src/lib.rs", "README.md"]);
        let mut q = QuickOpen::new(Some("p".into()), Page::Files);
        q.refresh(Some(&files));
        assert_eq!(q.hits.len(), 3);
        q.step(true);
        assert_eq!(q.selected, 1);
        q.query = "lib".into();
        q.refresh(Some(&files));
        assert_eq!(q.hits.len(), 1);
        assert_eq!(q.selected, 0);
    }

    #[test]
    fn the_selection_stays_inside_the_results() {
        let files = list(&["a.rs", "b.rs"]);
        let mut q = QuickOpen::new(Some("p".into()), Page::Files);
        q.refresh(Some(&files));
        q.step(false);
        assert_eq!(q.selected, 0);
        q.step(true);
        q.step(true);
        assert_eq!(q.selected, 1);
    }

    fn entry(label: &str, keys: Option<&str>, needs_you: bool) -> Entry {
        Entry {
            id: label.to_owned(),
            label: label.to_owned(),
            keys: keys.map(str::to_owned),
            needs_you,
            run: Run::GoToFile,
        }
    }

    fn indexes(q: &QuickOpen) -> Vec<usize> {
        q.command_hits.iter().map(|h| h.index).collect()
    }

    #[test]
    fn the_greater_than_sign_picks_the_list() {
        let mut q = QuickOpen::new(Some("p".into()), Page::Commands);
        assert_eq!((q.query.as_str(), q.page()), (">", Page::Commands));
        q.query = "src>".into();
        assert_eq!(q.page(), Page::Files);
        q.query.clear();
        assert_eq!(q.page(), Page::Files);
    }

    #[test]
    fn the_keys_switch_lists_and_close_the_one_showing() {
        let mut q = QuickOpen::new(Some("p".into()), Page::Commands);
        q.query = ">git".into();
        assert!(!q.switch(Page::Files));
        assert_eq!((q.query.as_str(), q.page()), ("", Page::Files));
        assert!(!q.switch(Page::Commands));
        assert_eq!(q.query, ">");
        assert!(q.switch(Page::Commands));
    }

    #[test]
    fn files_open_only_in_code_mode_with_a_project() {
        assert!(opens(Page::Files, Mode::Code, true));
        assert!(!opens(Page::Files, Mode::Code, false));
        assert!(!opens(Page::Files, Mode::Ssh, true));
        assert!(opens(Page::Commands, Mode::Ssh, false));
        assert!(opens(Page::Commands, Mode::Code, false));
    }

    #[test]
    fn commands_are_ranked_by_what_follows_the_sign() {
        let list = [
            entry("New session", None, false),
            entry("Git: Pull", None, false),
            entry("Git: Push", None, false),
        ];
        let mut q = QuickOpen::new(None, Page::Commands);
        q.refresh_commands(&list);
        assert_eq!(indexes(&q), [0, 1, 2]);
        q.query = "> gpu".into();
        q.refresh_commands(&list);
        assert_eq!(indexes(&q), [1, 2]);
    }

    #[test]
    fn the_selection_stays_in_range_when_the_list_shrinks() {
        let three = [
            entry("a", None, false),
            entry("b", None, false),
            entry("c", None, false),
        ];
        let mut q = QuickOpen::new(None, Page::Commands);
        q.refresh_commands(&three);
        q.step(true);
        q.refresh_commands(&three);
        assert_eq!(q.selected, 1);
        q.step(true);
        q.refresh_commands(&three[..1]);
        assert_eq!(q.selected, 0);
    }

    #[test]
    fn the_selection_stays_on_its_command_when_rows_move() {
        let three = [
            entry("a", None, false),
            entry("b", None, false),
            entry("c", None, false),
        ];
        let mut q = QuickOpen::new(None, Page::Commands);
        q.refresh_commands(&three);
        q.step(true);
        q.step(true);
        // A row comes in above it (a session started, Git came back from busy).
        let four = [
            entry("x", None, false),
            entry("a", None, false),
            entry("b", None, false),
            entry("c", None, false),
        ];
        q.refresh_commands(&four);
        assert_eq!(q.command_hits[q.selected].index, 3);
        // Renamed but the same command ("Connect to server" becomes "Go to server").
        let mut renamed = four;
        renamed[3].label = "c, now connected".into();
        q.refresh_commands(&renamed);
        assert_eq!(q.command_hits[q.selected].index, 3);
    }

    #[test]
    fn a_command_row_shows_its_keys_and_bold_matches() {
        let list = [
            entry("New session", Some("Ctrl+Shift+N"), false),
            entry("Go to session: Fix — beta", None, true),
        ];
        let t = colors_of(true);
        let mut q = QuickOpen::new(None, Page::Commands);
        q.query = ">ns".into();
        q.refresh_commands(&list);
        let drawn = shapes(egui::ThemePreference::Dark, |ui| {
            command_rows(ui, &mut q, &list);
        });
        assert!(text_center(&drawn, "Ctrl+Shift+N").is_some());
        assert!(has_text_color(&drawn, t.accent));
        assert!(text_center(&drawn, "needs you").is_none());
        q.query = ">".into();
        q.refresh_commands(&list);
        let drawn = shapes(egui::ThemePreference::Dark, |ui| {
            command_rows(ui, &mut q, &list);
        });
        assert!(text_center(&drawn, "needs you").is_some());
        assert!(has_text_color(&drawn, t.needs_you));
    }

    #[test]
    fn a_long_label_is_cut_to_one_line_and_keeps_its_keys() {
        let long = format!("Go to project: {}", "x".repeat(300));
        let list = [entry(&long, Some("Ctrl+2"), false)];
        let mut q = QuickOpen::new(None, Page::Commands);
        q.refresh_commands(&list);
        let drawn = shapes(egui::ThemePreference::Dark, |ui| {
            ui.set_width(600.0);
            command_rows(ui, &mut q, &list);
        });
        let keys = text_center(&drawn, "Ctrl+2").expect("the keys are drawn");
        let label = flat_shapes(&drawn)
            .into_iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text().starts_with("Go to project") => Some(t),
                _ => None,
            })
            .expect("the label is drawn");
        assert_eq!(label.galley.rows.len(), 1);
        let last = label.galley.rows[0].glyphs.last().expect("glyphs").chr;
        assert_eq!(last, '…');
        assert!(label.pos.x + label.galley.rect.max.x < keys.x);
    }

    #[test]
    fn palette_keys_are_taken_before_the_text_box_sees_them() {
        let ctx = egui::Context::default();
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let input = egui::RawInput {
            events: vec![
                press(Key::Enter),
                press(Key::Escape),
                press(Key::ArrowUp),
                press(Key::ArrowDown),
            ],
            ..Default::default()
        };
        let mut keys = None;
        let mut left = usize::MAX;
        let mut output = ctx.run_ui(input, |ui| {
            keys = Some(take_list_keys(ui.ctx()));
            left = ui.ctx().input(|i| i.events.len());
        });
        output.textures_delta.clear();
        assert_eq!(
            keys,
            Some(ListKeys {
                up: true,
                down: true,
                enter: true,
                escape: true
            })
        );
        assert_eq!(left, 0);
    }

    #[test]
    fn typing_after_the_box_opens_goes_after_the_sign() {
        let ctx = egui::Context::default();
        // A cursor left at the start by an earlier use of the box.
        let mut stale = egui::text_edit::TextEditState::default();
        stale
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(0),
            )));
        stale.store(&ctx, query_id());
        let mut q = QuickOpen::new(None, Page::Commands);
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                query_field(ui, &mut q);
            });
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![egui::Event::Text("g".into())]);
        assert_eq!(q.query, ">g");
    }

    #[test]
    fn deleting_the_sign_starts_the_file_list_at_the_top() {
        let files = list(&["a.rs", "b.rs", "c.rs"]);
        let three = [
            entry("a", None, false),
            entry("b", None, false),
            entry("c", None, false),
        ];
        let mut q = QuickOpen::new(Some("p".into()), Page::Files);
        q.refresh(Some(&files));
        q.query = ">".into();
        q.follow_page();
        q.refresh_commands(&three);
        q.step(true);
        q.step(true);
        assert_eq!(q.selected, 2);
        q.query.clear();
        q.follow_page();
        q.refresh(Some(&files));
        assert_eq!(q.selected, 0);
    }

    #[test]
    fn nothing_is_ranked_before_the_list_arrives() {
        let mut q = QuickOpen::new(Some("p".into()), Page::Files);
        q.refresh(None);
        assert!(q.hits.is_empty());
        q.step(true);
        assert_eq!(q.selected, 0);
    }
}
