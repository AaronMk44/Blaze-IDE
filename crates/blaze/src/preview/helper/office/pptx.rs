//! PowerPoint files as slide cards: title, text, tables, pictures and speaker notes.

use std::collections::HashMap;

use roxmltree::Node;

use super::{Package, Rel, attr, child, children, has_text, is, parse, push_run, size_pt};
use crate::preview::outline::{Block, Outline, Run, Slide};

const PRESENTATION: &str = "ppt/presentation.xml";
/// Placeholders that only repeat the date, footer or slide number.
const SKIPPED: [&str; 4] = ["dt", "ftr", "sldNum", "hdr"];

pub fn outline(pkg: &mut Package) -> Result<Outline, String> {
    let text = pkg
        .text(PRESENTATION)?
        .ok_or("Couldn't read this file: it has no presentation in it.")?;
    let rels = pkg.rels(PRESENTATION)?;
    let doc = parse(&text)?;
    // Slide order is the order of `sldIdLst`, not the file names.
    let parts: Vec<String> = doc
        .descendants()
        .filter(|n| is(n, "sldId"))
        .filter_map(|n| {
            let id = n
                .attributes()
                .find(|a| a.name() == "id" && a.namespace().is_some())?
                .value();
            rels.get(id)
                .filter(|r| r.kind == "slide")
                .map(|r| r.target.clone())
        })
        .collect();
    let mut slides = Vec::with_capacity(parts.len());
    for part in parts {
        slides.push(slide(pkg, &part)?);
    }
    Ok(Outline::Slides(slides))
}

fn slide(pkg: &mut Package, part: &str) -> Result<Slide, String> {
    let mut slide = Slide {
        title: Vec::new(),
        body: Vec::new(),
        notes: Vec::new(),
    };
    let Some(text) = pkg.text(part)? else {
        return Ok(slide);
    };
    let rels = pkg.rels(part)?;
    let doc = parse(&text)?;
    if let Some(tree) = doc.descendants().find(|n| is(n, "spTree")) {
        shapes(&tree, &rels, &mut slide);
    }
    let notes = rels
        .values()
        .find(|r| r.kind == "notesSlide")
        .map(|r| r.target.clone());
    if let Some(notes) = notes {
        slide.notes = speaker_notes(pkg, &notes)?;
    }
    Ok(slide)
}

fn shapes(tree: &Node, rels: &HashMap<String, Rel>, slide: &mut Slide) {
    for item in tree.children().filter(Node::is_element) {
        match item.tag_name().name() {
            "sp" => {
                let ph = placeholder(&item);
                let Some(body) = child(&item, "txBody") else {
                    continue;
                };
                match ph {
                    Some("title" | "ctrTitle") => slide.title = title_runs(&body),
                    Some(kind) if SKIPPED.contains(&kind) => {}
                    Some(kind) => slide.body.extend(paragraphs(&body, kind != "subTitle")),
                    None => slide.body.extend(paragraphs(&body, false)),
                }
            }
            "grpSp" => shapes(&item, rels, slide),
            "pic" => {
                let entry = item
                    .descendants()
                    .find(|n| is(n, "blip"))
                    .and_then(|b| attr(&b, "embed"))
                    .and_then(|id| rels.get(id));
                if let Some(rel) = entry {
                    let size = item
                        .descendants()
                        .find(|n| is(n, "xfrm"))
                        .and_then(|x| child(&x, "ext"))
                        .and_then(|e| size_pt(&e));
                    slide.body.push(Block::Picture {
                        entry: rel.target.clone(),
                        size_pt: size,
                    });
                }
            }
            "graphicFrame" => {
                if let Some(tbl) = item.descendants().find(|n| is(n, "tbl")) {
                    slide.body.push(table(&tbl));
                } else if item.descendants().any(|n| is(&n, "chart")) {
                    slide.body.push(Block::Placeholder("[chart]".into()));
                } else if item.descendants().any(|n| is(&n, "relIds")) {
                    slide.body.push(Block::Placeholder("[diagram]".into()));
                }
            }
            _ => {}
        }
    }
}

/// The placeholder type of a shape: `None` for a plain text box, "body" when untyped.
fn placeholder<'a>(sp: &Node<'a, '_>) -> Option<&'a str> {
    let ph = child(sp, "nvSpPr")
        .and_then(|n| child(&n, "nvPr"))
        .and_then(|n| child(&n, "ph"))?;
    Some(attr(&ph, "type").unwrap_or("body"))
}

/// The text paragraphs of a shape. In content placeholders they are bullets.
fn paragraphs(body: &Node, bullets: bool) -> Vec<Block> {
    children(body, "p")
        .filter_map(|p| {
            let runs = runs(&p);
            has_text(&runs).then(|| Block::Paragraph {
                runs,
                list_level: bullets.then(|| {
                    child(&p, "pPr")
                        .and_then(|pr| attr(&pr, "lvl"))
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0)
                }),
            })
        })
        .collect()
}

