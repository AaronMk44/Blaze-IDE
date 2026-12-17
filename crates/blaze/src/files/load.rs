//! Reading a file for the code viewer.

use std::io;
use std::ops::Range;
use std::path::Path;

use super::edit_text::{CantEdit, EDIT_LIMIT};
use super::markdown::{self, Doc, is_markdown};
use super::table::{Table, separator};
use crate::preview::{PreviewKind, preview_kind};

/// Bigger files are shown without colors.
pub const HIGHLIGHT_LIMIT: u64 = 2 * 1024 * 1024;
/// Bigger files aren't shown at all (they'd only cost memory).
pub const SHOW_LIMIT: u64 = 20 * 1024 * 1024;
/// Markdown bigger than this opens as text: laying out a long document takes too long.
pub const MARKDOWN_LIMIT: u64 = 512 * 1024;
/// Bigger images, PDFs and Office files aren't previewed. Blaze doesn't read them itself.
pub const PREVIEW_LIMIT: u64 = 100 * 1024 * 1024;
pub const TAB_WIDTH: usize = 4;

#[derive(Debug, PartialEq)]
pub enum Content {
    Text(TextFile),
    /// Drawn by the preview helper. `source` is the text of an SVG (if under SHOW_LIMIT).
    Preview {
        kind: PreviewKind,
        size: u64,
        source: Option<TextFile>,
    },
    /// A CSV or TSV file: the table, and its text for the "Text" view.
    Table {
        table: Table,
        text: TextFile,
    },
    /// A Markdown file: its blocks, and its text for the "Text" view.
    Markdown {
        doc: Doc,
        text: TextFile,
    },
    Binary {
        size: u64,
    },
    TooLarge {
        size: u64,
    },
    Missing,
    Error(String),
}

impl Content {
    /// The text to show and color, if the file has one.
    pub fn text(&self) -> Option<&TextFile> {
        match self {
            Content::Text(file) => Some(file),
            Content::Preview { source, .. } => source.as_ref(),
            Content::Table { text, .. } => Some(text),
            Content::Markdown { text, .. } => Some(text),
            _ => None,
        }
    }
}

struct Limits {
    highlight: u64,
    show: u64,
    preview: u64,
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
    /// Why Blaze can't edit this file (None: it can).
    pub cant_edit: Option<CantEdit>,
}

impl TextFile {
    pub fn line(&self, i: usize) -> &str {
        &self.text[self.lines[i].clone()]
    }

    /// The line and byte column of a byte offset in `text`.
    pub fn position(&self, offset: usize) -> (usize, usize) {
        let line = self
            .lines
            .partition_point(|r| r.start <= offset)
            .saturating_sub(1);
        let start = self.lines.get(line).map_or(0, |r| r.start);
        (line, offset.saturating_sub(start))
    }
}

pub fn load(path: &Path) -> Content {
    let limits = Limits {
        highlight: HIGHLIGHT_LIMIT,
        show: SHOW_LIMIT,
        preview: PREVIEW_LIMIT,
    };
    load_with_limits(path, &limits)
}

fn load_with_limits(path: &Path, limits: &Limits) -> Content {
    let size = match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => return Content::Error("That's a folder, not a file.".into()),
        Ok(m) => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Content::Missing,
        Err(e) => return Content::Error(e.to_string()),
    };
    if let Some(kind) = preview_kind(path) {
        if size > limits.preview {
            return Content::TooLarge { size };
        }
        let source = if kind == PreviewKind::Svg && size <= limits.show {
            match load_text(path, limits) {
                Content::Text(file) => Some(file),
                _ => None,
            }
        } else {
            None
        };
        return Content::Preview { kind, size, source };
    }
    if size > limits.show {
        return Content::TooLarge { size };
    }
    load_text(path, limits)
}

/// Read a file that's known to be small enough to show.
fn load_text(path: &Path, limits: &Limits) -> Content {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Content::Missing,
        Err(e) => return Content::Error(e.to_string()),
    };
    if looks_binary(&bytes) {
        return Content::Binary {
            size: bytes.len() as u64,
        };
    }
    let raw = String::from_utf8_lossy(&bytes);
    let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw);
    let mut file = text_file(raw);
    file.highlight = bytes.len() as u64 <= limits.highlight;
    file.cant_edit = if bytes.len() as u64 > EDIT_LIMIT {
        Some(CantEdit::TooLarge(bytes.len() as u64))
    } else if std::str::from_utf8(&bytes).is_err() {
        Some(CantEdit::NotUtf8)
    } else {
        None
    };
    // Bigger ones stay text: drawing them as a preview would be slow.
    if is_markdown(path) && file.highlight && bytes.len() as u64 <= MARKDOWN_LIMIT {
        return Content::Markdown {
            doc: markdown::parse(&file),
            text: file,
        };
    }
    let first_line = raw.lines().next().unwrap_or("");
    match separator(path, first_line) {
        Some(sep) => Content::Table {
            table: Table::parse(raw, sep),
            text: file,
        },
        None => Content::Text(file),
    }
}

/// Same test git uses: a NUL byte near the start means binary.
pub(crate) fn looks_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8000)].contains(&0)
}

