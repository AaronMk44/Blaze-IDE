//! Finding links in a line of terminal text: web addresses, and paths to the project's files.
//!
//! Pure functions, no disk access. The app says which paths are project files.

/// What a link opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// An `http://` or `https://` address, for the browser.
    Web(String),
    /// One of the project's files.
    File(FileLink),
}

/// A project file, maybe with a line to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink {
    /// Relative to the project folder, `/` between parts, spelled as the file list spells it.
    pub path: String,
    pub line: Option<u32>,
}

/// A link found in a line: chars `start..end` (char indices, not bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: usize,
    pub end: usize,
    pub target: LinkTarget,
}

/// What the terminal needs to know to spot paths to project files.
#[derive(Clone, Copy)]
pub struct FileLinks<'a> {
    /// The project folder as text, without `\\?\`.
    pub root: &'a str,
    /// Takes a relative path with `/` and gives back the file list's spelling of it, if it is
    /// one of the project's files. Must not touch the disk (it runs while drawing).
    pub find: &'a dyn Fn(&str) -> Option<String>,
}

/// The link covering char `at` of `text`, if any. Web addresses first, then full paths
/// inside the project, then relative paths. Paths count only when `files` knows them.
pub fn link_at(text: &str, at: usize, files: Option<&FileLinks<'_>>) -> Option<Found> {
    let chars: Vec<char> = text.chars().collect();
    if at >= chars.len() {
        return None;
    }
    if let Some(found) = web_at(&chars, at) {
        return Some(found);
    }
    let files = files?;
    full_path_at(&chars, at, files).or_else(|| relative_path_at(&chars, at, files))
}

/// What a link a program marked on purpose (OSC 8) opens: `http(s)` addresses, and
/// `file://` addresses of project files. Anything else opens nothing.
pub fn osc8_target(uri: &str, files: Option<&FileLinks<'_>>) -> Option<LinkTarget> {
    if web_scheme_len(uri).is_some_and(|n| uri.len() > n) {
        return Some(LinkTarget::Web(uri.to_owned()));
    }
    let rest = strip_prefix_ignore_case(uri, "file://")?;
    let files = files?;
    // `file:///D:/x` or `file://localhost/D:/x`; other hosts are other machines.
    let path = match rest.find('/') {
        Some(0) => rest,
        Some(i) if rest[..i].eq_ignore_ascii_case("localhost") => &rest[i..],
        _ => return None,
    };
    let path = percent_decode(path);
    // `/D:/x` is the Windows path `D:/x`.
    let b = path.as_bytes();
    let path = if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        &path[1..]
    } else {
        &path[..]
    };
    let root: Vec<char> = files.root.chars().collect();
    let chars: Vec<char> = path.chars().collect();
    let after = after_root(&chars, 0, &root)?;
    let relative: String = chars[after..].iter().collect();
    let path = (files.find)(&clean_relative(&relative)?)?;
    Some(LinkTarget::File(FileLink { path, line: None }))
}

/// Length of `http://` or `https://` at the start of `s` (any letter case).
fn web_scheme_len(s: &str) -> Option<usize> {
    ["http://", "https://"]
        .into_iter()
        .find(|scheme| strip_prefix_ignore_case(s, scheme).is_some())
        .map(str::len)
}

fn strip_prefix_ignore_case<'s>(s: &'s str, prefix: &str) -> Option<&'s str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

fn starts_with_ignore_case(chars: &[char], prefix: &str) -> bool {
    let mut it = chars.iter();
    prefix
        .chars()
        .all(|p| it.next().is_some_and(|c| c.eq_ignore_ascii_case(&p)))
}

/// Characters a web address can have (it ends at the first other one).
fn is_address_char(c: char) -> bool {
    !(c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
}

/// Characters a path can have (no spaces: there would be no telling where it ends).
fn is_path_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '\\' | '@' | '+' | '~')
}

