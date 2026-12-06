//! Telling from a session's screen whether Claude is waiting on a choice from you
//! (a permission prompt, a question, a menu).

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
