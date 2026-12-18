//! The terminal widget: draws the grid and handles keyboard, mouse, selection and clipboard.

use std::time::{Duration, Instant};

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use egui::text::LayoutJob;
use egui::{
    Color32, CursorIcon, Event, EventFilter, FontId, Id, ImeEvent, Key, Modifiers, MouseWheelUnit,
    Painter, PointerButton, Pos2, Rect, Response, Sense, Stroke, TextFormat, Ui, ViewportCommand,
    pos2, vec2,
};

use crate::boxdraw;
use crate::colors::{dim, dim_color};
use crate::fonts::TermFont;
use crate::input::{self, MouseAction, MouseButton};
use crate::links::{FileLinks, Found, LinkTarget, link_at, osc8_target};
use crate::reword::{Rewording, Slot};
use crate::rows;
use crate::terminal::Terminal;

/// Two clicks closer than this count as a double click.
const MULTI_CLICK: Duration = Duration::from_millis(400);
/// Wheel "line" events (one per notch) scroll this many terminal lines.
const LINES_PER_NOTCH: f32 = 3.0;

/// Per-terminal UI state that lives across frames.
#[derive(Default)]
pub(crate) struct ViewState {
    /// Focus state last frame, to send focus in/out reports when it changes.
    focused: bool,
    /// Dragging out a selection.
    selecting: bool,
    /// Button held down while the program has mouse reporting on.
    reporting_button: Option<MouseButton>,
    last_report_cell: Option<(usize, usize)>,
    last_click: Option<(Instant, usize, usize)>,
    click_count: u8,
    /// Fractional wheel lines carried to the next event.
    scroll_rest: f32,
    /// A paste was requested from the context menu; accept it even without focus.
    paste_requested: bool,
    /// Reused snapshot of the visible cells.
    cells: Vec<SnapCell>,
    /// The link under the pointer while Ctrl (Cmd on macOS) is held. Found again each frame.
    hover_link: Option<HoverLink>,
    /// The link Ctrl+clicked, waiting for the app (`Terminal::take_link_click`).
    pub(crate) link_click: Option<LinkTarget>,
    /// The link a Ctrl+press landed on. It opens if the button comes up on it; the
    /// release goes nowhere else either way.
    link_press: Option<HoverLink>,
}

#[derive(Clone)]
struct HoverLink {
    /// (row in the view, first column, end column) per row the link is on.
    cells: Vec<(i32, usize, usize)>,
    target: LinkTarget,
}

impl HoverLink {
    fn covers(&self, row: usize, col: usize) -> bool {
        self.cells
            .iter()
            .any(|&(r, c0, c1)| r == row as i32 && (c0..c1).contains(&col))
    }
}

#[derive(Clone, Default)]
struct SnapCell {
    c: char,
    /// Zero-width characters (combining marks) drawn with this cell.
    extra: Option<String>,
    fg: Color32,
    bg: Color32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    /// First half of a double-width character.
    wide: bool,
    /// Second half of a double-width character (draw nothing).
    spacer: bool,
}

/// The terminal widget. Fills all the space it's given.
///
/// ```ignore
/// TerminalView::new(&mut terminal, &font).show(ui);
/// ```
pub struct TerminalView<'a> {
    terminal: &'a mut Terminal,
    font: &'a TermFont,
    files: Option<FileLinks<'a>>,
    words: Option<&'a Rewording>,
}

impl<'a> TerminalView<'a> {
    pub fn new(terminal: &'a mut Terminal, font: &'a TermFont) -> Self {
        Self {
            terminal,
            font,
            files: None,
            words: None,
        }
    }

    /// Show some of the program's phrases in other words. Only what is drawn changes:
    /// copying, links and [`Terminal::screen_text`] still see what the program printed.
    pub fn reword(mut self, words: &'a Rewording) -> Self {
        self.words = Some(words);
        self
    }

    /// Let Ctrl+click open paths to the project's files too, not only web links.
    pub fn file_links(mut self, links: FileLinks<'a>) -> Self {
        self.files = Some(links);
        self
    }

