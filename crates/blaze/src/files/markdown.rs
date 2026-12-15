//! A Markdown file as blocks to draw: headings, paragraphs, list items, quotes, code,
//! tables, rules and pictures. Lists and quotes are flattened: each block carries its list
//! and quote depth. Parsed on the files worker when the file loads.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use pulldown_cmark::{CodeBlockKind, Event, MetadataBlockKind, Options, Parser, Tag, TagEnd};

use super::load::TextFile;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Words in headings, paragraphs and tables (code isn't counted).
    pub words: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// List depth: 0 outside lists, 1 inside a top-level list item.
    pub indent: u8,
    /// Block-quote depth.
    pub quote: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Heading {
        level: u8,
        text: Vec<Inline>,
        /// GitHub's anchor for it: `#setup--run`.
        anchor: String,
    },
    /// `marker` is set on a list item's first paragraph.
    Paragraph {
        text: Vec<Inline>,
        marker: Option<Marker>,
    },
    /// Code, front matter and raw HTML. Each line points into the file's text.
    Code {
        lang: String,
        lines: Vec<CodeLine>,
    },
    /// The header row first.
    Table {
        rows: Vec<Vec<String>>,
    },
    Rule,
    /// A picture in a paragraph of only pictures; `link` if it's wrapped in a link.
    Image {
        src: String,
        alt: String,
        link: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marker {
    Bullet,
    Number(u64),
    Task(bool),
}

/// A piece of text with one style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

/// One line of a code block: `file.line(line)[col..]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeLine {
    pub line: usize,
    pub col: usize,
}

/// Where a link or picture address points.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// `http:`, `https:` or `mailto:`, as written.
    Web(String),
    /// A file or folder inside the project; `line` from a `#L12` ending.
    File { path: PathBuf, line: Option<u32> },
    /// `#anchor` in the same file, lowercased.
    Heading(String),
    /// Not followed: another scheme, or a path outside the project.
    Nowhere,
}

/// Where `href`, written in the Markdown file `md`, points. Paths are relative to the
/// file's folder, or to `root` with a leading `/`, and must stay inside `root`.
pub fn target(md: &Path, root: &Path, href: &str) -> Target {
    let href = href.trim();
    if let Some((scheme, _)) = href.split_once(':')
        && !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
    {
        return match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" | "mailto" => Target::Web(href.to_string()),
            // Everything else (javascript:, file:, data:, editor links, C:) isn't followed.
            _ => Target::Nowhere,
        };
    }
    if href.starts_with("//") {
        return Target::Nowhere;
    }
    let (rest, fragment) = match href.split_once('#') {
        Some((rest, fragment)) => (rest, Some(percent_decode(fragment))),
        None => (href, None),
    };
    let rest = rest.split_once('?').map_or(rest, |(path, _)| path);
    let path = percent_decode(rest);
    if path.is_empty() {
        return match fragment {
            Some(f) if !f.is_empty() => Target::Heading(f.to_lowercase()),
            _ => Target::Nowhere,
        };
    }
    // `\` separates too on Windows (`..\..\x`). One segment at a time, since Windows
    // `\\?\` paths don't treat `/` as a separator.
    let separators: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    let mut out = if path.starts_with(separators) {
        root.to_path_buf()
    } else {
        match md.parent() {
            Some(folder) => folder.to_path_buf(),
            None => return Target::Nowhere,
        }
    };
    for segment in path.split(separators) {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            segment => out.push(segment),
        }
    }
    if !out.starts_with(root) || out.components().any(|c| c == Component::ParentDir) {
        return Target::Nowhere;
    }
    let line = fragment
        .as_deref()
        .and_then(|f| f.strip_prefix('L'))
        .and_then(|n| n.parse().ok());
    Target::File { path: out, line }
}

/// `%20` and the like decoded (as UTF-8); anything else kept as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|&b| hex(b)),
                bytes.get(i + 2).and_then(|&b| hex(b)),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `.md` and `.markdown`, not case-sensitive.
pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// The file's text as blocks. Raw HTML stays text; comment-only HTML blocks are dropped.
pub fn parse(file: &TextFile) -> Doc {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut builder = Builder::new(file);
    for (event, range) in Parser::new_ext(&file.text, options).into_offset_iter() {
        builder.event(event, range);
    }
    builder.flush();
    Doc {
        blocks: builder.blocks,
        words: builder.words,
    }
}

impl Doc {
    /// The block index of the heading with this anchor (not case-sensitive).
    pub fn heading(&self, anchor: &str) -> Option<usize> {
        let anchor = anchor.to_lowercase();
        self.blocks
            .iter()
            .position(|b| matches!(&b.kind, Kind::Heading { anchor: a, .. } if *a == anchor))
    }
}

/// GitHub's heading anchor: lowercase; letters, digits, `-` and `_` kept; spaces become `-`.
fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// A picture address that names a file (no `scheme:` and no `//host`).
fn is_local(src: &str) -> bool {
    !src.contains(':') && !src.starts_with("//")
}

fn same_style(a: &Inline, b: &Inline) -> bool {
    (a.bold, a.italic, a.strike, a.code, &a.link) == (b.bold, b.italic, b.strike, b.code, &b.link)
}

/// Inline text being gathered for a heading or a paragraph.
#[derive(Default)]
struct Para {
    heading: Option<u8>,
    text: Vec<Inline>,
    /// Some text that isn't a picture.
    has_text: bool,
    /// Pictures in it: (src, alt, the link around it).
    images: Vec<(String, String, Option<String>)>,
}

/// What raw lines (code, front matter, HTML) are being gathered for.
struct Raw {
    lang: String,
    lines: Vec<CodeLine>,
    html: String,
}

struct Builder<'f> {
    file: &'f TextFile,
    blocks: Vec<Block>,
    words: usize,
    indent: u8,
    quote: u8,
    /// Each open list's next number (None for a bullet list).
    lists: Vec<Option<u64>>,
    /// The marker for the open list item's first paragraph.
    marker: Option<Marker>,
    para: Option<Para>,
    raw: Option<Raw>,
    /// Rows so far, and the cell being read.
    table: Option<(Vec<Vec<String>>, String)>,
    /// The picture being read: its src and alt text.
    image: Option<(String, String)>,
    bold: u32,
    italic: u32,
    strike: u32,
    links: Vec<String>,
    anchors: HashMap<String, usize>,
}

impl<'f> Builder<'f> {
    fn new(file: &'f TextFile) -> Self {
        Self {
            file,
            blocks: Vec::new(),
            words: 0,
            indent: 0,
            quote: 0,
            lists: Vec::new(),
            marker: None,
            para: None,
            raw: None,
            table: None,
            image: None,
            bold: 0,
            italic: 0,
            strike: 0,
            links: Vec::new(),
            anchors: HashMap::new(),
        }
    }

    fn push(&mut self, kind: Kind) {
        self.blocks.push(Block {
            kind,
            indent: self.indent,
            quote: self.quote,
        });
    }

