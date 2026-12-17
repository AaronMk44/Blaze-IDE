//! The editor: a file's text in an egui `TextEdit`, with line numbers, colors and the
//! keys an editor needs (Tab indents with the file's unit, Enter keeps the indent, Esc stays).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use blaze_term::TermFont;
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::text_edit::TextEditState;
use egui::util::undoer::{Settings, Undoer};
use egui::{
    Align2, Color32, CursorIcon, Event, EventFilter, Frame, Galley, Id, Key, Margin, Modifiers,
    ScrollArea, Sense, Shape, TextBuffer, TextEdit, Ui, pos2, vec2,
};

use crate::files::edit_text::{byte_at, new_line, raw_text_file, tab};
use crate::files::editing::Editing;
use crate::files::find::Found;
use crate::files::highlight::{Span, Token};
use crate::files::load::TextFile;
use crate::theme::{Colors, MONO_SIZE, colors, mono_font};
use crate::ui::files_panel::{CodeFonts, code_fonts, format, highlight, jump_offset, line_marks};

/// Undo keeps whole copies of the text: at most about this much in all.
const UNDO_BYTES: usize = 32 << 20;

/// The `TextEdit`'s id for `path` (the same wherever it is drawn).
pub fn edit_id(path: &Path) -> Id {
    Id::unique(("edit", path))
}

/// How many undo steps to keep for a text `len` bytes long.
pub fn undo_steps(len: usize) -> usize {
    (UNDO_BYTES / len.max(1)).clamp(10, 100)
}

/// The fill behind the cursor's line.
pub fn cursor_line_fill(t: &Colors) -> Color32 {
    t.bg_hover
}

/// The whole buffer as one layout job, colored like the viewer and with find hits marked.
/// Its text is exactly `lines.text` (no long lines cut): egui's cursor math needs that.
pub fn buffer_job(
    lines: &TextFile,
    spans: Option<&Vec<Vec<Span>>>,
    found: Option<&Found>,
    fonts: &CodeFonts,
    t: &Colors,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.text.reserve(lines.text.len());
    job.sections.reserve(lines.lines.len() * 2);
    job.wrap.max_width = f32::INFINITY;
    job.keep_trailing_whitespace = true;
    let found = found.filter(|f| !f.hits.is_empty());
    let count = lines.lines.len();
    for i in 0..count {
        let line = lines.line(i);
        let line_spans = spans.and_then(|s| s.get(i)).map(Vec::as_slice);
        let marks = found.map(|f| line_marks(f, i, t)).unwrap_or_default();
        if marks.is_empty() {
            append_line(&mut job, line, line_spans, fonts, t);
        } else {
            let mut one = LayoutJob::default();
            append_line(&mut one, line, line_spans, fonts, t);
            highlight(&mut one, &marks);
            let at = job.text.len();
            job.text.push_str(&one.text);
            for mut section in one.sections {
                let range = section.byte_range;
                section.byte_range = egui::text::ByteIndex(range.start.0 + at)
                    ..egui::text::ByteIndex(range.end.0 + at);
                job.sections.push(section);
            }
        }
        if i + 1 < count {
            // The `\n` joins the line's last piece (an empty line has none of its own).
            job.text.push('\n');
            let end = job.text.len();
            if let Some(last) = job.sections.last_mut() {
                last.byte_range.end = egui::text::ByteIndex(end);
            } else {
                job.text.pop();
                job.append("\n", 0.0, format(Token::Plain, fonts, t));
            }
        }
    }
    if job.sections.is_empty() {
        job.append("", 0.0, format(Token::Plain, fonts, t));
    }
    job
}

