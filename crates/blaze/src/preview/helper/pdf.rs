//! PDF pages, drawn with hayro.

use std::path::{Path, PathBuf};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use crate::preview::Rgba;
use crate::preview::protocol::Info;

/// Parsed documents kept, newest used first. Drawing another page doesn't parse again.
pub const KEEP: usize = 2;
/// The biggest page drawn, in pixels.
pub const MAX_PAGE: (u32, u32) = (4096, 8192);

pub struct Pdfs {
    open: Vec<(PathBuf, u64, Pdf)>,
}

impl Pdfs {
    pub fn new() -> Self {
        Self { open: Vec::new() }
    }

    /// Page sizes in points, rotation applied.
    pub fn inspect(&mut self, path: &Path, version: u64) -> Result<Info, String> {
        let pdf = self.get(path, version)?;
        let pages = pdf
            .pages()
            .iter()
            .map(|page| {
                let (w, h) = page.render_dimensions();
                [w, h]
            })
            .collect();
        Ok(Info::Pdf { pages })
    }

    /// Page `index` on white, `width` px wide unless that breaks MAX_PAGE.
    pub fn draw_page(
        &mut self,
        path: &Path,
        version: u64,
        index: usize,
        width: u32,
    ) -> Result<Rgba, String> {
        let pdf = self.get(path, version)?;
        let pages = pdf.pages();
        let page = pages
            .get(index)
            .ok_or_else(|| format!("This PDF has no page {}.", index + 1))?;
        let (w, h) = page.render_dimensions();
        if !(w >= 1.0 && h >= 1.0) {
            return Err(format!("Page {} of this PDF has no size.", index + 1));
        }
        let largest = (MAX_PAGE.0 as f32 / w).min(MAX_PAGE.1 as f32 / h);
        let scale = (width as f32 / w).min(largest);
        let settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &settings,
        );
        let (width, height) = (pixmap.width() as u32, pixmap.height() as u32);
        if width == 0 || height == 0 {
            return Err(format!(
                "Page {} of this PDF is too small to draw.",
                index + 1
            ));
        }
        Ok(Rgba {
            width,
            height,
            pixels: pixmap.take_rgba8(ImageAlphaType::Alpha),
        })
    }

    /// The parsed file, read again when `version` is new.
    fn get(&mut self, path: &Path, version: u64) -> Result<&Pdf, String> {
        let kept = self
            .open
            .iter()
            .position(|(p, v, _)| p == path && *v == version);
        let entry = match kept {
            Some(i) => self.open.remove(i),
            None => {
                self.open.retain(|(p, _, _)| p != path);
                let bytes =
                    std::fs::read(path).map_err(|e| format!("Couldn't read this PDF: {e}"))?;
                let pdf = Pdf::new(bytes).map_err(|e| match e {
                    LoadPdfError::Decryption(_) => {
                        "This PDF is password-protected. Blaze can't show it.".to_string()
                    }
                    LoadPdfError::Invalid => "Couldn't read this PDF.".to_string(),
                })?;
                (path.to_path_buf(), version, pdf)
            }
        };
        self.open.insert(0, entry);
        self.open.truncate(KEEP);
        Ok(&self.open[0].2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    /// `pages` pages of `w`×`h` pt, each with a red box at (10,10,50,50) and "Hello" in
    /// Helvetica 24 at (10,100). `extra` objects follow the pages; `extra_trailer` goes
    /// inside the trailer dict.
    fn sample_pdf(pages: usize, w: f32, h: f32, extra: &[&str], extra_trailer: &str) -> Vec<u8> {
        let content = b"1 0 0 rg 10 10 50 50 re f BT /F1 24 Tf 10 100 Td (Hello) Tj ET";
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 5 + i)).collect();
        let mut objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                kids.join(" ")
            )
            .into_bytes(),
            [
                format!("<< /Length {} >>\nstream\n", content.len()).into_bytes(),
                content.to_vec(),
                b"\nendstream".to_vec(),
            ]
            .concat(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ];
        for _ in 0..pages {
            objs.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
                     /Contents 3 0 R /Resources << /Font << /F1 4 0 R >> >> >>"
                )
                .into_bytes(),
            );
        }
        objs.extend(extra.iter().map(|e| e.as_bytes().to_vec()));
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R {extra_trailer} >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .bytes(),
        );
        out
    }

    fn write(t: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = t.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn pixel(out: &Rgba, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * out.width + x) * 4) as usize;
        out.pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn page_sizes_come_from_the_file() {
        let t = TempDir::new("pdf-sizes");
        let path = write(&t, "a.pdf", &sample_pdf(2, 200.0, 150.0, &[], ""));
        assert_eq!(
            Pdfs::new().inspect(&path, 1).unwrap(),
            Info::Pdf {
                pages: vec![[200.0, 150.0], [200.0, 150.0]]
            }
        );
    }

    #[test]
    fn a_page_is_drawn_at_the_asked_width() {
        let t = TempDir::new("pdf-draw");
        let path = write(&t, "a.pdf", &sample_pdf(1, 200.0, 150.0, &[], ""));
        let out = Pdfs::new().draw_page(&path, 1, 0, 400).unwrap();
        assert_eq!((out.width, out.height), (400, 300));
        assert_eq!(pixel(&out, 70, 250), [255, 0, 0, 255]);
        assert_eq!(pixel(&out, 2, 2), [255, 255, 255, 255]);
    }

    #[test]
    fn standard_fonts_draw_text() {
        let t = TempDir::new("pdf-text");
        let path = write(&t, "a.pdf", &sample_pdf(1, 200.0, 150.0, &[], ""));
        let out = Pdfs::new().draw_page(&path, 1, 0, 400).unwrap();
        let inked = (0..120)
            .flat_map(|y| (21..out.width).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&out, x, y) != [255, 255, 255, 255])
            .count();
        assert!(inked > 200, "{inked} text pixels");
    }

    #[test]
    fn tall_pages_stay_under_the_cap() {
        let t = TempDir::new("pdf-tall");
        let path = write(&t, "a.pdf", &sample_pdf(1, 100.0, 10000.0, &[], ""));
        let out = Pdfs::new().draw_page(&path, 1, 0, 4096).unwrap();
        assert!(
            out.width <= 4096 && out.height <= 8192,
            "{}x{}",
            out.width,
            out.height
        );
        assert!(out.width >= 1 && out.height >= 1);
    }

    #[test]
    fn garbage_is_not_a_pdf() {
        let t = TempDir::new("pdf-garbage");
        let path = write(&t, "a.pdf", b"not a pdf");
        assert_eq!(
            Pdfs::new().inspect(&path, 1),
            Err("Couldn't read this PDF.".to_string())
        );
    }

    #[test]
    fn a_missing_page_is_an_error() {
        let t = TempDir::new("pdf-missing-page");
        let path = write(&t, "a.pdf", &sample_pdf(1, 200.0, 150.0, &[], ""));
        assert!(Pdfs::new().draw_page(&path, 1, 5, 400).is_err());
    }

    #[test]
    fn a_pdf_without_pages_has_an_empty_list() {
        let t = TempDir::new("pdf-empty");
        let path = write(&t, "a.pdf", &sample_pdf(0, 200.0, 150.0, &[], ""));
        match Pdfs::new().inspect(&path, 1) {
            Ok(info) => assert_eq!(info, Info::Pdf { pages: vec![] }),
            Err(e) => assert!(!e.is_empty()),
        }
    }

    #[test]
    fn a_locked_pdf_says_so() {
        let t = TempDir::new("pdf-locked");
        let zeros = "0".repeat(64);
        let encrypt = format!("<< /Filter /Standard /V 1 /R 2 /O <{zeros}> /U <{zeros}> /P -4 >>");
        let id = "0".repeat(32);
        let trailer = format!("/Encrypt 6 0 R /ID [<{id}> <{id}>]");
        let path = write(
            &t,
            "a.pdf",
            &sample_pdf(1, 200.0, 150.0, &[&encrypt], &trailer),
        );
        assert_eq!(
            Pdfs::new().inspect(&path, 1),
            Err("This PDF is password-protected. Blaze can't show it.".to_string())
        );
    }

    #[test]
    fn a_new_version_is_read_again() {
        let t = TempDir::new("pdf-version");
        let path = write(&t, "a.pdf", &sample_pdf(2, 200.0, 150.0, &[], ""));
        let mut pdfs = Pdfs::new();
        let pages = |info: Info| match info {
            Info::Pdf { pages } => pages.len(),
            other => panic!("{other:?}"),
        };
        assert_eq!(pages(pdfs.inspect(&path, 1).unwrap()), 2);
        fs::write(&path, sample_pdf(1, 200.0, 150.0, &[], "")).unwrap();
        assert_eq!(pages(pdfs.inspect(&path, 2).unwrap()), 1);
    }
}
