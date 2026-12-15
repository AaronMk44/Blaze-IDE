//! Telling from a session's screen whether Claude is waiting on a choice from you
//! (a permission prompt, a question, a menu).

use std::time::{Duration, Instant};

/// A session this quiet may be waiting on you; read its screen.
pub const QUIET_BEFORE_CHECK: Duration = Duration::from_millis(1500);

/// While output flows, look at the screen at most this often to see whether Claude works.
pub const PEEK_EVERY: Duration = Duration::from_secs(1);

/// One session's "needs you" state, kept up to date from its output and screen.
#[derive(Debug, Default)]
pub struct Watch {
    pub waiting: bool,
    /// Claude was seen at work ("esc to interrupt", a spinner line) since it last finished.
    pub working: bool,
    /// The output time the screen was last read at, so a quiet screen is read once.
    checked: Option<Instant>,
    /// When the screen was last peeked at while output was still flowing.
    peeked: Option<Instant>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Tick {
    /// It just started waiting (time to tell the user).
    pub started: bool,
    /// It was working and just went quiet without asking anything (time to tell the user).
    pub finished: bool,
    /// Call again after this long, once the output has been quiet long enough.
    pub again_in: Option<Duration>,
}

impl Watch {
    /// Look at the session after new output, or once it goes quiet. `screen` is only
    /// called when the screen needs reading.
    pub fn tick(
        &mut self,
        now: Instant,
        last_output: Instant,
        screen: impl FnOnce() -> String,
    ) -> Tick {
        if self.checked == Some(last_output) {
            return Tick::default();
        }
        if self.waiting {
            // New output while waiting: still waiting if the menu is still there (it redrew),
            // not waiting once it's gone (you answered). Checked at once, so the badge
            // doesn't blink and nobody is told twice.
            self.checked = Some(last_output);
            let screen = screen();
            self.waiting = needs_you(&screen);
            if !self.waiting {
                self.working = is_working(&screen);
            }
            return Tick::default();
        }
        let quiet = now.saturating_duration_since(last_output);
        if quiet < QUIET_BEFORE_CHECK {
            // Still printing (a numbered list may be streaming in): whether it waits is
            // decided once it settles. Meanwhile, look now and then for Claude at work.
            if !self.working
                && self
                    .peeked
                    .is_none_or(|at| now.saturating_duration_since(at) >= PEEK_EVERY)
            {
                self.peeked = Some(now);
                self.working = is_working(&screen());
            }
            return Tick {
                again_in: Some(QUIET_BEFORE_CHECK - quiet),
                ..Tick::default()
            };
        }
        self.checked = Some(last_output);
        let screen = screen();
        self.waiting = needs_you(&screen);
        // Quiet with the spinner still up (a stall) is not the end of the work.
        let still_working = is_working(&screen);
        let finished = self.working && !self.waiting && !still_working;
        self.working = still_working;
        Tick {
            started: self.waiting,
            finished,
            again_in: None,
        }
    }
}

/// Which alert a session's tick calls for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    NeedsYou,
    Finished,
}

/// The alert for this tick, if any. A session you're looking at gets none.
pub fn alert(tick: &Tick, in_view: bool) -> Option<Alert> {
    if in_view {
        None
    } else if tick.started {
        Some(Alert::NeedsYou)
    } else if tick.finished {
        Some(Alert::Finished)
    } else {
        None
    }
}

/// Whether you're looking at `session`: Blaze is in front, in Code mode (SSH mode shows no
/// Claude session), with that session shown.
pub fn in_view(code_mode: bool, focused: bool, shown: Option<&str>, session: &str) -> bool {
    code_mode && focused && shown == Some(session)
}

/// Spinner glyphs Claude Code cycles through in front of its "Thinking…" line.
const SPINNER: [char; 7] = ['·', '✢', '✳', '✶', '✻', '✽', '*'];

