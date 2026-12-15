//! Syntax colors for the code viewer. Runs on the highlighter thread.
//!
//! syntect parses each line into scopes ("storage.type.rust", "string.quoted.double"...).
//! We map scopes to a few [`Token`] kinds ourselves instead of using a syntect theme, because
//! some grammars give keywords and types the same scope (Rust's `let` and `u32` are both
//! `storage.type`), and only the word itself tells them apart.

use std::path::Path;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use super::load::TextFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    Type,
    Function,
    /// Attributes and decorators: `#[derive(..)]`, `@decorator`.
    Meta,
    Heading,
    Emphasis,
    Strong,
    Invalid,
}

/// A colored part of one line (byte offsets in the line). Plain text has no spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub token: Token,
}

/// Lines that long stop the coloring (minified files would take forever).
pub const MAX_LINE_BYTES: usize = 5000;

/// What a scope means for the color.
#[derive(Clone, Copy)]
enum Rule {
    Is(Token),
    /// No opinion: look at the scope around it (so `"` takes the string's color).
    Outer,
    /// `storage.type`: `let`, `fn`, `const` are keywords; `u32`, `str`, `Self` are types.
    StorageType,
    /// `keyword.operator`: words (`and`, `typeof`, `new`) are keywords, symbols are plain.
    Operator,
}

/// Checked in order for each scope, innermost scope first. More specific prefixes first.
const RULES: &[(&str, Rule)] = &[
    ("punctuation", Rule::Outer),
    ("meta.annotation", Rule::Is(Token::Meta)),
    ("meta.attribute", Rule::Is(Token::Meta)),
    ("meta", Rule::Outer),
    ("variable.annotation", Rule::Is(Token::Meta)),
    ("comment", Rule::Is(Token::Comment)),
    ("constant.character.escape", Rule::Is(Token::String)),
    ("string", Rule::Is(Token::String)),
    ("constant.numeric", Rule::Is(Token::Number)),
    ("constant.language", Rule::Is(Token::Number)),
    ("constant.character", Rule::Is(Token::String)),
    ("support.constant", Rule::Is(Token::Number)),
    ("constant", Rule::Is(Token::Plain)),
    ("keyword.operator", Rule::Operator),
    ("keyword", Rule::Is(Token::Keyword)),
    ("storage.modifier", Rule::Is(Token::Keyword)),
    ("storage.type.numeric", Rule::Is(Token::Type)),
    ("storage.type", Rule::StorageType),
    ("storage", Rule::Is(Token::Keyword)),
    ("variable.language", Rule::Is(Token::Keyword)),
    ("variable.function", Rule::Is(Token::Function)),
    ("entity.name.function", Rule::Is(Token::Function)),
    ("entity.name.macro", Rule::Is(Token::Function)),
    ("support.function", Rule::Is(Token::Function)),
    ("support.macro", Rule::Is(Token::Function)),
    ("entity.other.attribute-name", Rule::Is(Token::Function)),
    ("entity.name.section", Rule::Is(Token::Heading)),
    ("markup.heading", Rule::Is(Token::Heading)),
    ("entity.name", Rule::Is(Token::Type)),
    ("entity.other.inherited-class", Rule::Is(Token::Type)),
    ("support.type", Rule::Is(Token::Type)),
    ("support.class", Rule::Is(Token::Type)),
    ("markup.bold", Rule::Is(Token::Strong)),
    ("markup.italic", Rule::Is(Token::Emphasis)),
    ("markup.raw", Rule::Is(Token::String)),
    ("markup.inline.raw", Rule::Is(Token::String)),
    ("markup.quote", Rule::Is(Token::Comment)),
    ("invalid", Rule::Is(Token::Invalid)),
    ("variable", Rule::Is(Token::Plain)),
];

/// Words that grammars mark `storage.type` but read as keywords.
const DECLARATION_WORDS: &[&str] = &[
    "let",
    "const",
    "var",
    "static",
    "mut",
    "fn",
    "func",
    "function",
    "def",
    "class",
    "struct",
    "enum",
    "impl",
    "trait",
    "interface",
    "type",
    "module",
    "namespace",
    "union",
    "mod",
    "val",
    "fun",
    "record",
    "dyn",
    "extern",
    "typedef",
    "package",
];

pub struct Highlighter {
    syntaxes: SyntaxSet,
    rules: Vec<(Scope, Rule)>,
}

