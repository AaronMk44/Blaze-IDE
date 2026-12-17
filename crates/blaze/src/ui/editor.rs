//! The editor: a file's text in an egui `TextEdit`, with line numbers, colors and the
//! keys an editor needs (Tab indents with the file's unit, Enter keeps the indent, Esc stays).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use blaze_term::TermFont;
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::text_edit::TextEditState;
use egui::util::undoer::{Settings, Undoer};
use egui::{
    Align, Align2, Button, Color32, CursorIcon, Event, EventFilter, FontId, Frame, Galley, Id, Key,
    Layout, Margin, Modal, Modifiers, RichText, ScrollArea, Sense, Shape, Stroke, TextBuffer,
    TextEdit, Ui, pos2, vec2,
};

use crate::app::{Action, EditCommand};
use crate::files::edit_text::{CantEdit, byte_at, new_line, raw_text_file, tab};
use crate::files::editing::{After, Ask, DiskState, Editing};
use crate::files::find::Found;
use crate::files::highlight::{Span, Token};
use crate::files::load::{Content, TextFile};
use crate::files::project::{Edit, OpenFile, ProjectFiles};
use crate::git::state::Confirm;
use crate::theme::*;
use crate::ui::file_menu::{self, MenuContext, editing_items};
use crate::ui::files_panel::{
    CodeFonts, code_fonts, find_strip, format, highlight, jump_offset, line_marks, reveal_offset,
};
use crate::ui::preview::bar::{bar, bar_button_ui};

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

/// Pasted text (a middle-click paste too, which needs no keyboard) gets plain `\n` line ends:
/// saving gives every line the file's own ending. A terminal's paste is unchanged by it: the
/// terminal sends every line end as `\r`.
fn plain_new_lines(ui: &Ui) {
    ui.input_mut(|i| {
        for event in &mut i.events {
            if let Event::Paste(text) | Event::MiddleClickPaste { text, .. } = event
                && text.contains('\r')
            {
                *text = text.replace("\r\n", "\n").replace('\r', "\n");
            }
        }
    });
}

/// The editor's own keys, before the `TextEdit` sees them: Esc stays in the editor, Tab and
/// Shift+Tab indent with the file's unit, Enter keeps the indent. True if the text changed.
fn keys(ui: &Ui, ed: &mut Editing, state: &mut TextEditState) -> bool {
    let (outdents, indents, enters) = ui.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::Escape);
        let outdents = i.count_and_consume_key(Modifiers::SHIFT, Key::Tab);
        let indents = i.count_and_consume_key(Modifiers::NONE, Key::Tab);
        let enters = i.count_and_consume_key(Modifiers::NONE, Key::Enter);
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
    plain_new_lines(ui);
    if ctx.memory(|m| m.has_focus(id)) {
        changed = keys(ui, ed, &mut state);
    }
    let goto = ed.goto.take();
    if let Some(line) = goto.or(ed.keep_line.take()) {
        let at = CCursor::new(line_start(&ed.text, line));
        state.cursor.set_char_range(Some(CCursorRange::one(at)));
    }
    state.store(&ctx, id);
    let wants_focus = ed.focus || goto.is_some();
    if wants_focus {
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
    } else if let Some(y) = ctx.data_mut(|d| d.remove_temp::<f32>(id.with("scroll-to"))) {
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
                    // With no line picked, the cursor starts at the top, not the end.
                    .cursor_at_end(false)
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
    // A click on a bar button this frame (Load theirs) takes the focus away while the text
    // is drawn: ask again.
    if wants_focus && !ctx.memory(|m| m.has_focus(id)) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    // A find match out of view: scroll to it next frame.
    if let Some(line) = ctx.data_mut(|d| d.remove_temp::<u32>(id.with("reveal")))
        && let Some(y) = reveal_offset(
            line,
            lines.lines.len(),
            row_h,
            shown.inner_rect.height(),
            shown.state.clamped_offset().y,
        )
    {
        ctx.data_mut(|d| d.insert_temp(id.with("scroll-to"), y));
        ctx.request_repaint();
    }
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
    // The selection as the press finds it: by the release, the click outside the text has
    // taken the keyboard away and the text box has dropped its selection.
    if gutter.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed()) {
        let state = TextEditState::load(&ctx, id).unwrap_or_default();
        let range = state
            .cursor
            .char_range()
            .map_or((0, 0), |r| (r.secondary.index.0, r.primary.index.0));
        ctx.data_mut(|d| d.insert_temp(id.with("gutter-from"), range));
    }
    if gutter.clicked()
        && let Some(pos) = gutter.interact_pointer_pos()
    {
        let row = galley
            .rows
            .partition_point(|r| origin.y + r.rect().bottom() < pos.y)
            .min(galley.rows.len().saturating_sub(1));
        let row_len = |n: usize| galley.rows[n].char_count_including_newline().0;
        let row_start = |n: usize| -> usize { (0..n).map(row_len).sum() };
        let row_of = |at: usize| -> usize {
            let mut start = 0;
            for n in 0..galley.rows.len() {
                start += row_len(n);
                if at < start {
                    return n;
                }
            }
            galley.rows.len() - 1
        };
        let mut state = TextEditState::load(&ctx, id).unwrap_or_default();
        // Shift+click: every line from the selection's fixed end (or the cursor) to this one.
        // A selection made upward has that end after its line's last char.
        let shift = ui.input(|i| i.modifiers.shift);
        let pressed_on = ctx.data_mut(|d| d.remove_temp::<(usize, usize)>(id.with("gutter-from")));
        let anchor = match pressed_on {
            Some((fixed, moving)) if shift => {
                row_of(if fixed > moving { fixed - 1 } else { fixed })
            }
            _ => row,
        };
        let (first, last) = (anchor.min(row), anchor.max(row));
        let (start, end) = (row_start(first), row_start(last) + row_len(last));
        // The cursor ends on the clicked line.
        let (fixed, moving) = if row < anchor {
            (end, start)
        } else {
            (start, end)
        };
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(fixed),
            CCursor::new(moving),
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

/// Drop what the editor of `path` kept in egui's memory (the laid-out text, the cursor and
/// up to 32 MB of undo steps) once it stops editing: Done, Don't save, a closed tab.
pub fn forget(ctx: &egui::Context, path: &Path) {
    let id = edit_id(path);
    ctx.data_mut(|d| {
        d.remove::<Arc<(LaidFrom, Arc<Galley>)>>(id.with("galley"));
        d.remove::<TextEditState>(id);
        d.remove::<f32>(id.with("scroll-to"));
        d.remove::<u32>(id.with("reveal"));
        d.remove::<(usize, usize)>(id.with("menu-selection"));
        d.remove::<(usize, usize)>(id.with("gutter-from"));
    });
}

/// Whether a tab offers ✎ Edit, and why not when greyed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOffer {
    /// No text to edit: pictures, PDF, Word, binary, too large to show.
    Hidden,
    Enabled,
    Disabled(String),
}

