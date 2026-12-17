//! A Markdown file drawn as a document: the outline view's centred column, with headings,
//! paragraphs, lists, quotes, code, tables, rules and pictures. "Text" shows its source.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use blaze_term::TermFont;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Id,
    Label, Layout, Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextWrapMode, Ui,
    UiBuilder, Vec2, pos2, vec2,
};

use super::bar::{bar, switch};
use super::outline::{Heights, LIST_INDENT, column, heading_size, table};
use super::table::thousands;
use crate::app::Action;
use crate::files::highlight::Span;
use crate::files::load::{Content, TextFile};
use crate::files::markdown::{Block, CodeLine, Doc, Inline, Kind, Marker, Target, target};
use crate::files::project::OpenFile;
use crate::preview::protocol::Job;
use crate::preview::state::{PreviewState, Shot};
use crate::preview::{PreviewKind, STEPS, preview_kind, size_step};
use crate::theme::*;
use crate::ui::editor::EditButton;
use crate::ui::file_menu::MenuContext;
use crate::ui::files_panel::{CodeFonts, MAX_DRAW_CHARS, code_fonts, line_job, text_tab};
use crate::ui::widgets::{check_mark, note};
use crate::workers::preview::Want;

const BODY_SIZE: f32 = UI_SIZE;
/// Lists deeper than this don't indent further, so the text keeps its room.
const MAX_INDENT: u8 = 6;
/// Room per quote level, and the width of its bar.
const QUOTE_STEP: f32 = 12.0;
const QUOTE_BAR: f32 = 3.0;
const TASK_BOX: f32 = 12.0;

/// "Markdown · 1,234 words".
pub fn markdown_bar_text(words: usize) -> String {
    if words == 1 {
        "Markdown · 1 word".into()
    } else {
        format!("Markdown · {} words", thousands(words))
    }
}