    /// The egui id of a terminal's widget, e.g. to give it keyboard focus:
    /// `ctx.memory_mut(|m| m.request_focus(TerminalView::id(&terminal)))`.
    pub fn id(terminal: &Terminal) -> Id {
        Id::unique(("blaze-term", terminal.id()))
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let TerminalView {
            terminal,
            font,
            files,
            words,
        } = self;
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let snap = |v: f32| (v * ppp).round() / ppp;

        // Cell size from the regular font. Width stays exact so runs of text line up with
        // the grid; height is snapped to whole pixels so rows don't drift.
        let font_id = font.font_id(false, false);
        let (glyph_w, row_h) =
            ctx.fonts_mut(|f| (f.glyph_width(&font_id, 'M'), f.row_height(&font_id)));
        let cell_w = glyph_w.max(1.0);
        let cell_h = ((row_h * ppp).ceil() / ppp).max(1.0);

        let rect = ui.available_rect_before_wrap();
        let id = Self::id(terminal);
        ui.allocate_rect(rect, Sense::hover());
        let response = ui.interact(rect, id, Sense::click_and_drag() | Sense::FOCUSABLE);
        let origin = pos2(snap(rect.left()), snap(rect.top()));

        let cols = ((rect.width() / cell_w).floor() as usize).max(2);
        let rows = ((rect.height() / cell_h).floor() as usize).max(1);
        terminal.resize(cols, rows, cell_w * ppp, cell_h * ppp);

        let grid = Grid {
            origin,
            cell_w,
            cell_h,
            cols,
            rows,
            snap: &snap,
        };

        // ---- Focus ----
        if response.clicked() || response.drag_started() || response.secondary_clicked() {
            response.request_focus();
        }
        let has_focus = response.has_focus();
        if has_focus {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        }
        let window_focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let focused = has_focus && window_focused;
        let mode = terminal.mode();
        if focused != terminal.view.focused {
            terminal.view.focused = focused;
            if mode.contains(TermMode::FOCUS_IN_OUT) {
                terminal.write(input::focus_report(focused));
            }
        }

        // ---- Input ----
        terminal.view.hover_link = hover_link(ui, terminal, &response, &grid, files.as_ref());
        handle_keyboard(ui, terminal, focused, mode);
        handle_mouse(ui, terminal, &response, &grid, mode);

        // Copy requested by the program (OSC 52).
        if let Some(text) = terminal.take_clipboard() {
            ctx.copy_text(text);
        }

        // ---- Draw ----
        let painter = ui.painter_at(rect);
        draw(&painter, terminal, font, &grid, focused, ppp, row_h, words);
        draw_link_underline(&painter, terminal, &grid);

        // ---- Context menu (only when the program isn't using the mouse) ----
        if !mode.intersects(TermMode::MOUSE_MODE) {
            let has_selection = terminal.term.lock().selection.is_some();
            response.context_menu(|ui| {
                if ui
                    .add_enabled(has_selection, egui::Button::new("Copy"))
                    .clicked()
                {
                    copy_selection(ui.ctx(), terminal);
                    ui.close();
                }
                if ui.button("Paste").clicked() {
                    terminal.view.paste_requested = true;
                    ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    ui.close();
                }
                if ui.button("Select all").clicked() {
                    let mut term = terminal.term.lock();
                    let top = Point::new(term.topmost_line(), Column(0));
                    let bottom = Point::new(term.bottommost_line(), term.last_column());
                    let mut sel = Selection::new(SelectionType::Simple, top, Side::Left);
                    sel.update(bottom, Side::Right);
                    term.selection = Some(sel);
                    ui.close();
                }
            });
        }
        if terminal.view.hover_link.is_some() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        } else if !mode.intersects(TermMode::MOUSE_MODE) && response.hovered() {
            ctx.set_cursor_icon(CursorIcon::Text);
        }
        response
    }
}

/// The link under the pointer, while Ctrl (Cmd on macOS) is held: a link the program marked
/// (OSC 8) first, else a web address or project path in the text.
fn hover_link(
    ui: &Ui,
    terminal: &Terminal,
    response: &Response,
    grid: &Grid<'_>,
    files: Option<&FileLinks<'_>>,
) -> Option<HoverLink> {
    let (command, pos) = ui.input(|i| (i.modifiers.command, i.pointer.latest_pos()));
    let pos = pos?;
    if !command || !response.rect.contains(pos) || !response.contains_pointer() {
        return None;
    }
    let (col, row, _) = grid.cell_at(pos);
    let term = terminal.term.lock();
    let line = rows::line_through(&term, row);
    let at = line.char_at(row as i32, col)?;
    let marked = rows::hyperlink_span(&term, &line, at).and_then(|(uri, start, end)| {
        let target = osc8_target(&uri, files)?;
        Some(Found { start, end, target })
    });
    let found = marked.or_else(|| link_at(&line.text, at, files))?;
    Some(HoverLink {
        cells: rows::link_cells(&line, &found),
        target: found.target,
    })
}

/// Underline the link under the pointer, in its text color.
fn draw_link_underline(painter: &Painter, terminal: &Terminal, grid: &Grid<'_>) {
    let Some(link) = &terminal.view.hover_link else {
        return;
    };
    for &(row, c0, c1) in &link.cells {
        if row < 0 || row as usize >= grid.rows || c0 >= c1 {
            continue;
        }
        let row = row as usize;
        let color = terminal
            .view
            .cells
            .get(row * grid.cols + c0)
            .map_or(Color32::GRAY, |cell| cell.fg);
        let rect = grid.cell_rect(row, c0, c1 - c0);
        painter.hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
    }
}

