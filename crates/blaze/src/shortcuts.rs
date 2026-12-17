//! App keyboard shortcuts (BLAZE_SPEC.md §7.7).
//!
//! Ctrl means Cmd on macOS. Claude Code and shells use Ctrl+N/P/B/W, so while a terminal
//! has the keyboard those go to it and Ctrl+Shift+N/P/B/W do the app's job instead.

use egui::{Context, Key, KeyboardShortcut, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    NewSession,
    QuickOpen,
    /// Ctrl+Shift+P: the command palette, even while a terminal has the keyboard.
    Palette,
    ToggleFiles,
    CloseTab,
    /// Ctrl+1..9, counted from 0.
    Project(usize),
    PrevRunning,
    NextRunning,
    /// Show or hide the terminal panel (Ctrl+`).
    ToggleShells,
    /// Ctrl+Shift+F: find in the terminal that has the keyboard, else in files.
    Search,
    /// Ctrl+F: find in a code tab.
    Find,
    /// Ctrl+S: save the code tab in front.
    Save,
}

/// Where a find shortcut searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindIn {
    /// The terminal that has the keyboard.
    Terminal,
    /// The project's files (the Search tab).
    Files,
    /// The code tab in front.
    Tab,
}

/// Where `shortcut` finds, by who has the keyboard. None for other shortcuts. (Ctrl+F only
/// arrives with a terminal focused on macOS, where Cmd never reaches the terminal.)
pub fn find_in(shortcut: Shortcut, terminal_has_keys: bool) -> Option<FindIn> {
    match (shortcut, terminal_has_keys) {
        (Shortcut::Search | Shortcut::Find, true) => Some(FindIn::Terminal),
        (Shortcut::Search, false) => Some(FindIn::Files),
        (Shortcut::Find, false) => Some(FindIn::Tab),
        _ => None,
    }
}

/// Take this frame's shortcuts out of the input, so the terminal doesn't also get them.
/// Ctrl+S is taken only when the code tab in front has unsaved changes (`save_ready`), and
/// then even from a terminal.
pub fn take(ctx: &Context, terminal_has_keys: bool, save_ready: bool) -> Vec<Shortcut> {
    // Cmd on macOS never reaches the terminal, so there the plain shortcuts always work.
    let terminal_keeps_ctrl = terminal_has_keys && !cfg!(target_os = "macos");
    let ctrl = Modifiers::COMMAND;
    let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
    ctx.input_mut(|input| {
        // Shift variants first: a Ctrl pattern also matches Ctrl+Shift.
        let mut take = |mods, key| input.consume_shortcut(&KeyboardShortcut::new(mods, key));
        let mut found = Vec::new();
        for (key, shortcut) in [
            (Key::N, Shortcut::NewSession),
            (Key::B, Shortcut::ToggleFiles),
            (Key::W, Shortcut::CloseTab),
            (Key::Backtick, Shortcut::ToggleShells),
        ] {
            if take(ctrl_shift, key) || (!terminal_keeps_ctrl && take(ctrl, key)) {
                found.push(shortcut);
            }
        }
        if take(ctrl_shift, Key::P) {
            found.push(Shortcut::Palette);
        } else if !terminal_keeps_ctrl && take(ctrl, Key::P) {
            found.push(Shortcut::QuickOpen);
        }
        if take(ctrl_shift, Key::F) {
            found.push(Shortcut::Search);
        } else if !terminal_keeps_ctrl && take(ctrl, Key::F) {
            found.push(Shortcut::Find);
        }
        if save_ready && take(ctrl, Key::S) {
            found.push(Shortcut::Save);
        }
        // With Shift held, most layouts report `{` and `}` rather than `[` and `]`.
        if take(ctrl_shift, Key::OpenBracket) | take(ctrl_shift, Key::OpenCurlyBracket) {
            found.push(Shortcut::PrevRunning);
        }
        if take(ctrl_shift, Key::CloseBracket) | take(ctrl_shift, Key::CloseCurlyBracket) {
            found.push(Shortcut::NextRunning);
        }
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (i, key) in digits.into_iter().enumerate() {
            if take(ctrl, key) {
                found.push(Shortcut::Project(i));
            }
        }
        found
    })
}

/// How the palette writes `shortcut`: the form that works even while a terminal has the
/// keyboard (Ctrl+Shift+N, not Ctrl+N). On macOS (`mac`) Cmd never reaches the terminal, so
/// the plain Cmd form is shown.
pub fn label(shortcut: Shortcut, mac: bool) -> String {
    use Shortcut::*;
    let (ctrl, extra_shift) = if mac { ("Cmd", "") } else { ("Ctrl", "Shift+") };
    match shortcut {
        NewSession => format!("{ctrl}+{extra_shift}N"),
        QuickOpen => format!("{ctrl}+P"),
        Palette => format!("{ctrl}+Shift+P"),
        ToggleFiles => format!("{ctrl}+{extra_shift}B"),
        CloseTab => format!("{ctrl}+{extra_shift}W"),
        Project(i) => format!("{ctrl}+{}", i + 1),
        PrevRunning => format!("{ctrl}+Shift+["),
        NextRunning => format!("{ctrl}+Shift+]"),
        ToggleShells => format!("{ctrl}+{extra_shift}`"),
        Search => format!("{ctrl}+Shift+F"),
        Find => format!("{ctrl}+F"),
        Save => format!("{ctrl}+S"),
    }
}

