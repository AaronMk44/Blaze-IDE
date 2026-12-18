//! `blaze-term`: a terminal widget for egui, built on `alacritty_terminal` and its PTY.
//!
//! ```ignore
//! let mut terminal = Terminal::spawn(ctx, TerminalOptions::default())?;
//! // every frame:
//! TerminalView::new(&mut terminal, &font).show(ui);
//! ```
//!
//! Try it on its own with `cargo run -p blaze-term --example demo`.

mod boxdraw;
pub mod colors;
pub mod command;
pub mod fonts;
pub mod input;
mod job;
pub mod links;
mod reword;
mod rows;
mod terminal;
mod view;

pub use colors::Palette;
pub use fonts::{FontBytes, TermFont};
pub use job::{end_children_with_this_process, keep_other_programs_on_exit};
pub use links::{FileLink, FileLinks, Found, LinkTarget};
pub use reword::{Reword, Rewording};
pub use terminal::{GridSize, Terminal, TerminalOptions};
pub use view::TerminalView;

/// Re-exported so callers can use `Scroll`, `TermMode` etc. without a direct dependency.
pub use alacritty_terminal;
