//! `blaze.exe` as ssh's password helper (`SSH_ASKPASS`).
//!
//! ssh runs the helper with its question as the only argument and reads the answer from
//! its output. Blaze sets [`MODE_VAR`] for ssh, so `main` sees it before any window opens.
//! A password question gets the saved password once per connection; every other
//! question is asked in the terminal (ssh's console), and the typed line is the answer.

use std::io::{self, Write};

use super::{secret, token};

/// Set to "1" in ssh's environment: blaze.exe started with it is the helper.
pub const MODE_VAR: &str = "BLAZE_SSH_ASKPASS";
/// The server's id, to find its saved password.
pub const SERVER_VAR: &str = "BLAZE_SSH_SERVER";
/// The connection's one-use token (see [`token`]).
pub const TOKEN_VAR: &str = "BLAZE_SSH_TOKEN";
/// The server's user and host: the saved password is only for their login.
pub const USER_VAR: &str = "BLAZE_SSH_USER";
pub const HOST_VAR: &str = "BLAZE_SSH_HOST";

/// How to answer one question.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Give the saved password.
    Saved,
    /// Ask in the terminal, showing what is typed or not.
    Ask { echo: bool },
}

/// ssh's password questions end in "password:" (password and keyboard-interactive logins).
pub fn is_password_question(prompt: &str) -> bool {
    prompt.trim().to_lowercase().ends_with("password:")
}

/// Whether `prompt` asks for `user`'s password on `host`: `user@host's password:`
/// (password login) or `(user@host) Password:` (keyboard-interactive). A jump host from
/// `~/.ssh/config` logs in through the same helper; its questions name another host.
/// ssh lowercases the host and cuts the user to 30 bytes and the host to 128.
fn asks_for_this_server(prompt: &str, user: &str, host: &str) -> bool {
    if user.is_empty() || host.is_empty() || !is_password_question(prompt) {
        return false;
    }
    let login = format!("{}@{}", cut(user, 30), cut(host, 128)).to_lowercase();
    let prompt = prompt.trim().to_lowercase();
    prompt.starts_with(&format!("{login}'s ")) || prompt.starts_with(&format!("({login}) "))
}

/// The start of `text`, at most `max` bytes, not splitting a letter.
fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// How to answer `prompt`. `take_token` is called only for this server's password
/// question, and the saved password goes out only when it returns true (the first time
/// per connection).
/// Typing shows only for yes/no questions (trusting a new server); everything else is
/// typed hidden, so a secret question Blaze doesn't recognize never shows on screen.
pub fn decide(prompt: &str, user: &str, host: &str, take_token: impl FnOnce() -> bool) -> Answer {
    if asks_for_this_server(prompt, user, host) && take_token() {
        return Answer::Saved;
    }
    Answer::Ask {
        echo: prompt.to_lowercase().contains("yes/no"),
    }
}

/// The helper process's `main`. Returns its exit code.
pub fn run() -> i32 {
    let prompt = std::env::args_os()
        .nth(1)
        .map(|a| a.to_string_lossy().into_owned())
        .unwrap_or_default();
    let server = std::env::var(SERVER_VAR).unwrap_or_default();
    let token_name = std::env::var(TOKEN_VAR).unwrap_or_default();
    let user = std::env::var(USER_VAR).unwrap_or_default();
    let host = std::env::var(HOST_VAR).unwrap_or_default();
    // ssh reads the answer from this pipe. Keep a copy before attaching to the console,
    // which may change what "standard output" means.
    let out = match answer_pipe() {
        Ok(out) => out,
        Err(e) => return failed(&e),
    };
    let answer = match decide(&prompt, &user, &host, || {
        !token_name.is_empty() && token::take(&token_name)
    }) {
        Answer::Saved => match secret::read(&secret::target(&server)) {
            Ok(Some(password)) => Ok(password),
            // Removed meanwhile, or unreadable: ask instead.
            _ => ask_in_console(&prompt, false),
        },
        Answer::Ask { echo } => ask_in_console(&prompt, echo),
    };
    let sent = answer.and_then(|mut line| {
        line.push('\n');
        let mut out = out;
        let result = out.write_all(line.as_bytes()).and_then(|()| out.flush());
        line.clear();
        result
    });
    match sent {
        Ok(()) => 0,
        Err(e) => failed(&e),
    }
}

fn failed(e: &io::Error) -> i32 {
    eprintln!("Blaze couldn't ask ssh's question in this terminal: {e}");
    1
}

#[cfg(windows)]
fn answer_pipe() -> io::Result<std::fs::File> {
    use std::os::windows::io::AsHandle;
    Ok(io::stdout().as_handle().try_clone_to_owned()?.into())
}

#[cfg(not(windows))]
fn answer_pipe() -> io::Result<std::fs::File> {
    use std::os::fd::AsFd;
    Ok(io::stdout().as_fd().try_clone_to_owned()?.into())
}