    fn event(&mut self, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text, range, false),
            Event::Html(text) => self.text(&text, range, false),
            Event::Code(text) => self.text(&text, range, true),
            Event::InlineHtml(text) | Event::InlineMath(text) | Event::DisplayMath(text) => {
                self.text(&text, range, false)
            }
            Event::FootnoteReference(name) => self.text(&format!("[^{name}]"), range, false),
            Event::SoftBreak => self.text(" ", range, false),
            Event::HardBreak => self.text("\n", range, false),
            Event::Rule => {
                self.flush();
                self.push(Kind::Rule);
            }
            Event::TaskListMarker(done) => self.marker = Some(Marker::Task(done)),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.para = Some(Para {
                    heading: Some(level as u8),
                    ..Default::default()
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_add(1);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.raw = Some(Raw {
                    lang,
                    lines: Vec::new(),
                    html: String::new(),
                });
            }
            Tag::HtmlBlock => {
                self.flush();
                self.raw = Some(Raw {
                    lang: "html".into(),
                    lines: Vec::new(),
                    html: String::new(),
                });
            }
            Tag::MetadataBlock(kind) => {
                self.flush();
                let lang = match kind {
                    MetadataBlockKind::YamlStyle => "yaml",
                    MetadataBlockKind::PlusesStyle => "toml",
                };
                self.raw = Some(Raw {
                    lang: lang.into(),
                    lines: Vec::new(),
                    html: String::new(),
                });
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                self.indent = self.indent.saturating_add(1);
                self.marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let marker = Marker::Number(*n);
                        *n += 1;
                        Some(marker)
                    }
                    _ => Some(Marker::Bullet),
                };
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some((Vec::new(), String::new()));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((rows, _)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some((_, cell)) = &mut self.table {
                    cell.clear();
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.links.push(dest_url.to_string()),
            Tag::Image { dest_url, .. } => {
                if self.table.is_none() {
                    self.para.get_or_insert_with(Para::default);
                }
                self.image = Some((dest_url.to_string(), String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::MetadataBlock(_) => {
                if let Some(raw) = self.raw.take() {
                    let html = raw.html.trim();
                    let comment = raw.lang == "html"
                        && html.starts_with("<!--")
                        && html.ends_with("-->")
                        && html.len() >= 7
                        && html[4..].find("-->") == Some(html.len() - 7);
                    if !comment {
                        self.push(Kind::Code {
                            lang: raw.lang,
                            lines: raw.lines,
                        });
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.indent = self.indent.saturating_sub(1);
                self.marker = None;
            }
            TagEnd::TableCell => {
                if let Some((rows, cell)) = &mut self.table {
                    let cell = std::mem::take(cell).trim().to_string();
                    self.words += cell.split_whitespace().count();
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
            }
            TagEnd::Table => {
                if let Some((rows, _)) = self.table.take() {
                    self.push(Kind::Table { rows });
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                let Some((src, alt)) = self.image.take() else {
                    return;
                };
                let alt = alt.trim().to_string();
                let text = if alt.is_empty() {
                    "[image]".to_string()
                } else {
                    format!("[image: {alt}]")
                };
                if let Some((_, cell)) = &mut self.table {
                    cell.push_str(&text);
                    return;
                }
                let around = self.links.last().cloned();
                let link = around.clone().unwrap_or_else(|| src.clone());
                let para = self.para.get_or_insert_with(Para::default);
                para.images.push((src, alt, around));
                // A picture's text never merges with its neighbours.
                para.text.push(Inline {
                    text,
                    link: Some(link),
                    ..Default::default()
                });
            }
            _ => {}
        }
    }

    /// Text, inline code or raw lines, sent where they belong.
    fn text(&mut self, text: &str, range: Range<usize>, code: bool) {
        if let Some((_, alt)) = &mut self.image {
            alt.push_str(text);
            return;
        }
        if let Some(raw) = &mut self.raw {
            raw.html.push_str(text);
            let (first, col) = self.file.position(range.start);
            let count = text.split_inclusive('\n').count();
            raw.lines.extend((0..count).map(|k| CodeLine {
                line: first + k,
                col,
            }));
            return;
        }
        if let Some((_, cell)) = &mut self.table {
            cell.push_str(text);
            return;
        }
        let inline = Inline {
            text: text.to_string(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.links.last().cloned(),
        };
        let para = self.para.get_or_insert_with(Para::default);
        if !text.trim().is_empty() {
            para.has_text = true;
        }
        match para.text.last_mut() {
            Some(last) if !last.text.starts_with("[image") && same_style(last, &inline) => {
                last.text.push_str(text)
            }
            _ => para.text.push(inline),
        }
    }

    /// Ends the open heading or paragraph, if any.
    fn flush(&mut self) {
        let Some(para) = self.para.take() else {
            return;
        };
        let plain: String = para.text.iter().map(|i| i.text.as_str()).collect();
        if let Some(level) = para.heading {
            let base = slug(&plain);
            let seen = self.anchors.entry(base.clone()).or_insert(0);
            let anchor = if *seen == 0 {
                base
            } else {
                format!("{base}-{seen}")
            };
            *seen += 1;
            self.words += plain.split_whitespace().count();
            self.push(Kind::Heading {
                level,
                text: para.text,
                anchor,
            });
            return;
        }
        // A paragraph of only pictures (each perhaps in a link), one of them from the
        // project: a picture block each. A row of web badges stays one line of text.
        if !para.has_text
            && self.marker.is_none()
            && para.images.iter().any(|(src, ..)| is_local(src))
        {
            for (src, alt, link) in para.images {
                self.push(Kind::Image { src, alt, link });
            }
            return;
        }
        if plain.trim().is_empty() {
            return;
        }
        self.words += plain.split_whitespace().count();
        let mut text = para.text;
        if let Some(first) = text.first_mut() {
            first.text = first.text.trim_start().to_string();
        }
        let marker = self.marker.take();
        self.push(Kind::Paragraph { text, marker });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::load::text_file;

    fn tf(s: &str) -> TextFile {
        text_file(s)
    }

    fn joined(text: &[Inline]) -> String {
        text.iter().map(|i| i.text.as_str()).collect()
    }

    fn paragraph(block: &Block) -> &[Inline] {
        match &block.kind {
            Kind::Paragraph { text, .. } => text,
            other => panic!("not a paragraph: {other:?}"),
        }
    }

    #[test]
    fn headings_paragraphs_and_inline_styles() {
        let doc = parse(&tf(
            "# Title\n\nSome **bold**, *it*, ~~old~~, `code` and [a link](https://example.com).\n",
        ));
        assert!(
            matches!(&doc.blocks[0].kind, Kind::Heading { level: 1, anchor, .. } if anchor == "title"),
            "{:?}",
            doc.blocks
        );
        let text = paragraph(&doc.blocks[1]);
        let find = |s: &str| {
            text.iter()
                .find(|i| i.text == s)
                .unwrap_or_else(|| panic!("{s} in {text:?}"))
        };
        assert!(find("bold").bold);
        assert!(find("it").italic);
        assert!(find("old").strike);
        assert!(find("code").code);
        assert_eq!(find("a link").link.as_deref(), Some("https://example.com"));
        assert!(
            text.iter()
                .all(|i| !i.text.contains("**") && !i.text.contains("~~") && !i.text.contains('`'))
        );
    }

    #[test]
    fn lists_record_depth_and_markers() {
        let doc = parse(&tf("- a\n  - b\n1. c\n- [x] d\n- [ ] e\n"));
        let items: Vec<(String, Option<Marker>, u8)> = doc
            .blocks
            .iter()
            .map(|b| match &b.kind {
                Kind::Paragraph { text, marker } => (joined(text), *marker, b.indent),
                other => panic!("{other:?}"),
            })
            .collect();
        let want = |s: &str, m, i| (s.to_string(), Some(m), i);
        assert_eq!(
            items,
            [
                want("a", Marker::Bullet, 1),
                want("b", Marker::Bullet, 2),
                want("c", Marker::Number(1), 1),
                want("d", Marker::Task(true), 1),
                want("e", Marker::Task(false), 1),
            ]
        );
    }

    #[test]
    fn quotes_record_depth() {
        let doc = parse(&tf("> a\n>> b\n"));
        let depths: Vec<(String, u8)> = doc
            .blocks
            .iter()
            .map(|b| (joined(paragraph(b)), b.quote))
            .collect();
        assert_eq!(depths, [("a".to_string(), 1), ("b".to_string(), 2)]);
    }

    #[test]
    fn code_blocks_point_at_their_source_lines() {
        let doc = parse(&tf("x\n\n```rust title=\"m\"\nfn main() {}\n```\n"));
        assert_eq!(
            doc.blocks[1].kind,
            Kind::Code {
                lang: "rust".into(),
                lines: vec![CodeLine { line: 3, col: 0 }],
            }
        );

        let doc = parse(&tf("x\n\n    code\n"));
        assert_eq!(
            doc.blocks[1].kind,
            Kind::Code {
                lang: String::new(),
                lines: vec![CodeLine { line: 2, col: 4 }],
            }
        );

        let doc = parse(&tf("- a\n\n  ```\n  b\n  ```\n"));
        let code = doc
            .blocks
            .iter()
            .find(|b| matches!(b.kind, Kind::Code { .. }))
            .expect("a code block");
        assert_eq!(
            code.kind,
            Kind::Code {
                lang: String::new(),
                lines: vec![CodeLine { line: 3, col: 2 }],
            }
        );
        assert_eq!(code.indent, 1);
    }

    #[test]
    fn front_matter_and_mermaid_are_code() {
        let doc = parse(&tf("---\ntitle: x\n---\n# H\n"));
        assert!(
            matches!(&doc.blocks[0].kind, Kind::Code { lang, .. } if lang == "yaml"),
            "{:?}",
            doc.blocks
        );
        assert!(matches!(doc.blocks[1].kind, Kind::Heading { .. }));

        let doc = parse(&tf("```mermaid\ngraph TD\n```\n"));
        assert!(matches!(&doc.blocks[0].kind, Kind::Code { lang, .. } if lang == "mermaid"));
    }

    #[test]
    fn html_is_text_and_comments_are_hidden() {
        let doc = parse(&tf(
            "<!-- note -->\n\n<p align=\"center\"><img src=\"logo.png\"></p>\n\nA<br>b\n",
        ));
        assert_eq!(doc.blocks.len(), 2, "{:?}", doc.blocks);
        assert_eq!(
            doc.blocks[0].kind,
            Kind::Code {
                lang: "html".into(),
                lines: vec![CodeLine { line: 2, col: 0 }],
            }
        );
        assert_eq!(joined(paragraph(&doc.blocks[1])), "A<br>b");
    }

    #[test]
    fn a_picture_alone_is_a_block_and_inline_ones_are_text() {
        let doc = parse(&tf("![chart](img/c.png)\n"));
        assert_eq!(
            doc.blocks[0].kind,
            Kind::Image {
                src: "img/c.png".into(),
                alt: "chart".into(),
                link: None,
            }
        );

        let image_in = |src: &str| {
            let doc = parse(&tf(src));
            paragraph(&doc.blocks[0])
                .iter()
                .find(|i| i.text.starts_with("[image"))
                .cloned()
                .unwrap_or_else(|| panic!("{:?}", doc.blocks))
        };
        let x = image_in("See ![x](a.png) here\n");
        assert_eq!(
            (x.text.as_str(), x.link.as_deref()),
            ("[image: x]", Some("a.png"))
        );
        let badge = image_in("[![build](https://b/x.svg)](https://ci)\n");
        assert_eq!(
            (badge.text.as_str(), badge.link.as_deref()),
            ("[image: build]", Some("https://ci"))
        );
        assert_eq!(image_in("![](a.png) b\n").text, "[image]");
    }

    #[test]
    fn pictures_in_links_and_side_by_side_are_blocks() {
        let doc = parse(&tf("[![logo](logo.png)](https://site)\n"));
        assert_eq!(
            doc.blocks[0].kind,
            Kind::Image {
                src: "logo.png".into(),
                alt: "logo".into(),
                link: Some("https://site".into()),
            }
        );

        let doc = parse(&tf("![a](a.png)\n![b](b.png)\n"));
        let srcs: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| match &b.kind {
                Kind::Image { src, .. } => src.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(srcs, ["a.png", "b.png"]);

        // A row of web badges stays one line of text.
        let doc = parse(&tf(
            "[![build](https://b/x.svg)](https://ci) [![cov](https://c/y.svg)](https://cov)\n",
        ));
        assert_eq!(doc.blocks.len(), 1);
        assert!(matches!(doc.blocks[0].kind, Kind::Paragraph { .. }));
    }

    #[test]
    fn tables_keep_the_header_first() {
        let doc = parse(&tf("| A | B |\n|---|---|\n| 1 | **2** |\n"));
        assert_eq!(
            doc.blocks[0].kind,
            Kind::Table {
                rows: vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]],
            }
        );
    }

    #[test]
    fn rules() {
        let doc = parse(&tf("a\n\n---\n\nb\n"));
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(doc.blocks[1].kind, Kind::Rule);
    }

    #[test]
    fn anchors_follow_github() {
        let doc = parse(&tf("# Setup & Run\n\n# Über uns\n\n# Setup & Run\n"));
        let anchors: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| match &b.kind {
                Kind::Heading { anchor, .. } => anchor.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(anchors, ["setup--run", "über-uns", "setup--run-1"]);
        assert_eq!(doc.heading("Über-Uns"), Some(1));
        assert_eq!(doc.heading("nope"), None);
    }

    #[test]
    fn words_skip_code() {
        let doc = parse(&tf(
            "# Two words\n\nthree more words\n\n```\nnot counted\n```\n",
        ));
        assert_eq!(doc.words, 5);
    }

    fn root() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\proj")
        } else {
            PathBuf::from("/proj")
        }
    }

    /// `target` from `root/docs/guide.md`.
    fn from_guide(href: &str) -> Target {
        let root = root();
        target(&root.join("docs").join("guide.md"), &root, href)
    }

    fn file(parts: &[&str], line: Option<u32>) -> Target {
        let mut path = root();
        for p in parts {
            path.push(p);
        }
        Target::File { path, line }
    }

    #[test]
    fn web_and_heading_targets() {
        assert_eq!(
            from_guide("https://x.io/a"),
            Target::Web("https://x.io/a".into())
        );
        assert_eq!(
            from_guide("mailto:a@example.com"),
            Target::Web("mailto:a@example.com".into())
        );
        assert_eq!(from_guide("#Setup"), Target::Heading("setup".into()));
        for nowhere in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:image/png;base64,AA",
            "vscode://x",
        ] {
            assert_eq!(from_guide(nowhere), Target::Nowhere, "{nowhere}");
        }
    }

    #[test]
    fn file_targets_resolve_inside_the_project() {
        assert_eq!(from_guide("setup.md"), file(&["docs", "setup.md"], None));
        assert_eq!(from_guide("../README.md"), file(&["README.md"], None));
        assert_eq!(from_guide("/src/main.rs"), file(&["src", "main.rs"], None));
        assert_eq!(from_guide("../../outside.md"), Target::Nowhere);
    }

    #[test]
    fn odd_links_resolve_like_a_browser() {
        assert_eq!(
            from_guide("my%20notes.md"),
            file(&["docs", "my notes.md"], None)
        );
        assert_eq!(
            from_guide("guide.md#install"),
            file(&["docs", "guide.md"], None)
        );
        assert_eq!(
            from_guide("../src/main.rs#L12"),
            file(&["src", "main.rs"], Some(12))
        );
        assert_eq!(
            from_guide("page.md?raw=1"),
            file(&["docs", "page.md"], None)
        );
        assert_eq!(
            from_guide("./a/./b/../c.md"),
            file(&["docs", "a", "c.md"], None)
        );
    }

    #[cfg(windows)]
    #[test]
    fn backslashes_cant_leave_the_project() {
        let root = PathBuf::from(r"C:\proj");
        let md = root.join("README.md");
        for out in [
            r"..\..\Users\me\c.png",
            "..%5C..%5Cw.png",
            r"docs\..\..\x.md",
        ] {
            assert_eq!(target(&md, &root, out), Target::Nowhere, "{out}");
        }
        assert_eq!(
            target(&md, &root, r"docs\setup.md"),
            Target::File {
                path: PathBuf::from(r"C:\proj\docs\setup.md"),
                line: None,
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn links_resolve_under_a_verbatim_windows_folder() {
        let root = PathBuf::from(r"\\?\C:\proj");
        assert_eq!(
            target(&root.join("README.md"), &root, "docs/a b.md"),
            Target::File {
                path: PathBuf::from(r"\\?\C:\proj\docs\a b.md"),
                line: None,
            }
        );
    }

    #[test]
    fn is_markdown_by_extension() {
        for yes in ["a.md", "B.MD", "c.markdown"] {
            assert!(is_markdown(Path::new(yes)), "{yes}");
        }
        for no in ["d.mdx", "e.txt", "md"] {
            assert!(!is_markdown(Path::new(no)), "{no}");
        }
    }
}