/// True when the screen shows Claude at work: a spinner line just above the input box, or
/// the "esc to interrupt" hint under it (Claude Code's footer). Older transcript lines don't
/// count: they may quote the hint or keep an old spinner line. A spinner line looks
/// like `✶ Pondering… (3s · ↑ 1.2k tokens)`. "✻ Worked for 1m 12s" (done) isn't.
pub fn is_working(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let (above, below) = match input_box_top(&lines) {
        Some(top) => lines.split_at(top),
        None => (&lines[..], &[][..]),
    };
    below.iter().any(|line| has_hint(line))
        || above
            .iter()
            .rev()
            .filter(|line| !line.trim().is_empty())
            .take(WORK_SPAN)
            .any(|line| is_spinner_line(line))
}

/// How many lines above the input box the spinner may be (a todo list can sit between).
const WORK_SPAN: usize = 12;

fn has_hint(line: &str) -> bool {
    line.to_ascii_lowercase().contains("esc to interrupt")
}

/// The input box's top rule: the last rule with a prompt line (`❯`, `>`) right after it.
fn input_box_top(lines: &[&str]) -> Option<usize> {
    (0..lines.len()).rev().find(|&i| {
        is_rule(lines[i])
            && lines[i + 1..]
                .iter()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|next| next.trim_start().starts_with(['❯', '>']))
    })
}

/// `<glyph> <Word>…` alone, or followed by ` (`.
fn is_spinner_line(line: &str) -> bool {
    let line = line.trim();
    let Some(rest) = line.strip_prefix(SPINNER).and_then(|r| r.strip_prefix(' ')) else {
        return false;
    };
    if has_hint(rest) {
        return true;
    }
    let Some((word, after)) = rest.split_once('…') else {
        return false;
    };
    let letters = word.chars().count();
    (3..=20).contains(&letters)
        && word.chars().all(char::is_alphabetic)
        && (after.is_empty() || after.starts_with(" ("))
}

/// How far apart the options of one menu can be (options may have a description line).
const MENU_SPAN: usize = 8;

/// True when the screen shows a numbered choice list with one option selected (`❯ 1. Yes`).
///
/// Claude Code hides its input box while it waits on a choice, so a menu with the input box
/// below it is an old one, and a "menu" on the input box's first line is just typed text.
pub fn needs_you(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    lines.iter().enumerate().any(|(i, line)| {
        let Some((true, number)) = option(line) else {
            return false;
        };
        let near = i.saturating_sub(MENU_SPAN)..(i + MENU_SPAN + 1).min(lines.len());
        let has_other_option = near
            .into_iter()
            .any(|j| matches!(option(lines[j]), Some((false, n)) if n != number));
        let above = lines[..i].iter().rev().find(|l| !l.trim().is_empty());
        has_other_option && !above.is_some_and(|l| is_rule(l)) && !has_input_box(&lines[i + 1..])
    })
}

/// `❯ 2. Text` → `(true, 2)`, `  3. Text` → `(false, 3)`. Box sides (`│`) are allowed.
fn option(line: &str) -> Option<(bool, u32)> {
    let rest = line.trim_start_matches(|c: char| c.is_whitespace() || c == '│');
    let (selected, rest) = match rest.strip_prefix('❯') {
        Some(r) => (true, r.trim_start()),
        None => (false, rest),
    };
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 2 {
        return None;
    }
    let text = rest[digits..].strip_prefix('.')?;
    let after = text.trim_start();
    let spaced = after.len() < text.len();
    (spaced && !after.is_empty()).then(|| (selected, rest[..digits].parse().unwrap_or(0)))
}

/// A full-width line like the ones around the input box.
fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.chars().count() >= 10 && line.chars().all(|c| c == '─' || c == '━')
}

