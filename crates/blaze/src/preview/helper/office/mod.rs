//! Word (.docx) and PowerPoint (.pptx) files: zip files of XML. Read as a readable outline,
//! not drawn like Office does.

pub mod docx;
pub mod pptx;

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use roxmltree::{Document, Node};

use super::raster;
use crate::files::load::PREVIEW_LIMIT;
use crate::preview::outline::{Block, Outline};
use crate::preview::protocol::Info;
use crate::preview::{PreviewKind, Rgba};

/// Most bytes read from one XML part, so a "zip bomb" can't use up memory.
pub const MAX_PART: u64 = 50 * 1024 * 1024;
pub const NOT_A_ZIP: &str =
    "Couldn't read this file: it may be password-protected, or an old .doc/.ppt file.";

// Blaze lays out the outline's text, so it must stay a size Blaze can hold: a small file
// can unpack to a 50 MB paragraph.
/// Most characters kept in one paragraph or title; the rest becomes "…".
pub const MAX_PARAGRAPH: usize = 20_000;
/// Most characters kept in one table cell.
pub const MAX_CELL: usize = 2_000;
/// Most characters in the whole outline.
pub const MAX_TEXT: usize = 2_000_000;
/// Most blocks (paragraphs, pictures, table rows) in the whole outline.
pub const MAX_BLOCKS: usize = 50_000;
/// Ends an outline that was cut short.
pub const REST_NOT_SHOWN: &str = "[the rest isn't shown]";

/// An open Office file.
pub struct Package {
    zip: zip::ZipArchive<BufReader<File>>,
}

/// Where a relationship points.
#[derive(Debug)]
pub struct Rel {
    /// The full entry name in the zip.
    pub target: String,
    /// The last part of its type: "image", "slide", "notesSlide", …
    pub kind: String,
}

impl Package {
    pub fn open(path: &Path) -> Result<Package, String> {
        let file = File::open(path).map_err(|e| format!("Couldn't read this file: {e}"))?;
        let zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|_| NOT_A_ZIP.to_string())?;
        Ok(Package { zip })
    }

    /// The entry's bytes, `None` if it isn't there. More than `limit` bytes is an error.
    pub fn bytes(&mut self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
        let entry = match self.zip.by_name(name) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(format!("Couldn't read this file: {e}")),
        };
        let mut bytes = Vec::new();
        entry
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Couldn't read this file: {e}"))?;
        if bytes.len() as u64 > limit {
            return Err(format!("Couldn't read this file: {name} is too large."));
        }
        Ok(Some(bytes))
    }

    /// An XML part as text, `None` if it isn't there.
    pub fn text(&mut self, name: &str) -> Result<Option<String>, String> {
        Ok(self
            .bytes(name, MAX_PART)?
            .map(|b| String::from_utf8_lossy(&b).into_owned()))
    }

    /// The relationships of `part`, by id. Links to outside the file are left out.
    pub fn rels(&mut self, part: &str) -> Result<HashMap<String, Rel>, String> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let name = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(text) = self.text(&name)? else {
            return Ok(HashMap::new());
        };
        let doc = parse(&text)?;
        Ok(doc
            .descendants()
            .filter(|n| is(n, "Relationship") && attr(n, "TargetMode") != Some("External"))
            .filter_map(|n| {
                let id = attr(&n, "Id")?;
                let target = resolve(part, attr(&n, "Target")?);
                let kind = attr(&n, "Type")?.rsplit('/').next()?.to_string();
                Some((id.to_string(), Rel { target, kind }))
            })
            .collect())
    }
}

/// A relationship target as a full entry name, relative to the part that links to it.
pub fn resolve(part: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut parts: Vec<&str> = part.split('/').collect();
    parts.pop();
    for segment in target.split('/') {
        match segment {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            name => parts.push(name),
        }
    }
    parts.join("/")
}

pub fn inspect(path: &Path, kind: PreviewKind) -> Result<Info, String> {
    let mut pkg = Package::open(path)?;
    let mut outline = match kind {
        PreviewKind::Word => docx::outline(&mut pkg)?,
        PreviewKind::Slides => pptx::outline(&mut pkg)?,
        _ => return Err("This isn't a Word or PowerPoint file.".into()),
    };
    cap(&mut outline);
    Ok(Info::Outline(outline))
}

