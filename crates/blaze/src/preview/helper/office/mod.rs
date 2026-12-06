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
use crate::preview::protocol::Info;
use crate::preview::{PreviewKind, Rgba};

/// Most bytes read from one XML part, so a "zip bomb" can't use up memory.
pub const MAX_PART: u64 = 50 * 1024 * 1024;
pub const NOT_A_ZIP: &str =
    "Couldn't read this file: it may be password-protected, or an old .doc/.ppt file.";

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
    let outline = match kind {
        PreviewKind::Word => docx::outline(&mut pkg)?,
        PreviewKind::Slides => pptx::outline(&mut pkg)?,
        _ => return Err("This isn't a Word or PowerPoint file.".into()),
    };
    Ok(Info::Outline(outline))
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