impl Highlighter {
    /// Loads the grammars (tens of milliseconds): do it on the highlighter thread.
    pub fn new() -> Self {
        let rules = RULES
            .iter()
            .map(|(name, rule)| (Scope::new(name).expect("valid scope"), *rule))
            .collect();
        Self {
            syntaxes: two_face::syntax::extra_newlines(),
            rules,
        }
    }

    /// The language name for a file, or None for plain text.
    #[cfg(test)]
    pub fn language(&self, path: &Path, first_line: &str) -> Option<&str> {
        self.syntax(path, first_line).map(|s| s.name.as_str())
    }

    fn syntax(&self, path: &Path, first_line: &str) -> Option<&SyntaxReference> {
        let ss = &self.syntaxes;
        let name = path.file_name().and_then(|n| n.to_str());
        let ext = path.extension().and_then(|e| e.to_str());
        // Whole names first: "Dockerfile", "Makefile", "CMakeLists.txt".
        name.and_then(|n| ss.find_syntax_by_extension(n))
            .or_else(|| ext.and_then(|e| ss.find_syntax_by_extension(e)))
            .or_else(|| ss.find_syntax_by_first_line(first_line))
            .filter(|s| s.name != "Plain Text")
    }

    /// Spans for every line, or None if the file is plain text or `cancelled()` turned true.
    pub fn highlight(
        &self,
        path: &Path,
        file: &TextFile,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<Vec<Span>>> {
        let first = file.lines.first().map_or("", |_| file.line(0));
        let syntax = self.syntax(path, first)?;
        let mut state = ParseState::new(syntax);
        let mut stack = ScopeStack::new();
        let mut out = Vec::with_capacity(file.lines.len());
        let mut line_buf = String::new();
        for i in 0..file.lines.len() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            let line = file.line(i);
            if line.len() > MAX_LINE_BYTES {
                break;
            }
            // The grammars expect each line to end with a newline.
            line_buf.clear();
            line_buf.push_str(line);
            line_buf.push('\n');
            let Ok(ops) = state.parse_line(&line_buf, &self.syntaxes) else {
                break;
            };
            let mut spans: Vec<Span> = Vec::new();
            let mut last = 0;
            for (pos, op) in ops {
                let pos = pos.min(line.len());
                if pos > last {
                    self.push(&mut spans, &stack, line, last, pos);
                    last = pos;
                }
                if stack.apply(&op).is_err() {
                    break;
                }
            }
            if line.len() > last {
                self.push(&mut spans, &stack, line, last, line.len());
            }
            out.push(spans);
        }
        out.resize_with(file.lines.len(), Vec::new);
        Some(out)
    }

    /// Add `line[start..end]` (styled by `stack`), merging with the previous span if alike.
    fn push(
        &self,
        spans: &mut Vec<Span>,
        stack: &ScopeStack,
        line: &str,
        start: usize,
        end: usize,
    ) {
        let token = self.token(stack, &line[start..end]);
        if token == Token::Plain {
            return;
        }
        if let Some(prev) = spans.last_mut()
            && prev.token == token
            && prev.end as usize == start
        {
            prev.end = end as u32;
            return;
        }
        spans.push(Span {
            start: start as u32,
            end: end as u32,
            token,
        });
    }

    fn token(&self, stack: &ScopeStack, text: &str) -> Token {
        for scope in stack.as_slice().iter().rev() {
            let Some((_, rule)) = self.rules.iter().find(|(p, _)| p.is_prefix_of(*scope)) else {
                continue;
            };
            match rule {
                Rule::Is(token) => return *token,
                Rule::Outer => continue,
                Rule::StorageType => {
                    let word = text.trim();
                    return if DECLARATION_WORDS.contains(&word) {
                        Token::Keyword
                    } else {
                        Token::Type
                    };
                }
                Rule::Operator => {
                    let word = text.trim();
                    let is_word = !word.is_empty() && word.chars().all(char::is_alphabetic);
                    return if is_word {
                        Token::Keyword
                    } else {
                        Token::Plain
                    };
                }
            }
        }
        Token::Plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::{Content, load};
    use crate::testutil::TempDir;
    use std::sync::OnceLock;

    #[test]
    fn the_highlighter_colours_fenced_code_by_its_language() {
        let file = crate::files::load::text_file("```rust\nfn main() {}\n```\n");
        let spans = hl()
            .highlight(Path::new("x.md"), &file, &|| false)
            .expect("markdown is highlighted");
        assert!(
            spans[1].iter().any(|s| s.token == Token::Keyword),
            "{:?}",
            spans[1]
        );
    }

    fn hl() -> &'static Highlighter {
        static H: OnceLock<Highlighter> = OnceLock::new();
        H.get_or_init(Highlighter::new)
    }