/// The tab body for `Content::Markdown`.
pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    font: &TermFont,
    menu: &MenuContext,
    wants: &mut Vec<Want>,
    actions: &mut Vec<Action>,
) {
    let Some(content) = file.content.clone() else {
        return;
    };
    let Content::Markdown { doc, text } = content.as_ref() else {
        return;
    };
    // A jump to a line (a terminal link with `:12`) needs the text.
    if file.goto_line.is_some() {
        file.preview.view.show_source = true;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut tab = usize::from(file.preview.view.show_source);
    let mut edit = EditButton::new(file, menu.editor, actions);
    bar(ui, &markdown_bar_text(doc.words), |ui| {
        edit.show(ui, path);
        ui.add_space(8.0);
        switch(ui, &["Preview", "Text"], &mut tab);
    });
    file.preview.view.show_source = tab == 1;
    if file.preview.view.show_source {
        return text_tab(ui, path, file, font, menu, actions);
    }
    if doc.blocks.is_empty() {
        return note(ui, "This file is empty.");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let cache_id = Id::unique(("preview-md-heights", path));
    // Keyed by the loaded text, not the version: the version grows before the new text is
    // read, and new text with as many blocks must still be measured again.
    let key = Arc::as_ptr(&content) as *const () as usize as u64;
    let mut cache = ui
        .data_mut(|d| d.remove_temp::<Heights>(cache_id))
        .filter(|c| c.version == key)
        .unwrap_or_else(|| Heights {
            version: key,
            bar: String::new(),
            width: 0.0,
            items: Vec::new(),
        });
    let pending: Option<usize> = ui.data(|d| d.get_temp(scroll_id(path)));
    file.preview.seen(Instant::now());
    let version = file.version;
    let mut draw = Drawer {
        md: path,
        root: menu.root,
        text,
        spans: file.spans.as_deref(),
        fonts: code_fonts(font),
        state: &file.preview,
        version,
        ppp: ui.ctx().pixels_per_point(),
        measuring: false,
        near: Vec::new(),
        asked: Vec::new(),
        clicked: None,
    };
    let scrolled = column(
        ui,
        Id::unique(("preview-md", path)),
        &mut cache,
        doc.blocks.len(),
        pending,
        &mut |ui, i, measuring| {
            draw.measuring = measuring;
            draw.block(ui, &doc.blocks[i], i)
        },
    );
    if scrolled {
        ui.data_mut(|d| d.remove::<usize>(scroll_id(path)));
    }
    ui.data_mut(|d| d.insert_temp(cache_id, cache));
    let Drawer {
        near,
        asked,
        clicked,
        ..
    } = draw;

    // One ask per picture, at the biggest size it's shown at.
    for (picture, kind, long_side) in asked {
        let job = Job::Linked {
            file: picture.clone(),
            long_side,
        };
        if file.preview.needs(version, &Shot::Linked(picture), &job) {
            wants.push(Want {
                path: path.to_path_buf(),
                version,
                kind,
                job,
            });
        }
    }
    // Keep only the pictures in or near the view.
    file.preview
        .pictures
        .retain(|shot, _| !matches!(shot, Shot::Linked(p) if !near.contains(p)));

    if let Some(href) = clicked {
        match follow(doc, target(path, menu.root, &href)) {
            Follow::Act(action) => actions.push(action),
            Follow::Scroll(item) => scroll_to(ui.ctx(), path, item),
            Follow::Nothing => {}
        }
    }
}

/// What a click on a link does.
pub(super) enum Follow {
    Act(Action),
    Scroll(usize),
    Nothing,
}

/// Where a click on a link to `target` goes: the browser, a tab, the file manager for a
/// folder, or a heading in this file. A missing file or unknown heading does nothing.
pub(super) fn follow(doc: &Doc, target: Target) -> Follow {
    match target {
        Target::Web(url) => Follow::Act(Action::OpenWeb(url)),
        Target::File { path, line } => match std::fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => Follow::Act(Action::RevealItem(path)),
            Ok(_) => Follow::Act(Action::OpenFileAt(path, line)),
            Err(_) => Follow::Nothing,
        },
        Target::Heading(anchor) => doc.heading(&anchor).map_or(Follow::Nothing, Follow::Scroll),
        Target::Nowhere => Follow::Nothing,
    }
}

fn scroll_id(path: &Path) -> Id {
    Id::unique(("md-scroll", path))
}

/// Scroll the preview of `path` so block `item` is at the top (a `#heading` link).
pub(super) fn scroll_to(ctx: &Context, path: &Path, item: usize) {
    ctx.data_mut(|d| d.insert_temp(scroll_id(path), item));
}

/// Draws one block at a time, and collects the pictures to ask for and the link clicked.
struct Drawer<'a> {
    /// The Markdown file, and its project folder (links and pictures resolve from these).
    md: &'a Path,
    root: &'a Path,
    text: &'a TextFile,
    spans: Option<&'a Vec<Vec<Span>>>,
    fonts: CodeFonts,
    state: &'a PreviewState,
    version: u64,
    ppp: f32,
    /// Only finding sizes: nothing is asked for or clicked.
    measuring: bool,
    /// Pictures in or near the view this frame.
    near: Vec<PathBuf>,
    /// Pictures to ask for, each at the biggest size it's shown at this frame.
    asked: Vec<(PathBuf, PreviewKind, u32)>,
    /// The address of the link clicked this frame.
    clicked: Option<String>,
}

