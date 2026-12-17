//! A file's bytes as text the owner can edit, and back: line endings, a BOM and tabs come
//! back exactly as they were. Also saving with a check that the disk still holds what Blaze
//! read, and the small text changes the editor's Tab and Enter make.

use std::io;
use std::ops::Range;
use std::path::Path;

use super::load::{TextFile, looks_binary};

/// Bigger files aren't edited in Blaze: egui lays out the whole text after each change.
pub const EDIT_LIMIT: u64 = 1024 * 1024;

const BOM: &[u8] = b"\xEF\xBB\xBF";
/// How many spaces Shift+Tab takes away when the indent unit is a tab.
const TAB_COLUMNS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

/// A file's text for editing.
#[derive(Clone, Debug, PartialEq)]
pub struct RawText {
    /// Lines end with `\n` only (a lone `\r` stays as it is).
    pub text: String,
    pub ending: LineEnding,
    pub bom: bool,
    /// The file has both endings; saving uses `ending` everywhere.
    pub mixed: bool,
}

/// Why a file can't be edited in Blaze.
#[derive(Clone, Debug, PartialEq)]
pub enum CantEdit {
    TooLarge(u64),
    NotUtf8,
    Binary,
    Missing,
    Error(String),
    /// Open for editing in another project's files (nested projects share files): the name.
    EditedElsewhere(String),
}

impl CantEdit {
    /// Why, for the greyed Edit button. `editor`: the name of the editor "Open in" starts.
    pub fn hint(&self, editor: Option<&str>) -> String {
        match self {
            CantEdit::TooLarge(_) => {
                let other = match editor {
                    Some(name) => format!("Open in {name}"),
                    None => "another editor".to_owned(),
                };
                format!(
                    "Too large to edit in Blaze (over {}). Use {other}.",
                    limit_text()
                )
            }
            CantEdit::NotUtf8 => "Blaze can only edit UTF-8 text.".to_owned(),
            CantEdit::Binary => "Blaze can only edit text.".to_owned(),
            CantEdit::Missing => "This file was deleted.".to_owned(),
            CantEdit::Error(e) => format!("Couldn't read this file: {e}"),
            CantEdit::EditedElsewhere(name) => {
                format!("Already being edited in {name}. Finish there first.")
            }
        }
    }
}

/// `EDIT_LIMIT` as people say it: "1 MB", "512 KB".
fn limit_text() -> String {
    const MB: u64 = 1024 * 1024;
    if EDIT_LIMIT.is_multiple_of(MB) {
        format!("{} MB", EDIT_LIMIT / MB)
    } else {
        format!("{} KB", EDIT_LIMIT / 1024)
    }
}

