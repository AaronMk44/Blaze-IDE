//! Reads git's machine-readable output: status, log, branches, name-status lists and diffs.

/// What happened to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Modified,
    Added,
    Deleted,
    Renamed,
    /// New, and git doesn't have it yet.
    Untracked,
    /// A merge or rebase stopped on it.
    Conflict,
}

impl Kind {
    /// The letter shown next to the file, as in VS Code.
    pub fn letter(self) -> char {
        match self {
            Kind::Modified => 'M',
            Kind::Added => 'A',
            Kind::Deleted => 'D',
            Kind::Renamed => 'R',
            Kind::Untracked => 'U',
            Kind::Conflict => '!',
        }
    }

    /// A status letter from git (`M`, `A`, …); None for `.` (no change) and unknown letters.
    fn from_git(letter: u8) -> Option<Kind> {
        match letter {
            b'M' | b'T' => Some(Kind::Modified),
            b'A' | b'C' => Some(Kind::Added),
            b'D' => Some(Kind::Deleted),
            b'R' => Some(Kind::Renamed),
            _ => None,
        }
    }
}

/// One changed file. Paths are relative to the repo's top folder, with `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// The name before a rename.
    pub old_path: Option<String>,
    pub kind: Kind,
}

/// `git status --porcelain=v2 -z --branch`, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// None when HEAD is detached.
    pub branch: Option<String>,
    /// The full commit id; None before the first commit.
    pub head: Option<String>,
    /// The branch this one follows, e.g. "origin/main".
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// What the next commit takes.
    pub staged: Vec<FileChange>,
    /// Everything else: changed, deleted, new and conflicted files, in git's order.
    pub unstaged: Vec<FileChange>,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Reads `git status --porcelain=v2 -z --branch` (with `--untracked-files=all`).
pub fn parse_status(out: &[u8]) -> Status {
    let mut s = Status::default();
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(field) = fields.next() {
        let line = text(field);
        if let Some(header) = line.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => s.head = (value != "(initial)").then(|| value.to_owned()),
                "branch.head" => s.branch = (value != "(detached)").then(|| value.to_owned()),
                "branch.upstream" => s.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for part in value.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            s.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            s.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = line.as_bytes()[0];
        match kind {
            b'1' | b'2' => {
                // `1 XY sub mH mI mW hH hI path`; `2` adds `Xscore` and then the old path.
                let before_path = if kind == b'1' { 8 } else { 9 };
                let parts: Vec<&str> = line.splitn(before_path + 1, ' ').collect();
                let (Some(xy), Some(path)) = (parts.get(1), parts.get(before_path)) else {
                    continue;
                };
                let old_path = if kind == b'2' {
                    fields.next().map(text)
                } else {
                    None
                };
                let xy = xy.as_bytes();
                let entry = |k: Kind| FileChange {
                    path: (*path).to_owned(),
                    old_path: if k == Kind::Renamed {
                        old_path.clone()
                    } else {
                        None
                    },
                    kind: k,
                };
                if let Some(k) = xy.first().copied().and_then(Kind::from_git) {
                    s.staged.push(entry(k));
                }
                if let Some(k) = xy.get(1).copied().and_then(Kind::from_git) {
                    s.unstaged.push(entry(k));
                }
            }
            b'u' => {
                // `u XY sub m1 m2 m3 mW h1 h2 h3 path`
                if let Some(path) = line.splitn(11, ' ').nth(10) {
                    s.unstaged.push(FileChange {
                        path: path.to_owned(),
                        old_path: None,
                        kind: Kind::Conflict,
                    });
                }
            }
            b'?' => {
                if let Some(path) = line.strip_prefix("? ") {
                    s.unstaged.push(FileChange {
                        path: path.to_owned(),
                        old_path: None,
                        kind: Kind::Untracked,
                    });
                }
            }
            _ => {}
        }
    }
    s
}

/// One commit from `git log`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub short: String,
    pub author: String,
    /// Seconds since 1970.
    pub time: i64,
    /// The message's first line.
    pub subject: String,
    /// The rest of the message, trimmed.
    pub body: String,
}

/// For `git log -z --format=…`: fields split by 0x1f, commits by NUL.
pub const LOG_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%at%x1f%B";

/// Reads `git log -z --format=LOG_FORMAT`.
pub fn parse_log(out: &[u8]) -> Vec<Commit> {
    out.split(|b| *b == 0)
        .filter_map(|record| {
            let record = text(record);
            let record = record.trim_start_matches('\n');
            let mut parts = record.splitn(5, '\x1f');
            let id = parts.next()?.trim();
            if id.is_empty() {
                return None;
            }
            let short = parts.next()?;
            let author = parts.next()?;
            let time = parts.next()?.trim().parse().unwrap_or(0);
            let message = parts.next().unwrap_or("").trim();
            let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
            Some(Commit {
                id: id.to_owned(),
                short: short.to_owned(),
                author: author.to_owned(),
                time,
                subject: subject.trim().to_owned(),
                body: body.trim().to_owned(),
            })
        })
        .collect()
}