struct Grid<'a> {
    origin: Pos2,
    cell_w: f32,
    cell_h: f32,
    cols: usize,
    rows: usize,
    snap: &'a dyn Fn(f32) -> f32,
}

impl Grid<'_> {
    /// Rect of `span` cells starting at (row, col), with edges on whole pixels so
    /// neighbouring cells share edges exactly.
    fn cell_rect(&self, row: usize, col: usize, span: usize) -> Rect {
        let x0 = (self.snap)(self.origin.x + col as f32 * self.cell_w);
        let x1 = (self.snap)(self.origin.x + (col + span) as f32 * self.cell_w);
        let y0 = self.origin.y + row as f32 * self.cell_h;
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y0 + self.cell_h))
    }

    /// Cell under `pos` (clamped to the grid) and which half of it.
    fn cell_at(&self, pos: Pos2) -> (usize, usize, Side) {
        let x = (pos.x - self.origin.x) / self.cell_w;
        let y = (pos.y - self.origin.y) / self.cell_h;
        let col = (x.max(0.0) as usize).min(self.cols - 1);
        let row = (y.max(0.0) as usize).min(self.rows - 1);
        let side = if x - x.floor() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (col, row, side)
    }
}

fn copy_selection(ctx: &egui::Context, terminal: &Terminal) {
    let text = terminal.term.lock().selection_to_string();
    if let Some(text) = text.filter(|t| !t.is_empty()) {
        ctx.copy_text(text);
    }
}

/// After the user types: jump to the bottom and drop the selection, like other terminals.
fn after_user_input(terminal: &Terminal) {
    let mut term = terminal.term.lock();
    term.selection = None;
    if term.grid().display_offset() != 0 {
        term.scroll_display(Scroll::Bottom);
    }
}

fn handle_keyboard(ui: &Ui, terminal: &mut Terminal, focused: bool, mode: TermMode) {
    let events = ui.input(|i| i.events.clone());
    let current_mods = ui.input(|i| i.modifiers);
    let is_mac = cfg!(target_os = "macos");
    let alt_is_meta = !is_mac;
    let mut typed = false;

    for event in &events {
        // A paste from the context menu arrives while the menu still has focus.
        if let Event::Paste(text) = event {
            if focused || std::mem::take(&mut terminal.view.paste_requested) {
                terminal.write(input::paste_bytes(
                    text,
                    mode.contains(TermMode::BRACKETED_PASTE),
                ));
                typed = true;
            }
            continue;
        }
        if !focused {
            continue;
        }
        match event {
            Event::Text(text) => {
                // With Alt as Meta, the key event already sent ESC + key.
                if alt_is_meta && current_mods.alt && !current_mods.ctrl {
                    continue;
                }
                terminal.write(text.clone().into_bytes());
                typed = true;
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if handle_local_shortcut(ui, terminal, *key, *modifiers, mode, is_mac) {
                    continue;
                }
                if let Some(bytes) = input::key_to_bytes(*key, *modifiers, mode, alt_is_meta) {
                    terminal.write(bytes);
                    typed = true;
                }
            }
            // egui turns Ctrl+C / Cmd+C into Copy, Ctrl+X / Cmd+X into Cut.
            Event::Copy => {
                if is_mac {
                    copy_selection(ui.ctx(), terminal);
                } else {
                    terminal.write(&b"\x03"[..]);
                    typed = true;
                }
            }
            Event::Cut => {
                if is_mac {
                    copy_selection(ui.ctx(), terminal);
                } else if current_mods.shift && !current_mods.ctrl {
                    // Windows maps Shift+Delete to Cut; send Shift+Delete instead.
                    terminal.write(&b"\x1b[3;2~"[..]);
                    typed = true;
                } else {
                    terminal.write(&b"\x18"[..]);
                    typed = true;
                }
            }
            Event::Ime(ImeEvent::Commit(text)) => {
                terminal.write(text.clone().into_bytes());
                typed = true;
            }
            _ => {}
        }
    }
    if typed {
        after_user_input(terminal);
    }
}

/// Shortcuts the terminal handles itself instead of sending to the program.
fn handle_local_shortcut(
    ui: &Ui,
    terminal: &Terminal,
    key: Key,
    mods: Modifiers,
    mode: TermMode,
    is_mac: bool,
) -> bool {
    let ctrl_shift = mods.ctrl && mods.shift && !mods.alt && !is_mac;
    match key {
        Key::C if ctrl_shift => {
            copy_selection(ui.ctx(), terminal);
            true
        }
        Key::V if ctrl_shift => {
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
            true
        }
        Key::PageUp | Key::PageDown
            if mods.shift && !mods.ctrl && !mods.alt && !mode.contains(TermMode::ALT_SCREEN) =>
        {
            terminal.scroll(if key == Key::PageUp {
                Scroll::PageUp
            } else {
                Scroll::PageDown
            });
            true
        }
        _ => false,
    }
}

