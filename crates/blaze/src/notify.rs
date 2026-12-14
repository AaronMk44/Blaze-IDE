//! Desktop notifications when a Claude session needs you or finishes.
//!
//! Windows: a toast, which tells Blaze when it is clicked. macOS: `osascript`. Linux:
//! `notify-send` if it is installed. Elsewhere, or if that fails, the taskbar flash still
//! tells you.

use std::path::Path;

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::status::Alert;

/// Blaze's AppUserModelID on Windows. `installer/blaze.iss` gives the Start menu shortcut
/// the same ID (Windows shows a toast only for an ID a shortcut has). Change both together.
pub const APP_ID: &str = "Blaze.IDE";

/// A notification's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub body: String,
}

/// The text for `alert`: the project name above "Claude needs you: <session title>".
pub fn note(alert: Alert, project: &str, session: &str) -> Note {
    let what = match alert {
        Alert::NeedsYou => "Claude needs you",
        Alert::Finished => "Claude finished",
    };
    Note {
        title: project.to_owned(),
        body: format!("{what}: {session}"),
    }
}

/// Whether `exe` runs from an installed copy (the setup's uninstaller sits beside it).
/// Only Windows has a setup.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn installed(exe: &Path) -> bool {
    exe.parent()
        .is_some_and(|dir| dir.join("unins000.exe").is_file())
}

/// Give this process Blaze's AppUserModelID, so its window groups with the Start menu
/// shortcut on the taskbar. Only for an installed copy: a build run from `target\` has no
/// shortcut. Call before the window exists.
pub fn use_app_id() {
    #[cfg(windows)]
    if std::env::current_exe().is_ok_and(|exe| installed(&exe)) {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let wide: Vec<u16> = APP_ID.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
        let result = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
        if result != 0 {
            log::warn!("couldn't set Blaze's app ID: {result:#x}");
        }
    }
}

/// A notification that was clicked: show this session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clicked {
    pub project: String,
    pub session: String,
}

/// Shows notifications and collects clicks on them.
pub struct Notifier {
    ctx: egui::Context,
    tx: Sender<Clicked>,
    rx: Receiver<Clicked>,
    #[cfg_attr(not(windows), allow(dead_code))]
    app_id: String,
}

impl Notifier {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = unbounded();
        Self {
            ctx,
            tx,
            rx,
            app_id: app_id(),
        }
    }

    /// Show `note` without waiting for it. A click on it reports `project` and `session`
    /// (Windows only).
    pub fn show(&self, note: Note, project: &str, session: &str) {
        let clicked = Clicked {
            project: project.to_owned(),
            session: session.to_owned(),
        };
        let (ctx, tx) = (self.ctx.clone(), self.tx.clone());
        #[cfg(windows)]
        let app_id = self.app_id.clone();
        let spawned = std::thread::Builder::new()
            .name("notification".into())
            .spawn(move || {
                // A toast can be clicked more than once (popup, then Action Center).
                let on_click = move || {
                    let _ = tx.send(clicked.clone());
                    ctx.request_repaint();
                };
                #[cfg(windows)]
                show_toast(&app_id, &note, on_click);
                #[cfg(not(windows))]
                {
                    drop(on_click);
                    show_with_command(&note);
                }
            });
        if let Err(e) = spawned {
            log::warn!("couldn't show a notification: {e}");
        }
    }

    /// The next notification clicked since the last call.
    pub fn clicked(&self) -> Option<Clicked> {
        self.rx.try_recv().ok()
    }
}

/// The ID toasts are sent under: Blaze's own when installed, else PowerShell's (a copy run
/// from `target\` has no shortcut, and Windows drops toasts from unknown IDs).
fn app_id() -> String {
    #[cfg(windows)]
    if !std::env::current_exe().is_ok_and(|exe| installed(&exe)) {
        return tauri_winrt_notification::Toast::POWERSHELL_APP_ID.to_owned();
    }
    APP_ID.to_owned()
}

#[cfg(windows)]
fn show_toast(app_id: &str, note: &Note, on_click: impl Fn() + Send + 'static) {
    use tauri_winrt_notification::Toast;
    let shown = Toast::new(app_id)
        .title(&note.title)
        .text1(&note.body)
        .sound(None)
        .on_activated(move |_| {
            on_click();
            Ok(())
        })
        .show();
    if let Err(e) = shown {
        log::warn!("couldn't show a notification: {e}");
    }
}

#[cfg(not(windows))]
fn show_with_command(note: &Note) {
    use std::process::{Command, Stdio};
    let mut command = if cfg!(target_os = "macos") {
        let script = format!(
            "display notification {} with title {}",
            applescript_string(&note.body),
            applescript_string(&note.title)
        );
        let mut c = Command::new("osascript");
        c.args(["-e", &script]);
        c
    } else {
        let Some(program) = blaze_term::command::find_program("notify-send") else {
            return;
        };
        let mut c = Command::new(program);
        c.args(["--app-name=Blaze", &note.title, &note.body]);
        c
    };
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(e) = status {
        log::warn!("couldn't show a notification: {e}");
    }
}

/// `s` as an AppleScript string literal.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Alert;
    use crate::testutil::TempDir;

    #[test]
    fn the_text_names_the_project_and_the_session() {
        let n = note(Alert::NeedsYou, "web-app", "Fix the login form");
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("web-app", "Claude needs you: Fix the login form")
        );
        let n = note(Alert::Finished, "web-app", "Fix the login form");
        assert_eq!(n.body, "Claude finished: Fix the login form");
    }

    #[test]
    fn an_install_is_told_by_its_uninstaller() {
        let dir = TempDir::new("installed");
        let exe = dir.path().join("blaze.exe");
        assert!(!installed(&exe));
        std::fs::write(dir.path().join("unins000.exe"), "").unwrap();
        assert!(installed(&exe));
    }

    #[test]
    fn the_installer_gives_the_shortcut_blazes_app_id() {
        let iss = include_str!("../../../installer/blaze.iss");
        assert!(iss.contains(&format!("AppUserModelID: \"{APP_ID}\"")));
    }

    #[test]
    fn applescript_text_is_quoted() {
        assert_eq!(
            applescript_string(r#"say "hi" \ bye"#),
            r#""say \"hi\" \\ bye""#
        );
    }
}
