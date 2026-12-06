//! Turning keys, pastes and mouse actions into the bytes a terminal program expects.
//!
//! Everything here is a pure function so it can be unit tested without a window.

use alacritty_terminal::term::TermMode;
use egui::{Key, Modifiers};

/// What Shift+Enter sends. ESC + CR is "Alt+Enter" to most programs; Claude Code treats it
/// as "insert a newline" (same as the VS Code keybinding `/terminal-setup` installs).
pub const SHIFT_ENTER: &[u8] = b"\x1b\r";

/// Bytes for a key press, or `None` if the key should be left to the text event
/// (plain printable keys) or isn't something we send.
///
/// `alt_is_meta`: Alt+key sends ESC + key (true on Windows/Linux; false on macOS, where
/// Option composes characters instead).
pub fn key_to_bytes(
    key: Key,
    mods: Modifiers,
    mode: TermMode,
    alt_is_meta: bool,
) -> Option<Vec<u8>> {
    // Cmd shortcuts on macOS belong to the app, not the terminal.
    if mods.mac_cmd {
        return None;
    }
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let meta = mods.alt && alt_is_meta;
    let m = modifier_param(mods);

    let bytes: Vec<u8> = match key {
        Key::Enter => {
            if mods.shift && !mods.ctrl && !mods.alt {
                SHIFT_ENTER.to_vec()
            } else if meta {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        Key::Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                with_meta(meta, b"\t")
            }
        }
        Key::Backspace => {
            if mods.ctrl {
                with_meta(meta, b"\x08")
            } else {
                with_meta(meta, b"\x7f")
            }
        }
        Key::Escape => with_meta(meta, b"\x1b"),
        Key::Space => {
            if mods.ctrl {
                with_meta(meta, b"\x00")
            } else if meta {
                b"\x1b ".to_vec()
            } else {
                return None; // arrives as text
            }
        }

        Key::ArrowUp => cursor_key(b'A', m, app_cursor),
        Key::ArrowDown => cursor_key(b'B', m, app_cursor),
        Key::ArrowRight => cursor_key(b'C', m, app_cursor),
        Key::ArrowLeft => cursor_key(b'D', m, app_cursor),
        Key::Home => cursor_key(b'H', m, app_cursor),
        Key::End => cursor_key(b'F', m, app_cursor),

        Key::Insert => tilde_key(2, m),
        Key::Delete => tilde_key(3, m),
        Key::PageUp => tilde_key(5, m),
        Key::PageDown => tilde_key(6, m),

        Key::F1 => ss3_key(b'P', m),
        Key::F2 => ss3_key(b'Q', m),
        Key::F3 => ss3_key(b'R', m),
        Key::F4 => ss3_key(b'S', m),
        Key::F5 => tilde_key(15, m),
        Key::F6 => tilde_key(17, m),
        Key::F7 => tilde_key(18, m),
        Key::F8 => tilde_key(19, m),
        Key::F9 => tilde_key(20, m),
        Key::F10 => tilde_key(21, m),
        Key::F11 => tilde_key(23, m),
        Key::F12 => tilde_key(24, m),

        _ => {
            if let Some(letter) = letter(key) {
                if mods.ctrl {
                    // Ctrl+A = 0x01 ... Ctrl+Z = 0x1A.
                    with_meta(meta, &[letter - b'a' + 1])
                } else if meta {
                    let c = if mods.shift {
                        letter.to_ascii_uppercase()
                    } else {
                        letter
                    };
                    vec![0x1b, c]
                } else {
                    return None; // arrives as text
                }
            } else if mods.ctrl {
                // Control characters reachable from punctuation keys.
                let c = match key {
                    Key::OpenBracket => 0x1b,
                    Key::Backslash => 0x1c,
                    Key::CloseBracket => 0x1d,
                    Key::Slash | Key::Minus => 0x1f, // Ctrl+_ (undo in readline / Claude Code)
                    Key::Num2 => 0x00,
                    _ => return None,
                };
                with_meta(meta, &[c])
            } else if meta && !mods.shift {
                // Alt+digit / Alt+punctuation, e.g. Alt+. in bash.
                let c = unshifted_char(key)?;
                vec![0x1b, c]
            } else {
                return None;
            }
        }
    };
    Some(bytes)
}

/// xterm modifier parameter: 1 + shift(1) + alt(2) + ctrl(4). 1 means "no modifiers".
fn modifier_param(mods: Modifiers) -> u8 {
    1 + (mods.shift as u8) + 2 * (mods.alt as u8) + 4 * (mods.ctrl as u8)
}

fn with_meta(meta: bool, bytes: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(bytes.len() + 1);
    if meta {
        v.push(0x1b);
    }
    v.extend_from_slice(bytes);
    v
}