/// Reads `--name-status -z` output: a status (`M`, `R087`, …) then one path, or two for
/// renames and copies.
pub fn parse_name_status(out: &[u8]) -> Vec<FileChange> {
    let mut files = Vec::new();
    let mut fields = out
        .split(|b| *b == 0)
        .map(|f| text(f).trim_matches('\n').to_owned())
        .filter(|f| !f.is_empty());
    while let Some(status) = fields.next() {
        let letter = status.as_bytes()[0];
        let two_paths = matches!(letter, b'R' | b'C');
        let first = fields.next();
        let (path, old_path) = if two_paths {
            (fields.next(), first)
        } else {
            (first, None)
        };
        let Some(path) = path else { break };
        let kind = match letter {
            b'U' => Kind::Conflict,
            other => Kind::from_git(other).unwrap_or(Kind::Modified),
        };
        files.push(FileChange {
            path,
            old_path: if kind == Kind::Renamed {
                old_path
            } else {
                None
            },
            kind,
        });
    }
    files
}

/// A local or remote branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    /// "main", or "origin/main" for a remote branch.
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// For `git for-each-ref --format=…` (run with `LC_ALL=C`, so "ahead"/"behind" are English).
pub const BRANCH_FORMAT: &str =
    "%(refname)%00%(HEAD)%00%(upstream:short)%00%(upstream:track,nobracket)";

/// Reads `git for-each-ref --format=BRANCH_FORMAT refs/heads refs/remotes`: local branches,
/// then remote ones, in git's order, without `<remote>/HEAD`.
pub fn parse_branches(out: &[u8]) -> Vec<Branch> {
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for line in out.split(|b| *b == b'\n') {
        let line = text(line);
        let line = line.trim_end_matches('\r');
        let parts: Vec<&str> = line.split('\0').collect();
        let [refname, head, upstream, track] = parts[..] else {
            continue;
        };
        let (name, is_remote) = if let Some(n) = refname.strip_prefix("refs/heads/") {
            (n, false)
        } else if let Some(n) = refname.strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue;
            }
            (n, true)
        } else {
            continue;
        };
        let (mut ahead, mut behind) = (0, 0);
        for part in track.split(", ") {
            if let Some(n) = part.strip_prefix("ahead ") {
                ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix("behind ") {
                behind = n.trim().parse().unwrap_or(0);
            }
        }
        let branch = Branch {
            name: name.to_owned(),
            remote: is_remote,
            current: head == "*",
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            ahead,
            behind,
        };
        if is_remote {
            remote.push(branch);
        } else {
            local.push(branch);
        }
    }
    local.extend(remote);
    local
}

/// What a diff line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// The start of a changed part (`@@ … @@`); its text is what git shows after it.
    Hunk,
    Context,
    Added,
    Removed,
}

/// One line of a diff, with its number in the old and the new file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

/// One file's diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub lines: Vec<DiffLine>,
    pub binary: bool,
    /// Stopped after [`MAX_DIFF_LINES`] lines.
    pub cut: bool,
    /// The file's name before a rename.
    pub renamed_from: Option<String>,
}

/// Diffs stop after this many lines.
pub const MAX_DIFF_LINES: usize = 20_000;

impl Diff {
    /// Adds a line; false once the diff is full (it is then marked cut).
    fn push(&mut self, line: DiffLine) -> bool {
        if self.lines.len() >= MAX_DIFF_LINES {
            self.cut = true;
            return false;
        }
        self.lines.push(line);
        true
    }
}

/// `@@ -12,3 +12,4 @@ heading` → (12, 12, "heading").
fn hunk_start(line: &str) -> Option<(u32, u32, &str)> {
    let rest = line.strip_prefix("@@ ")?;
    let (ranges, heading) = rest.split_once(" @@").unwrap_or((rest, ""));
    let mut parts = ranges.split(' ');
    let number = |s: Option<&str>, sign: char| -> Option<u32> {
        s?.strip_prefix(sign)?.split(',').next()?.parse().ok()
    };
    let old = number(parts.next(), '-')?;
    let new = number(parts.next(), '+')?;
    Some((old, new, heading.trim()))
}

