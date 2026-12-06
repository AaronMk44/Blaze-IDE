//! End-to-end: start real programs in a PTY and read the screen back. No window needed.

use std::time::{Duration, Instant};

use blaze_term::{Terminal, TerminalOptions};

fn wait_for(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

fn spawn(program: &str, args: &[&str]) -> Terminal {
    let ctx = egui::Context::default();
    let options = TerminalOptions {
        program: Some(program.into()),
        args: args.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    Terminal::spawn(&ctx, options).expect("spawn")
}

#[test]
fn shows_program_output_and_notices_exit() {
    let t = if cfg!(windows) {
        spawn("cmd.exe", &["/c", "echo hello-blaze"])
    } else {
        spawn("sh", &["-c", "echo hello-blaze"])
    };
    assert!(
        wait_for(Duration::from_secs(15), || t
            .screen_text()
            .contains("hello-blaze")),
        "screen was:\n{}",
        t.screen_text()
    );
    assert!(
        wait_for(Duration::from_secs(15), || !t.is_running()),
        "program should have exited"
    );
}

#[test]
fn typed_input_reaches_the_program() {
    let t = if cfg!(windows) {
        spawn("cmd.exe", &[])
    } else {
        spawn("sh", &[])
    };
    t.write(&b"echo typed-ok\r"[..]);
    // The command line shows "echo typed-ok"; its output is a line that is just "typed-ok".
    let ok = wait_for(Duration::from_secs(15), || {
        t.screen_text().lines().any(|l| l.trim() == "typed-ok")
    });
    assert!(ok, "screen was:\n{}", t.screen_text());
    t.write(&b"exit\r"[..]);
    assert!(
        wait_for(Duration::from_secs(15), || !t.is_running()),
        "shell should have exited"
    );
}

#[test]
fn resize_changes_the_grid() {
    let mut t = if cfg!(windows) {
        spawn("cmd.exe", &[])
    } else {
        spawn("sh", &[])
    };
    t.resize(100, 30, 8.0, 16.0);
    assert_eq!((t.size().cols, t.size().rows), (100, 30));
    // `lines()` would drop a trailing empty row, so split on '\n' instead.
    assert_eq!(t.screen_text().split('\n').count(), 30);
}

#[test]
fn shutdown_marks_the_terminal_as_ended() {
    // Blaze's Stop button falls back to this when Ctrl+C doesn't end the program.
    let mut t = if cfg!(windows) {
        spawn("cmd.exe", &[])
    } else {
        spawn("sh", &[])
    };
    assert!(t.is_running());
    t.shutdown();
    assert!(
        wait_for(Duration::from_secs(5), || !t.is_running()),
        "terminal still says it is running after shutdown"
    );
}

#[test]
fn screen_text_is_the_bottom_screen_even_when_scrolled_up() {
    use blaze_term::alacritty_terminal::grid::Scroll;
    let mut t = if cfg!(windows) {
        spawn("cmd.exe", &["/c", "for /L %i in (1,1,80) do @echo line-%i"])
    } else {
        spawn(
            "sh",
            &[
                "-c",
                "i=1; while [ $i -le 80 ]; do echo line-$i; i=$((i+1)); done",
            ],
        )
    };
    t.resize(80, 20, 8.0, 16.0);
    let done = |t: &Terminal| t.screen_text().lines().any(|l| l.trim() == "line-80");
    assert!(
        wait_for(Duration::from_secs(15), || done(&t)),
        "screen was:\n{}",
        t.screen_text()
    );
    t.scroll(Scroll::Delta(30));
    assert!(done(&t), "screen was:\n{}", t.screen_text());
}