fn web_at(chars: &[char], at: usize) -> Option<Found> {
    let mut i = 0;
    while i < chars.len() {
        let scheme = ["https://", "http://"]
            .into_iter()
            .find(|s| starts_with_ignore_case(&chars[i..], s));
        let Some(scheme) = scheme else {
            i += 1;
            continue;
        };
        let start = i;
        let mut end = start;
        while end < chars.len() && is_address_char(chars[end]) {
            end += 1;
        }
        end = trim_address_end(&chars[start..end]) + start;
        if end > start + scheme.len() && (start..end).contains(&at) {
            let target = LinkTarget::Web(chars[start..end].iter().collect());
            return Some(Found { start, end, target });
        }
        i = end.max(start + 1);
    }
    None
}

/// How much of `address` is the address: trailing punctuation and closing brackets
/// with no opening partner belong to the sentence around it.
fn trim_address_end(address: &[char]) -> usize {
    let mut end = address.len();
    while end > 0 {
        let last = address[end - 1];
        let unmatched = |open: char| {
            let opens = address[..end].iter().filter(|&&c| c == open).count();
            let closes = address[..end].iter().filter(|&&c| c == last).count();
            closes > opens
        };
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' => true,
            ')' => unmatched('('),
            ']' => unmatched('['),
            '}' => unmatched('{'),
            _ => false,
        };
        if !trim {
            break;
        }
        end -= 1;
    }
    end
}

/// Full paths that start with the project folder (its own text, spaces and all).
fn full_path_at(chars: &[char], at: usize, files: &FileLinks<'_>) -> Option<Found> {
    let root: Vec<char> = files.root.chars().collect();
    if root.is_empty() {
        return None;
    }
    (0..chars.len()).find_map(|start| {
        let after = after_root(chars, start, &root)?;
        file_link(chars, start, after, at, files)
    })
}

/// Paths relative to the project folder: each run of path characters in the line.
fn relative_path_at(chars: &[char], at: usize, files: &FileLinks<'_>) -> Option<Found> {
    let mut i = 0;
    while i < chars.len() {
        if !is_path_char(chars[i]) {
            i += 1;
            continue;
        }
        let start = i;
        if start > at {
            break;
        }
        if let Some(found) = file_link(chars, start, start, at, files) {
            return Some(found);
        }
        while i < chars.len() && is_path_char(chars[i]) {
            i += 1;
        }
    }
    None
}