impl Drawer<'_> {
    /// One block, shifted right by its list and quote depth, with its quote bars.
    fn block(&mut self, ui: &mut Ui, block: &Block, i: usize) {
        let t = colors(ui);
        let top = ui.cursor().top();
        let left = ui.max_rect().left();
        let quote = f32::from(block.quote) * QUOTE_STEP;
        let indent = f32::from(block.indent.min(MAX_INDENT)) * LIST_INDENT;
        let color = if block.quote > 0 {
            t.text_muted
        } else {
            t.text
        };
        if matches!(block.kind, Kind::Heading { .. }) {
            ui.add_space(10.0);
        }
        let room = ui.available_rect_before_wrap();
        let inner = Rect::from_min_max(pos2(room.left() + quote + indent, room.top()), room.max);
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(("md-block", i))
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let after = match &block.kind {
            Kind::Heading { level, text, .. } => {
                self.paragraph(&mut child, text, heading_size(*level), true, t.text);
                6.0
            }
            Kind::Paragraph { text, marker } => {
                if let Some(marker) = marker {
                    gutter(&child, inner.left_top(), *marker);
                }
                self.paragraph(&mut child, text, BODY_SIZE, false, color);
                if marker.is_some() || block.indent > 0 {
                    4.0
                } else {
                    6.0
                }
            }
            Kind::Code { lang, lines } => {
                self.code(&mut child, i, lang, lines);
                10.0
            }
            Kind::Table { rows } => {
                table(&mut child, rows);
                10.0
            }
            Kind::Rule => {
                child.add_space(10.0);
                let (rect, _) =
                    child.allocate_exact_size(vec2(child.available_width(), 1.0), Sense::hover());
                child
                    .painter()
                    .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, t.border));
                10.0
            }
            Kind::Image { src, alt, link } => {
                let link = link.as_deref();
                match target(self.md, self.root, src) {
                    Target::File { path, .. } => match preview_kind(&path) {
                        Some(kind @ (PreviewKind::Image | PreviewKind::Svg)) => {
                            self.picture(&mut child, path, kind, alt, src, link)
                        }
                        _ => self.image_text(&mut child, alt, link.unwrap_or(src)),
                    },
                    // Web pictures are never downloaded.
                    _ => self.image_text(&mut child, alt, link.unwrap_or(src)),
                }
                6.0
            }
        };
        let used = child.min_rect().height();
        ui.allocate_exact_size(vec2(room.width(), used), Sense::hover());
        ui.add_space(after);
        let bottom = ui.cursor().top();
        for k in 0..block.quote {
            let x = left + f32::from(k) * QUOTE_STEP;
            let bar = Rect::from_min_max(pos2(x, top), pos2(x + QUOTE_BAR, bottom));
            ui.painter().rect_filled(bar, 0, t.border_input);
        }
    }

    /// A project picture once drawn; a box of its shape until then; its text if it failed.
    /// A picture smaller than asked is shown at its own size; a bigger one fills the column.
    /// A click on it follows `link`, if it's wrapped in one.
    fn picture(
        &mut self,
        ui: &mut Ui,
        picture: PathBuf,
        kind: PreviewKind,
        alt: &str,
        src: &str,
        link: Option<&str>,
    ) {
        let t = colors(ui);
        let shot = Shot::Linked(picture.clone());
        if self
            .state
            .shot_errors
            .get(&shot)
            .is_some_and(|(v, _)| *v == self.version)
        {
            return self.image_text(ui, alt, link.unwrap_or(src));
        }
        let shown = self.state.pictures.get(&shot);
        let room = ui.available_width();
        let size = match shown {
            Some(shown) => {
                let [w, h] = shown.picture.size.map(|v| v.max(1) as f32);
                let asked = match shown.job {
                    Job::Linked { long_side, .. } => long_side as f32,
                    _ => 0.0,
                };
                let width = if w.max(h) < asked {
                    (w / self.ppp).min(room)
                } else {
                    room
                };
                vec2(width, width * h / w)
            }
            None => {
                let width = room.min(480.0);
                vec2(width, width * 9.0 / 16.0)
            }
        };
        let sense = if link.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        let view = ui.clip_rect();
        if self.measuring || !view.expand2(vec2(0.0, view.height())).intersects(rect) {
            return; // far from the view: not asked for, not drawn
        }
        self.near.push(picture.clone());
        match shown {
            Some(shown) => {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter()
                    .image(shown.picture.texture.id(), rect, whole, Color32::WHITE);
            }
            None => {
                ui.painter().rect_filled(rect, 4, t.bg_hover);
                ui.painter()
                    .rect_stroke(rect, 4, Stroke::new(1.0, t.border), StrokeKind::Inside);
            }
        }
        let long_side = size_step(size.max_elem() * self.ppp, STEPS[STEPS.len() - 1]);
        match self.asked.iter_mut().find(|(p, ..)| *p == picture) {
            Some((_, _, biggest)) => *biggest = (*biggest).max(long_side),
            None => self.asked.push((picture, kind, long_side)),
        }
        if let Some(link) = link {
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                self.clicked = Some(link.to_string());
            }
            response.on_hover_text(self.hover_text(link));
        }
    }

    /// `[image: alt]`, linked to the picture's address.
    fn image_text(&mut self, ui: &mut Ui, alt: &str, src: &str) {
        let text = if alt.is_empty() {
            "[image]".to_string()
        } else {
            format!("[image: {alt}]")
        };
        let inline = Inline {
            text,
            link: Some(src.to_string()),
            ..Default::default()
        };
        let color = colors(ui).text;
        self.paragraph(ui, &[inline], BODY_SIZE, false, color);
    }

    /// Wrapped text in its styles: bold, italic, struck through, code, links. A link shows
    /// where it goes on hover, and a click on it is kept in `clicked`.
    fn paragraph(&mut self, ui: &mut Ui, text: &[Inline], size: f32, bold: bool, color: Color32) {
        let galley = ui
            .painter()
            .layout_job(text_job(ui, text, size, bold, color));
        let response = ui.add(Label::new(galley.clone()).sense(Sense::click()));
        if self.measuring {
            return;
        }
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        let local = pointer - response.rect.min;
        if !galley.rect.contains(local.to_pos2()) {
            return;
        }
        let index = galley.cursor_from_pos(local).index.0;
        let mut chars = 0;
        let link = text
            .iter()
            .find(|inline| {
                chars += inline.text.chars().count();
                index < chars
            })
            .and_then(|inline| inline.link.clone());
        let Some(link) = link else {
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() {
            self.clicked = Some(link.clone());
        }
        response.on_hover_text(self.hover_text(&link));
    }

    /// Where a link goes, in words.
    fn hover_text(&self, href: &str) -> String {
        match target(self.md, self.root, href) {
            Target::Web(url) => url,
            Target::File { path, .. } => {
                let shown = path.strip_prefix(self.root).map_or_else(
                    |_| path.display().to_string(),
                    |p| p.to_string_lossy().replace('\\', "/"),
                );
                if path.exists() {
                    format!("Open {shown}")
                } else {
                    format!("Not found: {shown}")
                }
            }
            Target::Heading(anchor) => format!("#{anchor}"),
            Target::Nowhere => "Not opened (only web and project links)".into(),
        }
    }

    /// A code line's text from its column, and that column.
    fn code_line(&self, line: &CodeLine) -> (&str, usize) {
        let Some(range) = self.text.lines.get(line.line) else {
            return ("", 0);
        };
        let text = &self.text.text[range.clone()];
        let col = line.col.min(text.len());
        let col = if text.is_char_boundary(col) { col } else { 0 };
        (&text[col..], col)
    }

    /// Code in a box, coloured like a code tab, scrolling sideways when long.
    fn code(&self, ui: &mut Ui, i: usize, lang: &str, lines: &[CodeLine]) {
        let t = colors(ui);
        let frame = Frame::new()
            .fill(t.bg_panel_alt)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(CornerRadius::same(RADIUS))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::horizontal()
                    .id_salt(("md-code", i))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mono = &self.fonts.regular;
                        let (row_h, char_w) =
                            ui.fonts_mut(|f| (f.row_height(mono), f.glyph_width(mono, '0')));
                        let texts: Vec<(&str, usize)> =
                            lines.iter().map(|l| self.code_line(l)).collect();
                        let longest = texts
                            .iter()
                            .map(|(s, _)| s.chars().count().min(MAX_DRAW_CHARS))
                            .max()
                            .unwrap_or(0);
                        let size = vec2(
                            (longest as f32 * char_w).max(ui.available_width()),
                            texts.len() as f32 * row_h,
                        );
                        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                        // Only the lines in view are laid out: a long log stays quick.
                        let rows =
                            visible_rows(ui.clip_rect().y_range(), rect.top(), row_h, texts.len());
                        for k in rows {
                            let (text, col) = texts[k];
                            let spans = self
                                .spans
                                .and_then(|s| s.get(lines[k].line))
                                .map(|s| shift(s, col));
                            let job = line_job(text, spans.as_deref(), &self.fonts, t);
                            let row = Rect::from_min_size(
                                rect.min + vec2(0.0, k as f32 * row_h),
                                vec2(rect.width(), row_h),
                            );
                            ui.scope_builder(
                                UiBuilder::new()
                                    .max_rect(row)
                                    .layout(Layout::left_to_right(Align::Min)),
                                |ui| ui.add(Label::new(job).wrap_mode(TextWrapMode::Extend)),
                            );
                        }
                    });
            });
        if !lang.is_empty() {
            ui.painter().text(
                frame.response.rect.right_top() + vec2(-8.0, 4.0),
                Align2::RIGHT_TOP,
                lang,
                FontId::proportional(SMALL_SIZE),
                t.text_faint,
            );
        }
    }
}

