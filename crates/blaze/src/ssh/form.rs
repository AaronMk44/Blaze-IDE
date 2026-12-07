//! The server and snippet forms: what was typed, and the checks before saving.

use crate::config::{Server, ServerFields, Snippet, SnippetFields};

const BAD_HOST: &str = "The address can't start with - or contain spaces or @.";
const BAD_USER: &str = "The user can't start with - or contain spaces or @.";

/// The Add/Edit server form. No `Debug`: it holds a typed password.
pub struct ServerForm {
    /// The server being edited; none when adding.
    pub editing: Option<String>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub user: String,
    /// A new password to save; empty keeps what is saved.
    pub password: String,
    /// Editing a server that has a saved password.
    pub has_saved: bool,
    /// Remove the saved password on save.
    pub clear_saved: bool,
    pub error: Option<String>,
    /// Put the keyboard in the Name field on the next frame.
    pub focus_name: bool,
}

impl ServerForm {
    pub fn new() -> Self {
        Self {
            editing: None,
            name: String::new(),
            host: String::new(),
            port: "22".into(),
            user: String::new(),
            password: String::new(),
            has_saved: false,
            clear_saved: false,
            error: None,
            focus_name: true,
        }
    }

    /// The form for an existing server. The password itself is never filled in.
    pub fn edit(server: &Server, has_saved: bool) -> Self {
        Self {
            editing: Some(server.id.clone()),
            name: server.name.clone(),
            host: server.host.clone(),
            port: server.port.to_string(),
            user: server.user.clone(),
            has_saved,
            ..Self::new()
        }
    }

    /// The fields to save, or the message to show.
    pub fn check(&self) -> Result<ServerFields, String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err("Give the server a name.".into());
        }
        let host = self.host.trim();
        check_host(host)?;
        let port = match self.port.trim().parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => return Err("The port is a number from 1 to 65535.".into()),
        };
        let user = self.user.trim();
        check_user(user)?;
        Ok(ServerFields {
            name: name.to_owned(),
            host: host.to_owned(),
            port,
            user: user.to_owned(),
        })
    }
}

/// Something ssh could read as an option, or as more than one argument.
fn unsafe_word(text: &str) -> bool {
    text.starts_with('-')
        || text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '@')
}

/// The host as ssh gets it: never empty, never an option, one word.
pub fn check_host(host: &str) -> Result<(), &'static str> {
    if host.is_empty() {
        return Err("Enter the server's address.");
    }
    if unsafe_word(host) {
        return Err(BAD_HOST);
    }
    Ok(())
}

/// The user as ssh gets it (`user@host`): never empty, never an option, no `@`.
pub fn check_user(user: &str) -> Result<(), &'static str> {
    if user.is_empty() {
        return Err("Enter the user to log in as.");
    }
    if unsafe_word(user) {
        return Err(BAD_USER);
    }
    Ok(())
}

/// The Add/Edit snippet form.
pub struct SnippetForm {
    /// The snippet being edited; none when adding.
    pub editing: Option<String>,
    pub name: String,
    pub command: String,
    /// The server it's for; none means every server.
    pub server: Option<String>,
    pub error: Option<String>,
    /// Put the keyboard in the Name field on the next frame.
    pub focus_name: bool,
}

impl SnippetForm {
    pub fn new(server: Option<String>) -> Self {
        Self {
            editing: None,
            name: String::new(),
            command: String::new(),
            server,
            error: None,
            focus_name: true,
        }
    }

    pub fn edit(s: &Snippet) -> Self {
        Self {
            editing: Some(s.id.clone()),
            name: s.name.clone(),
            command: s.command.clone(),
            server: s.server.clone(),
            error: None,
            focus_name: true,
        }
    }

