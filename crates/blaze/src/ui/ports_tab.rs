//! The Dev servers tab: every program listening on a port, grouped by project, with Open
//! and Stop. It draws from `PortsPanel` and pushes `PortsAction`s; the app runs them.

use egui::{
    Align2, Color32, CursorIcon, Frame, Id, Label, Margin, Rect, Response, RichText, ScrollArea,
    Sense, Shape, Stroke, Ui, pos2, vec2,
};

use crate::memory::format_memory;
use crate::ports::model::{Group, GroupKind, Row, running_for};
use crate::ports::state::{PortsAction, PortsPanel};
use crate::theme::*;
use crate::ui::widgets::{close_button, divider, dot, note, one_line, row_background};

const ROW_HEIGHT: f32 = 26.0;
const HEAD_HEIGHT: f32 = 30.0;
/// Space on the left and right.
const PAD: f32 = 14.0;
/// Where a row's text starts: past the group's dot or arrow.
const INDENT: f32 = 14.0;
/// Room for a port number (":65535").
const PORT_WIDTH: f32 = 58.0;

/// `groups` are the panel's rows by project; `now_unix` is the time in seconds since the
/// Unix epoch (for "12 min").
pub fn show(
    ui: &mut Ui,
    panel: &PortsPanel,
    groups: &[Group],
    now_unix: u64,
    actions: &mut Vec<PortsAction>,
) {
    if let Some(error) = &panel.stop_error {
        message(ui, error, Some(actions));
    }
    if let Some(error) = &panel.error {
        message(ui, error, None);
    }
    if groups.is_empty() {
        match &panel.rows {
            Some(_) => note(ui, "No programs are listening on a port."),
            None if panel.error.is_none() => note(ui, "Looking for servers…"),
            None => {}
        }
        return;
    }
    ScrollArea::vertical()
        .id_salt("ports_rows")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            for group in groups {
                let open = group_head(ui, group, panel.other_open, actions);
                if !open {
                    continue;
                }
                for row in &group.rows {
                    port_row(ui, panel, row, now_unix, actions);
                }
                ui.add_space(6.0);
            }
        });
}

/// One line in the error colour. With `actions`, it has a button that dismisses it.
fn message(ui: &mut Ui, text: &str, actions: Option<&mut Vec<PortsAction>>) {
    let t = colors(ui);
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
                    let text = RichText::new(text).size(SMALL_SIZE).color(t.error);
                    ui.add(Label::new(text).wrap().selectable(true));
                });
                if let Some(actions) = actions
                    && close_button(ui).on_hover_text("Dismiss").clicked()
                {
                    actions.push(PortsAction::DismissError);
                }
            });
        });
    divider(ui);
}

/// The group's name. "Other" also has its count and opens and closes on a click. Returns
/// whether the group's rows show.
fn group_head(
    ui: &mut Ui,
    group: &Group,
    other_open: bool,
    actions: &mut Vec<PortsAction>,
) -> bool {
    let t = colors(ui);
    let other = group.kind == GroupKind::Other;
    let sense = if other {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD_HEIGHT), sense);
    let painter = ui.painter().clone();
    let mark = pos2(rect.left() + PAD + 3.0, rect.center().y);
    let text_at = pos2(rect.left() + PAD + INDENT, rect.center().y);
    if !other {
        if group.kind == GroupKind::Current {
            dot(&painter, mark, t.accent);
        }
        painter.text(
            text_at,
            Align2::LEFT_CENTER,
            &group.title,
            strong_font(UI_SIZE),
            t.text,
        );
        return true;
    }
    row_background(&painter, rect, false, response.hovered(), t);
    // A small arrow: down when open, right when closed.
    let arrow = if other_open {
        [vec2(-4.0, -2.0), vec2(4.0, -2.0), vec2(0.0, 3.0)]
    } else {
        [vec2(-2.0, -4.0), vec2(-2.0, 4.0), vec2(3.0, 0.0)]
    };
    painter.add(Shape::convex_polygon(
        arrow.iter().map(|&offset| mark + offset).collect(),
        t.text_muted,
        Stroke::NONE,
    ));
    painter.text(
        text_at,
        Align2::LEFT_CENTER,
        format!("{} ({})", group.title, group.rows.len()),
        strong_font(UI_SIZE),
        t.text_secondary,
    );
    let hover = "Programs outside your projects, and ones Blaze can't read";
    if response.on_hover_text(hover).clicked() {
        actions.push(PortsAction::ToggleOther);
    }
    other_open
}

