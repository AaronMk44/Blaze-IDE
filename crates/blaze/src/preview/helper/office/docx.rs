//! Word documents as an outline: headings, paragraphs, lists, tables and pictures in order.
//! Text boxes, headers, footers, footnotes and comments are left out.

use std::collections::HashMap;

use roxmltree::Node;

use super::{Package, Rel, attr, child, children, has_text, is, parse, push_run, size_pt};
use crate::preview::outline::{Block, Outline, Run};

const DOCUMENT: &str = "word/document.xml";

pub fn outline(pkg: &mut Package) -> Result<Outline, String> {
    let text = pkg
        .text(DOCUMENT)?
        .ok_or("Couldn't read this file: it has no document in it.")?;
    let styles = match pkg.text("word/styles.xml")? {
        Some(xml) => style_names(&xml)?,
        None => HashMap::new(),
    };
    let rels = pkg.rels(DOCUMENT)?;
    let doc = parse(&text)?;
    let mut blocks = Vec::new();
    if let Some(body) = doc.descendants().find(|n| is(n, "body")) {
        let word = Word {
            styles: &styles,
            rels: &rels,
        };
        word.body(&body, &mut blocks);
    }
    Ok(Outline::Document(blocks))
}

/// Style id → its name, lowercased ("Heading1" → "heading 1").
fn style_names(xml: &str) -> Result<HashMap<String, String>, String> {
    let doc = parse(xml)?;
    Ok(doc
        .descendants()
        .filter(|n| is(n, "style"))
        .filter_map(|n| {
            let id = attr(&n, "styleId")?;
            let name = attr(&child(&n, "name")?, "val")?;
            Some((id.to_string(), name.to_lowercase()))
        })
        .collect())
}

struct Word<'a> {
    styles: &'a HashMap<String, String>,
    rels: &'a HashMap<String, Rel>,
}

impl Word<'_> {
    fn body(&self, node: &Node, out: &mut Vec<Block>) {
        for item in node.children().filter(Node::is_element) {
            match item.tag_name().name() {
                "p" => self.paragraph(&item, out),
                "tbl" => out.push(table(&item)),
                "sdt" => {
                    if let Some(content) = child(&item, "sdtContent") {
                        self.body(&content, out);
                    }
                }
                _ => {}
            }
        }
    }

    fn paragraph(&self, p: &Node, out: &mut Vec<Block>) {
        let props = child(p, "pPr");
        let style = props
            .and_then(|pr| child(&pr, "pStyle"))
            .and_then(|s| attr(&s, "val"))
            .map(|id| {
                self.styles
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.to_lowercase())
            });
        let mut runs = Vec::new();
        let mut extras = Vec::new();
        self.runs(p, &mut runs, &mut extras);
        if has_text(&runs) {
            let list = props.and_then(|pr| child(&pr, "numPr")).map(|num| {
                child(&num, "ilvl")
                    .and_then(|l| attr(&l, "val"))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0)
            });
            out.push(match style.as_deref().and_then(heading_level) {
                Some(level) => Block::Heading { level, runs },
                None => Block::Paragraph {
                    runs,
                    list_level: list,
                },
            });
        }
        out.extend(extras);
    }

    /// The runs of a paragraph, skipping deleted text. Pictures and charts go to `extras`.
    fn runs(&self, node: &Node, runs: &mut Vec<Run>, extras: &mut Vec<Block>) {
        for item in node.children().filter(Node::is_element) {
            match item.tag_name().name() {
                "r" => self.run(&item, runs, extras),
                "hyperlink" | "ins" | "moveTo" | "smartTag" | "fldSimple" | "customXml" | "sdt"
                | "sdtContent" => self.runs(&item, runs, extras),
                _ => {}
            }
        }
    }

    fn run(&self, r: &Node, runs: &mut Vec<Run>, extras: &mut Vec<Block>) {
        let props = child(r, "rPr");
        let on = |name| {
            props
                .and_then(|pr| child(&pr, name))
                .is_some_and(|b| !matches!(attr(&b, "val"), Some("0" | "false" | "off")))
        };
        let (bold, italic) = (on("b"), on("i"));
        for item in r.children().filter(Node::is_element) {
            match item.tag_name().name() {
                "t" => push_run(runs, item.text().unwrap_or(""), bold, italic),
                "tab" => push_run(runs, " ", bold, italic),
                "br" | "cr" => push_run(runs, "\n", bold, italic),
                "drawing" | "pict" | "object" => self.drawing(&item, extras),
                _ => {}
            }
        }
    }

    fn drawing(&self, node: &Node, extras: &mut Vec<Block>) {
        let size = node
            .descendants()
            .find(|n| is(n, "extent"))
            .and_then(|n| size_pt(&n));
        for item in node.descendants().filter(Node::is_element) {
            match item.tag_name().name() {
                "blip" => {
                    if let Some(rel) = attr(&item, "embed").and_then(|id| self.rels.get(id)) {
                        extras.push(Block::Picture {
                            entry: rel.target.clone(),
                            size_pt: size,
                        });
                    }
                }
                "chart" => extras.push(Block::Placeholder("[chart]".into())),
                "relIds" => extras.push(Block::Placeholder("[diagram]".into())),
                _ => {}
            }
        }
    }
}