/// Reads one file's unified diff (`git diff` / `git show`).
pub fn parse_diff(out: &[u8]) -> Diff {
    let mut diff = Diff::default();
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    for raw in out.split(|b| *b == b'\n') {
        let line = text(raw);
        let line = line.strip_suffix('\r').unwrap_or(&line);
        if let Some((o, n, heading)) = hunk_start(line) {
            in_hunk = true;
            (old, new) = (o, n);
            let hunk = DiffLine {
                kind: LineKind::Hunk,
                old: None,
                new: None,
                text: heading.to_owned(),
            };
            if !diff.push(hunk) {
                break;
            }
            continue;
        }
        if !in_hunk || line.starts_with("diff --git ") {
            in_hunk = false;
            if let Some(from) = line.strip_prefix("rename from ") {
                diff.renamed_from = Some(from.to_owned());
            } else if line.starts_with("Binary files ") && line.ends_with(" differ") {
                diff.binary = true;
            }
            continue;
        }
        let (kind, rest) = match line.chars().next() {
            Some(' ') => (LineKind::Context, &line[1..]),
            Some('+') => (LineKind::Added, &line[1..]),
            Some('-') => (LineKind::Removed, &line[1..]),
            // "\ No newline at end of file", or the empty piece after the last newline.
            _ => continue,
        };
        let (o, n) = match kind {
            LineKind::Context => (Some(old), Some(new)),
            LineKind::Added => (None, Some(new)),
            _ => (Some(old), None),
        };
        let pushed = diff.push(DiffLine {
            kind,
            old: o,
            new: n,
            text: rest.to_owned(),
        });
        if !pushed {
            break;
        }
        if o.is_some() {
            old += 1;
        }
        if n.is_some() {
            new += 1;
        }
    }
    diff
}