/// The rows of a list `count` long, `row_h` apart from `top`, that show in `view`.
fn visible_rows(view: egui::Rangef, top: f32, row_h: f32, count: usize) -> Range<usize> {
    if row_h <= 0.0 {
        return 0..0;
    }
    let first = ((view.min - top) / row_h).floor().max(0.0) as usize;
    let last = ((view.max - top) / row_h).ceil().max(0.0) as usize;
    first.min(count)..last.min(count)
}

/// Spans for a line with its first `col` bytes cut off.
fn shift(spans: &[Span], col: usize) -> Vec<Span> {
    let col = col as u32;
    spans
        .iter()
        .filter(|s| s.end > col)
        .map(|s| Span {
            start: s.start.max(col) - col,
            end: s.end - col,
            token: s.token,
        })
        .collect()
}

/// A list item's bullet, number or task box, right-aligned in the room left of `at`.
fn gutter(ui: &Ui, at: egui::Pos2, marker: Marker) {
    let t = colors(ui);
    let painter = ui.painter();
    let right = at.x - 6.0;
    let text = |s: &str| {
        painter.text(
            pos2(right, at.y),
            Align2::RIGHT_TOP,
            s,
            FontId::proportional(BODY_SIZE),
            t.text_muted,
        );
    };
    match marker {
        Marker::Bullet => text("•"),
        Marker::Number(n) => text(&format!("{n}.")),
        Marker::Task(done) => {
            let middle = at.y + BODY_SIZE * 0.65;
            let rect = Rect::from_min_size(
                pos2(right - TASK_BOX, middle - TASK_BOX / 2.0),
                vec2(TASK_BOX, TASK_BOX),
            );
            if done {
                painter.rect_filled(rect, 3, t.accent);
                check_mark(painter, rect.center(), t.on_accent);
            } else {
                painter.rect_stroke(rect, 3, Stroke::new(1.0, t.text_muted), StrokeKind::Inside);
            }
        }
    }
}