fn handle_mouse(
    ui: &Ui,
    terminal: &mut Terminal,
    response: &Response,
    grid: &Grid<'_>,
    mode: TermMode,
) {
    let (events, mods, pointer) =
        ui.input(|i| (i.events.clone(), i.modifiers, i.pointer.latest_pos()));
    // Shift bypasses mouse reporting so you can still select text.
    let reporting = mode.intersects(TermMode::MOUSE_MODE) && !mods.shift;
    let hovered = response.hovered();

    for event in &events {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                let inside = response.rect.contains(*pos);
                let (col, row, side) = grid.cell_at(*pos);
                let button = match button {
                    PointerButton::Primary => MouseButton::Left,
                    PointerButton::Middle => MouseButton::Middle,
                    PointerButton::Secondary => MouseButton::Right,
                    _ => continue,
                };

                // Ctrl+click on a link: the app opens it when the button comes up still on
                // the link. The press and its release start no selection and never reach
                // the program.
                if button == MouseButton::Left {
                    if *pressed {
                        // A press whose release never came (another window took the
                        // mouse) must not hold on to this one's release.
                        terminal.view.link_press = None;
                        let on_link = terminal
                            .view
                            .hover_link
                            .as_ref()
                            .filter(|link| modifiers.command && link.covers(row, col));
                        if inside && let Some(link) = on_link {
                            terminal.view.link_press = Some(link.clone());
                            continue;
                        }
                    } else if let Some(link) = terminal.view.link_press.take() {
                        if inside && link.covers(row, col) {
                            terminal.view.link_click = Some(link.target);
                        }
                        continue;
                    }
                }

                if reporting {
                    if *pressed && inside {
                        terminal.view.reporting_button = Some(button);
                        terminal.view.last_report_cell = Some((col, row));
                        report(
                            terminal,
                            button,
                            MouseAction::Press,
                            col,
                            row,
                            *modifiers,
                            mode,
                        );
                    } else if !*pressed && terminal.view.reporting_button == Some(button) {
                        terminal.view.reporting_button = None;
                        report(
                            terminal,
                            button,
                            MouseAction::Release,
                            col,
                            row,
                            *modifiers,
                            mode,
                        );
                    }
                    continue;
                }

                if button != MouseButton::Left {
                    continue;
                }
                if *pressed && inside {
                    start_selection(terminal, col, row, side);
                } else if !*pressed && terminal.view.selecting {
                    terminal.view.selecting = false;
                    let mut term = terminal.term.lock();
                    if term.selection.as_ref().is_some_and(|s| s.is_empty()) {
                        term.selection = None;
                    }
                }
            }
            Event::MiddleClickPaste { pos, text } if response.rect.contains(*pos) && !reporting => {
                terminal.write(input::paste_bytes(
                    text,
                    mode.contains(TermMode::BRACKETED_PASTE),
                ));
                after_user_input(terminal);
            }
            Event::MouseWheel { unit, delta, .. } if hovered => {
                let lines = match unit {
                    MouseWheelUnit::Point => delta.y / grid.cell_h,
                    MouseWheelUnit::Line => delta.y * LINES_PER_NOTCH,
                    MouseWheelUnit::Page => delta.y * grid.rows as f32,
                };
                let total = lines + terminal.view.scroll_rest;
                let whole = total.trunc();
                terminal.view.scroll_rest = total - whole;
                let n = whole as i32;
                if n != 0 {
                    scroll_wheel(terminal, n, pointer, grid, mods, mode, reporting);
                }
            }
            _ => {}
        }
    }

    // Drag: extend the selection, or report motion to the program.
    if let Some(pos) = pointer {
        let (col, row, side) = grid.cell_at(pos);
        if reporting {
            if let Some(button) = terminal.view.reporting_button {
                let wants_drag = mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION);
                if wants_drag && terminal.view.last_report_cell != Some((col, row)) {
                    terminal.view.last_report_cell = Some((col, row));
                    report(terminal, button, MouseAction::Drag, col, row, mods, mode);
                }
            }
        } else if terminal.view.selecting && ui.input(|i| i.pointer.primary_down()) {
            // Scroll when dragging past the top or bottom edge.
            let rect = response.rect;
            if pos.y < rect.top() {
                terminal.term.lock().scroll_display(Scroll::Delta(1));
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            } else if pos.y > rect.bottom() {
                terminal.term.lock().scroll_display(Scroll::Delta(-1));
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            }
            let mut term = terminal.term.lock();
            let point =
                viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col)));
            if let Some(sel) = term.selection.as_mut() {
                sel.update(point, side);
            }
        }
    }
}

fn report(
    terminal: &Terminal,
    button: MouseButton,
    action: MouseAction,
    col: usize,
    row: usize,
    mods: Modifiers,
    mode: TermMode,
) {
    if let Some(bytes) = input::mouse_report(button, action, col, row, mods, mode) {
        terminal.write(bytes);
    }
}