/// The text of a file's bytes: UTF-8 only, BOM and line endings noted and taken out.
pub fn decode(bytes: &[u8]) -> Result<RawText, CantEdit> {
    let (bom, body) = match bytes.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    if looks_binary(body) {
        return Err(CantEdit::Binary);
    }
    let text = std::str::from_utf8(body).map_err(|_| CantEdit::NotUtf8)?;
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let ending = if crlf > lf {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    Ok(RawText {
        text: text.replace("\r\n", "\n"),
        ending,
        bom,
        mixed: crlf > 0 && lf > 0,
    })
}

/// The bytes to save: `text` with the file's line endings and BOM. A `\r` left in the text
/// (a stray one in the file) stays; pasted text is made plain by the editor.
pub fn encode(text: &str, ending: LineEnding, bom: bool) -> Vec<u8> {
    let body = match ending {
        LineEnding::Lf => text.to_owned(),
        LineEnding::CrLf => text.replace('\n', "\r\n"),
    };
    let mut out = Vec::with_capacity(body.len() + BOM.len());
    if bom {
        out.extend_from_slice(BOM);
    }
    out.extend_from_slice(body.as_bytes());
    out
}

/// A file read for editing: its text, the bytes on disk (to spot changes) and whether the
/// disk says it's read-only.
#[derive(Clone, Debug, PartialEq)]
pub struct ForEdit {
    pub raw: RawText,
    pub bytes: Vec<u8>,
    pub read_only: bool,
}

/// Read `path` for editing, refusing files over `limit` bytes. Disk work: the files worker
/// calls it, never the screen's thread.
pub fn read_for_edit(path: &Path, limit: u64) -> Result<ForEdit, CantEdit> {
    let meta = std::fs::metadata(path).map_err(read_error)?;
    if meta.len() > limit {
        return Err(CantEdit::TooLarge(meta.len()));
    }
    let bytes = std::fs::read(path).map_err(read_error)?;
    // It may have grown since.
    if bytes.len() as u64 > limit {
        return Err(CantEdit::TooLarge(bytes.len() as u64));
    }
    let raw = decode(&bytes)?;
    Ok(ForEdit {
        raw,
        bytes,
        read_only: meta.permissions().readonly(),
    })
}

/// Pauses before reading a file again when a read failed (another program had it open, as
/// antivirus or a spreadsheet does for a moment).
pub const READ_RETRY: [std::time::Duration; 2] = [
    std::time::Duration::from_millis(150),
    std::time::Duration::from_millis(350),
];

/// `read`, tried again after each of `pauses` while it fails to read (not for a missing,
/// binary or too large file). Disk work: the files worker calls it.
pub fn retry_read<T>(
    mut read: impl FnMut() -> Result<T, CantEdit>,
    pauses: &[std::time::Duration],
) -> Result<T, CantEdit> {
    let mut result = read();
    for pause in pauses {
        if !matches!(result, Err(CantEdit::Error(_))) {
            break;
        }
        std::thread::sleep(*pause);
        result = read();
    }
    result
}

fn read_error(e: io::Error) -> CantEdit {
    if e.kind() == io::ErrorKind::NotFound {
        CantEdit::Missing
    } else {
        CantEdit::Error(e.to_string())
    }
}

/// What the disk must hold for a save to go ahead.
#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    /// Exactly these bytes (what Blaze last read or wrote).
    Same(Vec<u8>),
    /// No file (it was deleted while being edited).
    Missing,
    /// Anything: the owner chose to overwrite.
    Anything,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SaveError {
    /// The disk didn't hold what was expected: what it holds now (None: no file).
    Changed(Option<Vec<u8>>),
    Failed(String),
}

/// Write `bytes` to `path` in place (its permissions and links stay), but only if the disk
/// holds what `expect` says. Disk work: the files worker calls it.
pub fn save_file(path: &Path, bytes: &[u8], expect: &Expect) -> Result<(), SaveError> {
    if *expect != Expect::Anything {
        let current = match std::fs::read(path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(SaveError::Failed(e.to_string())),
        };
        let as_expected = match (expect, &current) {
            (Expect::Same(want), Some(have)) => want == have,
            (Expect::Missing, None) => true,
            _ => false,
        };
        if !as_expected {
            return Err(SaveError::Changed(current));
        }
    }
    std::fs::write(path, bytes).map_err(|e| SaveError::Failed(e.to_string()))
}

/// What Tab inserts in this file: a tab if its indented lines mostly start with one, else
/// its indent step in spaces (2 or 4; 4 when unsure).
pub fn indent_unit(text: &str) -> String {
    let (mut tabs, mut spaces, mut least) = (0, 0, usize::MAX);
    // A comment block's " * " lines sit one space in from its "/**" (an odd indent), not a
    // step in. A Markdown bullet nested a step in ("  * b") still counts.
    let comment = |l: &&str| {
        let spaces = l.len() - l.trim_start_matches(' ').len();
        spaces % 2 == 1 && l[spaces..].starts_with('*')
    };
    let indented = text
        .lines()
        .filter(|l| l.starts_with([' ', '\t']) && !l.trim().is_empty())
        .filter(|l| !comment(l))
        .take(1000);
    for line in indented {
        if line.starts_with('\t') {
            tabs += 1;
        } else {
            spaces += 1;
            least = least.min(line.len() - line.trim_start_matches(' ').len());
        }
    }
    if tabs > spaces {
        "\t".to_owned()
    } else if least == 2 {
        "  ".to_owned()
    } else {
        "    ".to_owned()
    }
}

/// What Tab inserts in the file at `path`: a tab in a tab-separated file (it separates the
/// columns), else what the file's indented lines use.
pub fn indent_for(path: &Path, text: &str) -> String {
    let tsv = (path.extension()).is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
    if tsv {
        "\t".to_owned()
    } else {
        indent_unit(text)
    }
}

/// The byte offset of char `at` in `text` (its end when past it).
pub(crate) fn byte_at(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(b, _)| b)
}

/// The line (0-based) holding char `at`.
fn line_of(text: &str, at: usize) -> usize {
    text.chars().take(at).filter(|&c| c == '\n').count()
}

/// Take one `unit` of indent off the start of `line`; returns how many chars went.
fn outdent(line: &mut String, unit: &str) -> usize {
    if line.starts_with('\t') {
        line.remove(0);
        return 1;
    }
    let width = if unit == "\t" {
        TAB_COLUMNS
    } else {
        unit.chars().count()
    };
    let spaces = line.len() - line.trim_start_matches(' ').len();
    let n = spaces.min(width);
    line.drain(..n);
    n
}