    fn file(t: &TempDir, name: &str, code: &str) -> (std::path::PathBuf, TextFile) {
        let path = t.path().join(name);
        std::fs::write(&path, code).unwrap();
        match load(&path) {
            Content::Text(f) => (path, f),
            other => panic!("{other:?}"),
        }
    }

    /// The token at the first place `needle` appears in line `line`.
    fn token(f: &TextFile, spans: &[Vec<Span>], line: usize, needle: &str) -> Token {
        let at = f.line(line).find(needle).expect("needle in line") as u32;
        spans[line]
            .iter()
            .find(|s| s.start <= at && at < s.end)
            .map_or(Token::Plain, |s| s.token)
    }

    const RUST: &str =
        "fn main() {\n    let n: u32 = 42; // note\n    let s = \"hi\";\n    Self::run(s)\n}\n";

    #[test]
    fn rust_keywords_types_numbers_strings_and_comments() {
        let t = TempDir::new("hl-rust");
        let (path, f) = file(&t, "main.rs", RUST);
        assert_eq!(hl().language(&path, f.line(0)), Some("Rust"));
        let spans = hl().highlight(&path, &f, &|| false).unwrap();
        assert_eq!(spans.len(), f.lines.len());
        assert_eq!(token(&f, &spans, 0, "fn"), Token::Keyword);
        assert_eq!(token(&f, &spans, 0, "main"), Token::Function);
        assert_eq!(token(&f, &spans, 1, "let"), Token::Keyword);
        assert_eq!(token(&f, &spans, 1, "u32"), Token::Type);
        assert_eq!(token(&f, &spans, 1, "42"), Token::Number);
        assert_eq!(token(&f, &spans, 1, "// note"), Token::Comment);
        assert_eq!(token(&f, &spans, 1, " n"), Token::Plain);
        // The quotes take the string's color too.
        assert_eq!(token(&f, &spans, 2, "\"hi"), Token::String);
        assert_eq!(token(&f, &spans, 3, "Self"), Token::Type);
    }

    #[test]
    fn typescript_and_toml_are_known() {
        let t = TempDir::new("hl-ts");
        let (path, f) = file(&t, "a.ts", "const x: number = f('y');\n");
        let spans = hl().highlight(&path, &f, &|| false).unwrap();
        assert_eq!(token(&f, &spans, 0, "const"), Token::Keyword);
        assert_eq!(token(&f, &spans, 0, "number"), Token::Type);
        assert_eq!(token(&f, &spans, 0, "'y'"), Token::String);
        let (path, f) = file(&t, "Cargo.toml", "name = \"x\" # c\n");
        assert_eq!(hl().language(&path, f.line(0)), Some("TOML"));
    }

    #[test]
    fn a_shebang_names_the_language_when_there_is_no_extension() {
        let t = TempDir::new("hl-shebang");
        let (path, f) = file(
            &t,
            "deploy",
            "#!/usr/bin/env python3\ndef go():\n    pass\n",
        );
        assert_eq!(hl().language(&path, f.line(0)), Some("Python"));
        let spans = hl().highlight(&path, &f, &|| false).unwrap();
        assert_eq!(token(&f, &spans, 1, "def"), Token::Keyword);
    }

    #[test]
    fn unknown_files_are_plain() {
        let t = TempDir::new("hl-plain");
        let (path, f) = file(&t, "notes.qqq", "just text\n");
        assert_eq!(hl().language(&path, f.line(0)), None);
        assert!(hl().highlight(&path, &f, &|| false).is_none());
    }

    #[test]
    fn cancelling_gives_nothing() {
        let t = TempDir::new("hl-cancel");
        let (path, f) = file(&t, "main.rs", RUST);
        assert!(hl().highlight(&path, &f, &|| true).is_none());
    }

    #[test]
    fn coloring_stops_at_a_huge_line() {
        let t = TempDir::new("hl-long");
        let long = format!("let a = \"{}\";", "x".repeat(MAX_LINE_BYTES));
        let code = format!("let n = 1;\n{long}\nlet m = 2;\n");
        let (path, f) = file(&t, "min.rs", &code);
        let spans = hl().highlight(&path, &f, &|| false).unwrap();
        assert_eq!(token(&f, &spans, 0, "1"), Token::Number);
        assert!(spans[1].is_empty() && spans[2].is_empty());
    }
}
