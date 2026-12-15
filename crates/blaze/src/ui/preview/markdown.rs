//! A Markdown file drawn as a document: the outline view's centred column, with headings,
//! paragraphs, lists, quotes, code, tables, rules and pictures. "Text" shows its source.

use std::path::Path;

use blaze_term::TermFont;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, FontFamily, FontId, Frame, Id, Label, Layout,
    Margin, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextWrapMode, Ui, UiBuilder, Vec2, pos2,
    vec2,
};

use super::bar::{bar, switch};
use super::outline::{Heights, LIST_INDENT, column, heading_size, table};
use super::table::thousands;
use crate::app::Action;
use crate::files::highlight::Span;
use crate::files::load::{Content, TextFile};
use crate::files::markdown::{Block, CodeLine, Inline, Kind, Marker};
use crate::files::project::OpenFile;
use crate::theme::*;
use crate::ui::file_menu::MenuContext;
use crate::ui::files_panel::{CodeFonts, code_fonts, line_job, text_tab};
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
    _wants: &mut Vec<Want>,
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
    bar(ui, &markdown_bar_text(doc.words), |ui| {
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
    let mut cache = ui
        .data_mut(|d| d.remove_temp::<Heights>(cache_id))
        .filter(|c| c.version == file.version)
        .unwrap_or_else(|| Heights {
            version: file.version,
            bar: String::new(),
            width: 0.0,
            items: Vec::new(),
        });
    let pending: Option<usize> = ui.data(|d| d.get_temp(scroll_id(path)));
    let mut draw = Drawer {
        text,
        spans: file.spans.as_deref(),
        fonts: code_fonts(font),
    };
    let scrolled = column(
        ui,
        Id::unique(("preview-md", path)),
        &mut cache,
        doc.blocks.len(),
        pending,
        &mut |ui, i, _measuring| draw.block(ui, &doc.blocks[i], i),
    );
    if scrolled {
        ui.data_mut(|d| d.remove::<usize>(scroll_id(path)));
    }
    ui.data_mut(|d| d.insert_temp(cache_id, cache));
}

fn scroll_id(path: &Path) -> Id {
    Id::unique(("md-scroll", path))
}

/// Scroll the preview of `path` so block `item` is at the top (a `#heading` link).
pub(super) fn scroll_to(ctx: &Context, path: &Path, item: usize) {
    ctx.data_mut(|d| d.insert_temp(scroll_id(path), item));
}

/// Draws one block at a time.
struct Drawer<'a> {
    text: &'a TextFile,
    spans: Option<&'a Vec<Vec<Span>>>,
    fonts: CodeFonts,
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
                paragraph(&mut child, text, heading_size(*level), true, t.text);
                6.0
            }
            Kind::Paragraph { text, marker } => {
                if let Some(marker) = marker {
                    gutter(&child, inner.left_top(), *marker);
                }
                paragraph(&mut child, text, BODY_SIZE, false, color);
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
            Kind::Image { alt, .. } => {
                let text = if alt.is_empty() {
                    "[image]".to_string()
                } else {
                    format!("[image: {alt}]")
                };
                child.label(
                    egui::RichText::new(text)
                        .size(BODY_SIZE)
                        .color(t.text_faint),
                );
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
                        for code_line in lines {
                            let Some(range) = self.text.lines.get(code_line.line) else {
                                continue;
                            };
                            let line = &self.text.text[range.clone()];
                            let col = code_line.col.min(line.len());
                            let col = if line.is_char_boundary(col) { col } else { 0 };
                            let spans = self
                                .spans
                                .and_then(|s| s.get(code_line.line))
                                .map(|s| shift(s, col));
                            let job = line_job(&line[col..], spans.as_deref(), &self.fonts, t);
                            ui.add(Label::new(job).wrap_mode(TextWrapMode::Extend));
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

/// Wrapped text in its styles: bold, italic, struck through, code, links.
fn paragraph(ui: &mut Ui, text: &[Inline], size: f32, bold: bool, color: Color32) {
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
    ui.add(Label::new(job));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::highlight::{Span, Token};
    use crate::files::load::{Content, text_file};
    use crate::files::markdown::parse;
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
            let (ctx, font) = ready_ctx();
            crate::theme::apply_style(&ctx, pref);
            let root = PathBuf::from(if cfg!(windows) { r"C:\proj" } else { "/proj" });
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