/// What's left of the outline's limits.
struct Budget {
    chars: usize,
    blocks: usize,
}

/// Cut the outline to the limits above.
fn cap(outline: &mut Outline) {
    let mut budget = Budget {
        chars: MAX_TEXT,
        blocks: MAX_BLOCKS,
    };
    match outline {
        Outline::Document(blocks) => {
            cap_blocks(blocks, &mut budget);
        }
        Outline::Slides(slides) => {
            for i in 0..slides.len() {
                let slide = &mut slides[i];
                cap_runs(&mut slide.title, MAX_PARAGRAPH, &mut budget);
                if cap_blocks(&mut slide.body, &mut budget) {
                    slide.notes.clear();
                    slides.truncate(i + 1);
                    return;
                }
                if cap_blocks(&mut slide.notes, &mut budget) {
                    slides.truncate(i + 1);
                    return;
                }
            }
        }
    }
}

/// True if the limits ran out: the blocks from there on are replaced by a note.
fn cap_blocks(blocks: &mut Vec<Block>, budget: &mut Budget) -> bool {
    for i in 0..blocks.len() {
        if budget.blocks == 0 || budget.chars == 0 {
            blocks.truncate(i);
            blocks.push(Block::Placeholder(REST_NOT_SHOWN.into()));
            return true;
        }
        budget.blocks -= 1;
        match &mut blocks[i] {
            Block::Heading { runs, .. } | Block::Paragraph { runs, .. } => {
                cap_runs(runs, MAX_PARAGRAPH, budget);
            }
            Block::Table { rows } => {
                // Each row after the first counts as a block too.
                rows.truncate(budget.blocks + 1);
                budget.blocks -= rows.len().saturating_sub(1);
                for cell in rows.iter_mut().flatten() {
                    cap_text(cell, MAX_CELL, budget);
                }
            }
            Block::Picture { .. } | Block::Placeholder(_) => {}
        }
    }
    false
}

/// Keep at most `limit` characters of the runs (and what the budget allows), then "…".
fn cap_runs(runs: &mut Vec<crate::preview::outline::Run>, limit: usize, budget: &mut Budget) {
    let mut left = limit.min(budget.chars);
    for (i, run) in runs.iter_mut().enumerate() {
        let n = run.text.chars().count();
        if n <= left {
            left -= n;
            budget.chars -= n;
            continue;
        }
        cut(&mut run.text, left);
        budget.chars -= left;
        runs.truncate(i + 1);
        return;
    }
}

/// Keep at most `limit` characters of `text` (and what the budget allows), then "…".
fn cap_text(text: &mut String, limit: usize, budget: &mut Budget) {
    let keep = limit.min(budget.chars);
    let n = text.chars().count();
    if n <= keep {
        budget.chars -= n;
    } else {
        cut(text, keep);
        budget.chars -= keep;
    }
}

/// Cut `text` to its first `chars` characters and add "…".
fn cut(text: &mut String, chars: usize) {
    let end = text
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(i, _)| i);
    text.truncate(end);
    text.push('…');
}

/// A picture inside the file, drawn like any image.
pub fn draw_embedded(path: &Path, entry: &str, long_side: u32) -> Result<Rgba, String> {
    let lower = entry.to_ascii_lowercase();
    if [".emf", ".wmf", ".emz", ".wmz"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return Err("This picture's format isn't supported.".into());
    }
    let bytes = Package::open(path)?
        .bytes(entry, PREVIEW_LIMIT)?
        .ok_or("This picture is missing from the file.")?;
    raster::draw(&bytes, long_side)
}

// ----- XML helpers -----
//
// Elements are matched by local name and by where they sit, not by namespace: "t" only
// directly inside a run, "blip" only inside a drawing. That also reads "strict" Office
// files, which use other namespace names.

fn parse(text: &str) -> Result<Document<'_>, String> {
    Document::parse(text).map_err(|e| format!("Couldn't read this file: {e}"))
}

fn is(node: &Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

fn child<'a, 'i>(node: &Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| is(n, name))
}

fn children<'a, 'i: 'a>(node: &Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| is(n, name))
}

