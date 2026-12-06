//! Run a program in a hidden 100×30 terminal and print its screen as text. Used to capture
//! real Claude Code screens for the "needs you" tests.
//!
//! ```text
//! cargo run -p blaze-term --example screen -- <seconds> <program> [args...]
//! ```
//!
//! Set `SCREEN_KEYS` to type something after the wait (`\r` is Enter, `\e` is Esc); the
//! screen is printed before and after.

use std::time::Duration;

use blaze_term::{Terminal, TerminalOptions};

fn main() {
    let mut args = std::env::args().skip(1);
    let wait: f64 = args
        .next()
        .and_then(|s| s.parse().ok())
        .expect("usage: screen <seconds> <program> [args...]");
    let program = args.next().expect("a program to run");
    let options = TerminalOptions {
        program: Some(program),
        args: args.collect(),
        ..Default::default()
    };
    let mut term = Terminal::spawn(&egui::Context::default(), options).expect("start the program");
    term.resize(100, 30, 8.0, 16.0);
    let pause = Duration::from_secs_f64(wait);

    std::thread::sleep(pause);
    println!("{}", term.screen_text());
    if let Ok(keys) = std::env::var("SCREEN_KEYS") {
        let keys = keys.replace("\\r", "\r").replace("\\e", "\x1b");
        term.write(keys.into_bytes());
        std::thread::sleep(pause);
        println!("----- after typing -----");
        println!("{}", term.screen_text());
    }
    term.shutdown();
}
