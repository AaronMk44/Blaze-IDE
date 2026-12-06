//! Right column. The file tree and code tabs come in Milestone 4; for now it holds the
//! layout (resizable, collapsible by dragging its edge).

use egui::{CentralPanel, Frame, Margin, Panel, RichText, Ui};

use crate::app::App;
use crate::theme::*;
use crate::ui::widgets::section_label;

pub fn show(app: &mut App, ui: &mut Ui) {
    let was_open = app.cfg.ui.right_open;
    let shown = Panel::right("files")
        .resizable(true)
        .default_size(app.cfg.ui.right_width)
        .size_range(320.0..=900.0)
        .frame(Frame::new().fill(BG_PANEL_ALT))
        .show_collapsible(ui, &mut app.cfg.ui.right_open, |ui| {
            Panel::top("files_header")
                .exact_size(52.0)
                .frame(Frame::new().inner_margin(Margin::symmetric(16, 0)))
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| ui.label(section_label("Files")));
                });
            CentralPanel::default()
                .frame(Frame::new().inner_margin(24))
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.3);
                        ui.label(RichText::new("File tree and code tabs").color(TEXT_MUTED));
                        ui.label(
                            RichText::new("Coming in the next milestone.")
                                .size(SMALL_SIZE)
                                .color(TEXT_FAINT),
                        );
                    });
                });
        });
    if app.cfg.ui.right_open != was_open {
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
}