/// "title" → 1, "heading N" → N for N in 1–6.
fn heading_level(style: &str) -> Option<u8> {
    if style == "title" {
        return Some(1);
    }
    let level: u8 = style.strip_prefix("heading ")?.parse().ok()?;
    (1..=6).contains(&level).then_some(level)
}

/// Cells as plain text: each cell's paragraphs joined with "\n".
fn table(tbl: &Node) -> Block {
    let rows = children(tbl, "tr")
        .map(|tr| {
            children(&tr, "tc")
                .map(|tc| {
                    tc.descendants()
                        .filter(|n| is(n, "p"))
                        .map(|p| paragraph_text(&p))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .collect()
        })
        .collect();
    Block::Table { rows }
}

fn paragraph_text(p: &Node) -> String {
    let mut text = String::new();
    for r in p.descendants().filter(|n| is(n, "r")) {
        if r.ancestors().any(|a| is(&a, "del")) {
            continue;
        }
        for item in r.children().filter(Node::is_element) {
            match item.tag_name().name() {
                "t" => text.push_str(item.text().unwrap_or("")),
                "tab" => text.push(' '),
                _ => {}
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::helper::office::testing::{package, png, rels};
    use crate::preview::outline::{Block, Run};
    use crate::testutil::TempDir;

    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart""#;

    const STYLES: &str = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:styleId="Heading1"><w:name w:val="heading 1"/></w:style><w:style w:styleId="Title"><w:name w:val="Title"/></w:style></w:styles>"#;

    /// The outline of a document whose body is `body`.
    fn outline_of(body: &str) -> Vec<Block> {
        outline_with(body, &[])
    }

    fn outline_with(body: &str, extra: &[(&str, &[u8])]) -> Vec<Block> {
        let t = TempDir::new("docx");
        let document = format!("<w:document {NS}><w:body>{body}</w:body></w:document>");
        let mut parts: Vec<(&str, &[u8])> = vec![
            ("word/document.xml", document.as_bytes()),
            ("word/styles.xml", STYLES.as_bytes()),
        ];
        parts.extend_from_slice(extra);
        let path = package(&t, "x.docx", &parts);
        let mut pkg = Package::open(&path).unwrap();
        match outline(&mut pkg).unwrap() {
            Outline::Document(blocks) => blocks,
            other => panic!("{other:?}"),
        }
    }

    fn run(text: &str, bold: bool, italic: bool) -> Run {
        Run {
            text: text.into(),
            bold,
            italic,
        }
    }

    fn plain(text: &str) -> Vec<Run> {
        vec![run(text, false, false)]
    }

    #[test]
    fn headings_come_from_paragraph_styles() {
        let blocks = outline_of(
            r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Report</w:t></w:r></w:p>
               <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>
               <w:p><w:r><w:t>Plain</w:t></w:r></w:p>"#,
        );
        assert_eq!(
            blocks,
            [
                Block::Heading {
                    level: 1,
                    runs: plain("Report")
                },
                Block::Heading {
                    level: 1,
                    runs: plain("Intro")
                },
                Block::Paragraph {
                    runs: plain("Plain"),
                    list_level: None
                },
            ]
        );
    }

    #[test]
    fn bold_and_italic_runs_are_kept_and_merged() {
        let blocks = outline_of(
            r#"<w:p>
                <w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Bold </w:t></w:r>
                <w:r><w:rPr><w:b/></w:rPr><w:t>text</w:t></w:r>
                <w:r><w:t xml:space="preserve"> plain</w:t></w:r>
                <w:r><w:rPr><w:i/></w:rPr><w:t>it</w:t></w:r>
                <w:r><w:rPr><w:b w:val="0"/></w:rPr><w:t xml:space="preserve"> notbold</w:t></w:r>
            </w:p>"#,
        );
        assert_eq!(
            blocks,
            [Block::Paragraph {
                runs: vec![
                    run("Bold text", true, false),
                    run(" plain", false, false),
                    run("it", false, true),
                    run(" notbold", false, false),
                ],
                list_level: None
            }]
        );
    }

    #[test]
    fn list_items_get_their_level() {
        let blocks = outline_of(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>Inner</w:t></w:r></w:p>
               <w:p><w:pPr><w:numPr><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>Outer</w:t></w:r></w:p>"#,
        );
        assert_eq!(
            blocks,
            [
                Block::Paragraph {
                    runs: plain("Inner"),
                    list_level: Some(1)
                },
                Block::Paragraph {
                    runs: plain("Outer"),
                    list_level: Some(0)
                },
            ]
        );
    }

    #[test]
    fn deleted_text_is_hidden_and_inserted_text_shown() {
        let blocks = outline_of(
            r#"<w:p><w:r><w:t xml:space="preserve">Keep </w:t></w:r>
               <w:del><w:r><w:delText>gone</w:delText></w:r></w:del>
               <w:ins><w:r><w:t>new</w:t></w:r></w:ins></w:p>"#,
        );
        assert_eq!(
            blocks,
            [Block::Paragraph {
                runs: plain("Keep new"),
                list_level: None
            }]
        );
    }

    #[test]
    fn empty_paragraphs_are_skipped() {
        assert_eq!(outline_of("<w:p/><w:p><w:r><w:t> </w:t></w:r></w:p>"), []);
    }

    #[test]
    fn tables_become_plain_text_cells() {
        let blocks = outline_of(
            r#"<w:tbl><w:tr>
                <w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc>
                <w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc>
            </w:tr></w:tbl>"#,
        );
        assert_eq!(
            blocks,
            [Block::Table {
                rows: vec![vec!["a\nb".into(), "c".into()]]
            }]
        );
    }

    #[test]
    fn pictures_point_at_their_zip_entry() {
        let rels = rels(&[("rId5", "image", "media/image1.png")]);
        let png = png();
        let blocks = outline_with(
            r#"<w:p><w:r><w:t>Logo</w:t></w:r><w:r><w:drawing><wp:inline>
                <wp:extent cx="1270000" cy="635000"/>
                <a:graphic><a:graphicData><a:blip r:embed="rId5"/></a:graphicData></a:graphic>
            </wp:inline></w:drawing></w:r></w:p>"#,
            &[
                ("word/_rels/document.xml.rels", &rels),
                ("word/media/image1.png", &png),
            ],
        );
        assert_eq!(
            blocks,
            [
                Block::Paragraph {
                    runs: plain("Logo"),
                    list_level: None
                },
                Block::Picture {
                    entry: "word/media/image1.png".into(),
                    size_pt: Some([100.0, 50.0])
                },
            ]
        );
    }

    #[test]
    fn charts_show_a_placeholder() {
        let blocks = outline_of(
            r#"<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData>
                <c:chart r:id="rId9"/>
            </a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
        );
        assert_eq!(blocks, [Block::Placeholder("[chart]".into())]);
    }
}