/// One line's pieces, colored by its spans (byte offsets in the line). Spans that don't
/// fit (colors from before an edit) are skipped.
fn append_line(
    job: &mut LayoutJob,
    line: &str,
    spans: Option<&[Span]>,
    fonts: &CodeFonts,
    t: &Colors,
) {
    let mut at = 0;
    for span in spans.unwrap_or_default() {
        let (start, end) = (span.start as usize, (span.end as usize).min(line.len()));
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
    if at < line.len() {
        job.append(&line[at..], 0.0, format(Token::Plain, fonts, t));
    }
}

/// What the last galley was laid out from, besides its text.
#[derive(Clone, Copy, PartialEq)]
struct LaidFrom {
    spans: usize,
    hits: (usize, usize, Option<usize>),
    dark: bool,
}

/// The buffer laid out, reusing the last galley while the text, colors and hits are the same.
#[allow(clippy::too_many_arguments)]
fn lay_out(
    ui: &Ui,
    id: Id,
    text: &str,
    lines: &TextFile,
    spans: Option<&Arc<Vec<Vec<Span>>>>,
    found: Option<&Found>,
    fonts: &CodeFonts,
    t: &Colors,
) -> Arc<Galley> {
    let from = LaidFrom {
        spans: spans.map_or(0, |s| Arc::as_ptr(s) as usize),
        hits: found.map_or((0, 0, None), |f| {
            (f.hits.as_ptr() as usize, f.hits.len(), f.current)
        }),
        dark: t.dark,
    };
    let cache = id.with("galley");
    if let Some(laid) = ui.data(|d| d.get_temp::<Arc<(LaidFrom, Arc<Galley>)>>(cache))
        && laid.0 == from
        && laid.1.text() == text
    {
        return laid.1.clone();
    }
    let typed;
    let lines = if lines.text == text {
        lines
    } else {
        typed = raw_text_file(text);
        &typed
    };
    let job = buffer_job(lines, spans.map(Arc::as_ref), found, fonts, t);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.data_mut(|d| d.insert_temp(cache, Arc::new((from, galley.clone()))));
    galley
}

/// The char index where line `line` (1-based) starts; past the end, the end.
fn line_start(text: &str, line: u32) -> usize {
    let mut chars = 0;
    for (i, piece) in text.split('\n').enumerate() {
        if i + 1 >= line as usize {
            return chars;
        }
        chars += piece.chars().count() + 1;
    }
    text.chars().count()
}

/// The selection as (start, end) chars, start first.
fn selected(state: &TextEditState) -> (usize, usize) {
    state.cursor.char_range().map_or((0, 0), |r| {
        let (a, b) = (r.primary.index.0, r.secondary.index.0);
        (a.min(b), a.max(b))
    })
}

/// The editor's own keys, before the `TextEdit` sees them: Esc stays in the editor, Tab and
/// Shift+Tab indent with the file's unit, Enter keeps the indent, pasted `\r\n` becomes `\n`.
/// True if the text changed.
fn keys(ui: &Ui, ed: &mut Editing, state: &mut TextEditState) -> bool {
    let (outdents, indents, enters) = ui.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::Escape);
        let outdents = i.count_and_consume_key(Modifiers::SHIFT, Key::Tab);
        let indents = i.count_and_consume_key(Modifiers::NONE, Key::Tab);
        let enters = i.count_and_consume_key(Modifiers::NONE, Key::Enter);
        for event in &mut i.events {
            if let Event::Paste(text) = event
                && text.contains('\r')
            {
                *text = text.replace("\r\n", "\n").replace('\r', "\n");
            }
        }
        (outdents, indents, enters)
    });
    let mut changed = false;
    for back in std::iter::repeat_n(true, outdents).chain(std::iter::repeat_n(false, indents)) {
        let (start, end) = selected(state);
        let after = tab(&mut ed.text, start..end, &ed.indent, back);
        let range = if after.is_empty() {
            CCursorRange::one(CCursor::new(after.start))
        } else {
            CCursorRange::two(CCursor::new(after.start), CCursor::new(after.end))
        };
        state.cursor.set_char_range(Some(range));
        changed = true;
    }
    for _ in 0..enters {
        let (start, end) = selected(state);
        let insert = new_line(&ed.text, start);
        let (from, to) = (byte_at(&ed.text, start), byte_at(&ed.text, end));
        ed.text.replace_range(from..to, &insert);
        let at = start + insert.chars().count();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        changed = true;
    }
    changed
}

