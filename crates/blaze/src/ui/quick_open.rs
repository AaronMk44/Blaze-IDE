//! Ctrl+P: find a file in the active project by typing part of its name.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Frame, Id, Key, Margin, Modal, Modifiers, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Ui, pos2, vec2,
};

use crate::app::{Action, App};
use crate::files::fuzzy::{Hit, rank};
use crate::files::listing::{AllFiles, from_relative};
use crate::theme::*;
use crate::ui::widgets::*;

/// Most results shown.
const LIMIT: usize = 50;
const WIDTH: f32 = 600.0;
const ROW_HEIGHT: f32 = 30.0;
const VISIBLE_ROWS: f32 = 12.0;

pub struct QuickOpen {
    pub project: String,
    pub query: String,
    pub selected: usize,
    pub hits: Vec<Hit>,
    /// The query and list `hits` came from, to rank again only when one changes.
    ranked: Option<(String, Arc<AllFiles>)>,
    /// The selection moved with the keyboard; scroll it into view.
    moved: bool,
}

impl QuickOpen {
    pub fn new(project: String) -> Self {
        Self {
            project,
            query: String::new(),
            selected: 0,
            hits: Vec::new(),
            ranked: None,
            moved: false,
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

    fn step(&mut self, down: bool) {
        if self.hits.is_empty() {
            return;
        }
        let last = self.hits.len() - 1;
        self.selected = if down {
            (self.selected + 1).min(last)
        } else {
            self.selected.saturating_sub(1)
        };
        self.moved = true;
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let App {
        quick_open, files, ..
    } = app;
    let Some(open) = quick_open.as_mut() else {
        return;
    };
    let Some(pf) = files.get(&open.project) else {
        actions.push(Action::CloseQuickOpen);
        return;
    };
    open.refresh(pf.index.as_ref());
    let root = pf.tree.root.clone();
    let index = pf.index.clone();

    // Keys the list handles, taken before the text field sees them.
    let (up, down, enter, escape) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    if escape {
        actions.push(Action::CloseQuickOpen);
        return;
    }
    if up || down {
        open.step(down);
    }
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let chosen = |hit: &Hit| {
        let list = index.as_ref().expect("hits come from the list");
        from_relative(&root, &list.files[hit.index])
    };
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
            let edit = ui.add(
                TextEdit::singleline(&mut open.query)
                    .hint_text("Go to file… type part of its name")
                    .font(ui_font(14.0))
                    .text_color(t.text)
                    .background_color(t.bg_input)
                    .margin(Margin::symmetric(10, 8))
                    .desired_width(f32::INFINITY),
            );
            if !edit.has_focus() {
                edit.request_focus();
            }
            // Rank again with what was typed this frame, so the list and Enter match it.
            open.refresh(index.as_ref());
            if enter && let Some(hit) = open.hits.get(open.selected) {
                actions.push(Action::OpenFile(chosen(hit)));
                actions.push(Action::CloseQuickOpen);
                return;
            }
            ui.add_space(6.0);
            match &index {
                None => note(ui, "Listing files…"),
                Some(list) if list.files.is_empty() => note(ui, "This project has no files."),
                Some(_) if open.hits.is_empty() => {
                    note(ui, &format!("No files match “{}”.", open.query.trim()))
                }
                Some(list) => {
                    if let Some(i) = results(ui, open, list) {
                        let hit = &open.hits[i];
                        actions.push(Action::OpenFile(chosen(hit)));
                        actions.push(Action::CloseQuickOpen);
                    }
                    footer(ui, list);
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

/// The result rows. Returns the row clicked, if any.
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
    let t = colors(ui);
    let count = list.files.len();
    let mut text = format!("{count} files · ↑↓ to move · Enter to open · Esc to close");
    if list.truncated {
        text = format!("Only the first {count} files are searched · Enter to open");
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(text).size(SMALL_SIZE).color(t.text_faint));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut q = QuickOpen::new("p".into());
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
        let mut q = QuickOpen::new("p".into());
        q.refresh(Some(&files));
        q.step(false);
        assert_eq!(q.selected, 0);
        q.step(true);
        q.step(true);
        assert_eq!(q.selected, 1);
    }

    #[test]
    fn nothing_is_ranked_before_the_list_arrives() {
        let mut q = QuickOpen::new("p".into());
        q.refresh(None);
        assert!(q.hits.is_empty());
        q.step(true);
        assert_eq!(q.selected, 0);
    }
}