/// Arrows, Home, End: `ESC [ X` / `ESC O X` (app cursor mode) / `ESC [ 1 ; m X`.
fn cursor_key(code: u8, m: u8, app_cursor: bool) -> Vec<u8> {
    if m > 1 {
        format!("\x1b[1;{m}{}", code as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', code]
    } else {
        vec![0x1b, b'[', code]
    }
}

/// F1–F4: `ESC O P` or `ESC [ 1 ; m P` with modifiers.
fn ss3_key(code: u8, m: u8) -> Vec<u8> {
    if m > 1 {
        format!("\x1b[1;{m}{}", code as char).into_bytes()
    } else {
        vec![0x1b, b'O', code]
    }
}

/// `ESC [ n ~` or `ESC [ n ; m ~`.
fn tilde_key(n: u8, m: u8) -> Vec<u8> {
    if m > 1 {
        format!("\x1b[{n};{m}~").into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

fn letter(key: Key) -> Option<u8> {
    use Key::*;
    let all = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    all.iter().position(|k| *k == key).map(|i| b'a' + i as u8)
}

fn unshifted_char(key: Key) -> Option<u8> {
    use Key::*;
    Some(match key {
        Num0 => b'0',
        Num1 => b'1',
        Num2 => b'2',
        Num3 => b'3',
        Num4 => b'4',
        Num5 => b'5',
        Num6 => b'6',
        Num7 => b'7',
        Num8 => b'8',
        Num9 => b'9',
        Minus => b'-',
        Equals => b'=',
        Comma => b',',
        Period => b'.',
        Slash => b'/',
        Semicolon => b';',
        Quote => b'\'',
        Backslash => b'\\',
        OpenBracket => b'[',
        CloseBracket => b']',
        Backtick => b'`',
        _ => return None,
    })
}

/// Bytes for pasted text. Newlines become CR (what Enter sends). With bracketed paste on,
/// the text is wrapped in `ESC[200~ … ESC[201~` and any ESC inside is removed so the paste
/// can't end the bracket early.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let mut v = b"\x1b[200~".to_vec();
        v.extend(text.bytes().filter(|b| *b != 0x1b));
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        text.into_bytes()
    }
}

/// Mouse buttons we report to programs that turned mouse reporting on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// What happened with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    /// Moved while the button is held.
    Drag,
}

/// Encode a mouse event for a program in mouse-reporting mode (SGR, UTF-8 or classic X10).
/// `col` and `line` are 0-based viewport cells. Returns `None` if the position can't be
/// encoded in the active format.
pub fn mouse_report(
    button: MouseButton,
    action: MouseAction,
    col: usize,
    line: usize,
    mods: Modifiers,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let mut code: u32 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    if action == MouseAction::Drag {
        code += 32;
    }
    if mods.shift {
        code += 4;
    }
    if mods.alt {
        code += 8;
    }
    if mods.ctrl {
        code += 16;
    }
    let (x, y) = (col as u32 + 1, line as u32 + 1);

    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if action == MouseAction::Release {
            'm'
        } else {
            'M'
        };
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }

    // Classic encoding can't say which button was released.
    if action == MouseAction::Release {
        code = (code & !0b11) | 3;
    }
    let mut v = b"\x1b[M".to_vec();
    v.push((32 + code) as u8);
    if mode.contains(TermMode::UTF8_MOUSE) {
        for n in [x, y] {
            let c = char::from_u32(32 + n)?;
            let mut buf = [0u8; 4];
            v.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    } else {
        if 32 + x > 255 || 32 + y > 255 {
            return None;
        }
        v.push((32 + x) as u8);
        v.push((32 + y) as u8);
    }
    Some(v)
}