/// One port: `:5173  node vite.js        142 MB  12 min  Open  Stop`.
fn port_row(
    ui: &mut Ui,
    panel: &PortsPanel,
    row: &Row,
    now_unix: u64,
    actions: &mut Vec<PortsAction>,
) {
    let t = colors(ui);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let painter = ui.painter().clone();
    row_background(&painter, rect, false, response.contains_pointer(), t);
    let x = rect.left() + PAD + INDENT;
    let y = rect.center().y;
    painter.text(
        pos2(x, y),
        Align2::LEFT_CENTER,
        format!(":{}", row.port),
        mono_font(MONO_SIZE),
        t.text,
    );

    // From the right edge: Stop, Open, the running time, the memory, the network mark.
    let mut right = rect.right() - PAD + 6.0;
    let stop = if panel.force(row.port, row.pid()) {
        "Force stop"
    } else {
        "Stop"
    };
    if button_at(ui, rect, &mut right, row, stop, t.error).clicked() {
        actions.push(PortsAction::AskStop {
            port: row.port,
            pid: row.pid(),
        });
    }
    let address = format!("http://localhost:{}", row.port);
    let open = button_at(ui, rect, &mut right, row, "Open", t.accent);
    if open.on_hover_text(format!("Open {address}")).clicked() {
        actions.push(PortsAction::Browse(row.port));
    }
    let mut small = |text: String, width: f32, color| {
        right -= 8.0;
        painter.text(
            pos2(right, y),
            Align2::RIGHT_CENTER,
            text,
            ui_font(SMALL_SIZE),
            color,
        );
        right -= width;
    };
    let time = match row.started {
        0 => String::new(),
        started => running_for(now_unix.saturating_sub(started)),
    };
    small(time, 44.0, t.text_muted);
    let memory = match row.memory {
        0 => String::new(),
        bytes => format_memory(bytes),
    };
    small(memory, 50.0, t.text_muted);
    if row.network {
        small("network".to_owned(), 44.0, t.needs_you);
        let at = Rect::from_min_max(pos2(right, rect.top()), pos2(right + 52.0, rect.bottom()));
        ui.interact(
            at,
            Id::unique(("port_network", row.port, row.pid())),
            Sense::hover(),
        )
        .on_hover_text("Other machines on your network can reach this port.");
    }

    let command = match row.pids.len() - 1 {
        0 => row.command.clone(),
        more => format!("{}  +{more} more", row.command),
    };
    let from = x + PORT_WIDTH;
    let galley = one_line(
        ui,
        &command,
        ui_font(UI_SIZE),
        t.text_secondary,
        right - from - 8.0,
    );
    painter.galley(
        pos2(from, y - galley.size().y / 2.0),
        galley,
        t.text_secondary,
    );

    response.context_menu(|ui| {
        if ui.button("Copy address").clicked() {
            actions.push(PortsAction::Copy(address.clone()));
            ui.close();
        }
        if ui.button("Copy command").clicked() {
            actions.push(PortsAction::Copy(row.full_command.clone()));
            ui.close();
        }
    });
    response.on_hover_ui(|ui| {
        ui.label(RichText::new(&row.full_command).font(mono_font(SMALL_SIZE)));
        let ids: Vec<String> = row.pids.iter().map(|(pid, _)| pid.to_string()).collect();
        let processes = if ids.len() == 1 {
            "Process"
        } else {
            "Processes"
        };
        ui.label(format!("{processes} {}", ids.join(", ")));
        match &row.cwd {
            Some(folder) => ui.label(format!("Started in {}", folder.display())),
            None => ui.label("Blaze can't read the folder it was started in."),
        };
    });
}