fn start_selection(terminal: &mut Terminal, col: usize, row: usize, side: Side) {
    let now = Instant::now();
    let view = &mut terminal.view;
    let same_spot = view
        .last_click
        .is_some_and(|(t, c, r)| now.duration_since(t) < MULTI_CLICK && c == col && r == row);
    view.click_count = if same_spot {
        view.click_count % 3 + 1
    } else {
        1
    };
    view.last_click = Some((now, col, row));
    view.selecting = true;

    let ty = match view.click_count {
        2 => SelectionType::Semantic,
        3 => SelectionType::Lines,
        _ => SelectionType::Simple,
    };
    let mut term = terminal.term.lock();
    let point = viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col)));
    term.selection = Some(Selection::new(ty, point, side));
}

fn scroll_wheel(
    terminal: &Terminal,
    lines: i32,
    pointer: Option<Pos2>,
    grid: &Grid<'_>,
    mods: Modifiers,
    mode: TermMode,
    reporting: bool,
) {
    let count = lines.unsigned_abs().min(20);
    let up = lines > 0;
    if reporting {
        let (col, row, _) = grid.cell_at(pointer.unwrap_or(grid.origin));
        let button = if up {
            MouseButton::WheelUp
        } else {
            MouseButton::WheelDown
        };
        for _ in 0..count {
            report(terminal, button, MouseAction::Press, col, row, mods, mode);
        }
    } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        // Full-screen programs without mouse support (less, man): send arrow keys.
        let key: &[u8] = match (up, mode.contains(TermMode::APP_CURSOR)) {
            (true, true) => b"\x1bOA",
            (true, false) => b"\x1b[A",
            (false, true) => b"\x1bOB",
            (false, false) => b"\x1b[B",
        };
        let mut bytes = Vec::with_capacity(key.len() * count as usize);
        for _ in 0..count {
            bytes.extend_from_slice(key);
        }
        terminal.write(bytes);
    } else {
        terminal.scroll(Scroll::Delta(lines));
    }
}

/// Swap the phrases of `words` on the rows it doesn't leave alone.
fn reword_rows(cells: &mut [SnapCell], cols: usize, words: &Rewording) {
    if cols == 0 {
        return;
    }
    // One character per cell: an empty cell reads as a space, and the second half of a
    // wide character as something that is neither a space nor a letter.
    let seen = |cell: &SnapCell| match cell.c {
        _ if cell.spacer => '\u{1}',
        '\0' => ' ',
        c => c,
    };
    let heads = cells.chunks(cols).map(|line| {
        let second = line.get(1).map_or(' ', seen);
        let blank = line.iter().all(|cell| seen(cell) == ' ');
        (seen(&line[0]), second, blank)
    });
    let alone = words.left_alone(heads);
    let mut text = Vec::with_capacity(cols);
    for (line, alone) in cells.chunks_mut(cols).zip(alone) {
        if alone {
            continue;
        }
        text.clear();
        text.extend(line.iter().map(seen));
        let Some(slots) = words.row(&text) else {
            continue;
        };
        let old = line.to_vec();
        for (cell, slot) in line.iter_mut().zip(slots) {
            *cell = match slot {
                Slot::Keep(col) => old[col].clone(),
                Slot::Put(c, col) => SnapCell {
                    c,
                    extra: None,
                    wide: false,
                    spacer: false,
                    ..old[col].clone()
                },
            };
        }
    }
}