/// A title's paragraphs, joined with line breaks.
fn title_runs(body: &Node) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for p in children(body, "p") {
        let runs = runs(&p);
        if !has_text(&runs) {
            continue;
        }
        if !out.is_empty() {
            push_run(&mut out, "\n", false, false);
        }
        for run in runs {
            push_run(&mut out, &run.text, run.bold, run.italic);
        }
    }
    out
}

fn runs(p: &Node) -> Vec<Run> {
    let mut runs = Vec::new();
    for item in p.children().filter(Node::is_element) {
        match item.tag_name().name() {
            "r" | "fld" => {
                let props = child(&item, "rPr");
                let on = |name| {
                    props
                        .and_then(|pr| attr(&pr, name))
                        .is_some_and(|v| v == "1" || v == "true")
                };
                let text = child(&item, "t").and_then(|t| t.text()).unwrap_or("");
                push_run(&mut runs, text, on("b"), on("i"));
            }
            "br" => push_run(&mut runs, "\n", false, false),
            _ => {}
        }
    }
    runs
}

/// Cells as plain text: each cell's paragraphs joined with "\n".
fn table(tbl: &Node) -> Block {
    let rows = children(tbl, "tr")
        .map(|tr| {
            children(&tr, "tc")
                .map(|tc| {
                    tc.descendants()
                        .filter(|n| is(n, "p"))
                        .map(|p| runs(&p).into_iter().map(|r| r.text).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .collect()
        })
        .collect();
    Block::Table { rows }
}

/// The text of the notes page's body placeholder.
fn speaker_notes(pkg: &mut Package, part: &str) -> Result<Vec<Block>, String> {
    let Some(text) = pkg.text(part)? else {
        return Ok(Vec::new());
    };
    let doc = parse(&text)?;
    Ok(doc
        .descendants()
        .filter(|n| is(n, "sp") && placeholder(n) == Some("body"))
        .filter_map(|sp| child(&sp, "txBody"))
        .flat_map(|body| paragraphs(&body, false))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::helper::office::testing::{package, png, rels};
    use crate::preview::outline::{Block, Run};
    use crate::testutil::TempDir;

    const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn slide_xml(tree: &str) -> String {
        format!("<p:sld {NS}><p:cSld><p:spTree>{tree}</p:spTree></p:cSld></p:sld>")
    }

    fn shape(ph: &str, paragraphs: &str) -> String {
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"s\"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:txBody>{paragraphs}</p:txBody></p:sp>"
        )
    }

    fn para(text: &str) -> String {
        format!("<a:p><a:r><a:t>{text}</a:t></a:r></a:p>")
    }

    fn title(text: &str) -> String {
        shape(r#"<p:ph type="title"/>"#, &para(text))
    }

    /// A presentation listing `order` (relationship ids), with `slides` as
    /// (rel id, slide file name, slide xml) and any extra parts.
    fn slides_of(
        order: &[&str],
        slides: &[(&str, &str, String)],
        extra: &[(&str, Vec<u8>)],
    ) -> Vec<Slide> {
        let t = TempDir::new("pptx");
        let ids: String = order
            .iter()
            .enumerate()
            .map(|(i, id)| format!(r#"<p:sldId id="{}" r:id="{id}"/>"#, 256 + i))
            .collect();
        let presentation =
            format!("<p:presentation {NS}><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>");
        let targets: Vec<(String, String)> = slides
            .iter()
            .map(|(id, file, _)| (id.to_string(), format!("slides/{file}")))
            .collect();
        let rel_items: Vec<(&str, &str, &str)> = targets
            .iter()
            .map(|(id, target)| (id.as_str(), "slide", target.as_str()))
            .collect();
        let pres_rels = rels(&rel_items);
        let names: Vec<String> = slides
            .iter()
            .map(|(_, file, _)| format!("ppt/slides/{file}"))
            .collect();
        let mut parts: Vec<(&str, &[u8])> = vec![
            ("ppt/presentation.xml", presentation.as_bytes()),
            ("ppt/_rels/presentation.xml.rels", &pres_rels),
        ];
        for ((_, _, xml), name) in slides.iter().zip(&names) {
            parts.push((name, xml.as_bytes()));
        }
        for (name, bytes) in extra {
            parts.push((name, bytes));
        }
        let path = package(&t, "x.pptx", &parts);
        match outline(&mut Package::open(&path).unwrap()).unwrap() {
            Outline::Slides(slides) => slides,
            other => panic!("{other:?}"),
        }
    }

    fn plain(text: &str) -> Vec<Run> {
        vec![Run {
            text: text.into(),
            bold: false,
            italic: false,
        }]
    }

    #[test]
    fn slides_come_in_presentation_order() {
        let slides = slides_of(
            &["rId3", "rId2"],
            &[
                ("rId2", "slide1.xml", slide_xml(&title("First"))),
                ("rId3", "slide2.xml", slide_xml(&title("Second"))),
            ],
            &[],
        );
        let titles: Vec<_> = slides.iter().map(|s| s.title.clone()).collect();
        assert_eq!(titles, [plain("Second"), plain("First")]);
    }

    #[test]
    fn titles_and_bullets_are_split() {
        let body = shape(
            r#"<p:ph idx="1"/>"#,
            &format!(
                "{}<a:p><a:pPr lvl=\"1\"/><a:r><a:rPr b=\"1\"/><a:t>Sub</a:t></a:r></a:p>",
                para("Top")
            ),
        );
        let text_box = shape("", &para("Note"));
        let footer = shape(r#"<p:ph type="ftr"/>"#, &para("Company"));
        let xml = slide_xml(&format!("{}{body}{text_box}{footer}", title("Plan")));
        let slides = slides_of(&["rId2"], &[("rId2", "slide1.xml", xml)], &[]);
        assert_eq!(slides[0].title, plain("Plan"));
        assert_eq!(
            slides[0].body,
            [
                Block::Paragraph {
                    runs: plain("Top"),
                    list_level: Some(0)
                },
                Block::Paragraph {
                    runs: vec![Run {
                        text: "Sub".into(),
                        bold: true,
                        italic: false
                    }],
                    list_level: Some(1)
                },
                Block::Paragraph {
                    runs: plain("Note"),
                    list_level: None
                },
            ]
        );
    }

    #[test]
    fn speaker_notes_are_read() {
        let notes = format!(
            "<p:notes {NS}><p:cSld><p:spTree>{}{}</p:spTree></p:cSld></p:notes>",
            shape(r#"<p:ph type="sldImg"/>"#, ""),
            shape(r#"<p:ph type="body" idx="1"/>"#, &para("Say hello")),
        );
        let slide_rels = rels(&[("rId1", "notesSlide", "../notesSlides/notesSlide1.xml")]);
        let slides = slides_of(
            &["rId2"],
            &[("rId2", "slide1.xml", slide_xml(&title("Hi")))],
            &[
                ("ppt/slides/_rels/slide1.xml.rels", slide_rels),
                ("ppt/notesSlides/notesSlide1.xml", notes.into_bytes()),
            ],
        );
        assert_eq!(
            slides[0].notes,
            [Block::Paragraph {
                runs: plain("Say hello"),
                list_level: None
            }]
        );
    }

    #[test]
    fn group_shapes_are_looked_inside() {
        let group = format!(
            "<p:grpSp><p:nvGrpSpPr/><p:grpSpPr/>{}</p:grpSp>",
            shape("", &para("Inside"))
        );
        let slides = slides_of(&["rId2"], &[("rId2", "slide1.xml", slide_xml(&group))], &[]);
        assert_eq!(
            slides[0].body,
            [Block::Paragraph {
                runs: plain("Inside"),
                list_level: None
            }]
        );
    }

    #[test]
    fn slide_pictures_resolve_relative_paths() {
        let pic = r#"<p:pic><p:nvPicPr/><p:blipFill><a:blip r:embed="rId2"/></p:blipFill>
            <p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm></p:spPr></p:pic>"#;
        let slide_rels = rels(&[("rId2", "image", "../media/image1.png")]);
        let slides = slides_of(
            &["rId2"],
            &[("rId2", "slide1.xml", slide_xml(pic))],
            &[
                ("ppt/slides/_rels/slide1.xml.rels", slide_rels),
                ("ppt/media/image1.png", png()),
            ],
        );
        assert_eq!(
            slides[0].body,
            [Block::Picture {
                entry: "ppt/media/image1.png".into(),
                size_pt: Some([100.0, 100.0])
            }]
        );
    }

    #[test]
    fn slide_tables_are_read() {
        let cell = |t: &str| format!("<a:tc><a:txBody>{}</a:txBody></a:tc>", para(t));
        let frame = format!(
            "<p:graphicFrame><a:graphic><a:graphicData><a:tbl><a:tr>{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            cell("a"),
            cell("b")
        );
        let slides = slides_of(&["rId2"], &[("rId2", "slide1.xml", slide_xml(&frame))], &[]);
        assert_eq!(
            slides[0].body,
            [Block::Table {
                rows: vec![vec!["a".into(), "b".into()]]
            }]
        );
    }

    #[test]
    fn a_presentation_without_slides_is_empty() {
        assert!(slides_of(&[], &[], &[]).is_empty());
    }
}