/// If the project folder's text starts at `chars[start]`, followed by a separator, where
/// the path inside the project starts. Windows ignores letter case and `\` versus `/`.
fn after_root(chars: &[char], start: usize, root: &[char]) -> Option<usize> {
    let end = start + root.len();
    let head = chars.get(start..end)?;
    if !head.iter().zip(root).all(|(&a, &b)| same_path_char(a, b)) {
        return None;
    }
    if root.last().is_some_and(|&c| is_separator(c)) {
        return Some(end);
    }
    chars
        .get(end)
        .is_some_and(|&c| is_separator(c))
        .then_some(end + 1)
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

fn same_path_char(a: char, b: char) -> bool {
    if cfg!(windows) {
        (is_separator(a) && is_separator(b)) || a.to_lowercase().eq(b.to_lowercase())
    } else {
        a == b
    }
}

/// A file link whose text starts at `start` and whose relative part starts at `from`:
/// path characters, then maybe `:line` or `:line:col`. `None` unless it covers `at` and
/// the project has that file.
fn file_link(
    chars: &[char],
    start: usize,
    from: usize,
    at: usize,
    files: &FileLinks<'_>,
) -> Option<Found> {
    if at < start {
        return None;
    }
    let mut path_end = from;
    while path_end < chars.len() && is_path_char(chars[path_end]) {
        path_end += 1;
    }
    let (end, line) = match line_suffix(chars, path_end) {
        Some((end, line)) => (end, Some(line)),
        None => {
            // A full stop after a path ends the sentence.
            while path_end > from && chars[path_end - 1] == '.' {
                path_end -= 1;
            }
            (path_end, None)
        }
    };
    if path_end == from || at >= end {
        return None;
    }
    let relative: String = chars[from..path_end].iter().collect();
    let path = (files.find)(&clean_relative(&relative)?)?;
    let target = LinkTarget::File(FileLink { path, line });
    Some(Found { start, end, target })
}

/// `:42` or `:42:7` at `chars[i]`: where it ends, and the line.
fn line_suffix(chars: &[char], i: usize) -> Option<(usize, u32)> {
    let digits = |from: usize| {
        let mut end = from;
        while end < chars.len() && chars[end].is_ascii_digit() {
            end += 1;
        }
        (end > from).then_some(end)
    };
    if chars.get(i) != Some(&':') {
        return None;
    }
    let line_end = digits(i + 1)?;
    let line: String = chars[i + 1..line_end].iter().collect();
    let line = line.parse().ok()?;
    let end = match chars.get(line_end) {
        Some(':') => digits(line_end + 1).unwrap_or(line_end),
        _ => line_end,
    };
    Some((end, line))
}

/// A relative path as the file list writes it: `/` between parts, no leading `./`.
/// `None` for paths that leave the project folder.
fn clean_relative(path: &str) -> Option<String> {
    let mut path = path.replace('\\', "/");
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    if path.is_empty() || path.starts_with('/') || path.split('/').any(|p| p == "..") {
        return None;
    }
    Some(path)
}

/// `%20` → space; bad escapes stay as they are.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"D:\My Code\app";

    /// A file check that knows only `list`.
    fn files(list: &[&str]) -> impl Fn(&str) -> Option<String> {
        let list: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        move |p| list.iter().find(|f| f.as_str() == p).cloned()
    }

    fn web(start: usize, end: usize, url: &str) -> Option<Found> {
        Some(Found {
            start,
            end,
            target: LinkTarget::Web(url.into()),
        })
    }

    fn file(start: usize, end: usize, path: &str, line: Option<u32>) -> Option<Found> {
        Some(Found {
            start,
            end,
            target: LinkTarget::File(FileLink {
                path: path.into(),
                line,
            }),
        })
    }

    /// `link_at` with the project file list `list` under `ROOT`.
    fn at(text: &str, at: usize, list: &[&str]) -> Option<Found> {
        let find = files(list);
        let links = FileLinks {
            root: ROOT,
            find: &find,
        };
        link_at(text, at, Some(&links))
    }

    #[test]
    fn web_address_in_text() {
        let text = "see https://example.com/a?b=1&c=2 now";
        assert_eq!(
            link_at(text, 6, None),
            web(4, 33, "https://example.com/a?b=1&c=2")
        );
        assert_eq!(
            link_at(text, 32, None),
            web(4, 33, "https://example.com/a?b=1&c=2")
        );
    }

    #[test]
    fn trailing_punctuation_is_trimmed() {
        assert_eq!(
            link_at("(https://example.com/x).", 3, None),
            web(1, 22, "https://example.com/x")
        );
        assert_eq!(
            link_at("https://example.com/a,", 0, None),
            web(0, 21, "https://example.com/a")
        );
        let wiki = "https://en.wikipedia.org/wiki/Rust_(programming_language)";
        assert_eq!(link_at(wiki, 0, None), web(0, wiki.chars().count(), wiki));
        assert_eq!(
            link_at("\"https://example.com/q\"", 1, None),
            web(1, 22, "https://example.com/q")
        );
    }

    #[test]
    fn other_schemes_are_not_links() {
        for text in [
            "ftp://x.org/a",
            "javascript:alert(1)",
            "mailto:a@b.c",
            "file:///D:/x",
            "https://",
        ] {
            assert_eq!(link_at(text, 2, None), None, "{text}");
        }
    }

    #[test]
    fn outside_a_link_is_none() {
        assert_eq!(link_at("see https://example.com", 1, None), None);
        assert_eq!(link_at("see https://example.com", 3, None), None);
        assert_eq!(link_at("short", 99, None), None);
    }

    #[test]
    fn relative_path_with_line() {
        let text = "Update(src/chart.rs:42) done";
        let want = file(7, 22, "src/chart.rs", Some(42));
        assert_eq!(at(text, 9, &["src/chart.rs"]), want);
        // The line number is part of the link too.
        assert_eq!(at(text, 21, &["src/chart.rs"]), want);
        assert_eq!(at(text, 6, &["src/chart.rs"]), None);
    }

    #[test]
    fn line_and_column() {
        assert_eq!(
            at("src/chart.rs:42:7", 0, &["src/chart.rs"]),
            file(0, 17, "src/chart.rs", Some(42))
        );
        // A sentence's full stop isn't part of the path.
        assert_eq!(
            at("See src/chart.rs.", 5, &["src/chart.rs"]),
            file(4, 16, "src/chart.rs", None)
        );
    }

    #[test]
    fn dot_slash_and_backslashes() {
        assert_eq!(
            at("./src/chart.rs", 3, &["src/chart.rs"]),
            file(0, 14, "src/chart.rs", None)
        );
        assert_eq!(
            at(r"src\chart.rs", 3, &["src/chart.rs"]),
            file(0, 12, "src/chart.rs", None)
        );
        assert_eq!(
            at("README.md", 0, &["README.md"]),
            file(0, 9, "README.md", None)
        );
    }

    #[test]
    fn unknown_paths_are_not_links() {
        assert_eq!(at("src/nope.rs", 2, &["src/chart.rs"]), None);
        assert_eq!(at("/src/chart.rs", 2, &["src/chart.rs"]), None);
        assert_eq!(at("../src/chart.rs", 4, &["src/chart.rs"]), None);
    }

    #[test]
    fn full_path_with_spaces_in_the_root() {
        let text = r"Wrote D:\My Code\app\src\chart.rs:9 ok";
        let want = file(6, 35, "src/chart.rs", Some(9));
        assert_eq!(at(text, 25, &["src/chart.rs"]), want);
        // Inside the project folder's part counts too.
        assert_eq!(at(text, 10, &["src/chart.rs"]), want);
        assert_eq!(
            at(r"D:\My Code\app/README.md", 0, &["README.md"]),
            file(0, 24, "README.md", None)
        );
    }

    #[test]
    fn full_path_outside_the_project() {
        assert_eq!(at(r"D:\Other\src\chart.rs", 12, &["src/chart.rs"]), None);
        assert_eq!(
            at(r"D:\My Code\app2\src\chart.rs", 20, &["src/chart.rs"]),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn full_path_ignores_case_and_slashes() {
        assert_eq!(
            at("d:/my code/APP/src/chart.rs", 20, &["src/chart.rs"]),
            file(0, 27, "src/chart.rs", None)
        );
    }

    #[test]
    fn without_a_file_list_only_web_links() {
        assert_eq!(link_at("src/chart.rs", 2, None), None);
        assert_eq!(
            link_at("src/chart.rs https://x.org", 15, None),
            web(13, 26, "https://x.org")
        );
    }

    #[test]
    fn char_index_after_wide_text() {
        assert_eq!(
            link_at("→ 日本 https://x.org", 5, None),
            web(5, 18, "https://x.org")
        );
    }

    /// `osc8_target` with the file list `["src/chart.rs"]` under `root`.
    fn osc8(uri: &str, root: &str) -> Option<LinkTarget> {
        let find = files(&["src/chart.rs"]);
        let links = FileLinks { root, find: &find };
        osc8_target(uri, Some(&links))
    }

    fn chart() -> Option<LinkTarget> {
        Some(LinkTarget::File(FileLink {
            path: "src/chart.rs".into(),
            line: None,
        }))
    }

    /// Runs on every OS: a project folder written with `/` reads the same everywhere.
    #[test]
    fn osc8_targets() {
        const ROOT: &str = "/srv/My Code/app";
        assert_eq!(
            osc8("https://x.org", ROOT),
            Some(LinkTarget::Web("https://x.org".into()))
        );
        assert_eq!(
            osc8("file:///srv/My%20Code/app/src/chart.rs", ROOT),
            chart()
        );
        assert_eq!(
            osc8("file://localhost/srv/My%20Code/app/src/chart.rs", ROOT),
            chart()
        );
        assert_eq!(
            osc8("file://other-pc/srv/My%20Code/app/src/chart.rs", ROOT),
            None
        );
        assert_eq!(osc8("ms-settings:display", ROOT), None);
        assert_eq!(osc8("file:///srv/Other/x.rs", ROOT), None);
        assert_eq!(
            osc8_target("file:///srv/My%20Code/app/src/chart.rs", None),
            None
        );
    }

    /// `file:///D:/...` is the Windows path `D:\...`.
    #[cfg(windows)]
    #[test]
    fn osc8_file_addresses_with_a_drive_letter() {
        assert_eq!(osc8("file:///D:/My%20Code/app/src/chart.rs", ROOT), chart());
        assert_eq!(osc8("file:///D:/Other/x.rs", ROOT), None);
    }
}