pub fn edit_offer(file: &OpenFile, editor: Option<&str>) -> EditOffer {
    match file.content.as_deref() {
        None => EditOffer::Disabled("Loading…".to_owned()),
        Some(Content::Missing) => EditOffer::Disabled(CantEdit::Missing.hint(editor)),
        Some(Content::Error(e)) => EditOffer::Disabled(CantEdit::Error(e.clone()).hint(editor)),
        Some(content) => match content.text() {
            None => EditOffer::Hidden,
            Some(text) => match &text.cant_edit {
                Some(cant) => EditOffer::Disabled(cant.hint(editor)),
                None => EditOffer::Enabled,
            },
        },
    }
}

/// The line in the middle of `path`'s text view, as last drawn (✎ Edit opens there).
pub fn middle_line(ctx: &egui::Context, path: &Path) -> Option<u32> {
    ctx.data(|d| d.get_temp(middle_id(path)))
}

pub(crate) fn note_middle_line(ctx: &egui::Context, path: &Path, line: u32) {
    ctx.data_mut(|d| d.insert_temp(middle_id(path), line));
}

fn middle_id(path: &Path) -> Id {
    Id::unique(("middle-line", path))
}

/// ✎ Edit for a tab: worked out before the tab borrows the file's parts.
pub struct EditButton<'a> {
    offer: EditOffer,
    /// Why the last Edit failed.
    error: Option<String>,
    opening: bool,
    actions: &'a mut Vec<Action>,
}

impl<'a> EditButton<'a> {
    pub fn new(file: &OpenFile, editor: Option<&str>, actions: &'a mut Vec<Action>) -> Self {
        Self {
            offer: edit_offer(file, editor),
            error: file.edit_error.as_ref().map(|e| e.hint(editor)),
            opening: matches!(file.edit, Edit::Opening(_)),
            actions,
        }
    }

    /// In a right-to-left row: the button (greyed with the reason when it can't edit), then
    /// why the last Edit failed, to its left.
    pub fn show(&mut self, ui: &mut Ui, path: &Path) {
        let (enabled, hint) = match &self.offer {
            EditOffer::Hidden => return,
            EditOffer::Enabled => (!self.opening, None),
            EditOffer::Disabled(hint) => (false, Some(hint.clone())),
        };
        let mut response = bar_button_ui(ui, "✎ Edit", enabled);
        if let Some(hint) = hint {
            response = response.on_disabled_hover_text(hint);
        }
        if response.clicked() {
            self.actions.push(Action::EditFile {
                path: path.to_path_buf(),
                line: middle_line(ui.ctx(), path),
            });
        }
        if let Some(error) = &self.error {
            let t = colors(ui);
            ui.label(
                RichText::new(error)
                    .font(FontId::proportional(SMALL_SIZE))
                    .color(t.text_muted),
            );
        }
    }
}