/// Show `prompt` in ssh's console (Blaze's terminal) and read the typed line.
#[cfg(windows)]
fn ask_in_console(prompt: &str, echo: bool) -> io::Result<String> {
    use std::fs::OpenOptions;
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, ENABLE_ECHO_INPUT, GetConsoleMode, SetConsoleMode,
    };

    // A release blaze.exe has no console of its own; a debug one already has ssh's.
    // SAFETY: no pointers.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_ACCESS_DENIED as i32) {
            return Err(e);
        }
    }
    let conout = OpenOptions::new().read(true).write(true).open("CONOUT$")?;
    let conin = OpenOptions::new().read(true).write(true).open("CONIN$")?;
    write_console(&conout, prompt)?;
    let input = conin.as_raw_handle();
    let mut mode = 0;
    // SAFETY: a console input handle and a valid out pointer.
    if unsafe { GetConsoleMode(input, &mut mode) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: as above.
    if !echo && unsafe { SetConsoleMode(input, mode & !ENABLE_ECHO_INPUT) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let line = read_console_line(&conin);
    if !echo {
        // SAFETY: as above.
        unsafe { SetConsoleMode(input, mode) };
        write_console(&conout, "\r\n")?;
    }
    line
}

#[cfg(windows)]
fn write_console(conout: &std::fs::File, text: &str) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::WriteConsoleW;

    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut done = 0;
    while done < wide.len() {
        let rest = &wide[done..];
        let mut written = 0;
        // SAFETY: `rest` is valid for its length; `written` is a valid out pointer.
        let ok = unsafe {
            WriteConsoleW(
                conout.as_raw_handle(),
                rest.as_ptr(),
                rest.len().min(u32::MAX as usize) as u32,
                &mut written,
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        done += written as usize;
    }
    Ok(())
}

/// One typed line, without its line ending.
#[cfg(windows)]
fn read_console_line(conin: &std::fs::File) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::ReadConsoleW;

    let mut line: Vec<u16> = Vec::new();
    let mut chunk = [0u16; 256];
    loop {
        let mut read = 0;
        // SAFETY: `chunk` is writable for its length; `read` is a valid out pointer.
        let ok = unsafe {
            ReadConsoleW(
                conin.as_raw_handle(),
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "no answer typed",
            ));
        }
        line.extend_from_slice(&chunk[..read as usize]);
        if let Some(end) = line.iter().position(|&c| c == u16::from(b'\n')) {
            line.truncate(end);
            if line.last() == Some(&u16::from(b'\r')) {
                line.pop();
            }
            let text = String::from_utf16_lossy(&line);
            line.fill(0);
            return Ok(text);
        }
    }
}

#[cfg(not(windows))]
fn ask_in_console(_prompt: &str, _echo: bool) -> io::Result<String> {
    // Never used: passwords aren't saved off Windows, so ssh asks in the terminal itself.
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "deploy";
    const HOST: &str = "web-01";

    const HOST_KEY: &str = "The authenticity of host '203.0.113.10 (203.0.113.10)' can't be established.\nED25519 key fingerprint is SHA256:abc.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";

    #[test]
    fn which_questions_are_password_questions() {
        assert!(is_password_question("deploy@203.0.113.10's password: "));
        assert!(is_password_question("(deploy@203.0.113.10) Password:"));
        assert!(is_password_question("deploy@web-01's PASSWORD:\n"));
        assert!(!is_password_question(
            "Enter passphrase for key 'C:\\Users\\x/.ssh/id_ed25519': "
        ));
        assert!(!is_password_question(HOST_KEY));
        assert!(!is_password_question("Verification code: "));
        assert!(!is_password_question(
            "Your password has expired. Continue? "
        ));
    }

    #[test]
    fn only_password_questions_use_the_token() {
        let mut used = false;
        let answer = decide(HOST_KEY, USER, HOST, || {
            used = true;
            true
        });
        assert_eq!(answer, Answer::Ask { echo: true });
        assert!(!used);
        assert_eq!(
            decide("Verification code: ", USER, HOST, || true),
            Answer::Ask { echo: false }
        );
        assert_eq!(
            decide("deploy@web-01's password: ", USER, HOST, || false),
            Answer::Ask { echo: false }
        );
        assert_eq!(
            decide("deploy@web-01's password: ", USER, HOST, || true),
            Answer::Saved
        );
    }

    /// With `ProxyJump` in `~/.ssh/config`, the jump host logs in first through the same
    /// helper. Its password question must not get (or use up) this server's password.
    #[test]
    fn a_jump_hosts_password_question_never_gets_the_saved_password() {
        let mut used = false;
        let answer = decide("deploy@bastion's password: ", USER, HOST, || {
            used = true;
            true
        });
        assert_eq!(answer, Answer::Ask { echo: false });
        assert!(!used, "the jump host must not use up the token");
        assert_eq!(
            decide("(deploy@bastion) Password:", USER, HOST, || true),
            Answer::Ask { echo: false }
        );
        // Another user on the same host isn't this server's login either.
        assert_eq!(
            decide("root@web-01's password: ", USER, HOST, || true),
            Answer::Ask { echo: false }
        );
        // This server's own questions, in both login styles; ssh lowercases the host.
        assert_eq!(
            decide("deploy@web-01's password: ", USER, HOST, || true),
            Answer::Saved
        );
        assert_eq!(
            decide("(deploy@web-01) Password:", USER, HOST, || true),
            Answer::Saved
        );
        assert_eq!(
            decide(
                "deploy@web-01.example.com's password: ",
                USER,
                "Web-01.Example.com",
                || true
            ),
            Answer::Saved
        );
        // ssh cuts the user to 30 bytes in the question.
        let long = "a".repeat(40);
        let prompt = format!("{}@web-01's password: ", &long[..30]);
        assert_eq!(decide(&prompt, &long, HOST, || true), Answer::Saved);
    }

    #[cfg(windows)]
    #[test]
    fn saved_password_only_for_the_first_password_question() {
        use crate::ssh::token::{Token, take};
        let token = Token::create().unwrap();
        let ask = |prompt| decide(prompt, USER, HOST, || take(token.name()));
        assert_eq!(ask(HOST_KEY), Answer::Ask { echo: true });
        assert_eq!(
            ask("deploy@bastion's password: "),
            Answer::Ask { echo: false }
        );
        assert_eq!(ask("deploy@web-01's password: "), Answer::Saved);
        assert_eq!(
            ask("deploy@web-01's password: "),
            Answer::Ask { echo: false }
        );
        assert_eq!(
            ask("(deploy@web-01) Password:"),
            Answer::Ask { echo: false }
        );
    }
}