/// Tab (`back` false) or Shift+Tab (`back` true) on the selection `sel` (char indices).
/// A selection within one line: Tab replaces it with `unit`; Shift+Tab outdents the line.
/// A selection over a line break: each line it touches is indented (outdented) by one unit;
/// a selection ending at a line's start leaves that line alone. Returns the new selection:
/// after the inserted unit; moved left with an outdented line (never before its start); or
/// from the start of the first line to the end of the last.
pub fn tab(text: &mut String, sel: Range<usize>, unit: &str, back: bool) -> Range<usize> {
    let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let (from, to) = (byte_at(text, start), byte_at(text, end));
    let over_lines = text[from..to].contains('\n');
    if !over_lines && !back {
        text.replace_range(from..to, unit);
        let at = start + unit.chars().count();
        return at..at;
    }
    let first = line_of(text, start);
    let mut last = line_of(text, end);
    if over_lines && text[..to].ends_with('\n') {
        last -= 1;
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut removed = 0;
    for line in &mut lines[first..=last] {
        if back {
            removed = outdent(line, unit);
        } else {
            line.insert_str(0, unit);
        }
    }
    *text = lines.join("\n");
    let start_of = |n: usize| -> usize { lines[..n].iter().map(|l| l.chars().count() + 1).sum() };
    if !over_lines {
        // Shift+Tab within one line.
        let line_start = start_of(first);
        let moved = |i: usize| i.saturating_sub(removed).max(line_start);
        return moved(start)..moved(end);
    }
    start_of(first)..start_of(last) + lines[last].chars().count()
}

/// What Enter inserts with the cursor at char `at`: a new line, indented like the current
/// line (only the indent before the cursor, if the cursor is inside it).
pub fn new_line(text: &str, at: usize) -> String {
    let at = byte_at(text, at);
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..];
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    format!("\n{}", &line[..indent.min(at - line_start)])
}