/// A new file git doesn't have yet, as a diff where every line is added.
pub fn new_file_diff(bytes: &[u8]) -> Diff {
    let mut diff = Diff::default();
    if bytes[..bytes.len().min(8000)].contains(&0) {
        diff.binary = true;
        return diff;
    }
    let content = text(bytes);
    for (i, line) in content.lines().enumerate() {
        let added = DiffLine {
            kind: LineKind::Added,
            old: None,
            new: Some(i as u32 + 1),
            text: line.strip_suffix('\r').unwrap_or(line).to_owned(),
        };
        if !diff.push(added) {
            break;
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &[u8] = b"# branch.oid 1234567890abcdef1234567890abcdef12345678\0\
# branch.head main\0# branch.upstream origin/main\0# branch.ab +1 -2\0\
1 M. N... 100644 100644 100644 aaaa bbbb src/login.rs\0\
1 .M N... 100644 100644 100644 aaaa aaaa src/main.rs\0\
1 MM N... 100644 100644 100644 aaaa bbbb both.rs\0\
2 R. N... 100644 100644 100644 aaaa aaaa R100 new name.rs\0old name.rs\0\
1 .D N... 100644 100644 000000 aaaa aaaa old.txt\0\
u UU N... 100644 100644 100644 100644 aaaa bbbb cccc clash.rs\0\
? docs/na\xc3\xafve plan.md\0";

    #[test]
    fn status_splits_staged_and_unstaged() {
        let s = parse_status(STATUS);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (1, 2));
        let staged: Vec<_> = s
            .staged
            .iter()
            .map(|c| (c.kind.letter(), c.path.as_str()))
            .collect();
        assert_eq!(
            staged,
            [
                ('M', "src/login.rs"),
                ('M', "both.rs"),
                ('R', "new name.rs")
            ]
        );
        assert_eq!(s.staged[2].old_path.as_deref(), Some("old name.rs"));
        let unstaged: Vec<_> = s
            .unstaged
            .iter()
            .map(|c| (c.kind.letter(), c.path.as_str()))
            .collect();
        assert_eq!(
            unstaged,
            [
                ('M', "src/main.rs"),
                ('M', "both.rs"),
                ('D', "old.txt"),
                ('!', "clash.rs"),
                ('U', "docs/naïve plan.md")
            ]
        );
    }

    #[test]
    fn status_of_detached_head_and_first_commit() {
        let s = parse_status(b"# branch.oid (initial)\0# branch.head main\0");
        assert_eq!((s.head, s.branch.as_deref()), (None, Some("main")));
        let s = parse_status(b"# branch.oid abcdef1234\0# branch.head (detached)\0");
        assert_eq!((s.head.as_deref(), s.branch), (Some("abcdef1234"), None));
    }

    #[test]
    fn log_reads_several_line_messages() {
        let out = b"aaaa1111\x1faaaa111\x1fAda\x1f1700000000\x1fFix the login redirect\n\nIt sent users home.\n\0\
bbbb2222\x1fbbbb222\x1fBo\x1f1690000000\x1fQuote \"this\" & that\n";
        let log = parse_log(out);
        assert_eq!(log.len(), 2);
        assert_eq!(
            (log[0].subject.as_str(), log[0].body.as_str()),
            ("Fix the login redirect", "It sent users home.")
        );
        assert_eq!(
            (log[1].short.as_str(), log[1].author.as_str(), log[1].time),
            ("bbbb222", "Bo", 1690000000)
        );
        assert_eq!(log[1].subject, "Quote \"this\" & that");
        assert_eq!(log[1].body, "");
    }

    #[test]
    fn name_status_reads_renames() {
        let files = parse_name_status(b"\nM\0src/a.rs\0R087\0old.rs\0new.rs\0A\0b.txt\0D\0c.txt\0");
        let got: Vec<_> = files
            .iter()
            .map(|c| (c.kind.letter(), c.path.as_str(), c.old_path.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ('M', "src/a.rs", None),
                ('R', "new.rs", Some("old.rs")),
                ('A', "b.txt", None),
                ('D', "c.txt", None)
            ]
        );
    }

    #[test]
    fn branches_read_local_and_remote() {
        let out = b"refs/heads/main\0*\0origin/main\0ahead 1, behind 2\n\
refs/heads/feature\0 \0\0\n\
refs/heads/gone\0 \0origin/gone\0gone\n\
refs/remotes/origin/HEAD\0 \0\0\n\
refs/remotes/origin/main\0 \0\0\n";
        let b = parse_branches(out);
        let names: Vec<_> = b
            .iter()
            .map(|b| (b.name.as_str(), b.remote, b.current))
            .collect();
        assert_eq!(
            names,
            [
                ("main", false, true),
                ("feature", false, false),
                ("gone", false, false),
                ("origin/main", true, false)
            ]
        );
        assert_eq!(
            (b[0].ahead, b[0].behind, b[0].upstream.as_deref()),
            (1, 2, Some("origin/main"))
        );
        assert_eq!((b[2].ahead, b[2].behind), (0, 0));
    }

    const DIFF: &str = "diff --git a/src/login.rs b/src/login.rs\nindex 1111111..2222222 100644\n\
--- a/src/login.rs\n+++ b/src/login.rs\n@@ -12,3 +12,3 @@ fn login() {\n fn login() {\n\
-    let url = \"/home\";\n+    let url = next_url();\n }\n@@ -40,2 +40,3 @@\n a\n+b\n c\n\
\\ No newline at end of file\n";

    #[test]
    fn diff_numbers_old_and_new_lines() {
        use LineKind::*;
        let d = parse_diff(DIFF.as_bytes());
        let got: Vec<_> = d.lines.iter().map(|l| (l.kind, l.old, l.new)).collect();
        assert_eq!(
            got,
            [
                (Hunk, None, None),
                (Context, Some(12), Some(12)),
                (Removed, Some(13), None),
                (Added, None, Some(13)),
                (Context, Some(14), Some(14)),
                (Hunk, None, None),
                (Context, Some(40), Some(40)),
                (Added, None, Some(41)),
                (Context, Some(41), Some(42))
            ]
        );
        assert_eq!(d.lines[2].text, "    let url = \"/home\";");
        assert_eq!(d.lines[0].text, "fn login() {");
        assert!(!d.binary && !d.cut && d.renamed_from.is_none());
    }

    #[test]
    fn diff_drops_windows_line_ends() {
        let d = parse_diff(DIFF.replace('\n', "\r\n").as_bytes());
        assert!(d.lines.iter().all(|l| !l.text.ends_with('\r')));
        assert_eq!(d.lines[3].text, "    let url = next_url();");
    }

    #[test]
    fn diff_of_renames_binaries_and_long_files() {
        let r = parse_diff(
            b"diff --git a/old.rs b/new.rs\nsimilarity index 90%\nrename from old.rs\nrename to new.rs\n",
        );
        assert_eq!(r.renamed_from.as_deref(), Some("old.rs"));
        let b = parse_diff(
            b"diff --git a/logo.png b/logo.png\nindex 1..2 100644\nBinary files a/logo.png and b/logo.png differ\n",
        );
        assert!(b.binary && b.lines.is_empty());
        let long = format!("@@ -0,0 +1,20001 @@\n{}", "+x\n".repeat(20_001));
        let l = parse_diff(long.as_bytes());
        assert_eq!(l.lines.len(), MAX_DIFF_LINES);
        assert!(l.cut);
    }

    #[test]
    fn new_files_are_all_added() {
        let d = new_file_diff(b"a\r\nb\n");
        let got: Vec<_> = d
            .lines
            .iter()
            .map(|l| (l.kind, l.new, l.text.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (LineKind::Added, Some(1), "a"),
                (LineKind::Added, Some(2), "b")
            ]
        );
        assert!(new_file_diff(b"PNG\0\x01").binary);
    }
}