/// A text button in the row `row`, whose right edge is at `right`; `right` moves to its
/// left edge. Painted by hand: a widget here would make the row taller.
fn button_at(
    ui: &mut Ui,
    row: Rect,
    right: &mut f32,
    of: &Row,
    text: &str,
    color: Color32,
) -> Response {
    let width = if text.len() > 4 { 76.0 } else { 44.0 };
    let at = Rect::from_min_max(pos2(*right - width, row.top()), pos2(*right, row.bottom()));
    *right -= width;
    let id = Id::unique(("port_button", of.port, of.pid(), text));
    let response = ui
        .interact(at, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let color = if response.hovered() {
        color
    } else {
        color.gamma_multiply(0.85)
    };
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        text,
        ui_font(SMALL_SIZE),
        color,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::model::GroupKind;
    use egui::{Pos2, Rect};

    /// "Now" in the drawings: rows started at 1_000 have run 12 minutes.
    const NOW: u64 = 1_000 + 12 * 60;

    fn row(port: u16) -> Row {
        Row {
            port,
            name: "node".to_owned(),
            command: "node vite.js".to_owned(),
            full_command: r"node C:\app\node_modules\vite\bin\vite.js".to_owned(),
            cwd: Some(r"C:\app".into()),
            pids: vec![(7, 1_000)],
            memory: 142 * 1024 * 1024,
            started: 1_000,
            network: false,
        }
    }

    /// "Blaze-IDE" (the current project) holds 5173 and 8000; "Other" holds 5432.
    fn sample() -> (PortsPanel, Vec<Group>) {
        let groups = vec![
            Group {
                title: "Blaze-IDE".to_owned(),
                kind: GroupKind::Current,
                rows: vec![row(5173), row(8000)],
            },
            Group {
                title: "Other".to_owned(),
                kind: GroupKind::Other,
                rows: vec![row(5432)],
            },
        ];
        let mut panel = PortsPanel::new();
        panel.rows = Some(groups.iter().flat_map(|g| g.rows.clone()).collect());
        (panel, groups)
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

    fn draw(panel: &PortsPanel, groups: &[Group]) -> Vec<(String, Pos2)> {
        let mut actions = Vec::new();
        texts(&crate::testutil::shapes(
            egui::ThemePreference::Dark,
            |ui| show(ui, panel, groups, NOW, &mut actions),
        ))
    }

    fn has(texts: &[(String, Pos2)], want: &str) -> bool {
        texts.iter().any(|(t, _)| t == want)
    }

    /// Where the `nth` text reading `want` is drawn, top to bottom.
    fn pos_of(texts: &[(String, Pos2)], want: &str, nth: usize) -> Pos2 {
        let mut found: Vec<Pos2> = texts
            .iter()
            .filter(|(t, _)| t == want)
            .map(|(_, p)| *p)
            .collect();
        found.sort_by(|a, b| a.y.total_cmp(&b.y));
        *found
            .get(nth)
            .unwrap_or_else(|| panic!("no {want:?} number {nth} in {texts:?}"))
    }

    /// Click the `nth` text reading `want`. Returns what was asked for.
    fn click(panel: &PortsPanel, groups: &[Group], want: &str, nth: usize) -> Vec<PortsAction> {
        let at = pos_of(&draw(panel, groups), want, nth) + egui::vec2(3.0, 3.0);
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        crate::theme::apply_style(&ctx, egui::ThemePreference::Dark);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let frames = [
            vec![],
            vec![],
            vec![egui::Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
            vec![],
        ];
        let mut actions = Vec::new();
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| show(ui, panel, groups, NOW, &mut actions))
                .textures_delta
                .clear();
        }
        actions
    }

    #[test]
    fn groups_and_rows_are_drawn_in_order() {
        let (panel, groups) = sample();
        let texts = draw(&panel, &groups);
        let y = |want: &str| pos_of(&texts, want, 0).y;
        assert!(y("Blaze-IDE") < y(":5173"));
        assert!(y(":5173") < y(":8000"));
        assert!(y(":8000") < y("Other (1)"));
        assert!(!has(&texts, ":5432"), "Other starts closed");
    }

    #[test]
    fn a_row_shows_its_command_memory_and_time() {
        let (panel, groups) = sample();
        let texts = draw(&panel, &groups);
        for want in ["node vite.js", "142 MB", "12 min", "Open", "Stop"] {
            assert!(has(&texts, want), "{want} in {texts:?}");
        }
        assert!(!has(&texts, "network"), "these ports are local only");
    }

    #[test]
    fn a_shared_or_open_port_says_so() {
        let (panel, mut groups) = sample();
        groups[0].rows[0].pids.push((8, 1_100));
        groups[0].rows[0].network = true;
        groups[0].rows[1].started = 0;
        let texts = draw(&panel, &groups);
        assert!(has(&texts, "node vite.js  +1 more"), "{texts:?}");
        assert!(has(&texts, "network"), "{texts:?}");
        let times = texts.iter().filter(|(t, _)| t == "12 min").count();
        assert_eq!(times, 1, "no time for an unknown start");
    }

    #[test]
    fn rows_are_evenly_spaced_whatever_they_show() {
        let (panel, mut groups) = sample();
        groups[0].rows.push(row(9000));
        groups[0].rows[0].network = true;
        let texts = draw(&panel, &groups);
        let y = |want: &str| pos_of(&texts, want, 0).y;
        assert_eq!(y(":8000") - y(":5173"), ROW_HEIGHT);
        assert_eq!(y(":9000") - y(":8000"), ROW_HEIGHT);
        // The buttons sit on the row's line, like its other small texts.
        assert_eq!(y("Open"), y("142 MB"));
        assert_eq!(y("Stop"), y("142 MB"));
    }

    #[test]
    fn other_opens_when_toggled() {
        let (mut panel, groups) = sample();
        assert_eq!(
            click(&panel, &groups, "Other (1)", 0),
            [PortsAction::ToggleOther]
        );
        panel.other_open = true;
        assert!(has(&draw(&panel, &groups), ":5432"));
    }

    #[test]
    fn open_and_stop_push_their_actions() {
        let (panel, groups) = sample();
        assert_eq!(
            click(&panel, &groups, "Open", 0),
            [PortsAction::Browse(5173)]
        );
        assert_eq!(
            click(&panel, &groups, "Stop", 1),
            [PortsAction::AskStop { port: 8000, pid: 7 }]
        );
    }

    #[test]
    fn empty_loading_and_failed_states_say_so() {
        let mut panel = PortsPanel::new();
        assert!(has(&draw(&panel, &[]), "Looking for servers…"));
        panel.rows = Some(Vec::new());
        assert!(has(
            &draw(&panel, &[]),
            "No programs are listening on a port."
        ));
        panel.error = Some("Couldn't read the open ports: x".to_owned());
        assert!(has(&draw(&panel, &[]), "Couldn't read the open ports: x"));
    }

    #[test]
    fn a_failed_stop_is_shown_and_dismissed_with_its_button() {
        let (mut panel, groups) = sample();
        panel.stop_error = Some("Blaze isn't allowed to stop node.".to_owned());
        let texts = draw(&panel, &groups);
        assert!(has(&texts, "Blaze isn't allowed to stop node."));
        assert!(
            pos_of(&texts, "Blaze isn't allowed to stop node.", 0).y < pos_of(&texts, ":5173", 0).y
        );
    }
}
