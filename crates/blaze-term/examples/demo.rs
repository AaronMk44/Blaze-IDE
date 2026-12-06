//! One terminal in a window, to test the widget on its own.
//!
//! ```text
//! cargo run -p blaze-term --example demo                # your shell
//! cargo run -p blaze-term --example demo -- claude      # any program + args
//! ```

use blaze_term::{FontBytes, TermFont, Terminal, TerminalOptions, TerminalView};
use eframe::egui::{self, Color32, RichText};

const FONTS: FontBytes = FontBytes {
    regular: include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    bold: include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf"),
    italic: include_bytes!("../../../assets/fonts/JetBrainsMono-Italic.ttf"),
    bold_italic: include_bytes!("../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"),
    fallbacks: &[
        include_bytes!("../../../assets/fonts/NotoSansSymbols-Regular.ttf"),
        include_bytes!("../../../assets/fonts/NotoSansSymbols2-Regular.ttf"),
    ],
};

const BAR_BG: Color32 = Color32::from_rgb(0x16, 0x17, 0x1A);
const TEXT_FAINT: Color32 = Color32::from_rgb(0x8A, 0x8D, 0x95);
const RUNNING: Color32 = Color32::from_rgb(0x63, 0xC3, 0x8D);
const ACCENT: Color32 = Color32::from_rgb(0xE8, 0x95, 0x5F);
const ERROR: Color32 = Color32::from_rgb(0xE0, 0x84, 0x84);

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let options = TerminalOptions {
        program: args.next(),
        args: args.collect(),
        ..Default::default()
    };

    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("blaze-term demo")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([400.0, 240.0]),
        ..Default::default()
    };

    eframe::run_native(
        "blaze-term demo",
        native,
        Box::new(move |cc| {
            let mut defs = egui::FontDefinitions::default();
            let font = TermFont::install(&mut defs, &FONTS, 13.0);
            cc.egui_ctx.set_fonts(defs);
            // Ctrl+Minus / Ctrl+Plus must reach the terminal, not zoom the window.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let mut app = Demo {
                options,
                font,
                terminal: None,
                error: None,
            };
            app.start(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}

struct Demo {
    options: TerminalOptions,
    font: TermFont,
    terminal: Option<Terminal>,
    error: Option<String>,
}

impl Demo {
    fn start(&mut self, ctx: &egui::Context) {
        match Terminal::spawn(ctx, self.options.clone()) {
            Ok(t) => {
                ctx.memory_mut(|m| m.request_focus(TerminalView::id(&t)));
                self.terminal = Some(t);
                self.error = None;
            }
            Err(e) => {
                let what = self
                    .options
                    .program
                    .as_deref()
                    .unwrap_or("the default shell");
                self.error = Some(format!("Couldn't start {what}: {e}"));
            }
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut restart = false;

        egui::Panel::top("status")
            .frame(
                egui::Frame::new()
                    .fill(BAR_BG)
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &self.terminal {
                        Some(t) if t.is_running() => {
                            ui.label(RichText::new("●").color(RUNNING));
                            let title = t.title().unwrap_or_else(|| "running".into());
                            ui.label(RichText::new(title).strong());
                        }
                        Some(t) => {
                            let code = t
                                .exit_code()
                                .map(|c| format!(" (exit code {c})"))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("Process ended{code}")).color(TEXT_FAINT),
                            );
                            if ui.button(RichText::new("Restart").color(ACCENT)).clicked() {
                                restart = true;
                            }
                        }
                        None => {
                            ui.label(
                                RichText::new(self.error.as_deref().unwrap_or("")).color(ERROR),
                            );
                            if ui.button("Retry").clicked() {
                                restart = true;
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(t) = &self.terminal {
                            let s = t.size();
                            ui.label(
                                RichText::new(format!("{}×{}", s.cols, s.rows))
                                    .monospace()
                                    .color(TEXT_FAINT),
                            );
                        }
                        ui.label(
                            RichText::new(
                                "Ctrl+Shift+C copy · Ctrl+Shift+V paste · Shift+PgUp/PgDn scroll",
                            )
                            .color(TEXT_FAINT),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(blaze_term::Palette::default().background)
                    .inner_margin(6),
            )
            .show(ui, |ui| {
                if let Some(t) = &mut self.terminal {
                    // The terminal is the only thing to type into, so it keeps focus even
                    // after a click on the status bar.
                    if ctx.memory(|m| m.focused().is_none()) {
                        ctx.memory_mut(|m| m.request_focus(TerminalView::id(t)));
                    }
                    TerminalView::new(t, &self.font).show(ui);
                }
            });

        if restart {
            self.terminal = None;
            self.start(&ctx);
        }
    }
}