/// Copy the visible cells out of the terminal (short lock), then draw them.
#[allow(clippy::too_many_arguments)]
fn draw(
    painter: &Painter,
    terminal: &mut Terminal,
    font: &TermFont,
    grid: &Grid<'_>,
    focused: bool,
    ppp: f32,
    row_h: f32,
    words: Option<&Rewording>,
) {
    let (cols, rows) = (grid.cols, grid.rows);
    let palette = terminal.palette().clone();
    let mut cells = std::mem::take(&mut terminal.view.cells);
    cells.clear();
    cells.resize(
        cols * rows,
        SnapCell {
            c: ' ',
            ..Default::default()
        },
    );

    let (term_bg, cursor, cursor_color);
    {
        let term = terminal.term.lock();
        let content = term.renderable_content();
        let colors = content.colors;
        term_bg = palette.resolve(Color::Named(NamedColor::Background), colors);
        cursor_color = palette.resolve(Color::Named(NamedColor::Cursor), colors);
        let offset = content.display_offset;
        cursor = point_to_viewport(offset, content.cursor.point)
            .map(|p| (p.line, p.column.0, content.cursor.shape));
        let selection = content.selection;

        for indexed in content.display_iter {
            let row = indexed.point.line.0 + offset as i32;
            let col = indexed.point.column.0;
            if row < 0 || row as usize >= rows || col >= cols {
                continue;
            }
            let cell = indexed.cell;
            let flags = cell.flags;

            let mut fg = if flags.contains(Flags::DIM) {
                match dim_color(cell.fg) {
                    Some(c) => palette.resolve(c, colors),
                    None => dim(palette.resolve(cell.fg, colors)),
                }
            } else {
                palette.resolve(cell.fg, colors)
            };
            let mut bg = palette.resolve(cell.bg, colors);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            if selection.is_some_and(|s| s.contains(indexed.point)) {
                bg = palette.selection;
            }

            cells[row as usize * cols + col] = SnapCell {
                c: cell.c,
                extra: cell.zerowidth().map(|z| z.iter().collect()),
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strike: flags.contains(Flags::STRIKEOUT),
                wide: flags.contains(Flags::WIDE_CHAR),
                spacer: flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
            };
        }
    }

    if let Some(words) = words {
        reword_rows(&mut cells, cols, words);
    }

    // A focused block cursor is drawn as inverted cell colors.
    let mut outline_cursor = None;
    if let Some((row, col, shape)) = cursor
        && row < rows
        && col < cols
        && shape != CursorShape::Hidden
    {
        if focused && shape == CursorShape::Block {
            let cell = &mut cells[row * cols + col];
            cell.fg = cell.bg;
            cell.bg = cursor_color;
        } else {
            let wide = cells[row * cols + col].wide;
            let shape = if focused {
                shape
            } else {
                CursorShape::HollowBlock
            };
            outline_cursor = Some((row, col, shape, wide));
        }
    }

    painter.rect_filled(painter.clip_rect(), 0.0, term_bg);

    // Text is vertically centered in the (pixel-snapped) row.
    let text_dy = ((grid.cell_h - row_h) / 2.0).max(0.0);

    for row in 0..rows {
        let line = &cells[row * cols..(row + 1) * cols];

        // Backgrounds: one rect per run of the same non-default color.
        let mut col = 0;
        while col < cols {
            let bg = line[col].bg;
            let start = col;
            while col < cols && line[col].bg == bg {
                col += 1;
            }
            if bg != term_bg {
                painter.rect_filled(grid.cell_rect(row, start, col - start), 0.0, bg);
            }
        }

        // Text: plain ASCII is merged into runs of the same style; everything else
        // (symbols, wide chars, box drawing) is placed cell by cell so it stays on the grid.
        let mut run = TextRun::default();
        for (col, cell) in line.iter().enumerate() {
            if cell.spacer {
                run.flush(painter, font, grid, row, text_dy);
                continue;
            }
            let c = cell.c;
            let simple = (' '..='~').contains(&c) && cell.extra.is_none() && !cell.wide;
            if simple {
                if !run.try_push(col, c, cell) {
                    run.flush(painter, font, grid, row, text_dy);
                    run.try_push(col, c, cell);
                }
                continue;
            }
            run.flush(painter, font, grid, row, text_dy);
            if c == '\0' {
                continue;
            }
            let span = if cell.wide { 2 } else { 1 };
            let rect = grid.cell_rect(row, col, span);
            if boxdraw::handles(c) && boxdraw::draw(painter, rect, c, cell.fg, ppp) {
                continue;
            }
            let mut text = c.to_string();
            if let Some(extra) = &cell.extra {
                text.push_str(extra);
            }
            let galley = painter.layout_job(job(text, font.font_id(cell.bold, cell.italic), cell));
            let x = rect.left() + (rect.width() - galley.size().x) / 2.0;
            painter.galley(pos2(x, rect.top() + text_dy), galley, cell.fg);
        }
        run.flush(painter, font, grid, row, text_dy);
    }

    if let Some((row, col, shape, wide)) = outline_cursor {
        let rect = grid.cell_rect(row, col, if wide { 2 } else { 1 });
        let px = 1.0 / ppp;
        let thick = (2.0 * px).max(1.0);
        match shape {
            CursorShape::Beam => {
                painter.rect_filled(
                    Rect::from_min_size(rect.min, vec2(thick, rect.height())),
                    0.0,
                    cursor_color,
                );
            }
            CursorShape::Underline => {
                let r = Rect::from_min_max(pos2(rect.left(), rect.bottom() - thick), rect.max);
                painter.rect_filled(r, 0.0, cursor_color);
            }
            _ => {
                painter.rect_stroke(
                    rect.shrink(px / 2.0),
                    0.0,
                    Stroke::new(px.max(1.0), cursor_color),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    terminal.view.cells = cells;
}

fn job(text: String, font_id: FontId, cell: &SnapCell) -> LayoutJob {
    let line = |on: bool| {
        if on {
            Stroke::new(1.0, cell.fg)
        } else {
            Stroke::NONE
        }
    };
    LayoutJob::single_section(
        text,
        TextFormat {
            font_id,
            color: cell.fg,
            underline: line(cell.underline),
            strikethrough: line(cell.strike),
            ..Default::default()
        },
    )
}

/// A run of same-style ASCII text in one row.
#[derive(Default)]
struct TextRun {
    text: String,
    start: usize,
    style: Option<SnapCell>,
}

impl TextRun {
    fn same_style(a: &SnapCell, b: &SnapCell) -> bool {
        a.fg == b.fg
            && a.bold == b.bold
            && a.italic == b.italic
            && a.underline == b.underline
            && a.strike == b.strike
    }

    /// Add a character. Returns false if it doesn't match this run's style; the caller
    /// then flushes the run and tries again.
    fn try_push(&mut self, col: usize, c: char, cell: &SnapCell) -> bool {
        let plain_space = c == ' ' && !(cell.underline || cell.strike);
        match &self.style {
            None => {
                // Nothing to draw for a plain space; don't start a run on one.
                if !plain_space {
                    self.start = col;
                    self.style = Some(cell.clone());
                    self.text.push(c);
                }
                true
            }
            Some(style) => {
                // Plain spaces fit in any undecorated run (their color doesn't show).
                let fits = (plain_space && !style.underline && !style.strike)
                    || Self::same_style(style, cell);
                if fits {
                    self.text.push(c);
                }
                fits
            }
        }
    }

    fn flush(&mut self, painter: &Painter, font: &TermFont, grid: &Grid<'_>, row: usize, dy: f32) {
        if let Some(style) = self.style.take() {
            let text = std::mem::take(&mut self.text);
            let trimmed = if style.underline || style.strike {
                text.as_str()
            } else {
                text.trim_end()
            };
            if !trimmed.is_empty() {
                let font_id = font.font_id(style.bold, style.italic);
                let galley = painter.layout_job(job(trimmed.to_owned(), font_id, &style));
                let x = grid.origin.x + self.start as f32 * grid.cell_w;
                let y = grid.origin.y + row as f32 * grid.cell_h + dy;
                painter.galley(pos2(x, y), galley, style.fg);
            }
        }
        self.text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::LinkTarget;
    use crate::reword::Reword;
    use crate::terminal::TerminalOptions;
    use alacritty_terminal::vte::ansi::Processor;
    use egui::{RawInput, Vec2};

    #[test]
    fn reworded_cells_take_the_style_of_the_phrase_and_wide_characters_stay_whole() {
        let words = Rewording {
            rules: vec![Reword::new("Tool", "Big kit")],
            keep: vec!['>'],
        };
        let row = |text: &str| -> Vec<SnapCell> {
            text.chars()
                .map(|c| SnapCell {
                    c,
                    ..Default::default()
                })
                .collect()
        };
        // Two rows of 14 cells: a label with a wide character, then a message.
        let mut cells = row("* 界  Tool x   ");
        cells[2].wide = true;
        cells[3].spacer = true;
        for cell in &mut cells[5..9] {
            cell.fg = Color32::RED;
            cell.bold = true;
        }
        cells.extend(row("> Tool x      "));
        reword_rows(&mut cells, 14, &words);

        let text = |cells: &[SnapCell]| cells.iter().map(|c| c.c).collect::<String>();
        assert_eq!(text(&cells[..14]), "* 界  Big kit x");
        assert!(cells[2].wide && cells[3].spacer);
        assert!(cells[5..12].iter().all(|c| c.fg == Color32::RED && c.bold));
        assert!(!cells[4].bold && !cells[12].bold && !cells[13].bold);
        assert_eq!(
            text(&cells[14..]),
            "> Tool x      ",
            "a message is left alone"
        );
    }

    const CTRL: Modifiers = Modifiers {
        alt: false,
        ctrl: true,
        shift: false,
        mac_cmd: false,
        command: true,
    };
    const NONE: Modifiers = Modifiers::NONE;
    const LINK: &str = "https://example.com/abc";

    /// The real widget, run headless: a terminal whose program has already exited, with
    /// `screen` written straight into its grid.
    struct Harness {
        ctx: egui::Context,
        term: Terminal,
        font: TermFont,
        rect: Rect,
        cell: Vec2,
    }

    impl Harness {
        fn new(screen: &str) -> Self {
            let ctx = egui::Context::default();
            let (program, args) = if cfg!(windows) {
                ("cmd.exe", ["/c", "exit"])
            } else {
                ("sh", ["-c", "true"])
            };
            let options = TerminalOptions {
                program: Some(program.into()),
                args: args.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            };
            let term = Terminal::spawn(&ctx, options).expect("spawn");
            let start = Instant::now();
            while term.is_running() && start.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!term.is_running(), "the program didn't exit");
            let mut h = Self {
                ctx,
                term,
                font: TermFont::default(),
                rect: Rect::NOTHING,
                cell: Vec2::ZERO,
            };
            // The first frame sizes the grid.
            h.frame(vec![], NONE);
            let font_id = h.font.font_id(false, false);
            let (w, row_h) = h
                .ctx
                .fonts_mut(|f| (f.glyph_width(&font_id, 'M'), f.row_height(&font_id)));
            h.cell = vec2(w.max(1.0), row_h.ceil().max(1.0));
            let mut parser: Processor = Processor::new();
            let mut term = h.term.term.lock();
            parser.advance(&mut *term, b"\x1bc");
            parser.advance(&mut *term, screen.as_bytes());
            drop(term);
            h
        }

        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) {
            let mut all = vec![Event::ModifiersChanged(modifiers)];
            all.extend(events);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                events: all,
                ..Default::default()
            };
            let (term, font) = (&mut self.term, &self.font);
            let mut rect = self.rect;
            let mut output = self.ctx.run_ui(input, |ui| {
                rect = TerminalView::new(&mut *term, font).show(ui).rect;
            });
            // Nothing is painted here; egui insists texture changes are dealt with.
            output.textures_delta.clear();
            self.rect = rect;
        }

        /// Middle of cell (row, col).
        fn pos(&self, row: usize, col: usize) -> Pos2 {
            self.rect.min
                + vec2(
                    (col as f32 + 0.5) * self.cell.x,
                    (row as f32 + 0.5) * self.cell.y,
                )
        }

        fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.frame(vec![event], modifiers);
        }

        /// Click cell (row, col). `while_down` runs between the press and the release.
        fn click_with(
            &mut self,
            row: usize,
            col: usize,
            modifiers: Modifiers,
            while_down: impl FnOnce(&Terminal),
        ) {
            let pos = self.pos(row, col);
            self.frame(vec![Event::PointerMoved(pos)], modifiers);
            self.button(pos, true, modifiers);
            while_down(&self.term);
            self.button(pos, false, modifiers);
        }

        fn click(&mut self, row: usize, col: usize, modifiers: Modifiers) {
            self.click_with(row, col, modifiers, |_| {});
        }
    }

    #[test]
    fn ctrl_click_on_a_link_hands_it_over_and_selects_nothing() {
        let mut h = Harness::new(&format!("go {LINK}"));
        h.click_with(0, 10, CTRL, |t| {
            assert!(!t.view.selecting, "the press started a selection");
            assert!(t.term.lock().selection.is_none());
        });
        assert_eq!(h.term.take_link_click(), Some(LinkTarget::Web(LINK.into())));
        assert!(h.term.term.lock().selection.is_none());
        assert_eq!(h.term.take_link_click(), None);
    }

    #[test]
    fn plain_click_and_drag_still_selects() {
        let mut h = Harness::new(&format!("go {LINK}"));
        let (from, to) = (h.pos(0, 5), h.pos(0, 10));
        h.frame(vec![Event::PointerMoved(from)], NONE);
        h.button(from, true, NONE);
        h.frame(vec![Event::PointerMoved(to)], NONE);
        h.button(to, false, NONE);
        assert_eq!(h.term.take_link_click(), None);
        let selected = h.term.term.lock().selection_to_string();
        assert!(selected.is_some_and(|s| !s.is_empty()), "nothing selected");
        // A plain click on a link opens nothing either.
        h.click(0, 10, NONE);
        assert_eq!(h.term.take_link_click(), None);
    }

    #[test]
    fn moving_off_the_link_before_letting_go_opens_nothing() {
        let mut h = Harness::new(&format!("go {LINK}"));
        let (on, off) = (h.pos(0, 10), h.pos(0, 0));
        h.frame(vec![Event::PointerMoved(on)], CTRL);
        h.button(on, true, CTRL);
        h.frame(vec![Event::PointerMoved(off)], CTRL);
        h.button(off, false, CTRL);
        assert_eq!(h.term.take_link_click(), None);
    }

    #[test]
    fn a_lost_release_after_a_link_press_swallows_no_later_click() {
        // The browser can take focus while the button is down, so its release may never come.
        let mut h = Harness::new(&format!("\x1b[?1000hgo {LINK}"));
        let on = h.pos(0, 10);
        h.frame(vec![Event::PointerMoved(on)], CTRL);
        h.button(on, true, CTRL);
        // Next, a plain click elsewhere goes to the program, release included.
        h.click(0, 0, NONE);
        assert!(
            h.term.view.reporting_button.is_none(),
            "the program never got the release"
        );
    }

    #[test]
    fn ctrl_click_works_when_the_program_uses_the_mouse() {
        let mut h = Harness::new(&format!("\x1b[?1000hgo {LINK}"));
        assert!(h.term.mode().intersects(TermMode::MOUSE_MODE));
        h.click_with(0, 10, CTRL, |t| {
            assert!(
                t.view.reporting_button.is_none(),
                "the press reached the program"
            );
        });
        assert_eq!(h.term.take_link_click(), Some(LinkTarget::Web(LINK.into())));
    }
}