/// A file being edited: the edit bar, notes, the changed or deleted bar, the find bar,
/// then the editor.
pub fn show(
    ui: &mut Ui,
    path: &Path,
    file: &mut OpenFile,
    font: &TermFont,
    menu: &MenuContext,
    actions: &mut Vec<Action>,
) {
    let t = colors(ui);
    let ctx = ui.ctx().clone();
    let tab_rect = ui.max_rect();
    ui.spacing_mut().item_spacing.y = 0.0;
    let OpenFile {
        edit, find, found, ..
    } = file;
    let Edit::On(ed) = edit else {
        return;
    };
    let ed: &mut Editing = ed;

    let dirty = ed.is_dirty();
    let can_save = (dirty || ed.disk == DiskState::Deleted) && !ed.is_saving();
    bar(ui, ed.status(), |ui| {
        if bar_button_ui(ui, "Done", true).clicked() {
            actions.push(Action::DoneEditing(path.to_path_buf()));
        }
        if bar_button_ui(ui, "Save", can_save).clicked() {
            actions.push(Action::SaveFile(path.to_path_buf()));
        }
    });
    let notes = ed.notes();
    if !notes.is_empty() || ed.save_error.is_some() {
        Frame::new()
            .fill(t.bg_panel)
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let small = FontId::proportional(SMALL_SIZE);
                for note in notes {
                    ui.label(RichText::new(note).font(small.clone()).color(t.text_muted));
                }
                if let Some(error) = &ed.save_error {
                    ui.label(RichText::new(error).font(small).color(t.error));
                }
            });
    }
    match ed.disk {
        DiskState::Changed => {
            let mut load = None;
            bar(ui, "Claude or another program changed this file.", |ui| {
                if bar_button_ui(ui, "Keep mine", true).clicked() {
                    load = Some(false);
                }
                if bar_button_ui(ui, "Load theirs", true).clicked() {
                    load = Some(true);
                }
            });
            match load {
                Some(true) => {
                    keep_for_undo(&ctx, path, ed);
                    if !ed.load_theirs() {
                        actions.push(Action::DiscardEdits(path.to_path_buf()));
                    }
                    ed.focus = true;
                }
                Some(false) => {
                    ed.keep_mine();
                    ed.focus = true;
                }
                None => {}
            }
        }
        DiskState::Deleted => bar(
            ui,
            "This file was deleted. Save to create it again.",
            |_| {},
        ),
        DiskState::Same => {}
    }

    let lines = ed.lines();
    if find.open {
        let moved = find_strip(ui, &lines, find, found);
        if !find.open {
            // Closed (Esc): the match becomes the selection and the editor takes the keys.
            select_hit(&ctx, path, &lines, found);
            ed.focus = true;
        } else if let Some(line) = moved {
            select_hit(&ctx, path, &lines, found);
            ctx.data_mut(|d| d.insert_temp(edit_id(path).with("reveal"), line));
        }
    }

    let response = body(ui, path, ed, find.open.then_some(found), font);
    let id = edit_id(path);
    if response.secondary_clicked() {
        let state = TextEditState::load(&ctx, id).unwrap_or_default();
        ctx.data_mut(|d| d.insert_temp(id.with("menu-selection"), selected(&state)));
    }
    let mut picked = Vec::new();
    response.context_menu(|ui| {
        let selection = ui
            .data(|d| d.get_temp(id.with("menu-selection")))
            .unwrap_or((0, 0));
        let items = editing_items(path, lines_of(&ed.text, selection), dirty, menu);
        file_menu::show(ui, items, &mut picked);
    });
    for action in picked {
        match action {
            Action::EditCommand(_, command) => run_command(&ctx, path, ed, command),
            other => actions.push(other),
        }
    }

    // A click in the tab that left nothing with the keyboard gives it to the editor now, so
    // the terminal (drawn later) doesn't take the keys. egui drops the editor's focus when a
    // click elsewhere (Save, the bar's text) is let go, so both halves of a click count.
    let clicked_here = ui.input(|i| {
        (i.pointer.any_pressed() || i.pointer.any_released())
            && i.pointer
                .interact_pos()
                .is_some_and(|p| tab_rect.contains(p))
    });
    if clicked_here && ctx.memory(|m| m.focused().is_none()) {
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// Before Load theirs replaces the text: make the text now an undo step, so Ctrl+Z brings
/// it back.
fn keep_for_undo(ctx: &egui::Context, path: &Path, ed: &Editing) {
    let id = edit_id(path);
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let range = state.cursor.char_range().unwrap_or_default();
    let mut undoer = state.undoer();
    undoer.add_undo(&(range, ed.text.clone()));
    state.set_undoer(undoer);
    state.store(ctx, id);
}

/// Select the find bar's current match in the editor.
fn select_hit(ctx: &egui::Context, path: &Path, lines: &TextFile, found: &Found) {
    let Some((line, range)) = found.current.and_then(|i| found.hits.get(i)) else {
        return;
    };
    let Some(span) = lines.lines.get(*line) else {
        return;
    };
    let (from, to) = (span.start + range.start, span.start + range.end);
    let text = &lines.text;
    if to > text.len() || !text.is_char_boundary(from) || !text.is_char_boundary(to) {
        return;
    }
    let start = text[..from].chars().count();
    let end = start + text[from..to].chars().count();
    let id = edit_id(path);
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(start),
        CCursor::new(end),
    )));
    state.store(ctx, id);
}

/// The lines (1-based, first and last) a selection of chars covers. A selection ending
/// at the start of a line leaves that line out.
fn lines_of(text: &str, (start, end): (usize, usize)) -> (u32, u32) {
    let (from, to) = (byte_at(text, start), byte_at(text, end));
    let first = text[..from].matches('\n').count() as u32 + 1;
    let mut last = first + text[from..to].matches('\n').count() as u32;
    if to > from && text[..to].ends_with('\n') {
        last -= 1;
    }
    (first, last.max(first))
}