/// `text` as lines for coloring and finding while it's edited: split on `\n`, tabs kept
/// (unlike the viewer's), so byte offsets match the editor's text.
pub fn raw_text_file(text: &str) -> TextFile {
    let mut lines = Vec::new();
    let (mut start, mut longest) = (0, 0);
    for line in text.split('\n') {
        lines.push(start..start + line.len());
        longest = longest.max(line.chars().count());
        start += line.len() + 1;
    }
    TextFile {
        text: text.to_owned(),
        lines,
        longest,
        highlight: true,
        cant_edit: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    #[test]
    fn decode_keeps_lf_files_as_they_are() {
        let r = decode(b"a\nb\n").unwrap();
        assert_eq!(
            (r.text.as_str(), r.ending, r.bom, r.mixed),
            ("a\nb\n", LineEnding::Lf, false, false)
        );
    }

    #[test]
    fn decode_turns_crlf_into_lf_and_remembers_it() {
        let r = decode(b"a\r\nb\r\n").unwrap();
        assert_eq!((r.text.as_str(), r.ending), ("a\nb\n", LineEnding::CrLf));
    }

    #[test]
    fn decode_picks_the_more_common_ending_of_a_mixed_file() {
        let r = decode(b"a\r\nb\r\nc\n").unwrap();
        assert_eq!(
            (r.text.as_str(), r.ending, r.mixed),
            ("a\nb\nc\n", LineEnding::CrLf, true)
        );
    }

    #[test]
    fn decode_strips_and_remembers_a_bom() {
        let r = decode(b"\xEF\xBB\xBFx\n").unwrap();
        assert_eq!((r.text.as_str(), r.bom), ("x\n", true));
    }

    #[test]
    fn decode_refuses_text_that_isnt_utf8() {
        assert_eq!(decode(b"caf\xe9\n"), Err(CantEdit::NotUtf8));
    }

    #[test]
    fn decode_refuses_binary() {
        assert_eq!(decode(b"a\0b"), Err(CantEdit::Binary));
    }

    #[test]
    fn encode_gives_back_the_same_bytes() {
        for bytes in [
            &b"a\nb\n"[..],
            b"a\r\nb\r\n",
            b"\xEF\xBB\xBF\tx\r\ny",
            b"no newline",
            b"",
            // A stray carriage return before a line end.
            b"a\r\r\nb\r\n",
        ] {
            let r = decode(bytes).unwrap();
            assert_eq!(encode(&r.text, r.ending, r.bom), bytes);
        }
    }

    #[test]
    fn read_for_edit_refuses_big_files() {
        let t = TempDir::new("edit-big");
        let p = t.path().join("big.txt");
        fs::write(&p, b"0123456789\n").unwrap();
        assert_eq!(read_for_edit(&p, 10), Err(CantEdit::TooLarge(11)));
    }

    #[test]
    fn read_for_edit_of_a_missing_file() {
        let t = TempDir::new("edit-missing");
        let p = t.path().join("gone.txt");
        assert_eq!(read_for_edit(&p, EDIT_LIMIT), Err(CantEdit::Missing));
    }

    #[test]
    fn read_for_edit_reads_the_text() {
        let t = TempDir::new("edit-read");
        let p = t.path().join("main.rs");
        fs::write(&p, b"a\r\nb").unwrap();
        let f = read_for_edit(&p, EDIT_LIMIT).unwrap();
        assert_eq!(
            (f.raw.text.as_str(), f.bytes.as_slice(), f.read_only),
            ("a\nb", &b"a\r\nb"[..], false)
        );
    }

    #[test]
    fn read_for_edit_notes_read_only_files() {
        let t = TempDir::new("edit-ro");
        let p = t.path().join("locked.txt");
        fs::write(&p, b"x").unwrap();
        let mut perms = fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&p, perms.clone()).unwrap();
        let read = read_for_edit(&p, EDIT_LIMIT);
        // Windows can't delete a read-only file: make it writable again first.
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&p, perms).unwrap();
        assert!(read.unwrap().read_only);
    }

    #[test]
    fn save_writes_in_place_when_the_disk_is_as_expected() {
        let t = TempDir::new("save-ok");
        let p = t.path().join("a.txt");
        fs::write(&p, b"old").unwrap();
        assert_eq!(
            save_file(&p, b"new", &Expect::Same(b"old".to_vec())),
            Ok(())
        );
        assert_eq!(fs::read(&p).unwrap(), b"new");
    }

    #[test]
    fn save_refuses_when_the_file_changed() {
        let t = TempDir::new("save-changed");
        let p = t.path().join("a.txt");
        fs::write(&p, b"theirs").unwrap();
        assert_eq!(
            save_file(&p, b"mine", &Expect::Same(b"old".to_vec())),
            Err(SaveError::Changed(Some(b"theirs".to_vec())))
        );
        assert_eq!(fs::read(&p).unwrap(), b"theirs");
    }

    #[test]
    fn save_refuses_when_a_deleted_file_came_back() {
        let t = TempDir::new("save-back");
        let p = t.path().join("a.txt");
        fs::write(&p, b"back").unwrap();
        assert_eq!(
            save_file(&p, b"mine", &Expect::Missing),
            Err(SaveError::Changed(Some(b"back".to_vec())))
        );
    }

    #[test]
    fn save_creates_a_deleted_file_again() {
        let t = TempDir::new("save-create");
        let p = t.path().join("a.txt");
        assert_eq!(save_file(&p, b"mine", &Expect::Missing), Ok(()));
        assert_eq!(fs::read(&p).unwrap(), b"mine");
    }

    #[test]
    fn save_with_anything_overwrites() {
        let t = TempDir::new("save-any");
        let p = t.path().join("a.txt");
        fs::write(&p, b"theirs").unwrap();
        assert_eq!(save_file(&p, b"mine", &Expect::Anything), Ok(()));
        assert_eq!(fs::read(&p).unwrap(), b"mine");
    }

    #[test]
    fn save_reports_a_failure() {
        let t = TempDir::new("save-fail");
        let p = t.path().join("no-such-folder").join("a.txt");
        assert!(matches!(
            save_file(&p, b"mine", &Expect::Anything),
            Err(SaveError::Failed(_))
        ));
    }

    #[test]
    fn a_locked_file_is_read_again_after_a_pause() {
        use std::cell::Cell;
        use std::time::Duration;
        let pauses = [Duration::ZERO, Duration::ZERO];
        let tries = Cell::new(0);
        let locked_twice = || {
            tries.set(tries.get() + 1);
            if tries.get() < 3 {
                Err(CantEdit::Error("The file is in use.".into()))
            } else {
                Ok("text")
            }
        };
        assert_eq!(retry_read(locked_twice, &pauses), Ok("text"));
        assert_eq!(tries.get(), 3);
        tries.set(0);
        let not_text = || {
            tries.set(tries.get() + 1);
            Err::<&str, _>(CantEdit::NotUtf8)
        };
        assert_eq!(retry_read(not_text, &pauses), Err(CantEdit::NotUtf8));
        assert_eq!(tries.get(), 1, "only a failed read is tried again");
        tries.set(0);
        let always = || {
            tries.set(tries.get() + 1);
            Err::<&str, _>(CantEdit::Error("in use".into()))
        };
        assert!(retry_read(always, &pauses).is_err());
        assert_eq!(tries.get(), 3);
    }

    #[test]
    fn indent_unit_follows_the_file() {
        assert_eq!(indent_unit("\tx\n\ty"), "\t");
        assert_eq!(indent_unit("  a\n    b"), "  ");
        assert_eq!(indent_unit("    a\n        b"), "    ");
        assert_eq!(indent_unit("x\ny"), "    ");
        // A comment block's " * " lines aren't an indent step.
        let js = "/**\n * Adds.\n */\nfunction add() {\n  return 1;\n}\n";
        assert_eq!(indent_unit(js), "  ");
        // Markdown bullets nested two spaces in are an indent step.
        assert_eq!(indent_unit("* a\n  * b\n    * c\n"), "  ");
    }

    #[test]
    fn tab_inserts_a_tab_in_tab_separated_files() {
        assert_eq!(indent_for(Path::new("/p/rows.tsv"), "a\tb\n"), "\t");
        assert_eq!(indent_for(Path::new("/p/a.rs"), "  a"), "  ");
    }

    #[test]
    fn tab_in_one_line_replaces_the_selection() {
        let mut t = "ab".to_owned();
        assert_eq!(tab(&mut t, 1..1, "    ", false), 5..5);
        assert_eq!(t, "a    b");
        let mut t = "abcd".to_owned();
        assert_eq!(tab(&mut t, 1..3, "\t", false), 2..2);
        assert_eq!(t, "a\td");
    }

    #[test]
    fn tab_over_lines_indents_each() {
        let mut t = "a\nb\nc".to_owned();
        assert_eq!(tab(&mut t, 0..3, "    ", false), 0..11);
        assert_eq!(t, "    a\n    b\nc");
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line() {
        let mut t = "a\nb".to_owned();
        tab(&mut t, 0..2, "    ", false);
        assert_eq!(t, "    a\nb");
    }

    #[test]
    fn shift_tab_outdents_one_unit() {
        let mut t = "      a".to_owned();
        assert_eq!(tab(&mut t, 7..7, "    ", true), 3..3);
        assert_eq!(t, "  a");
        let mut t = "\ta".to_owned();
        assert_eq!(tab(&mut t, 1..1, "    ", true), 0..0);
        assert_eq!(t, "a");
        let mut t = "  a".to_owned();
        // The cursor was inside the indent: it stops at the line start.
        assert_eq!(tab(&mut t, 1..1, "    ", true), 0..0);
        assert_eq!(t, "a");
        let mut t = "x\n    a\n    b".to_owned();
        assert_eq!(tab(&mut t, 2..13, "    ", true), 2..5);
        assert_eq!(t, "x\na\nb");
    }

    #[test]
    fn new_line_keeps_the_indent() {
        assert_eq!(new_line("    let x;", 10), "\n    ");
        assert_eq!(new_line("  ab", 1), "\n ");
        assert_eq!(new_line("x", 1), "\n");
        assert_eq!(new_line("a\n\tb", 4), "\n\t");
    }

    #[test]
    fn cant_edit_hints() {
        assert_eq!(
            CantEdit::TooLarge(2_000_000).hint(Some("VS Code")),
            "Too large to edit in Blaze (over 1 MB). Use Open in VS Code."
        );
        assert_eq!(
            CantEdit::TooLarge(2_000_000).hint(None),
            "Too large to edit in Blaze (over 1 MB). Use another editor."
        );
        assert_eq!(
            CantEdit::NotUtf8.hint(None),
            "Blaze can only edit UTF-8 text."
        );
        assert_eq!(CantEdit::Binary.hint(None), "Blaze can only edit text.");
        assert_eq!(CantEdit::Missing.hint(None), "This file was deleted.");
        assert_eq!(
            CantEdit::Error("x".into()).hint(None),
            "Couldn't read this file: x"
        );
    }

    #[test]
    fn raw_text_file_keeps_tabs_and_the_last_line() {
        let f = raw_text_file("\ta\n");
        let lines: Vec<&str> = (0..f.lines.len()).map(|i| f.line(i)).collect();
        assert_eq!(lines, ["\ta", ""]);
        assert!(f.highlight && f.cant_edit.is_none());
    }
}
