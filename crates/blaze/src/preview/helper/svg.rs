//! SVG pictures, drawn with resvg.

use std::sync::{Arc, OnceLock};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree, fontdb};

use crate::preview::Rgba;
use crate::preview::protocol::Info;

/// Size in pixels (rounded up) and the format "SVG".
pub fn inspect(bytes: &[u8]) -> Result<Info, String> {
    let size = parse(bytes)?.size();
    Ok(Info::Image {
        width: size.width().ceil() as u32,
        height: size.height().ceil() as u32,
        format: "SVG".into(),
    })
}

/// Drawn with its long side exactly `long_side` px. Unlike photos, SVGs may grow: they stay
/// sharp at any size.
pub fn draw(bytes: &[u8], long_side: u32) -> Result<Rgba, String> {
    let tree = parse(bytes)?;
    let size = tree.size();
    let scale = long_side as f32 / size.width().max(size.height());
    let side = |v: f32| ((v * scale).round() as u32).max(1);
    let (width, height) = (side(size.width()), side(size.height()));
    let mut pixmap = Pixmap::new(width, height).ok_or("Couldn't show this SVG: it has no size.")?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Ok(Rgba {
        width,
        height,
        pixels,
    })
}

fn parse(bytes: &[u8]) -> Result<Tree, String> {
    let mut options = Options::default();
    // Loading the system fonts takes a moment, so only for SVGs with text, once.
    if bytes.windows(5).any(|w| w == b"<text") {
        static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
        options.fontdb = FONTS
            .get_or_init(|| {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                Arc::new(db)
            })
            .clone();
    }
    Tree::from_data(bytes, &options).map_err(|e| format!("Couldn't show this SVG: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREEN: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20"><rect width="10" height="20" fill="#00ff00"/></svg>"##;

    #[test]
    fn an_svg_reports_its_size() {
        assert_eq!(
            inspect(GREEN).unwrap(),
            Info::Image {
                width: 10,
                height: 20,
                format: "SVG".into()
            }
        );
    }

    #[test]
    fn an_svg_is_drawn_sharp_at_the_asked_size() {
        let out = draw(GREEN, 100).unwrap();
        assert_eq!((out.width, out.height), (50, 100));
        assert_eq!(out.pixels[..4], [0, 255, 0, 255]);
        assert_eq!(out.pixels.len(), 50 * 100 * 4);
    }

    #[test]
    fn half_transparent_fill_is_not_premultiplied() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
        let out = draw(svg, 4).unwrap();
        let px = &out.pixels[..4];
        assert!(px[0] >= 250, "{px:?}");
        assert!((120..=135).contains(&px[3]), "{px:?}");
    }

    #[test]
    fn svg_text_does_not_fail() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><text x="1" y="15">Hi</text></svg>"#;
        assert!(draw(svg, 40).is_ok());
    }

    #[test]
    fn not_an_svg_gives_an_error() {
        assert!(inspect(b"hello").is_err());
        assert!(draw(b"hello", 100).is_err());
    }

    #[test]
    fn deeply_nested_svg_is_refused_not_crashing() {
        let mut svg =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">"#);
        svg.push_str(&"<g>".repeat(5000));
        svg.push_str(&"</g>".repeat(5000));
        svg.push_str("</svg>");
        assert!(draw(svg.as_bytes(), 4).is_err());
    }
}
