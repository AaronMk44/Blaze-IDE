//! SSH mode: saved servers, their sessions and snippets.

pub mod askpass;
pub mod command;
pub mod form;
pub mod secret;
pub mod token;

/// A snippet as keystrokes: each line, then Enter. No bracketed-paste markers, so the
/// shell runs it at once. Empty lines at the end are dropped; ones inside are kept.
pub fn run_bytes(command: &str) -> Vec<u8> {
    let mut lines: Vec<&str> = command
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let mut bytes = Vec::with_capacity(command.len() + 1);
    for line in lines {
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\r');
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_bytes_cases() {
        assert_eq!(run_bytes("df -h"), b"df -h\r");
        assert_eq!(
            run_bytes("cd /srv\r\n./deploy.sh\r\n"),
            b"cd /srv\r./deploy.sh\r"
        );
        assert_eq!(run_bytes("a\n\nb\n\n"), b"a\r\rb\r");
    }
}