/// The editor: line numbers and the text, scrolling both ways, filling the view (a click
/// under the last line lands in it). Returns the text box's response.
pub fn body(
    ui: &mut Ui,
    path: &Path,
    ed: &mut Editing,
    found: Option<&mut Found>,
    font: &TermFont,
) -> egui::Response {
    let t = colors(ui);
    let ctx = ui.ctx().clone();
    let id = edit_id(path);
    let mono = mono_font(MONO_SIZE);
    let (char_w, row_h) = ui.fonts_mut(|f| (f.glyph_width(&mono, '0'), f.row_height(&mono)));
    let lines = ed.lines();
    let digits = lines.lines.len().to_string().len().max(2);
    let gutter_w = 16.0 + digits as f32 * char_w + 16.0;
    let view = ui.available_size();

    let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
    if !ed.view_ready {
        // A new editing session: no old history or cursor; undo sized for this file.
        state = TextEditState::default();
        state.set_undoer(Undoer::with_settings(Settings {
            max_undos: undo_steps(ed.text.len()),
            ..Default::default()
        }));
        ed.view_ready = true;
    }
    let mut changed = false;
    if ctx.memory(|m| m.has_focus(id)) {
        changed = keys(ui, ed, &mut state);
    }
    let goto = ed.goto.take();
    if let Some(line) = goto {
        let at = CCursor::new(line_start(&ed.text, line));
        state.cursor.set_char_range(Some(CCursorRange::one(at)));
    }
    state.store(&ctx, id);
    if ed.focus || goto.is_some() {
        ctx.memory_mut(|m| m.request_focus(id));
        ed.focus = false;
    }

    let fonts = code_fonts(font);
    let spans = ed.spans.clone();
    let found_ref = found.as_deref();
    let last_width = ui
        .data(|d| d.get_temp::<Arc<(LaidFrom, Arc<Galley>)>>(id.with("galley")))
        .map_or(lines.longest as f32 * char_w, |laid| laid.1.size().x);
    let text_w = (view.x - gutter_w).max(last_width + 24.0);
    let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, _wrap: f32| {
        lay_out(
            ui,
            id,
            buf.as_str(),
            &lines,
            spans.as_ref(),
            found_ref,
            &fonts,
            t,
        )
    };
    let filter = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };

    let mut area = ScrollArea::both()
        .id_salt(("edit", path))
        .auto_shrink(false);
    if let Some(line) = goto {
        let y = jump_offset(line, lines.lines.len(), row_h, view.y);
        area = area.vertical_scroll_offset(y);
    }
    let shown = area.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let left = ui.max_rect().left();
        let behind = ui.painter().add(Shape::Noop);
        let output = ui
            .horizontal_top(|ui| {
                ui.add_space(gutter_w);
                TextEdit::multiline(&mut ed.text)
                    .id(id)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .event_filter(filter)
                    .desired_width(text_w)
                    .min_size(vec2(text_w, view.y))
                    .layouter(&mut layouter)
                    .show(ui)
            })
            .inner;
        ui.set_min_width(gutter_w + output.galley.size().x + 24.0);
        (left, behind, output)
    });
    let (left, behind, output) = shown.inner;
    let response = output.response.response.clone();
    let galley = &output.galley;
    let origin = output.galley_pos;
    let clip = shown.inner_rect;
    let right = (left + gutter_w + galley.size().x + 24.0).max(clip.right());
    let row_rect = |row: usize| {
        let r = galley.rows[row].rect();
        egui::Rect::from_min_max(
            pos2(left, origin.y + r.top()),
            pos2(right, origin.y + r.bottom()),
        )
    };

    // The cursor's line: where the caret is, highlighted while the editor has the keyboard.
    let focused = ctx.memory(|m| m.has_focus(id));
    if let Some(range) = output.cursor_range {
        let row = galley.layout_from_cursor(range.primary).row;
        ed.cursor_line = row as u32 + 1;
        if focused && row < galley.rows.len() {
            ui.painter().set(
                behind,
                Shape::rect_filled(row_rect(row), 0.0, cursor_line_fill(t)),
            );
        }
    }

    // Line numbers, only for the rows in view.
    let first = galley
        .rows
        .partition_point(|r| origin.y + r.rect().bottom() < clip.top());
    if let Some(found) = found {
        found.top = first;
    }
    let painter = ui.painter_at(clip);
    for (i, row) in galley.rows.iter().enumerate().skip(first) {
        let r = row.rect();
        if origin.y + r.top() > clip.bottom() {
            break;
        }
        painter.text(
            pos2(left + gutter_w - 16.0, origin.y + r.center().y),
            Align2::RIGHT_CENTER,
            (i + 1).to_string(),
            mono.clone(),
            t.code_gutter,
        );
    }

    // A click on a line number selects that line.
    let gutter_rect = egui::Rect::from_min_max(
        pos2(left, response.rect.top()),
        pos2(left + gutter_w, response.rect.bottom()),
    )
    .intersect(clip);
    let gutter = ui
        .interact(gutter_rect, id.with("gutter"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if gutter.clicked()
        && let Some(pos) = gutter.interact_pointer_pos()
    {
        let row = galley
            .rows
            .partition_point(|r| origin.y + r.rect().bottom() < pos.y)
            .min(galley.rows.len().saturating_sub(1));
        let start: usize = galley.rows[..row]
            .iter()
            .map(|r| r.char_count_including_newline().0)
            .sum();
        let end = start + galley.rows[row].char_count_including_newline().0;
        let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(start),
            CCursor::new(end),
        )));
        state.store(&ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        ed.cursor_line = row as u32 + 1;
        ctx.request_repaint();
    }

    if changed || response.changed() {
        ed.edited(Instant::now());
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::edit_text::{EDIT_LIMIT, ForEdit, decode};
    use crate::files::highlight::{Span, Token};
    use crate::files::load::TextFile;
    use crate::testutil::{click, frame_at, has_fill, has_text_color, ready_ctx, text_center};
    use crate::theme::DARK;
    use egui::text::{CCursor, CCursorRange};
    use egui::text_edit::TextEditState;
    use egui::{Event, Key, Modifiers};
    use std::time::{Duration, Instant};

    const P: &str = "/p/main.rs";

    fn editing(text: &str) -> Editing {
        let read = ForEdit {
            raw: decode(text.as_bytes()).unwrap(),
            bytes: text.as_bytes().to_vec(),
            read_only: false,
        };
        Editing::new(read, None)
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// One frame of the editor at `time` with these events; returns the shapes.
    fn frame(
        ctx: &egui::Context,
        font: &blaze_term::TermFont,
        ed: &mut Editing,
        time: f64,
        events: Vec<Event>,
    ) -> Vec<egui::Shape> {
        frame_at(ctx, time, events, |ui| {
            body(ui, Path::new(P), ed, None, font);
        })
    }

    fn selection(ctx: &egui::Context) -> Option<(usize, usize)> {
        let state = TextEditState::load(ctx, edit_id(Path::new(P)))?;
        let range = state.cursor.char_range()?;
        Some((range.secondary.index.0, range.primary.index.0))
    }

    fn put_cursor(ctx: &egui::Context, at: usize) {
        let id = edit_id(Path::new(P));
        let mut state = TextEditState::load(ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(ctx, id);
    }

    /// A timing: run it alone (`cargo test -p blaze --bin blaze a_keystroke_in -- --ignored`),
    /// not among hundreds of tests sharing the CPU.
    #[test]
    #[ignore = "timing: run alone with --ignored"]
    fn a_keystroke_in_a_full_size_file_lays_out_in_time() {
        let (ctx, font) = ready_ctx();
        let line = "    let shop_app = make_order(\"fix-login\", 42); // note\n";
        let mut text = line.repeat((EDIT_LIMIT as usize) / line.len());
        let spans: Vec<Vec<Span>> = text
            .lines()
            .map(|_| {
                vec![
                    Span {
                        start: 4,
                        end: 7,
                        token: Token::Keyword,
                    },
                    Span {
                        start: 19,
                        end: 30,
                        token: Token::String,
                    },
                    Span {
                        start: 36,
                        end: 43,
                        token: Token::Comment,
                    },
                ]
            })
            .collect();
        let fonts = code_fonts(&font);
        let lay_out = |text: &str| {
            let lines = crate::files::edit_text::raw_text_file(text);
            let started = Instant::now();
            let job = buffer_job(&lines, Some(&spans), None, &fonts, &DARK);
            let galley = ctx.fonts_mut(|f| f.layout_job(job));
            assert_eq!(galley.text().len(), text.len());
            started.elapsed()
        };
        lay_out(&text);
        let mut best = Duration::MAX;
        for i in 0..3 {
            let at = text.len() / 2 + i * line.len();
            text.replace_range(at..at + 1, "x");
            best = best.min(lay_out(&text));
        }
        assert!(best < Duration::from_millis(30), "{best:?}");
    }

    #[test]
    fn the_buffer_job_is_exactly_the_text() {
        let (_ctx, font) = ready_ctx();
        let long = "x".repeat(5000);
        let text = format!("\tfn a() {{}}\n\n{long}\nend");
        let lines: TextFile = crate::files::edit_text::raw_text_file(&text);
        let job = buffer_job(&lines, None, None, &code_fonts(&font), &DARK);
        assert_eq!(job.text, text);
    }

    #[test]
    fn the_editor_shows_the_text_with_line_numbers() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("fn a() {}\nlet b;");
        let shapes = frame(&ctx, &font, &mut ed, 1.0, vec![]);
        assert!(text_center(&shapes, "fn a() {}\nlet b;").is_some());
        assert!(text_center(&shapes, "1").is_some() && text_center(&shapes, "2").is_some());
        assert!(has_text_color(&shapes, DARK.code_gutter));
    }

    #[test]
    fn typed_text_goes_into_the_file() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("abc");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        let generation = ed.generation;
        frame(&ctx, &font, &mut ed, 1.1, vec![Event::Text("x".into())]);
        assert!(ed.text.contains('x'), "{:?}", ed.text);
        assert!(ed.is_dirty() && ed.generation > generation);
    }

    #[test]
    fn esc_never_leaves_the_editor() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("abc");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![]);
        frame(
            &ctx,
            &font,
            &mut ed,
            1.2,
            vec![key(Key::Escape, Modifiers::NONE)],
        );
        assert!(ctx.memory(|m| m.has_focus(edit_id(Path::new(P)))));
    }

    #[test]
    fn enter_keeps_the_indent() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("    let a;");
        ed.goto = Some(1);
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        put_cursor(&ctx, 10);
        frame(
            &ctx,
            &font,
            &mut ed,
            1.1,
            vec![key(Key::Enter, Modifiers::NONE)],
        );
        assert_eq!(ed.text, "    let a;\n    ");
        assert_eq!(selection(&ctx), Some((15, 15)));
    }

    #[test]
    fn tab_indents_with_the_files_unit() {
        for (text, after) in [
            ("\tfn a\n\tb", "\t\tfn a\n\tb"),
            ("    a\n    b", "        a\n    b"),
        ] {
            let (ctx, font) = ready_ctx();
            let mut ed = editing(text);
            // egui keeps Tab for the editor from its second frame with the keyboard.
            frame(&ctx, &font, &mut ed, 1.0, vec![]);
            frame(&ctx, &font, &mut ed, 1.1, vec![]);
            put_cursor(&ctx, 0);
            frame(
                &ctx,
                &font,
                &mut ed,
                1.2,
                vec![key(Key::Tab, Modifiers::NONE)],
            );
            assert_eq!(ed.text, after);
            assert!(ctx.memory(|m| m.has_focus(edit_id(Path::new(P)))));
        }
    }

    #[test]
    fn shift_tab_outdents_the_line() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("    a\n    b");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![]);
        put_cursor(&ctx, 6);
        frame(
            &ctx,
            &font,
            &mut ed,
            1.2,
            vec![key(Key::Tab, Modifiers::SHIFT)],
        );
        assert_eq!(ed.text, "    a\nb");
        assert!(ctx.memory(|m| m.has_focus(edit_id(Path::new(P)))));
    }

    #[test]
    fn pasted_windows_line_endings_become_plain_new_lines() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(
            &ctx,
            &font,
            &mut ed,
            1.1,
            vec![Event::Paste("a\r\nb".into())],
        );
        assert_eq!(ed.text, "a\nb");
    }

    #[test]
    fn goto_moves_the_cursor_to_its_line() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("a\nb\nc\nd");
        ed.goto = Some(3);
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        assert_eq!(selection(&ctx), Some((4, 4)));
        assert_eq!((ed.goto, ed.cursor_line), (None, 3));
    }

    #[test]
    fn a_click_on_a_line_number_selects_that_line() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("one\ntwo\nthree");
        let shapes = frame(&ctx, &font, &mut ed, 1.0, vec![]);
        let two = text_center(&shapes, "2").unwrap();
        click(&ctx, two, |ui| {
            body(ui, Path::new(P), &mut ed, None, &font);
        });
        assert_eq!(selection(&ctx), Some((4, 8)));
        assert_eq!(ed.cursor_line, 2);
    }

    #[test]
    fn undo_keeps_fewer_steps_for_big_files() {
        assert_eq!(undo_steps(1_000), 100);
        assert_eq!(undo_steps(1 << 20), 32);
        assert_eq!(undo_steps(10 << 20), 10);
    }

    #[test]
    fn the_cursor_line_is_highlighted() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("a\nb");
        let shapes = frame(&ctx, &font, &mut ed, 1.0, vec![]);
        assert!(has_fill(&shapes, cursor_line_fill(&DARK)));
    }
}