/// An attribute by local name, whatever its namespace.
fn attr<'a>(node: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

/// A shape's size from an `extent` / `ext` element (EMU → points).
fn size_pt(node: &Node) -> Option<[f32; 2]> {
    const EMU_PER_POINT: f32 = 12700.0;
    let cx: f32 = attr(node, "cx")?.parse().ok()?;
    let cy: f32 = attr(node, "cy")?.parse().ok()?;
    Some([cx / EMU_PER_POINT, cy / EMU_PER_POINT])
}

/// Add text to the runs, merging with the last run when the style is the same.
fn push_run(runs: &mut Vec<crate::preview::outline::Run>, text: &str, bold: bool, italic: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.bold == bold
        && last.italic == italic
    {
        last.text.push_str(text);
        return;
    }
    runs.push(crate::preview::outline::Run {
        text: text.to_string(),
        bold,
        italic,
    });
}

/// True when the runs have text other than spaces.
fn has_text(runs: &[crate::preview::outline::Run]) -> bool {
    runs.iter().any(|r| !r.text.trim().is_empty())
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds small made-up Office files for tests.

    use std::io::Write;
    use std::path::PathBuf;

    use zip::write::SimpleFileOptions;

    use crate::testutil::TempDir;

    /// A zip at `dir/name` holding `parts`.
    pub fn package(dir: &TempDir, name: &str, parts: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.path().join(name);
        let file = std::fs::File::create(&path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (part, bytes) in parts {
            zip.start_file(*part, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    /// An 8×4 red PNG.
    pub fn png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// A relationships part: (id, type's last part, target).
    pub fn rels(items: &[(&str, &str, &str)]) -> Vec<u8> {
        let mut xml = String::from(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (id, kind, target) in items {
            xml.push_str(&format!(
                r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
            ));
        }
        xml.push_str("</Relationships>");
        xml.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use crate::testutil::TempDir;

    use crate::preview::outline::{Block, Outline, Run, Slide};

    fn para(text: &str) -> Block {
        Block::Paragraph {
            runs: vec![Run {
                text: text.into(),
                bold: false,
                italic: false,
            }],
            list_level: None,
        }
    }

    fn para_text(block: &Block) -> &str {
        match block {
            Block::Paragraph { runs, .. } => &runs[0].text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_long_paragraph_is_cut() {
        let mut outline = Outline::Document(vec![para(&"é".repeat(MAX_PARAGRAPH + 500))]);
        cap(&mut outline);
        let Outline::Document(blocks) = &outline else {
            unreachable!()
        };
        let text = para_text(&blocks[0]);
        assert_eq!(text.chars().count(), MAX_PARAGRAPH + 1);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn a_long_table_cell_is_cut() {
        let mut outline = Outline::Document(vec![Block::Table {
            rows: vec![vec!["x".repeat(MAX_CELL * 2), "short".into()]],
        }]);
        cap(&mut outline);
        let Outline::Document(blocks) = &outline else {
            unreachable!()
        };
        let Block::Table { rows } = &blocks[0] else {
            unreachable!()
        };
        assert_eq!(rows[0][0].chars().count(), MAX_CELL + 1);
        assert_eq!(rows[0][1], "short");
    }

    #[test]
    fn a_huge_document_stops_with_a_note() {
        let mut outline = Outline::Document(vec![para("word"); MAX_BLOCKS + 10]);
        cap(&mut outline);
        let Outline::Document(blocks) = &outline else {
            unreachable!()
        };
        assert_eq!(blocks.len(), MAX_BLOCKS + 1);
        assert_eq!(
            blocks[MAX_BLOCKS],
            Block::Placeholder(REST_NOT_SHOWN.into())
        );
    }

    #[test]
    fn the_whole_outline_has_a_text_limit() {
        let count = MAX_TEXT / MAX_PARAGRAPH + 5;
        let mut outline = Outline::Document(vec![para(&"x".repeat(MAX_PARAGRAPH)); count]);
        cap(&mut outline);
        let Outline::Document(blocks) = &outline else {
            unreachable!()
        };
        let total: usize = blocks
            .iter()
            .filter(|b| matches!(b, Block::Paragraph { .. }))
            .map(|b| para_text(b).chars().count())
            .sum();
        assert!(total <= MAX_TEXT + 1, "{total}");
        assert_eq!(
            blocks.last(),
            Some(&Block::Placeholder(REST_NOT_SHOWN.into()))
        );
    }

    #[test]
    fn slides_after_the_limit_are_dropped() {
        let slide = Slide {
            title: vec![Run {
                text: "t".repeat(MAX_PARAGRAPH * 2),
                bold: false,
                italic: false,
            }],
            body: vec![para("x"); MAX_BLOCKS / 2],
            notes: Vec::new(),
        };
        let mut outline = Outline::Slides(vec![slide; 5]);
        cap(&mut outline);
        let Outline::Slides(slides) = &outline else {
            unreachable!()
        };
        assert_eq!(slides[0].title[0].text.chars().count(), MAX_PARAGRAPH + 1);
        assert!(slides.len() < 5, "{} slides kept", slides.len());
        assert_eq!(
            slides.last().unwrap().body.last(),
            Some(&Block::Placeholder(REST_NOT_SHOWN.into()))
        );
    }

    #[test]
    fn inspect_cuts_long_paragraphs() {
        let t = TempDir::new("office-cap");
        let long = "a".repeat(MAX_PARAGRAPH + 100);
        let doc = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{long}</w:t></w:r></w:p></w:body></w:document>"#
        );
        let path = package(&t, "x.docx", &[("word/document.xml", doc.as_bytes())]);
        let Info::Outline(Outline::Document(blocks)) = inspect(&path, PreviewKind::Word).unwrap()
        else {
            panic!("not a document outline")
        };
        assert_eq!(para_text(&blocks[0]).chars().count(), MAX_PARAGRAPH + 1);
    }

    #[test]
    fn resolve_handles_relative_and_absolute_targets() {
        assert_eq!(
            resolve("word/document.xml", "media/a.png"),
            "word/media/a.png"
        );
        assert_eq!(
            resolve("ppt/slides/slide1.xml", "../media/b.png"),
            "ppt/media/b.png"
        );
        assert_eq!(resolve("ppt/presentation.xml", "/ppt/x.xml"), "ppt/x.xml");
    }

    #[test]
    fn a_file_that_is_not_a_zip_says_so() {
        let t = TempDir::new("office-not-zip");
        let path = t.path().join("x.docx");
        let mut bytes = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        bytes.extend([0; 100]);
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(
            inspect(&path, PreviewKind::Word).unwrap_err(),
            NOT_A_ZIP.to_string()
        );
    }

    #[test]
    fn an_oversized_part_is_refused() {
        let t = TempDir::new("office-big-part");
        let path = package(&t, "x.docx", &[("big.xml", &[b'x'; 100])]);
        let mut pkg = Package::open(&path).unwrap();
        assert!(pkg.bytes("big.xml", 10).is_err());
        assert_eq!(pkg.bytes("big.xml", 100).unwrap().unwrap().len(), 100);
        assert_eq!(pkg.bytes("missing.xml", 100).unwrap(), None);
    }

    #[test]
    fn relationships_resolve_against_their_part() {
        let t = TempDir::new("office-rels");
        let path = package(
            &t,
            "x.docx",
            &[(
                "word/_rels/document.xml.rels",
                &rels(&[("rId5", "image", "media/image1.png")]),
            )],
        );
        let mut pkg = Package::open(&path).unwrap();
        let rels = pkg.rels("word/document.xml").unwrap();
        assert_eq!(rels["rId5"].target, "word/media/image1.png");
        assert_eq!(rels["rId5"].kind, "image");
    }

    #[test]
    fn embedded_pictures_are_drawn_and_vector_ones_refused() {
        let t = TempDir::new("office-embedded");
        let path = package(
            &t,
            "x.docx",
            &[
                ("word/media/image1.png", &png()),
                ("word/media/a.emf", b"x"),
            ],
        );
        let out = draw_embedded(&path, "word/media/image1.png", 512).unwrap();
        assert_eq!((out.width, out.height), (8, 4));
        assert_eq!(
            draw_embedded(&path, "word/media/a.emf", 512).unwrap_err(),
            "This picture's format isn't supported."
        );
    }
}
