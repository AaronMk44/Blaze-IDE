//! Fonts for the terminal: regular/bold/italic/bold-italic faces plus symbol fallbacks.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};

/// Raw font files to install. Usually `include_bytes!` data.
pub struct FontBytes {
    pub regular: &'static [u8],
    pub bold: &'static [u8],
    pub italic: &'static [u8],
    pub bold_italic: &'static [u8],
    /// Tried in order for characters the main font lacks (symbols, box-drawing, …).
    pub fallbacks: &'static [&'static [u8]],
}

/// Which font families the terminal draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct TermFont {
    pub size: f32,
    pub regular: FontFamily,
    pub bold: FontFamily,
    pub italic: FontFamily,
    pub bold_italic: FontFamily,
}

impl Default for TermFont {
    /// egui's built-in monospace font for every style.
    fn default() -> Self {
        Self {
            size: 13.0,
            regular: FontFamily::Monospace,
            bold: FontFamily::Monospace,
            italic: FontFamily::Monospace,
            bold_italic: FontFamily::Monospace,
        }
    }
}

impl TermFont {
    pub fn font_id(&self, bold: bool, italic: bool) -> FontId {
        let family = match (bold, italic) {
            (false, false) => &self.regular,
            (true, false) => &self.bold,
            (false, true) => &self.italic,
            (true, true) => &self.bold_italic,
        };
        FontId::new(self.size, family.clone())
    }

    /// Install `bytes` into `defs` as four families (`blaze-mono`, `blaze-mono-bold`, …)
    /// and make the regular face the first choice for egui's `Monospace` too.
    pub fn install(defs: &mut FontDefinitions, bytes: &FontBytes, size: f32) -> Self {
        let mut add = |name: &str, data: &'static [u8]| {
            defs.font_data
                .insert(name.to_owned(), Arc::new(FontData::from_static(data)));
            name.to_owned()
        };
        let regular = add("blaze-mono-regular", bytes.regular);
        let bold = add("blaze-mono-bold", bytes.bold);
        let italic = add("blaze-mono-italic", bytes.italic);
        let bold_italic = add("blaze-mono-bold-italic", bytes.bold_italic);
        let fallbacks: Vec<String> = bytes
            .fallbacks
            .iter()
            .enumerate()
            .map(|(i, data)| add(&format!("blaze-mono-fallback-{i}"), data))
            .collect();

        // egui's own monospace fonts (and emoji) stay as last-resort fallbacks.
        let egui_mono = defs
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default();

        let mut make_family = |family_name: &str, primary: &str| {
            let mut list = vec![primary.to_owned()];
            list.extend(fallbacks.iter().cloned());
            list.extend(
                egui_mono
                    .iter()
                    .filter(|n| !list.contains(n))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            let family = FontFamily::Name(family_name.into());
            defs.families.insert(family.clone(), list);
            family
        };
        let font = Self {
            size,
            regular: make_family("blaze-mono", &regular),
            bold: make_family("blaze-mono-bold", &bold),
            italic: make_family("blaze-mono-italic", &italic),
            bold_italic: make_family("blaze-mono-bold-italic", &bold_italic),
        };

        let mono = defs.families.entry(FontFamily::Monospace).or_default();
        mono.retain(|n| n != &regular);
        mono.insert(0, regular);

        // Let UI text (labels, headers) show the same symbols, e.g. "●" or "⎇ main".
        let ui = defs.families.entry(FontFamily::Proportional).or_default();
        for name in fallbacks {
            if !ui.contains(&name) {
                ui.push(name);
            }
        }
        font
    }
}
