//! Reading a file for the code viewer.

use std::io;
use std::ops::Range;
use std::path::Path;

/// Bigger files are shown without colors.
pub const HIGHLIGHT_LIMIT: u64 = 2 * 1024 * 1024;
/// Bigger files aren't shown at all (they'd only cost memory).
pub const SHOW_LIMIT: u64 = 20 * 1024 * 1024;
pub const TAB_WIDTH: usize = 4;

#[derive(Debug, PartialEq)]
pub enum Content {
    Text(TextFile),
    Binary { size: u64 },
    TooLarge { size: u64 },
    Missing,
    Error(String),
}

#[derive(Debug, PartialEq)]
pub struct TextFile {
    /// Tabs expanded, line endings removed, lines joined with '\n'.
    pub text: String,
    /// Byte range of each line in `text`.
    pub lines: Vec<Range<usize>>,
    /// Characters in the longest line.
    pub longest: usize,
    /// Small enough to color.
    pub highlight: bool,
}

impl TextFile {
    pub fn line(&self, i: usize) -> &str {
        &self.text[self.lines[i].clone()]
    }
}

pub fn load(path: &Path) -> Content {
    load_with_limits(path, HIGHLIGHT_LIMIT, SHOW_LIMIT)
}

fn load_with_limits(path: &Path, highlight_limit: u64, show_limit: u64) -> Content {
    let size = match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => return Content::Error("That's a folder, not a file.".into()),
        Ok(m) => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Content::Missing,
        Err(e) => return Content::Error(e.to_string()),
    };
    if size > show_limit {
        return Content::TooLarge { size };
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Content::Missing,
        Err(e) => return Content::Error(e.to_string()),
    };
    // Same test git uses: a NUL byte near the start means binary.
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return Content::Binary {
            size: bytes.len() as u64,
        };
    }
    let raw = String::from_utf8_lossy(&bytes);
    let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let mut file = text_file(raw);
    file.highlight = bytes.len() as u64 <= highlight_limit;
    Content::Text(file)
}

fn text_file(raw: &str) -> TextFile {
    let mut text = String::with_capacity(raw.len());
    let mut lines = Vec::new();
    let mut longest = 0;
    let body = raw.strip_suffix('\n').unwrap_or(raw);
    for (i, line) in body.split('\n').enumerate() {
        if i > 0 {
            text.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        let start = text.len();
        let mut col = 0;
        for c in line.chars() {
            if c == '\t' {
                let spaces = TAB_WIDTH - col % TAB_WIDTH;
                text.extend(std::iter::repeat_n(' ', spaces));
                col += spaces;
            } else {
                text.push(c);
                col += 1;
            }
        }
        longest = longest.max(col);
        lines.push(start..text.len());
    }
    TextFile {
        text,
        lines,
        longest,
        highlight: true,
    }
}

/// "12 bytes", "3.4 KB", "1.2 MB", "2.0 GB".
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return if bytes == 1 {
            "1 byte".into()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    fn text(t: &TempDir, name: &str, bytes: &[u8]) -> TextFile {
        let path = t.path().join(name);
        fs::write(&path, bytes).unwrap();
        match load(&path) {
            Content::Text(f) => f,
            other => panic!("{other:?}"),
        }
    }

    fn lines(f: &TextFile) -> Vec<&str> {
        (0..f.lines.len()).map(|i| f.line(i)).collect()
    }

    #[test]
    fn lines_split_on_lf_and_crlf_without_a_last_empty_line() {
        let t = TempDir::new("load-lines");
        let f = text(&t, "a.txt", b"one\r\ntwo\nthree\n");
        assert_eq!(lines(&f), ["one", "two", "three"]);
        assert!(f.highlight);
        assert_eq!(f.longest, 5);
    }

    #[test]
    fn an_empty_file_has_one_empty_line() {
        let t = TempDir::new("load-empty");
        assert_eq!(lines(&text(&t, "e.txt", b"")), [""]);
    }

    #[test]
    fn tabs_become_spaces_up_to_the_next_stop() {
        let t = TempDir::new("load-tabs");
        let f = text(&t, "t.go", b"\tx\na\tb\nabcd\te");
        assert_eq!(lines(&f), ["    x", "a   b", "abcd    e"]);
        assert_eq!(f.longest, 9);
    }

    #[test]
    fn bom_is_dropped_and_bad_utf8_is_replaced() {
        let t = TempDir::new("load-utf8");
        assert_eq!(lines(&text(&t, "b.txt", b"\xEF\xBB\xBFhi")), ["hi"]);
        assert_eq!(lines(&text(&t, "c.txt", b"caf\xE9")), ["caf\u{FFFD}"]);
    }

    #[test]
    fn longest_counts_characters_not_bytes() {
        let t = TempDir::new("load-chars");
        assert_eq!(text(&t, "u.txt", "héllo\nab".as_bytes()).longest, 5);
    }

    #[test]
    fn nul_bytes_mean_binary() {
        let t = TempDir::new("load-bin");
        let path = t.path().join("a.png");
        fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert_eq!(load(&path), Content::Binary { size: 16 });
    }

    #[test]
    fn big_files_skip_colors_and_huge_ones_are_not_read() {
        let t = TempDir::new("load-big");
        let path = t.path().join("big.txt");
        fs::write(&path, "x".repeat(100)).unwrap();
        match load_with_limits(&path, 50, 1000) {
            Content::Text(f) => assert!(!f.highlight),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            load_with_limits(&path, 10, 50),
            Content::TooLarge { size: 100 }
        );
    }

    #[test]
    fn missing_files_and_folders() {
        let t = TempDir::new("load-missing");
        assert_eq!(load(&t.path().join("gone.rs")), Content::Missing);
        assert!(matches!(load(t.path()), Content::Error(_)));
    }

    #[test]
    fn sizes_read_nicely() {
        assert_eq!(format_size(12), "12 bytes");
        assert_eq!(format_size(1), "1 byte");
        assert_eq!(format_size(3_500), "3.4 KB");
        assert_eq!(format_size(1_250_000), "1.2 MB");
        assert_eq!(format_size(2_147_483_648), "2.0 GB");
    }
}