pub(crate) fn text_file(raw: &str) -> TextFile {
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
        cant_edit: None,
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
    fn csv_files_load_as_a_table_and_text() {
        let t = TempDir::new("load-csv");
        let path = t.path().join("people.csv");
        fs::write(&path, "name,age\nAda,36\nLin,29\n").unwrap();
        let content = load(&path);
        match &content {
            Content::Table { table, .. } => assert_eq!(table.rows(), 3),
            other => panic!("{other:?}"),
        }
        assert_eq!(content.text().expect("csv text").lines.len(), 3);
    }

    #[test]
    fn a_csv_with_nul_bytes_stays_binary() {
        let t = TempDir::new("load-csv-bin");
        let path = t.path().join("odd.csv");
        fs::write(&path, b"a,b\n\0\0").unwrap();
        assert_eq!(load(&path), Content::Binary { size: 6 });
    }

    #[test]
    fn nul_bytes_mean_binary() {
        let t = TempDir::new("load-bin");
        let path = t.path().join("data.bin");
        fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert_eq!(load(&path), Content::Binary { size: 16 });
    }

    fn limits(highlight: u64, show: u64, preview: u64) -> Limits {
        Limits {
            highlight,
            show,
            preview,
        }
    }

    #[test]
    fn big_files_skip_colors_and_huge_ones_are_not_read() {
        let t = TempDir::new("load-big");
        let path = t.path().join("big.txt");
        fs::write(&path, "x".repeat(100)).unwrap();
        match load_with_limits(&path, &limits(50, 1000, 1000)) {
            Content::Text(f) => assert!(!f.highlight),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            load_with_limits(&path, &limits(10, 50, 1000)),
            Content::TooLarge { size: 100 }
        );
    }

    #[test]
    fn images_are_sized_not_read() {
        let t = TempDir::new("load-png");
        let path = t.path().join("a.png");
        fs::write(&path, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert_eq!(
            load(&path),
            Content::Preview {
                kind: PreviewKind::Image,
                size: 16,
                source: None
            }
        );
    }

    #[test]
    fn svg_keeps_its_source() {
        let t = TempDir::new("load-svg");
        let path = t.path().join("icon.svg");
        fs::write(&path, "<svg/>").unwrap();
        let content = load(&path);
        assert!(
            matches!(
                content,
                Content::Preview {
                    kind: PreviewKind::Svg,
                    ..
                }
            ),
            "{content:?}"
        );
        assert_eq!(lines(content.text().expect("svg source")), ["<svg/>"]);
    }

    #[test]
    fn previews_have_their_own_size_limit() {
        let t = TempDir::new("load-preview-limit");
        let path = t.path().join("big.png");
        fs::write(&path, [7u8; 100]).unwrap();
        assert!(matches!(
            load_with_limits(&path, &limits(10, 50, 1000)),
            Content::Preview { size: 100, .. }
        ));
        assert_eq!(
            load_with_limits(&path, &limits(10, 50, 50)),
            Content::TooLarge { size: 100 }
        );
    }

    #[test]
    fn big_svg_previews_without_source() {
        let t = TempDir::new("load-big-svg");
        let path = t.path().join("big.svg");
        fs::write(&path, "x".repeat(100)).unwrap();
        assert_eq!(
            load_with_limits(&path, &limits(10, 50, 1000)),
            Content::Preview {
                kind: PreviewKind::Svg,
                size: 100,
                source: None
            }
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

    #[test]
    fn markdown_loads_with_its_text() {
        let t = TempDir::new("load-md");
        let path = t.path().join("x.md");
        fs::write(&path, "# Hi\n").unwrap();
        let content = load(&path);
        assert!(matches!(content, Content::Markdown { .. }), "{content:?}");
        assert!(content.text().is_some());
    }

    #[test]
    fn a_markdown_file_over_512_kb_opens_as_text() {
        let t = TempDir::new("load-md-big");
        let path = t.path().join("big.md");
        fs::write(&path, "word\n".repeat(512 * 1024 / 5 + 1)).unwrap();
        assert!(matches!(load(&path), Content::Text(_)));
    }

    #[test]
    fn a_huge_markdown_file_opens_as_text() {
        let t = TempDir::new("load-md-huge");
        let path = t.path().join("x.md");
        fs::write(&path, "# twenty bytes long\n").unwrap();
        assert!(matches!(
            load_with_limits(&path, &limits(10, 1000, 1000)),
            Content::Text(_)
        ));
    }

    #[test]
    fn load_notes_files_blaze_cant_edit() {
        use crate::files::edit_text::{CantEdit, EDIT_LIMIT};
        let t = TempDir::new("load-cant-edit");
        assert_eq!(
            text(&t, "latin.txt", b"caf\xe9\n").cant_edit,
            Some(CantEdit::NotUtf8)
        );
        let big = vec![b'a'; EDIT_LIMIT as usize + 1];
        assert_eq!(
            text(&t, "big.txt", &big).cant_edit,
            Some(CantEdit::TooLarge(EDIT_LIMIT + 1))
        );
        assert_eq!(text(&t, "ok.txt", b"fine\n").cant_edit, None);
    }
}