/// A rule with a prompt line (`❯` or `>`) right after it.
fn has_input_box(lines: &[&str]) -> bool {
    let mut lines = lines.iter().filter(|l| !l.trim().is_empty());
    while let Some(line) = lines.next() {
        if is_rule(line)
            && lines
                .clone()
                .next()
                .is_some_and(|next| next.trim_start().starts_with(['❯', '>']))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! screen {
        ($name:literal) => {
            include_str!(concat!("../tests/fixtures/screens/", $name, ".txt"))
        };
    }

    fn t(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    fn menu() -> String {
        screen!("bash_permission").to_owned()
    }

    fn working() -> String {
        screen!("working").to_owned()
    }

    fn idle() -> String {
        screen!("finished").to_owned()
    }

    #[test]
    fn claude_at_work_is_working() {
        assert!(is_working(screen!("working")));
        assert!(is_working(screen!("working_spinner")));
    }

    #[test]
    fn claude_at_rest_is_not_working() {
        for s in [
            screen!("idle_prompt"),
            screen!("finished"),
            screen!("bash_permission"),
            screen!("question"),
            screen!("typing_list"),
            screen!("login_method"),
        ] {
            assert!(!is_working(s), "{s}");
        }
        // Text that only looks like a spinner line.
        assert!(!is_working("* Loading… the config"));
        assert!(!is_working("· two words… (3s)"));
    }

    #[test]
    fn needs_you_is_decided_only_once_output_is_quiet() {
        // The screen is peeked at while output flows, but a menu still waits for quiet.
        let t0 = Instant::now();
        let mut w = Watch::default();
        let tick = w.tick(t(t0, 500), t0, menu);
        assert_eq!(tick.again_in, Some(Duration::from_millis(1000)));
        assert!(!w.waiting);
    }

    #[test]
    fn the_screen_is_peeked_at_most_once_a_second_while_output_flows() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 100), t0, idle);
        assert!(!w.working);
        w.tick(t(t0, 600), t(t0, 500), || panic!("peeked too often"));
        w.tick(t(t0, 1200), t(t0, 1100), working);
        assert!(w.working);
    }

    #[test]
    fn going_quiet_after_work_is_finished_once() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 100), t0, working);
        let tick = w.tick(t(t0, 9000), t(t0, 7000), idle);
        assert!(tick.finished);
        assert!(!tick.started);
        assert!(!w.working);
        let tick = w.tick(t(t0, 20000), t(t0, 15000), idle);
        assert!(!tick.finished);
    }

    #[test]
    fn a_menu_after_work_needs_you_and_is_not_finished() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 100), t0, working);
        let tick = w.tick(t(t0, 9000), t(t0, 7000), menu);
        assert!(tick.started);
        assert!(!tick.finished);
    }

    #[test]
    fn quiet_without_work_is_not_finished() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert!(!w.tick(t(t0, 2000), t0, idle).finished);
    }

    #[test]
    fn work_after_an_answer_then_quiet_is_finished() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 2000), t0, menu);
        w.tick(t(t0, 3010), t(t0, 3000), working); // answered: back at work
        assert!(!w.waiting);
        assert!(w.working);
        assert!(w.tick(t(t0, 9000), t(t0, 7000), idle).finished);
    }

    /// An idle input box with Claude Code's footer under it.
    const IDLE_BOX: &str = "────────────────────────────────────────\n\
                            ❯ \n\
                            ────────────────────────────────────────\n  ? for shortcuts\n";

    #[test]
    fn old_work_lines_in_the_transcript_are_not_work() {
        // An old spinner line far up the transcript, and an answer that quotes the hint.
        let mut s = String::from("✻ Thinking… (2s · esc to interrupt)\n");
        for i in 0..20 {
            s.push_str(&format!("  line {i} of the answer\n"));
        }
        s.push_str("● Press esc to interrupt Claude while it works.\n\n");
        s.push_str(IDLE_BOX);
        assert!(!is_working(&s), "{s}");
    }

    #[test]
    fn a_todo_list_under_the_spinner_is_still_work() {
        let s = format!(
            "● Working on it.\n\n✻ Thinking… (5s · ↓ 1k tokens · esc to interrupt)\n\
             \u{20} ⎿  ☐ Read the config\n     ☐ Fix the parser\n     ☐ Add tests\n\
             \u{20}    ☐ Run the suite\n     ☐ Update the README\n\n{IDLE_BOX}"
        );
        assert!(is_working(&s), "{s}");
    }

    #[test]
    fn the_hint_in_the_footer_counts() {
        let s =
            format!("● Working on it.\n\n{IDLE_BOX}  esc to interrupt · ctrl+t to show todos\n");
        assert!(is_working(&s), "{s}");
    }

    #[test]
    fn going_quiet_while_still_showing_work_is_not_finished() {
        // Output stalls with the spinner still up (a slow tool, the PC waking up).
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 100), t0, working);
        let tick = w.tick(t(t0, 9000), t(t0, 7000), working);
        assert!(!tick.finished);
        assert!(w.working);
        // The real end comes later, once.
        assert!(w.tick(t(t0, 20000), t(t0, 15000), idle).finished);
    }

    #[test]
    fn a_session_is_in_view_only_on_screen_in_code_mode() {
        assert!(in_view(true, true, Some("a"), "a"));
        assert!(
            !in_view(true, false, Some("a"), "a"),
            "Blaze in the background"
        );
        assert!(
            !in_view(true, true, Some("b"), "a"),
            "another session shown"
        );
        assert!(
            !in_view(false, true, Some("a"), "a"),
            "SSH mode shows no session"
        );
    }

    #[test]
    fn alerts_go_only_to_sessions_out_of_view() {
        let needs = Tick {
            started: true,
            ..Default::default()
        };
        let done = Tick {
            finished: true,
            ..Default::default()
        };
        assert_eq!(alert(&needs, false), Some(Alert::NeedsYou));
        assert_eq!(alert(&done, false), Some(Alert::Finished));
        assert_eq!(alert(&needs, true), None);
        assert_eq!(alert(&done, true), None);
        assert_eq!(alert(&Tick::default(), false), None);
    }

    #[test]
    fn a_quiet_menu_starts_waiting_once() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert_eq!(
            w.tick(t(t0, 2000), t0, menu),
            Tick {
                started: true,
                finished: false,
                again_in: None
            }
        );
        assert!(w.waiting);
        // Nothing new printed: the screen isn't read again.
        assert_eq!(
            w.tick(t(t0, 5000), t0, || panic!("read twice")),
            Tick::default()
        );
    }

    #[test]
    fn output_while_waiting_is_checked_at_once_without_a_new_alert() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 2000), t0, menu);
        // The menu redraws (an arrow key, a title update): still waiting, no second alert.
        let tick = w.tick(t(t0, 3010), t(t0, 3000), menu);
        assert!(!tick.started);
        assert!(w.waiting);
        // You answered and Claude went back to work: not waiting, right away.
        w.tick(t(t0, 4010), t(t0, 4000), working);
        assert!(!w.waiting);
    }

    #[test]
    fn a_later_prompt_starts_waiting_again() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        w.tick(t(t0, 2000), t0, menu);
        w.tick(t(t0, 3010), t(t0, 3000), working);
        let tick = w.tick(t(t0, 9000), t(t0, 7000), menu);
        assert!(tick.started);
        assert!(w.waiting);
    }

    #[test]
    fn a_real_login_menu_needs_you() {
        assert!(needs_you(screen!("login_method")));
    }

    #[test]
    fn permission_prompts_need_you() {
        assert!(needs_you(screen!("bash_permission")));
        assert!(needs_you(screen!("edit_permission")));
    }

    #[test]
    fn a_question_from_claude_needs_you() {
        assert!(needs_you(screen!("question")));
    }

    #[test]
    fn working_or_idle_does_not() {
        assert!(!needs_you(screen!("working")));
        assert!(!needs_you(screen!("idle_prompt")));
        assert!(!needs_you(""));
    }

    #[test]
    fn a_numbered_list_typed_into_the_input_box_does_not() {
        assert!(!needs_you(screen!("typing_list")));
    }

    #[test]
    fn one_selected_line_alone_is_not_a_menu() {
        assert!(!needs_you("Done.\n\n ❯ 1. Yes\n\nmore text\n"));
    }

    #[test]
    fn menus_inside_a_box_need_you() {
        let screen = "╭──────────────────────╮\n\
                      │ Do you want to proceed? │\n\
                      │ ❯ 1. Yes               │\n\
                      │   2. No (esc)          │\n\
                      ╰──────────────────────╯\n";
        assert!(needs_you(screen));
    }

    #[test]
    fn only_the_last_menu_on_screen_counts() {
        // An old answered menu scrolled up, then normal output and the idle input box.
        let old = screen!("bash_permission");
        let screen = format!("{old}\n● Ran the tests.\n\n{}", screen!("idle_prompt"));
        assert!(!needs_you(&screen));
    }
}