/// Focus in / focus out report (mode 1004).
pub fn focus_report(focused: bool) -> &'static [u8] {
    if focused { b"\x1b[I" } else { b"\x1b[O" }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn mods(ctrl: bool, shift: bool, alt: bool) -> Modifiers {
        Modifiers {
            alt,
            ctrl,
            shift,
            mac_cmd: false,
            command: ctrl,
        }
    }

    fn key(k: Key, m: Modifiers) -> Option<Vec<u8>> {
        key_to_bytes(k, m, TermMode::default(), true)
    }

    #[test]
    fn enter_and_shift_enter() {
        assert_eq!(key(Key::Enter, NONE).unwrap(), b"\r");
        assert_eq!(
            key(Key::Enter, mods(false, true, false)).unwrap(),
            SHIFT_ENTER
        );
        assert_eq!(
            key(Key::Enter, mods(false, false, true)).unwrap(),
            b"\x1b\r"
        );
    }

    #[test]
    fn escape_tab_backspace() {
        assert_eq!(key(Key::Escape, NONE).unwrap(), b"\x1b");
        assert_eq!(key(Key::Tab, NONE).unwrap(), b"\t");
        assert_eq!(key(Key::Tab, mods(false, true, false)).unwrap(), b"\x1b[Z");
        assert_eq!(key(Key::Backspace, NONE).unwrap(), b"\x7f");
        assert_eq!(
            key(Key::Backspace, mods(true, false, false)).unwrap(),
            b"\x08"
        );
        assert_eq!(
            key(Key::Backspace, mods(false, false, true)).unwrap(),
            b"\x1b\x7f"
        );
    }

    #[test]
    fn ctrl_letters() {
        let ctrl = mods(true, false, false);
        assert_eq!(key(Key::C, ctrl).unwrap(), [0x03]);
        assert_eq!(key(Key::D, ctrl).unwrap(), [0x04]);
        assert_eq!(key(Key::A, ctrl).unwrap(), [0x01]);
        assert_eq!(key(Key::Z, ctrl).unwrap(), [0x1a]);
        assert_eq!(key(Key::OpenBracket, ctrl).unwrap(), [0x1b]);
        assert_eq!(key(Key::Minus, ctrl).unwrap(), [0x1f]);
        assert_eq!(key(Key::Space, ctrl).unwrap(), [0x00]);
    }

    #[test]
    fn plain_letters_are_left_to_text_events() {
        assert_eq!(key(Key::A, NONE), None);
        assert_eq!(key(Key::A, mods(false, true, false)), None);
        assert_eq!(key(Key::Space, NONE), None);
    }

    #[test]
    fn alt_sends_escape_prefix_except_on_mac() {
        let alt = mods(false, false, true);
        assert_eq!(key(Key::B, alt).unwrap(), b"\x1bb");
        assert_eq!(key(Key::B, mods(false, true, true)).unwrap(), b"\x1bB");
        assert_eq!(key(Key::Period, alt).unwrap(), b"\x1b.");
        assert_eq!(key_to_bytes(Key::B, alt, TermMode::default(), false), None);
    }

    #[test]
    fn arrows_normal_app_and_modified() {
        assert_eq!(key(Key::ArrowUp, NONE).unwrap(), b"\x1b[A");
        let app = TermMode::default() | TermMode::APP_CURSOR;
        assert_eq!(
            key_to_bytes(Key::ArrowUp, NONE, app, true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            key(Key::ArrowLeft, mods(true, false, false)).unwrap(),
            b"\x1b[1;5D"
        );
        assert_eq!(
            key(Key::ArrowRight, mods(false, true, false)).unwrap(),
            b"\x1b[1;2C"
        );
        assert_eq!(key(Key::Home, NONE).unwrap(), b"\x1b[H");
        assert_eq!(key(Key::End, NONE).unwrap(), b"\x1b[F");
    }

    #[test]
    fn tilde_and_function_keys() {
        assert_eq!(key(Key::Delete, NONE).unwrap(), b"\x1b[3~");
        assert_eq!(key(Key::PageUp, NONE).unwrap(), b"\x1b[5~");
        assert_eq!(
            key(Key::PageDown, mods(true, false, false)).unwrap(),
            b"\x1b[6;5~"
        );
        assert_eq!(key(Key::F1, NONE).unwrap(), b"\x1bOP");
        assert_eq!(key(Key::F5, NONE).unwrap(), b"\x1b[15~");
        assert_eq!(
            key(Key::F12, mods(false, true, false)).unwrap(),
            b"\x1b[24;2~"
        );
    }

    #[test]
    fn mac_cmd_is_not_sent() {
        let cmd = Modifiers {
            mac_cmd: true,
            command: true,
            ..NONE
        };
        assert_eq!(key(Key::K, cmd), None);
    }

    #[test]
    fn paste_plain_and_bracketed() {
        assert_eq!(paste_bytes("a\r\nb\nc", false), b"a\rb\rc");
        assert_eq!(
            paste_bytes("hi\x1b[201~x", true),
            b"\x1b[200~hi[201~x\x1b[201~"
        );
    }

    #[test]
    fn mouse_sgr() {
        let mode = TermMode::SGR_MOUSE | TermMode::MOUSE_REPORT_CLICK;
        let r = mouse_report(MouseButton::Left, MouseAction::Press, 0, 0, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[<0;1;1M");
        let r = mouse_report(MouseButton::Left, MouseAction::Release, 4, 2, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[<0;5;3m");
        let r = mouse_report(MouseButton::WheelDown, MouseAction::Press, 9, 9, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[<65;10;10M");
        let r = mouse_report(MouseButton::Left, MouseAction::Drag, 1, 1, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[<32;2;2M");
    }

    #[test]
    fn mouse_classic() {
        let mode = TermMode::MOUSE_REPORT_CLICK;
        let r = mouse_report(MouseButton::Left, MouseAction::Press, 0, 0, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[M\x20\x21\x21");
        let r = mouse_report(MouseButton::Right, MouseAction::Release, 0, 0, NONE, mode).unwrap();
        assert_eq!(r, b"\x1b[M\x23\x21\x21");
        assert_eq!(
            mouse_report(MouseButton::Left, MouseAction::Press, 300, 0, NONE, mode),
            None
        );
    }

    #[test]
    fn focus_reports() {
        assert_eq!(focus_report(true), b"\x1b[I");
        assert_eq!(focus_report(false), b"\x1b[O");
    }
}