/// The next (or previous) index in a list of `len`, wrapping around. With no current
/// item, forward starts at the first and backward at the last.
pub fn cycle(len: usize, current: Option<usize>, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (current, forward) {
        (Some(i), true) => (i + 1) % len,
        (Some(i), false) => (i + len - 1) % len,
        (None, true) => 0,
        (None, false) => len - 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};

    /// Run one frame with these key presses; return the shortcuts and the keys left over.
    fn press(keys: &[(Modifiers, Key)], terminal_has_keys: bool) -> (Vec<Shortcut>, usize) {
        press_saving(keys, terminal_has_keys, false)
    }

    /// [`press`], when the code tab in front has unsaved changes (`save_ready`) or not.
    fn press_saving(
        keys: &[(Modifiers, Key)],
        terminal_has_keys: bool,
        save_ready: bool,
    ) -> (Vec<Shortcut>, usize) {
        let ctx = Context::default();
        let input = RawInput {
            events: keys
                .iter()
                .map(|&(modifiers, key)| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                })
                .collect(),
            ..Default::default()
        };
        let mut taken = Vec::new();
        let mut left = 0;
        let mut output = ctx.run_pass(input, |ctx| {
            taken = take(ctx, terminal_has_keys, save_ready);
            left = ctx.input(|i| i.events.len());
        });
        output.textures_delta.clear(); // no painter here
        (taken, left)
    }

    const CTRL: Modifiers = Modifiers::COMMAND;
    const CTRL_SHIFT: Modifiers = Modifiers {
        shift: true,
        ..Modifiers::COMMAND
    };

    #[test]
    fn ctrl_backtick_toggles_the_terminal_panel_outside_a_terminal() {
        let (taken, _) = press(&[(CTRL, Key::Backtick)], false);
        assert_eq!(taken, [Shortcut::ToggleShells]);
    }

    #[test]
    fn ctrl_backtick_stays_in_a_focused_terminal() {
        let (taken, left) = press(&[(CTRL, Key::Backtick)], true);
        if cfg!(target_os = "macos") {
            assert_eq!(taken, [Shortcut::ToggleShells]);
        } else {
            assert!(taken.is_empty());
            assert_eq!(left, 1);
        }
        let (taken, _) = press(&[(CTRL_SHIFT, Key::Backtick)], true);
        assert_eq!(taken, [Shortcut::ToggleShells]);
    }

    #[test]
    fn ctrl_letters_work_when_the_terminal_is_not_focused() {
        let keys = [
            (CTRL, Key::N),
            (CTRL, Key::P),
            (CTRL, Key::B),
            (CTRL, Key::W),
        ];
        let (taken, left) = press(&keys, false);
        use Shortcut::*;
        // P is read after the letter loop, next to F (its Shift form means the palette).
        assert_eq!(taken, [NewSession, ToggleFiles, CloseTab, QuickOpen]);
        assert_eq!(left, 0);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn ctrl_letters_stay_with_a_focused_terminal() {
        let (taken, left) = press(&[(CTRL, Key::N), (CTRL, Key::W)], true);
        assert!(taken.is_empty());
        assert_eq!(left, 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cmd_letters_work_even_in_the_terminal() {
        let (taken, _) = press(&[(CTRL, Key::N)], true);
        assert_eq!(taken, [Shortcut::NewSession]);
    }

    #[test]
    fn ctrl_shift_letters_always_work() {
        let (taken, left) = press(&[(CTRL_SHIFT, Key::N), (CTRL_SHIFT, Key::B)], true);
        assert_eq!(taken, [Shortcut::NewSession, Shortcut::ToggleFiles]);
        assert_eq!(left, 0);
    }

    #[test]
    fn ctrl_digits_pick_a_project() {
        let (taken, left) = press(&[(CTRL, Key::Num3), (CTRL, Key::Num1)], true);
        assert_eq!(taken, [Shortcut::Project(0), Shortcut::Project(2)]);
        assert_eq!(left, 0);
    }

    #[test]
    fn ctrl_shift_brackets_step_through_running_sessions() {
        // With Shift held, most layouts report `{` and `}` rather than `[` and `]`.
        for (prev, next) in [
            (Key::OpenBracket, Key::CloseBracket),
            (Key::OpenCurlyBracket, Key::CloseCurlyBracket),
        ] {
            let (taken, left) = press(&[(CTRL_SHIFT, prev), (CTRL_SHIFT, next)], true);
            assert_eq!(taken, [Shortcut::PrevRunning, Shortcut::NextRunning]);
            assert_eq!(left, 0);
        }
    }

    #[test]
    fn ctrl_shift_f_is_taken_even_when_a_terminal_has_the_keys() {
        let (taken, left) = press(&[(Modifiers::COMMAND | Modifiers::SHIFT, Key::F)], true);
        assert_eq!(taken, [Shortcut::Search]);
        assert_eq!(left, 0);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn ctrl_f_stays_with_a_terminal_that_has_the_keys() {
        let (taken, left) = press(&[(Modifiers::COMMAND, Key::F)], true);
        assert_eq!(taken, []);
        assert_eq!(left, 1);
        let (taken, _) = press(&[(Modifiers::COMMAND, Key::F)], false);
        assert_eq!(taken, [Shortcut::Find]);
    }

    #[test]
    fn find_goes_where_the_keyboard_is() {
        assert_eq!(find_in(Shortcut::Search, true), Some(FindIn::Terminal));
        assert_eq!(find_in(Shortcut::Search, false), Some(FindIn::Files));
        assert_eq!(find_in(Shortcut::Find, true), Some(FindIn::Terminal));
        assert_eq!(find_in(Shortcut::Find, false), Some(FindIn::Tab));
        assert_eq!(find_in(Shortcut::NewSession, false), None);
    }

    #[test]
    fn ctrl_shift_p_opens_the_palette_even_from_a_terminal() {
        let (taken, left) = press(&[(CTRL_SHIFT, Key::P)], true);
        assert_eq!(taken, [Shortcut::Palette]);
        assert_eq!(left, 0);
        let (taken, _) = press(&[(CTRL_SHIFT, Key::P)], false);
        assert_eq!(taken, [Shortcut::Palette]);
    }

    #[test]
    fn labels_show_the_keys_that_work_from_a_terminal() {
        use Shortcut::*;
        assert_eq!(label(NewSession, false), "Ctrl+Shift+N");
        assert_eq!(label(QuickOpen, false), "Ctrl+P");
        assert_eq!(label(Palette, false), "Ctrl+Shift+P");
        assert_eq!(label(ToggleFiles, false), "Ctrl+Shift+B");
        assert_eq!(label(CloseTab, false), "Ctrl+Shift+W");
        assert_eq!(label(Project(1), false), "Ctrl+2");
        assert_eq!(label(PrevRunning, false), "Ctrl+Shift+[");
        assert_eq!(label(NextRunning, false), "Ctrl+Shift+]");
        assert_eq!(label(ToggleShells, false), "Ctrl+Shift+`");
        assert_eq!(label(Search, false), "Ctrl+Shift+F");
        assert_eq!(label(Find, false), "Ctrl+F");
    }

    #[test]
    fn mac_labels_use_cmd_without_the_extra_shift() {
        use Shortcut::*;
        assert_eq!(label(NewSession, true), "Cmd+N");
        assert_eq!(label(Palette, true), "Cmd+Shift+P");
        assert_eq!(label(Project(0), true), "Cmd+1");
        assert_eq!(label(ToggleShells, true), "Cmd+`");
        assert_eq!(label(Search, true), "Cmd+Shift+F");
        assert_eq!(label(NextRunning, true), "Cmd+Shift+]");
    }

    #[test]
    fn plain_keys_are_left_alone() {
        let keys = [(Modifiers::NONE, Key::N), (Modifiers::SHIFT, Key::Num1)];
        let (taken, left) = press(&keys, false);
        assert!(taken.is_empty());
        assert_eq!(left, 2);
    }

    #[test]
    fn cycling_wraps_around() {
        assert_eq!(cycle(3, Some(0), true), Some(1));
        assert_eq!(cycle(3, Some(2), true), Some(0));
        assert_eq!(cycle(3, Some(0), false), Some(2));
        assert_eq!(cycle(3, None, true), Some(0));
        assert_eq!(cycle(3, None, false), Some(2));
        assert_eq!(cycle(0, None, true), None);
    }

    #[test]
    fn ctrl_s_saves_when_the_front_tab_has_unsaved_changes_even_from_a_terminal() {
        for terminal in [true, false] {
            let (taken, left) = press_saving(&[(CTRL, Key::S)], terminal, true);
            assert_eq!((taken, left), (vec![Shortcut::Save], 0));
        }
    }

    #[test]
    fn ctrl_s_is_left_alone_when_nothing_is_unsaved() {
        for terminal in [true, false] {
            let (taken, left) = press_saving(&[(CTRL, Key::S)], terminal, false);
            assert_eq!((taken, left), (vec![], 1));
        }
    }

    #[test]
    fn the_save_shortcut_is_written_ctrl_s() {
        assert_eq!(label(Shortcut::Save, false), "Ctrl+S");
        assert_eq!(label(Shortcut::Save, true), "Cmd+S");
    }
}