/// Cut, Copy, Paste or Select all from the editor's menu, on the selection it was opened on.
fn run_command(ctx: &egui::Context, path: &Path, ed: &mut Editing, command: EditCommand) {
    let id = edit_id(path);
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let (start, end) = ctx
        .data(|d| d.get_temp(id.with("menu-selection")))
        .unwrap_or_else(|| selected(&state));
    let (from, to) = (byte_at(&ed.text, start), byte_at(&ed.text, end));
    match command {
        EditCommand::Copy | EditCommand::Cut if from < to => {
            ctx.copy_text(ed.text[from..to].to_owned());
            if command == EditCommand::Cut {
                ed.text.replace_range(from..to, "");
                ed.edited(Instant::now());
                state
                    .cursor
                    .set_char_range(Some(CCursorRange::one(CCursor::new(start))));
            } else {
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(start),
                    CCursor::new(end),
                )));
            }
        }
        EditCommand::Copy | EditCommand::Cut => {}
        EditCommand::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
        EditCommand::SelectAll => {
            let all = ed.text.chars().count();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(all))));
        }
    }
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// The answers to "Save changes to main.rs?".
enum SaveAnswer {
    Cancel,
    DontSave,
    Save,
}

/// The question an editor of `files` is asking, if any: "Save changes?" or "Overwrite?".
/// Either one, when closed, gives the editor the keyboard back.
pub fn show_questions(ctx: &egui::Context, files: &mut ProjectFiles, actions: &mut Vec<Action>) {
    let mut asking: Vec<PathBuf> = files
        .open
        .iter()
        .filter(|(_, f)| matches!(&f.edit, Edit::On(ed) if ed.ask.is_some()))
        .map(|(p, _)| p.clone())
        .collect();
    asking.sort();
    // The question on screen last frame: a new one gives Cancel the keyboard.
    let shown = Id::unique("editor-question");
    let Some(path) = asking.into_iter().next() else {
        ctx.data_mut(|d| d.remove::<(PathBuf, Ask)>(shown));
        return;
    };
    let Some(ed) = files.open.get_mut(&path).and_then(OpenFile::editing) else {
        return;
    };
    let Some(ask) = ed.ask else {
        return;
    };
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let now = (path.clone(), ask);
    let first = ctx.data(|d| d.get_temp::<(PathBuf, Ask)>(shown)) != Some(now.clone());
    ctx.data_mut(|d| d.insert_temp(shown, now));
    let answered = match ask {
        Ask::SaveChanges(after) => match save_question(ctx, &name, first) {
            Some(SaveAnswer::Cancel) => {
                ed.ask = None;
                true
            }
            // The question stays until the app drops the edits: it says what to do next.
            Some(SaveAnswer::DontSave) => {
                actions.push(Action::DiscardEdits(path.clone()));
                true
            }
            Some(SaveAnswer::Save) => {
                ed.ask = None;
                ed.after_save = after;
                actions.push(Action::SaveFile(path.clone()));
                true
            }
            None => false,
        },
        Ask::Overwrite => {
            let deleted = ed.disk == DiskState::Deleted;
            let mut confirm = overwrite_question(&name, deleted, first);
            match crate::ui::confirm::show(ctx, &mut confirm) {
                Some(true) => {
                    actions.push(Action::Overwrite(path.clone()));
                    true
                }
                Some(false) => {
                    ed.ask = None;
                    // Not after a later save either.
                    ed.after_save = After::Stay;
                    true
                }
                None => false,
            }
        }
    };
    if answered {
        ed.focus = true;
        ctx.data_mut(|d| d.remove::<(PathBuf, Ask)>(shown));
    }
}

/// "Save over their change?": the file changed on disk, or was deleted, since editing began.
fn overwrite_question(name: &str, deleted: bool, focus_cancel: bool) -> Confirm {
    let (title, did, risky, warning) = if deleted {
        (
            format!("{name} was deleted"),
            "deleted",
            "Save",
            "Saving creates it again with your text.",
        )
    } else {
        (
            format!("{name} changed on disk"),
            "changed",
            "Overwrite",
            "Overwriting replaces their changes with yours.",
        )
    };
    Confirm {
        title,
        text: format!("Claude or another program {did} this file after you started editing."),
        risky: risky.to_owned(),
        ops: Vec::new(),
        focus_cancel,
        warnings: vec![warning.to_owned()],
    }
}