    /// The fields to save, or the message to show.
    pub fn check(&self) -> Result<SnippetFields, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give the snippet a name.".into());
        }
        if self.command.trim().is_empty() {
            return Err("Enter the command to run.".into());
        }
        Ok(SnippetFields {
            name: name.to_owned(),
            command: self.command.trim_end().to_owned(),
            server: self.server.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_user_that_could_be_options_are_refused() {
        for bad in [
            "",
            "-oProxyCommand=x",
            "-p",
            "web 01",
            "a\tb",
            "web\n01",
            "a@b",
            "a\u{1b}b",
        ] {
            assert!(check_host(bad).is_err(), "{bad:?}");
            assert!(check_user(bad).is_err(), "{bad:?}");
        }
        assert!(check_host("203.0.113.10").is_ok());
        assert!(check_host("web-01.example.com").is_ok());
        assert!(check_host("2001:db8::1").is_ok());
        assert!(check_user("deploy").is_ok());
        assert!(check_user("deploy.bot_1").is_ok());
    }

    #[test]
    fn form_trims_and_refuses_inner_spaces() {
        let mut f = ServerForm::new();
        (f.name, f.host, f.user) = (
            " web-01 ".into(),
            " 203.0.113.10 ".into(),
            " deploy ".into(),
        );
        let fields = f.check().unwrap();
        assert_eq!(
            (
                fields.name.as_str(),
                fields.host.as_str(),
                fields.port,
                fields.user.as_str()
            ),
            ("web-01", "203.0.113.10", 22, "deploy")
        );
        f.host = "203.0.113.10 -p 2222".into();
        assert_eq!(
            f.check().unwrap_err(),
            "The address can't start with - or contain spaces or @."
        );
        f.host = "203.0.113.10".into();
        f.user = "deploy\nroot".into();
        assert_eq!(
            f.check().unwrap_err(),
            "The user can't start with - or contain spaces or @."
        );
    }

    fn filled() -> ServerForm {
        let mut f = ServerForm::new();
        (f.name, f.host, f.user) = ("web-01".into(), "203.0.113.10".into(), "deploy".into());
        f
    }

    #[test]
    fn form_errors_name_the_field() {
        let mut f = filled();
        f.name = "  ".into();
        assert_eq!(f.check().unwrap_err(), "Give the server a name.");
        let mut f = filled();
        f.host = String::new();
        assert_eq!(f.check().unwrap_err(), "Enter the server's address.");
        for port in ["0", "70000", "x", ""] {
            let mut f = filled();
            f.port = port.into();
            assert_eq!(
                f.check().unwrap_err(),
                "The port is a number from 1 to 65535.",
                "{port:?}"
            );
        }
        let mut f = filled();
        f.port = " 2222 ".into();
        assert_eq!(f.check().unwrap().port, 2222);
        let mut f = filled();
        f.user = String::new();
        assert_eq!(f.check().unwrap_err(), "Enter the user to log in as.");
    }

    #[test]
    fn editing_fills_the_form_without_the_password() {
        let server = Server {
            id: "s1".into(),
            name: "web-01".into(),
            host: "203.0.113.10".into(),
            port: 2222,
            user: "deploy".into(),
        };
        let f = ServerForm::edit(&server, true);
        assert_eq!(f.editing.as_deref(), Some("s1"));
        assert_eq!(f.port, "2222");
        assert!(f.password.is_empty() && f.has_saved && !f.clear_saved);
        assert_eq!(ServerForm::new().port, "22");
    }

    #[test]
    fn snippet_form_checks() {
        let mut f = SnippetForm::new(None);
        f.command = "df -h".into();
        assert_eq!(f.check().unwrap_err(), "Give the snippet a name.");
        f.name = " Disk space ".into();
        f.command = "  \n".into();
        assert_eq!(f.check().unwrap_err(), "Enter the command to run.");
        f.command = "df -h\n".into();
        let fields = f.check().unwrap();
        assert_eq!(fields.name, "Disk space");
        assert_eq!(fields.command, "df -h");
        assert_eq!(fields.server, None);
        let f = SnippetForm::new(Some("s1".into()));
        assert_eq!(f.server.as_deref(), Some("s1"));
    }
}
