//! The ssh command for a server, run in a Blaze terminal.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use blaze_term::TerminalOptions;

use super::askpass::{HOST_VAR, MODE_VAR, SERVER_VAR, TOKEN_VAR, USER_VAR};
use crate::config::Server;

/// What ssh needs to use Blaze as its password helper. Never the password itself.
pub struct Helper {
    /// blaze.exe.
    pub exe: PathBuf,
    pub server_id: String,
    /// The connection's one-use token name.
    pub token: String,
}

/// Windows' own ssh (`%SystemRoot%\System32\OpenSSH\ssh.exe`), else `ssh` on PATH.
pub fn ssh_program() -> String {
    pick_ssh(std::env::var_os("SystemRoot").as_deref(), &|p| p.is_file())
}

/// [`ssh_program`] with the lookups passed in.
pub fn pick_ssh(system_root: Option<&OsStr>, exists: &dyn Fn(&Path) -> bool) -> String {
    if cfg!(windows)
        && let Some(root) = system_root
    {
        let ssh = Path::new(root)
            .join("System32")
            .join("OpenSSH")
            .join("ssh.exe");
        if exists(&ssh) {
            return ssh.to_string_lossy().into_owned();
        }
    }
    "ssh".to_owned()
}

/// The terminal running ssh to `server`. The host and user were checked by the form, and
/// `--` ends the options, so neither can be read as an option.
pub fn ssh_options(program: String, server: &Server, helper: Option<&Helper>) -> TerminalOptions {
    let args = [
        "-p",
        &server.port.to_string(),
        // Notice a dropped connection in about a minute and a half instead of freezing.
        "-o",
        "ServerAliveInterval=30",
        "-o",
        "ServerAliveCountMax=3",
        "--",
        &format!("{}@{}", server.user, server.host),
    ]
    .map(str::to_owned)
    .to_vec();
    let mut env = HashMap::new();
    if let Some(h) = helper {
        env.insert("SSH_ASKPASS".into(), h.exe.to_string_lossy().into_owned());
        env.insert("SSH_ASKPASS_REQUIRE".into(), "force".into());
        env.insert(MODE_VAR.into(), "1".into());
        env.insert(SERVER_VAR.into(), h.server_id.clone());
        env.insert(TOKEN_VAR.into(), h.token.clone());
        // So the helper gives the password only to this server's own login question.
        env.insert(USER_VAR.into(), server.user.clone());
        env.insert(HOST_VAR.into(), server.host.clone());
    }
    TerminalOptions {
        program: Some(program),
        args,
        cwd: dirs::home_dir(),
        env,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web01() -> Server {
        Server {
            id: "s1".into(),
            name: "web-01".into(),
            host: "203.0.113.10".into(),
            port: 2222,
            user: "deploy".into(),
        }
    }

    #[test]
    fn the_command_line_ends_options_before_the_destination() {
        let o = ssh_options("ssh".into(), &web01(), None);
        assert_eq!(o.program.as_deref(), Some("ssh"));
        assert_eq!(
            o.args,
            [
                "-p",
                "2222",
                "-o",
                "ServerAliveInterval=30",
                "-o",
                "ServerAliveCountMax=3",
                "--",
                "deploy@203.0.113.10"
            ]
        );
        assert!(o.env.is_empty());
    }

    #[test]
    fn helper_variables_only_with_a_saved_password() {
        let h = Helper {
            exe: "C:/Program Files/Blaze/blaze.exe".into(),
            server_id: "s1".into(),
            token: "Local\\Blaze-SSH-1".into(),
        };
        let o = ssh_options("ssh".into(), &web01(), Some(&h));
        let mut keys: Vec<_> = o.env.keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "BLAZE_SSH_ASKPASS",
                "BLAZE_SSH_HOST",
                "BLAZE_SSH_SERVER",
                "BLAZE_SSH_TOKEN",
                "BLAZE_SSH_USER",
                "SSH_ASKPASS",
                "SSH_ASKPASS_REQUIRE"
            ]
        );
        assert_eq!(o.env["SSH_ASKPASS"], "C:/Program Files/Blaze/blaze.exe");
        assert_eq!(o.env["SSH_ASKPASS_REQUIRE"], "force");
        assert_eq!(o.env["BLAZE_SSH_ASKPASS"], "1");
        assert_eq!(o.env["BLAZE_SSH_SERVER"], "s1");
        assert_eq!(o.env["BLAZE_SSH_TOKEN"], "Local\\Blaze-SSH-1");
        assert_eq!(o.env["BLAZE_SSH_USER"], "deploy");
        assert_eq!(o.env["BLAZE_SSH_HOST"], "203.0.113.10");
        assert_eq!(
            o.args.last().map(String::as_str),
            Some("deploy@203.0.113.10")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_ssh_is_preferred() {
        let root = std::ffi::OsStr::new("C:\\Windows");
        assert_eq!(
            pick_ssh(Some(root), &|_| true),
            "C:\\Windows\\System32\\OpenSSH\\ssh.exe"
        );
        assert_eq!(pick_ssh(Some(root), &|_| false), "ssh");
        assert_eq!(pick_ssh(None, &|_| true), "ssh");
    }
}