/// "Save changes to main.rs?" — Cancel has the keyboard, so Enter and Esc cancel.
fn save_question(ctx: &egui::Context, name: &str, focus_cancel: bool) -> Option<SaveAnswer> {
    let t = colors_of(ctx.global_style().visuals.dark_mode);
    let frame = Frame::new()
        .fill(t.bg_panel)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(10)
        .inner_margin(22)
        .shadow(ctx.global_style().visuals.window_shadow);
    let mut answer = None;
    let modal = Modal::new(Id::unique("save-question"))
        .backdrop_color(t.backdrop)
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new(format!("Save changes to {name}?"))
                    .font(strong_font(18.0))
                    .color(t.text),
            );
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |text: &str, fill: Color32, color: Color32| {
                    Button::new(RichText::new(text).font(strong_font(UI_SIZE)).color(color))
                        .fill(fill)
                        .corner_radius(RADIUS)
                        .min_size(vec2(80.0, 34.0))
                };
                if ui.add(button("Save", t.accent, t.on_accent)).clicked() {
                    answer = Some(SaveAnswer::Save);
                }
                let red = t.error.gamma_multiply(0.85);
                if ui.add(button("Don't save", red, Color32::WHITE)).clicked() {
                    answer = Some(SaveAnswer::DontSave);
                }
                let cancel = ui.add(
                    Button::new(RichText::new("Cancel").color(t.text).font(ui_font(UI_SIZE)))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, t.border_input))
                        .corner_radius(RADIUS)
                        .min_size(vec2(80.0, 34.0)),
                );
                if focus_cancel {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    answer = Some(SaveAnswer::Cancel);
                }
            });
        });
    if answer.is_none() && modal.should_close() {
        answer = Some(SaveAnswer::Cancel);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use crate::files::edit_text::{EDIT_LIMIT, ForEdit, decode};
    use crate::files::editing::{DiskOutcome, DiskState};
    use crate::files::highlight::{Span, Token};
    use crate::files::load::Content;
    use crate::files::load::TextFile;
    use crate::files::project::{Edit, OpenFile};
    use crate::testutil::{click, frame_at, has_fill, has_text_color, ready_ctx, text_center};
    use crate::theme::DARK;
    use crate::ui::file_menu::MenuContext;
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
    #[ignore = "timing: run alone, in a release build: cargo test --release -p blaze --bin blaze a_keystroke_in -- --ignored"]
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
    fn a_middle_click_paste_gets_plain_new_lines_too() {
        // Linux pastes its selection with a middle click, keyboard or not.
        let (ctx, font) = ready_ctx();
        let mut ed = editing("x");
        let shapes = frame(&ctx, &font, &mut ed, 1.0, vec![]);
        ctx.memory_mut(|m| m.surrender_focus(edit_id(Path::new(P))));
        let at = text_center(&shapes, "x").unwrap();
        frame(&ctx, &font, &mut ed, 1.1, vec![Event::PointerMoved(at)]);
        let paste = Event::MiddleClickPaste {
            pos: at,
            text: "a\r\nb".into(),
        };
        frame(&ctx, &font, &mut ed, 1.2, vec![paste]);
        assert!(ed.text.contains("a\nb"), "{:?}", ed.text);
        assert!(!ed.text.contains('\r'));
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
    fn shift_click_on_line_numbers_selects_the_lines_between() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("one\ntwo\nthree\nfour\nfive");
        let shapes = frame(&ctx, &font, &mut ed, 1.0, vec![]);
        let mut time = 2.0;
        let mut click_line = |ed: &mut Editing, n: &str, shift: bool| {
            let at = text_center(&shapes, n).unwrap();
            let modifiers = if shift {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            };
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            for event in [Event::PointerMoved(at), button(true), button(false)] {
                let events = vec![Event::ModifiersChanged(modifiers), event];
                frame_at(&ctx, time, events, |ui| {
                    body(ui, Path::new(P), ed, None, &font);
                });
                time += 0.1;
            }
        };
        click_line(&mut ed, "2", false);
        assert_eq!(selection(&ctx), Some((4, 8)));
        click_line(&mut ed, "4", true);
        assert_eq!(selection(&ctx), Some((4, 19)), "lines 2 to 4");
        click_line(&mut ed, "1", true);
        assert_eq!(
            selection(&ctx),
            Some((8, 0)),
            "still from line 2: lines 1 to 2, the cursor on line 1"
        );
        // Moved in the text to line 4: the range starts there.
        put_cursor(&ctx, 15);
        click_line(&mut ed, "5", true);
        assert_eq!(selection(&ctx), Some((14, 23)), "lines 4 to 5");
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

    fn menu() -> MenuContext<'static> {
        MenuContext {
            root: Path::new("/p"),
            editor: Some("VS Code"),
            claude_ready: true,
        }
    }

    /// An open tab of `text`, being edited.
    fn open_editing(text: &str) -> OpenFile {
        OpenFile {
            content: Some(Arc::new(Content::Text(
                crate::files::edit_text::raw_text_file(text),
            ))),
            edit: Edit::On(Box::new(editing(text))),
            ..Default::default()
        }
    }

    fn ed(file: &mut OpenFile) -> &mut Editing {
        file.editing().unwrap()
    }

    /// One frame of the whole editing tab; returns the shapes and the actions.
    fn tab_frame(
        ctx: &egui::Context,
        font: &blaze_term::TermFont,
        file: &mut OpenFile,
        time: f64,
        events: Vec<Event>,
    ) -> (Vec<egui::Shape>, Vec<Action>) {
        let mut actions = Vec::new();
        let shapes = frame_at(ctx, time, events, |ui| {
            show(ui, Path::new(P), file, font, &menu(), &mut actions);
        });
        (shapes, actions)
    }

    fn click_text(
        ctx: &egui::Context,
        font: &blaze_term::TermFont,
        file: &mut OpenFile,
        shapes: &[egui::Shape],
        text: &str,
    ) -> Vec<Action> {
        let at = text_center(shapes, text).unwrap_or_else(|| panic!("no {text:?}"));
        let mut actions = Vec::new();
        click(ctx, at, |ui| {
            show(ui, Path::new(P), file, font, &menu(), &mut actions);
        });
        actions
    }

    fn theirs() -> ForEdit {
        ForEdit {
            raw: decode(b"theirs").unwrap(),
            bytes: b"theirs".to_vec(),
            read_only: false,
        }
    }

    fn conflict() -> OpenFile {
        let mut file = open_editing("old");
        let e = ed(&mut file);
        e.text = "old mine".into();
        e.edited(Instant::now());
        e.disk_read(Ok(theirs()));
        file
    }

    #[test]
    fn the_bar_says_whether_it_is_saved() {
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("abc");
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        assert!(text_center(&shapes, "Editing · saved").is_some());
        let clicked = click_text(&ctx, &font, &mut file, &shapes, "Save");
        assert!(
            clicked.is_empty(),
            "Save is greyed while saved: {clicked:?}"
        );
        let e = ed(&mut file);
        e.text.push('x');
        e.edited(Instant::now());
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 5.0, vec![]);
        assert!(text_center(&shapes, "Editing · unsaved changes").is_some());
        let clicked = click_text(&ctx, &font, &mut file, &shapes, "Save");
        assert_eq!(clicked, [Action::SaveFile(P.into())]);
        let clicked = click_text(&ctx, &font, &mut file, &shapes, "Done");
        assert_eq!(clicked, [Action::DoneEditing(P.into())]);
    }

    #[test]
    fn a_save_error_is_red() {
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("abc");
        ed(&mut file).save_error = Some("Couldn't save: Access is denied.".into());
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        assert!(text_center(&shapes, "Couldn't save: Access is denied.").is_some());
        assert!(has_text_color(&shapes, DARK.error));
    }

    #[test]
    fn load_theirs_and_keep_mine() {
        let (ctx, font) = ready_ctx();
        let mut file = conflict();
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        assert!(text_center(&shapes, "Claude or another program changed this file.").is_some());
        click_text(&ctx, &font, &mut file, &shapes, "Load theirs");
        assert_eq!(ed(&mut file).text, "theirs");
        assert_eq!(ed(&mut file).disk, DiskState::Same);

        let (ctx, font) = ready_ctx();
        let mut file = conflict();
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        click_text(&ctx, &font, &mut file, &shapes, "Keep mine");
        assert_eq!(ed(&mut file).text, "old mine");
        assert_eq!(ed(&mut file).disk, DiskState::Same);
    }

    #[test]
    fn load_theirs_can_be_undone() {
        // Typing less than a second old isn't an undo step in egui yet: Load theirs makes it one.
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("old");
        tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        tab_frame(
            &ctx,
            &font,
            &mut file,
            1.1,
            vec![key(Key::End, Modifiers::COMMAND)],
        );
        tab_frame(
            &ctx,
            &font,
            &mut file,
            1.2,
            vec![Event::Text(" mine".into())],
        );
        assert_eq!(ed(&mut file).text, "old mine");
        ed(&mut file).disk_read(Ok(theirs()));
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.3, vec![]);
        let at = text_center(&shapes, "Load theirs").unwrap();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        tab_frame(&ctx, &font, &mut file, 1.35, vec![Event::PointerMoved(at)]);
        tab_frame(&ctx, &font, &mut file, 1.4, vec![button(true)]);
        tab_frame(&ctx, &font, &mut file, 1.45, vec![button(false)]);
        assert_eq!(ed(&mut file).text, "theirs");
        tab_frame(&ctx, &font, &mut file, 3.0, vec![]);
        tab_frame(
            &ctx,
            &font,
            &mut file,
            3.1,
            vec![key(Key::Z, Modifiers::COMMAND)],
        );
        assert_eq!(ed(&mut file).text, "old mine");
        assert!(ed(&mut file).is_dirty());
    }

    #[test]
    fn a_click_on_the_line_numbers_keeps_the_keyboard_in_the_editor() {
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("one\ntwo\nthree");
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        tab_frame(&ctx, &font, &mut file, 1.1, vec![]);
        let focused = || ctx.memory(|m| m.has_focus(edit_id(Path::new(P))));
        assert!(focused());
        let two = text_center(&shapes, "2").unwrap();
        let button = |pressed| Event::PointerButton {
            pos: two,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        tab_frame(&ctx, &font, &mut file, 2.0, vec![Event::PointerMoved(two)]);
        tab_frame(&ctx, &font, &mut file, 2.1, vec![button(true)]);
        assert!(focused(), "pressed");
        tab_frame(&ctx, &font, &mut file, 2.2, vec![button(false)]);
        assert!(focused(), "let go");
        tab_frame(&ctx, &font, &mut file, 2.3, vec![]);
        assert!(focused(), "after");
    }

    #[test]
    fn the_edit_offer() {
        use crate::files::edit_text::CantEdit;
        use crate::preview::PreviewKind;
        let with = |content: Option<Content>| OpenFile {
            content: content.map(Arc::new),
            ..Default::default()
        };
        let text = |cant: Option<CantEdit>| {
            let mut file = crate::files::edit_text::raw_text_file("a");
            file.cant_edit = cant;
            file
        };
        let offer = |content| edit_offer(&with(content), Some("VS Code"));
        assert_eq!(offer(None), EditOffer::Disabled("Loading…".into()));
        assert_eq!(
            offer(Some(Content::Missing)),
            EditOffer::Disabled("This file was deleted.".into())
        );
        assert_eq!(
            offer(Some(Content::Error("Access is denied.".into()))),
            EditOffer::Disabled("Couldn't read this file: Access is denied.".into())
        );
        for hidden in [
            Content::Binary { size: 9 },
            Content::TooLarge { size: 9 },
            Content::Preview {
                kind: PreviewKind::Image,
                size: 9,
                source: None,
            },
        ] {
            assert_eq!(offer(Some(hidden)), EditOffer::Hidden);
        }
        assert_eq!(offer(Some(Content::Text(text(None)))), EditOffer::Enabled);
        assert_eq!(
            offer(Some(Content::Preview {
                kind: PreviewKind::Svg,
                size: 9,
                source: Some(text(None)),
            })),
            EditOffer::Enabled
        );
        assert_eq!(
            offer(Some(Content::Text(text(Some(CantEdit::TooLarge(600_000)))))),
            EditOffer::Disabled(
                "Too large to edit in Blaze (over 1 MB). Use Open in VS Code.".into()
            )
        );
        assert_eq!(
            offer(Some(Content::Text(text(Some(CantEdit::NotUtf8))))),
            EditOffer::Disabled("Blaze can only edit UTF-8 text.".into())
        );
    }

    #[test]
    fn find_selects_the_match_in_the_editor() {
        // egui keeps no selection in a text box without the keyboard, so the match is
        // selected when the find bar closes.
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("a\nb\nc\nb");
        tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        file.find.query = "b".into();
        file.find.open_now();
        tab_frame(&ctx, &font, &mut file, 1.1, vec![]);
        tab_frame(&ctx, &font, &mut file, 1.2, vec![]);
        tab_frame(
            &ctx,
            &font,
            &mut file,
            1.3,
            vec![key(Key::Enter, Modifiers::NONE)],
        );
        let hit = file.found.current.unwrap();
        tab_frame(
            &ctx,
            &font,
            &mut file,
            1.4,
            vec![key(Key::Escape, Modifiers::NONE)],
        );
        tab_frame(&ctx, &font, &mut file, 1.5, vec![]);
        let at = [(2, 3), (6, 7)][hit];
        assert_eq!(selection(&ctx), Some(at));
        assert!(ctx.memory(|m| m.has_focus(edit_id(Path::new(P)))));
    }

    #[test]
    fn find_scrolls_the_match_into_view() {
        let (ctx, font) = ready_ctx();
        let mut text = "x\n".repeat(150);
        text.push_str("needle\n");
        text.push_str(&"x\n".repeat(50));
        let mut file = open_editing(&text);
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        assert!(text_center(&shapes, "151").is_none());
        file.find.query = "needle".into();
        file.find.open_now();
        let mut seen = false;
        for i in 0..6 {
            let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.1 + i as f64 / 10.0, vec![]);
            seen |= text_center(&shapes, "151").is_some();
        }
        assert!(seen, "line 151 never came into view");
    }

    #[test]
    fn a_closing_find_bar_gives_the_editor_the_keyboard() {
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("a\nb\nc");
        tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        file.find.query = "b".into();
        file.find.open_now();
        tab_frame(&ctx, &font, &mut file, 1.1, vec![]);
        tab_frame(&ctx, &font, &mut file, 1.2, vec![]);
        tab_frame(
            &ctx,
            &font,
            &mut file,
            1.3,
            vec![key(Key::Escape, Modifiers::NONE)],
        );
        tab_frame(&ctx, &font, &mut file, 1.4, vec![]);
        assert!(!file.find.open);
        assert!(ctx.memory(|m| m.has_focus(edit_id(Path::new(P)))));
    }

    #[test]
    fn a_new_question_gives_cancel_the_keyboard_again() {
        let (ctx, _font) = ready_ctx();
        let mut files = ProjectFiles::new(PathBuf::from("/p"));
        files.open.insert(PathBuf::from(P), open_editing("abc"));
        let asking = |files: &mut ProjectFiles, ask| {
            files
                .open
                .get_mut(Path::new(P))
                .unwrap()
                .editing()
                .unwrap()
                .ask = ask;
        };
        let mut actions = Vec::new();
        let mut round = |files: &mut ProjectFiles, time| {
            frame_at(&ctx, time, vec![], |ui| {
                show_questions(ui.ctx(), files, &mut actions);
            });
        };
        asking(&mut files, Some(Ask::SaveChanges(After::Done)));
        round(&mut files, 1.0);
        round(&mut files, 1.1);
        assert!(
            ctx.memory(|m| m.focused().is_some()),
            "Cancel has the keyboard"
        );
        // The question went away without an answer here (the file was saved by Save all).
        asking(&mut files, None);
        round(&mut files, 1.2);
        round(&mut files, 1.3);
        assert!(ctx.memory(|m| m.focused().is_none()));
        asking(&mut files, Some(Ask::SaveChanges(After::Close)));
        round(&mut files, 1.4);
        round(&mut files, 1.5);
        assert!(
            ctx.memory(|m| m.focused().is_some()),
            "Cancel has the keyboard again"
        );
    }

    #[test]
    fn a_click_on_save_or_the_bar_keeps_the_keyboard_in_the_editor() {
        let (ctx, font) = ready_ctx();
        let mut file = open_editing("abc");
        tab_frame(&ctx, &font, &mut file, 1.0, vec![]);
        tab_frame(&ctx, &font, &mut file, 1.1, vec![Event::Text("x".into())]);
        let (shapes, _) = tab_frame(&ctx, &font, &mut file, 1.2, vec![]);
        let focused = || ctx.memory(|m| m.has_focus(edit_id(Path::new(P))));
        assert!(focused());
        let mut time = 2.0;
        for target in ["Save", "Editing · unsaved changes"] {
            let at = text_center(&shapes, target).unwrap();
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            for events in [
                vec![Event::PointerMoved(at)],
                vec![button(true)],
                vec![button(false)],
            ] {
                tab_frame(&ctx, &font, &mut file, time, events);
                time += 0.1;
                assert!(focused(), "{target}");
            }
            tab_frame(&ctx, &font, &mut file, time, vec![]);
            assert!(focused(), "{target}, a frame later");
        }
    }

    #[test]
    fn a_finished_editor_leaves_nothing_behind() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("one\ntwo");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![Event::Text("x".into())]);
        let id = edit_id(Path::new(P));
        let galley = |ctx: &egui::Context| {
            ctx.data(|d| d.get_temp::<Arc<(LaidFrom, Arc<Galley>)>>(id.with("galley")))
                .is_some()
        };
        assert!(galley(&ctx) && TextEditState::load(&ctx, id).is_some());
        forget(&ctx, Path::new(P));
        assert!(!galley(&ctx), "the laid-out text");
        assert!(
            TextEditState::load(&ctx, id).is_none(),
            "the cursor and undo steps"
        );
    }

    fn on_disk(text: &str) -> ForEdit {
        ForEdit {
            raw: decode(text.as_bytes()).unwrap(),
            bytes: text.as_bytes().to_vec(),
            read_only: false,
        }
    }

    #[test]
    fn a_quiet_reload_keeps_the_place_and_the_keyboard() {
        let (ctx, font) = ready_ctx();
        let id = edit_id(Path::new(P));
        let mut ed = editing("a\nb\nc\nd");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![]);
        put_cursor(&ctx, 4);
        frame(&ctx, &font, &mut ed, 1.2, vec![]);
        assert_eq!(ed.cursor_line, 3);
        // The keyboard is with Claude's terminal when Claude rewrites the file.
        ctx.memory_mut(|m| m.surrender_focus(id));
        frame(&ctx, &font, &mut ed, 1.3, vec![]);
        assert_eq!(
            ed.disk_read(Ok(on_disk("A\nB\nC\nD"))),
            DiskOutcome::Reloaded
        );
        frame(&ctx, &font, &mut ed, 1.4, vec![]);
        frame(&ctx, &font, &mut ed, 1.5, vec![]);
        assert!(
            !ctx.memory(|m| m.has_focus(id)),
            "the keyboard stays where it was"
        );
        assert_eq!(selection(&ctx), Some((4, 4)), "the cursor stays on line 3");
    }

    #[test]
    fn undo_stops_at_a_quiet_reload() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("abc");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![]);
        assert_eq!(ed.disk_read(Ok(on_disk("abc2"))), DiskOutcome::Reloaded);
        frame(&ctx, &font, &mut ed, 3.0, vec![]);
        frame(
            &ctx,
            &font,
            &mut ed,
            3.1,
            vec![key(Key::Z, Modifiers::COMMAND)],
        );
        assert_eq!(ed.text, "abc2", "Ctrl+Z doesn't take back Claude's change");
    }

    #[test]
    fn typing_with_no_place_picked_starts_at_the_top() {
        let (ctx, font) = ready_ctx();
        let mut ed = editing("abc\ndef");
        frame(&ctx, &font, &mut ed, 1.0, vec![]);
        frame(&ctx, &font, &mut ed, 1.1, vec![]);
        frame(&ctx, &font, &mut ed, 1.2, vec![Event::Text("x".into())]);
        assert_eq!(ed.text, "xabc\ndef");
    }

    #[test]
    fn the_overwrite_question_says_when_the_file_was_deleted() {
        let changed = overwrite_question("a.rs", false, true);
        assert_eq!(changed.title, "a.rs changed on disk");
        assert_eq!(changed.risky, "Overwrite");
        let gone = overwrite_question("a.rs", true, true);
        assert_eq!(gone.title, "a.rs was deleted");
        assert_eq!(
            gone.text,
            "Claude or another program deleted this file after you started editing."
        );
        assert_eq!(gone.risky, "Save");
        assert_eq!(
            gone.warnings,
            vec!["Saving creates it again with your text.".to_owned()]
        );
    }
}