/// Text in its styles, wrapped to the room left: bold, italic, struck through, code, links.
fn text_job(ui: &Ui, text: &[Inline], size: f32, bold: bool, color: Color32) -> LayoutJob {
    let t = colors(ui);
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width().max(40.0);
    for inline in text {
        let family = if bold || inline.bold {
            semibold()
        } else {
            FontFamily::Proportional
        };
        let mut format = TextFormat {
            font_id: FontId::new(size, family),
            italics: inline.italic,
            color,
            ..Default::default()
        };
        if inline.code {
            format.font_id = mono_font(size - 1.0);
            format.background = t.bg_hover;
        }
        if inline.link.is_some() {
            format.color = t.accent;
            format.underline = Stroke::new(1.0, t.accent);
        }
        if inline.strike {
            format.strikethrough = Stroke::new(1.0, format.color);
        }
        job.append(&inline.text, 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::highlight::{Span, Token};
    use crate::files::load::{Content, text_file};
    use crate::files::markdown::parse;
    use crate::preview::PreviewKind;
    use crate::preview::protocol::Job;
    use crate::preview::state::PreviewState;
    use crate::testutil::{has_fill, has_text_color, ready_ctx, tab_input};
    use crate::theme::{DARK, LIGHT};
    use egui::ThemePreference;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn md_file(src: &str) -> OpenFile {
        let text = text_file(src);
        OpenFile {
            version: 1,
            content: Some(Arc::new(Content::Markdown {
                doc: parse(&text),
                text,
            })),
            spans: None,
            preview: PreviewState::default(),
            goto_line: None,
            mark: None,
            pick: Default::default(),
            ..Default::default()
        }
    }

    /// A tab showing `root/notes.md`, in one theme.
    struct Tab {
        ctx: egui::Context,
        font: TermFont,
        root: PathBuf,
        path: PathBuf,
    }

    struct Drawn {
        shapes: Vec<egui::Shape>,
        wants: Vec<Want>,
        actions: Vec<Action>,
    }

    impl Tab {
        fn new(pref: ThemePreference) -> Self {
            let root = PathBuf::from(if cfg!(windows) { r"C:\proj" } else { "/proj" });
            Self::at(pref, root)
        }

        /// A tab showing `root/notes.md`.
        fn at(pref: ThemePreference, root: PathBuf) -> Self {
            let (ctx, font) = ready_ctx();
            crate::theme::apply_style(&ctx, pref);
            let path = root.join("notes.md");
            Self {
                ctx,
                font,
                root,
                path,
            }
        }

        fn frame(&self, file: &mut OpenFile) -> Drawn {
            self.frame_with(file, tab_input())
        }

        fn frame_with(&self, file: &mut OpenFile, input: egui::RawInput) -> Drawn {
            let menu = MenuContext {
                root: &self.root,
                editor: None,
                claude_ready: false,
            };
            let (mut wants, mut actions) = (Vec::new(), Vec::new());
            let mut output = self.ctx.run_ui(input, |ui| {
                show(
                    ui,
                    &self.path,
                    file,
                    &self.font,
                    &menu,
                    &mut wants,
                    &mut actions,
                )
            });
            output.textures_delta.clear(); // no painter here
            let shapes = output
                .shapes
                .into_iter()
                .map(|s| s.shape)
                .filter(|s| !matches!(s, egui::Shape::Noop))
                .collect();
            Drawn {
                shapes,
                wants,
                actions,
            }
        }
    }

    fn texts(shapes: &[egui::Shape]) -> Vec<String> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    }

    fn dark() -> Tab {
        Tab::new(ThemePreference::Dark)
    }

    #[test]
    fn markdown_shows_text_not_its_marks() {
        let mut file = md_file("# Title\n\nSome **bold** text\n");
        let all = texts(&dark().frame(&mut file).shapes);
        assert!(all.iter().any(|t| t == "Title"), "{all:?}");
        assert!(all.iter().any(|t| t.contains("bold")), "{all:?}");
        assert!(
            all.iter().all(|t| !t.contains("**") && !t.contains("# ")),
            "{all:?}"
        );
    }

    #[test]
    fn the_bar_counts_words_and_offers_text() {
        let mut file = md_file("# Title\n\nSome **bold** text\n");
        let all = texts(&dark().frame(&mut file).shapes);
        for want in ["Markdown · 4 words", "Preview", "Text"] {
            assert!(all.iter().any(|t| t == want), "{want} in {all:?}");
        }
    }

    #[test]
    fn text_mode_shows_the_source() {
        let mut file = md_file("# Title\n\nSome **bold** text\n");
        file.preview.view.show_source = true;
        let all = texts(&dark().frame(&mut file).shapes);
        assert!(all.iter().any(|t| t.contains("**bold**")), "{all:?}");
    }

    #[test]
    fn a_line_jump_opens_the_text() {
        let mut file = md_file("# Title\n\nSome **bold** text\n");
        file.goto_line = Some(3);
        dark().frame(&mut file);
        assert!(file.preview.view.show_source);
        assert_eq!(file.goto_line, None);
    }

    #[test]
    fn an_empty_file_says_so() {
        let mut file = md_file("");
        let all = texts(&dark().frame(&mut file).shapes);
        assert!(all.iter().any(|t| t == "This file is empty."), "{all:?}");
    }

    #[test]
    fn code_blocks_take_the_code_colours() {
        let src = "```rust\nfn main() {}\n```\n";
        for (pref, set) in [
            (ThemePreference::Light, &LIGHT),
            (ThemePreference::Dark, &DARK),
        ] {
            let tab = Tab::new(pref);
            let mut file = md_file(src);
            file.spans = Some(Arc::new(vec![
                vec![],
                vec![Span {
                    start: 0,
                    end: 2,
                    token: Token::Keyword,
                }],
                vec![],
            ]));
            let shapes = tab.frame(&mut file).shapes;
            assert!(has_text_color(&shapes, set.code_keyword), "{pref:?}");

            let mut plain = md_file(src);
            let shapes = tab.frame(&mut plain).shapes;
            assert!(!has_text_color(&shapes, set.code_keyword), "{pref:?}");
            assert!(
                texts(&shapes).iter().any(|t| t == "fn main() {}"),
                "{pref:?}"
            );
        }
    }

    #[test]
    fn task_boxes_show_their_state() {
        let tab = dark();
        let done = tab.frame(&mut md_file("- [x] done\n")).shapes;
        assert!(has_fill(&done, DARK.accent));
        let todo = tab.frame(&mut md_file("- [ ] todo\n")).shapes;
        assert!(!has_fill(&todo, DARK.accent));
    }

    #[test]
    fn quotes_draw_a_bar() {
        let tab = dark();
        let quote = tab.frame(&mut md_file("> said\n")).shapes;
        assert!(has_fill(&quote, DARK.border_input));
        let plain = tab.frame(&mut md_file("said\n")).shapes;
        assert!(!has_fill(&plain, DARK.border_input));
    }

    #[test]
    fn follow_goes_where_the_link_points() {
        let dir = crate::testutil::TempDir::new("md-follow");
        let root = dir.path().to_path_buf();
        std::fs::write(root.join("a.md"), "x").unwrap();
        std::fs::create_dir(root.join("docs")).unwrap();
        let doc = parse(&text_file("# Setup\n\ntext\n"));
        let file = |name: &str, line| Target::File {
            path: root.join(name),
            line,
        };

        assert!(matches!(
            follow(&doc, Target::Web("https://x.io".into())),
            Follow::Act(Action::OpenWeb(u)) if u == "https://x.io"
        ));
        assert!(matches!(
            follow(&doc, file("a.md", None)),
            Follow::Act(Action::OpenFileAt(p, None)) if p == root.join("a.md")
        ));
        assert!(matches!(
            follow(&doc, file("a.md", Some(12))),
            Follow::Act(Action::OpenFileAt(_, Some(12)))
        ));
        assert!(matches!(
            follow(&doc, file("docs", None)),
            Follow::Act(Action::RevealItem(p)) if p == root.join("docs")
        ));
        assert!(matches!(
            follow(&doc, file("gone.md", None)),
            Follow::Nothing
        ));
        assert!(matches!(
            follow(&doc, Target::Heading("setup".into())),
            Follow::Scroll(0)
        ));
        assert!(matches!(
            follow(&doc, Target::Heading("nope".into())),
            Follow::Nothing
        ));
        assert!(matches!(follow(&doc, Target::Nowhere), Follow::Nothing));
    }

    fn linked(wants: &[Want]) -> Vec<&Want> {
        wants
            .iter()
            .filter(|w| matches!(w.job, Job::Linked { .. }))
            .collect()
    }

    #[test]
    fn a_project_picture_is_asked_from_the_helper() {
        let dir = crate::testutil::TempDir::new("md-picture");
        let tab = Tab::at(ThemePreference::Dark, dir.path().to_path_buf());
        let mut file = md_file("![chart](img/c.png)\n");
        let drawn = tab.frame(&mut file);
        let asked = linked(&drawn.wants);
        assert_eq!(asked.len(), 1, "{:?}", drawn.wants);
        assert_eq!(asked[0].path, tab.path);
        assert_eq!(asked[0].kind, PreviewKind::Image);
        assert!(
            matches!(&asked[0].job, Job::Linked { file, .. } if *file == tab.root.join("img").join("c.png")),
            "{:?}",
            asked[0].job
        );
    }

    #[test]
    fn a_web_picture_is_never_asked_for() {
        let mut file = md_file("![logo](https://example.com/x.png)\n");
        let drawn = dark().frame(&mut file);
        assert!(drawn.wants.is_empty(), "{:?}", drawn.wants);
        assert!(texts(&drawn.shapes).iter().any(|t| t == "[image: logo]"));
    }

    #[test]
    fn a_picture_outside_the_project_is_not_asked_for() {
        let mut file = md_file("![x](../../x.png)\n");
        let drawn = dark().frame(&mut file);
        assert!(drawn.wants.is_empty(), "{:?}", drawn.wants);
        assert!(texts(&drawn.shapes).iter().any(|t| t == "[image: x]"));
    }

    #[test]
    fn a_missing_or_non_picture_file_shows_its_text() {
        let mut file = md_file("![d](doc.pdf)\n");
        let drawn = dark().frame(&mut file);
        assert!(drawn.wants.is_empty(), "{:?}", drawn.wants);
        assert!(texts(&drawn.shapes).iter().any(|t| t == "[image: d]"));
    }

    #[test]
    fn clicking_a_web_link_opens_the_browser() {
        let tab = dark();
        let mut file = md_file("[site](https://example.com)\n");
        let shapes = tab.frame(&mut file).shapes;
        let center = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == "site" => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .expect("the link is painted");
        let input = |time: f64, events: Vec<egui::Event>| egui::RawInput {
            time: Some(time),
            events,
            ..tab_input()
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        tab.frame_with(
            &mut file,
            input(1.0, vec![egui::Event::PointerMoved(center)]),
        );
        tab.frame_with(&mut file, input(1.1, vec![button(true)]));
        let drawn = tab.frame_with(&mut file, input(1.2, vec![button(false)]));
        assert!(
            drawn
                .actions
                .iter()
                .any(|a| matches!(a, Action::OpenWeb(u) if u == "https://example.com")),
            "no OpenWeb"
        );
    }

    #[test]
    fn code_rows_in_view() {
        let view = |a, b| egui::Rangef::new(a, b);
        assert_eq!(visible_rows(view(100.0, 300.0), 50.0, 20.0, 1000), 2..13);
        assert_eq!(visible_rows(view(0.0, 40.0), 50.0, 20.0, 1000), 0..0);
        assert_eq!(visible_rows(view(0.0, 99_999.0), 50.0, 20.0, 10), 0..10);
        assert_eq!(visible_rows(view(500.0, 900.0), 50.0, 20.0, 10), 10..10);
    }

    #[test]
    fn new_text_with_the_same_block_count_is_measured_again() {
        let short: String = (0..200).map(|i| format!("p{i}\n\n")).collect();
        let long: String = (0..200)
            .map(|i| format!("p{i} {}\n\n", "word ".repeat(400)))
            .collect();
        let tab = dark();
        let mut file = md_file(&short);
        tab.frame(&mut file);
        // The file changed on disk: its version grows before the new text is read.
        file.version = 2;
        tab.frame(&mut file);
        let text = text_file(&long);
        file.content = Some(Arc::new(Content::Markdown {
            doc: parse(&text),
            text,
        }));
        tab.frame(&mut file);
        scroll_to(&tab.ctx, &tab.path, 150);
        let mut all = Vec::new();
        for _ in 0..3 {
            all = texts(&tab.frame(&mut file).shapes);
        }
        assert!(
            all.iter().any(|t| t.starts_with("p150 ")),
            "{:?}",
            all.iter().map(|t| &t[..t.len().min(6)]).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_linked_picture_opens_its_link() {
        let dir = crate::testutil::TempDir::new("md-linked-picture");
        let tab = Tab::at(ThemePreference::Dark, dir.path().to_path_buf());
        let mut file = md_file("[![logo](logo.png)](https://example.com)\n");
        let shapes = tab.frame(&mut file).shapes;
        // The picture isn't drawn yet: its placeholder box is the bg_hover fill.
        let center = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == DARK.bg_hover => Some(r.rect.center()),
                _ => None,
            })
            .expect("the picture's box is painted");
        let input = |time: f64, events: Vec<egui::Event>| egui::RawInput {
            time: Some(time),
            events,
            ..tab_input()
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        tab.frame_with(
            &mut file,
            input(1.0, vec![egui::Event::PointerMoved(center)]),
        );
        tab.frame_with(&mut file, input(1.1, vec![button(true)]));
        let drawn = tab.frame_with(&mut file, input(1.2, vec![button(false)]));
        assert!(
            drawn
                .actions
                .iter()
                .any(|a| matches!(a, Action::OpenWeb(u) if u == "https://example.com")),
            "no OpenWeb"
        );
    }

    #[test]
    fn a_new_version_keeps_the_scroll_place() {
        let src: String = (0..200).map(|i| format!("line {i}\n\n")).collect();
        let tab = dark();
        let mut file = md_file(&src);
        scroll_to(&tab.ctx, &tab.path, 120);
        for _ in 0..3 {
            tab.frame(&mut file);
        }
        // Claude saves the file again: a new version with the same text.
        let mut again = md_file(&src);
        again.version = 2;
        again.preview = std::mem::take(&mut file.preview);
        let mut all = Vec::new();
        for _ in 0..2 {
            all = texts(&tab.frame(&mut again).shapes);
        }
        assert!(all.iter().any(|t| t == "line 120"), "{all:?}");
        assert!(!all.iter().any(|t| t == "line 0"), "{all:?}");
    }
}
