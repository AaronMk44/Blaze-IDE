# Light Theme Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Blaze gets System / Light / Dark themes with a footer button; everything goes light except the terminal frame.

**Architecture:** `theme.rs` holds two color sets (`DARK` = today, `LIGHT` = new) in a `Colors` struct. Drawing code looks colors up per `Ui` from `ui.visuals().dark_mode`; egui's own preference (`ThemePreference`) does the System/Light/Dark switching and follows the OS. The terminal frame's `Ui` always gets the dark style.

**Tech Stack:** Rust 2024, egui/eframe 0.38, egui_dock 0.23, serde + toml.

**Spec:** `docs/superpowers/specs/2026-12-07-light-theme-design.md`

## Global Constraints

- No new dependencies. egui/eframe stay at 0.38.
- Dark mode looks exactly as today: every `DARK` value equals today's constant.
- Light values start from the spec's table; the builder may tune them only within the spec's contrast rules.
- Only the terminal frame stays dark (terminal, "not running", "session ended" bar). Welcome, empty "New session" and "folder is missing" screens follow the theme.
- `config.toml`: `theme = "system" | "light" | "dark"` under `[ui]`; missing or bad → System; a bad value must never make the file fail to parse (a parse failure renames the whole file to `config.toml.broken`).
- Blaze writes only its `config.toml`; never `~/.claude`.
- Commit messages carry no Claude attribution (no `Co-Authored-By`, no "Generated with").
- Before each commit, grep the staged diff for the owner's private-word list (kept outside the repo); no hits.
- No GitHub Actions. Checks run locally. In Bash, run `export PATH="$HOME/.cargo/bin:$PATH"` first.
- Done means: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` clean for the host, `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`; `cargo fmt --all -- --check` clean.

## Review Focus

1. A bad `theme` value (`"purple"`, `5`, `""`) in `config.toml` → loads as System and the projects stay. A strict parse would rename the whole file to `.broken`. Test: Task 5 `a_bad_theme_keeps_the_other_settings`.
2. Text drawn without an explicit color (plain `ui.label("…")`) uses egui's widget colors, which must come from the light set in light mode. Test: Task 1 `each_theme_style_is_built_from_its_set` checks `dark_mode`, text and fill colors.
3. Buttons and links inside the dark terminal frame in a light window (Resume, Fork, "Start a new session"). They must draw dark. Test: Task 2 `the_terminal_frame_stays_dark_in_a_light_window`.
4. Code colors after a theme switch. The same highlighted file must redraw in the new colors without re-highlighting. Test: Task 3 `the_code_view_uses_the_themes_code_colors` draws one file in both themes.
5. Choosing Light while Windows is dark (and the reverse). The app and the title bar must follow the choice, not Windows. Test: Task 5 `theme_choice_maps_to_egui_and_the_title_bar`.

---

### Task 1: Color sets and egui styles

**Files:**
- Modify: `crates/blaze/src/theme.rs`
- Modify: `crates/blaze/src/app.rs:204` (call site of `apply_style`)

**Interfaces:**
- Produces:
  - `pub struct Colors` (`Clone, Copy, Debug, PartialEq`) with one `pub` `Color32` field per color, plus `pub dark: bool`. Fields:
    - `bg_window`, `bg_terminal`, `bg_panel`, `bg_panel_alt`, `bg_selected`, `bg_hover`, `bg_input`;
    - `border`, `border_input`, `border_hover`;
    - `text`, `text_secondary`, `text_muted`, `text_faint`;
    - `accent`, `accent_deep`, `on_accent`, `running`, `needs_you`, `error`;
    - `ok_fill`, `ok_border`, `bad_fill`, `bad_border`;
    - `code_gutter`, `code_comment`, `code_string`, `code_number`, `code_keyword`, `code_type`, `code_function`;
    - `selection`, `canvas`, `banner`, `backdrop`, `shadow_window`, `shadow_popup`, `page_note`.
  - `pub const DARK: Colors`, `pub const LIGHT: Colors`.
  - `pub fn colors(ui: &egui::Ui) -> &'static Colors`: `DARK` when `ui.visuals().dark_mode`, else `LIGHT`.
  - `pub fn colors_of(dark: bool) -> &'static Colors`.
  - `pub fn apply_style(ctx: &egui::Context, preference: egui::ThemePreference)`: builds the style for `Theme::Dark` from `DARK` and for `Theme::Light` from `LIGHT` (`ctx.style_mut_of`), then `ctx.set_theme(preference)`.
  - `pub fn use_dark(ui: &mut egui::Ui)`: replaces `ui`'s style with the dark style, so all children draw dark.
  - The old `pub const` colors stay until Task 4 removes them.

- [ ] **Step 1: Write the failing tests** (in `theme.rs`'s test module)

```rust
#[test]
fn dark_colors_are_todays() {
    let d = DARK;
    assert!(d.dark);
    assert_eq!(d.bg_window, hex(0x121316));
    assert_eq!(d.bg_terminal, hex(0x0F1012));
    assert_eq!(d.bg_panel, hex(0x18191D));
    assert_eq!(d.bg_panel_alt, hex(0x16171A));
    assert_eq!(d.bg_selected, hex(0x26282E));
    assert_eq!(d.bg_hover, hex(0x1F2025));
    assert_eq!(d.bg_input, hex(0x131417));
    assert_eq!(d.border, hex(0x2A2C32));
    assert_eq!(d.border_input, hex(0x33363D));
    assert_eq!(d.border_hover, hex(0x464951));
    assert_eq!(d.text, hex(0xE2E3E6));
    assert_eq!(d.text_secondary, hex(0xC4C6CC));
    assert_eq!(d.text_muted, hex(0xA4A7AF));
    assert_eq!(d.text_faint, hex(0x8A8D95));
    assert_eq!(d.accent, hex(0xE8955F));
    assert_eq!(d.accent_deep, hex(0xC8743F));
    assert_eq!(d.on_accent, hex(0x1E140D));
    assert_eq!(d.running, hex(0x63C38D));
    assert_eq!(d.needs_you, hex(0xE8955F));
    assert_eq!(d.error, hex(0xE08484));
    assert_eq!((d.ok_fill, d.ok_border), (hex(0x17241C), hex(0x2B4A36)));
    assert_eq!((d.bad_fill, d.bad_border), (hex(0x261A1B), hex(0x4E2E30)));
    assert_eq!(d.code_gutter, hex(0x5F626A));
    assert_eq!(d.code_comment, hex(0x7D8089));
    assert_eq!(d.code_string, hex(0xA9C98A));
    assert_eq!(d.code_number, hex(0xE5866E));
    assert_eq!(d.code_keyword, hex(0xE8955F));
    assert_eq!(d.code_type, hex(0x7FAEE6));
    assert_eq!(d.code_function, hex(0xE6C580));
    assert_eq!(d.selection, hex(0x2F4466));
    assert_eq!(d.canvas, hex(0x0F1012)); // the PDF backdrop used BG_TERMINAL
    assert_eq!(d.banner, hex(0x1C1D21));
    assert_eq!(d.backdrop, Color32::from_black_alpha(150));
    assert_eq!(d.shadow_window, Color32::from_black_alpha(140));
    assert_eq!(d.shadow_popup, Color32::from_black_alpha(110));
    assert_eq!(d.page_note, Color32::from_gray(90));
}

/// WCAG contrast ratio.
fn contrast(a: Color32, b: Color32) -> f32 { /* relative luminance formula */ }

#[test]
fn light_colors_are_readable() {
    let l = LIGHT;
    assert!(!l.dark);
    for (name, c) in [("text", l.text), ("text_secondary", l.text_secondary),
        ("text_muted", l.text_muted), ("code_string", l.code_string),
        ("code_number", l.code_number), ("code_type", l.code_type),
        ("code_function", l.code_function), ("code_keyword", l.code_keyword)] {
        assert!(contrast(c, l.bg_panel) >= 4.5, "{name}");
    }
    for (name, c) in [("text_faint", l.text_faint), ("accent", l.accent),
        ("running", l.running), ("error", l.error), ("code_gutter", l.code_gutter),
        ("code_comment", l.code_comment)] {
        assert!(contrast(c, l.bg_panel) >= 3.0, "{name}");
    }
    assert!(contrast(l.on_accent, l.accent) >= 4.5, "on_accent");
}

#[test]
fn a_light_window_gets_the_light_set_and_a_dark_ui_inside_it_the_dark_set() {
    let ctx = egui::Context::default();
    apply_style(&ctx, egui::ThemePreference::Light);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        assert_eq!(colors(ui), &LIGHT);
        ui.scope(|ui| {
            use_dark(ui);
            assert_eq!(colors(ui), &DARK);
        });
        assert_eq!(colors(ui), &LIGHT, "the dark style leaked out");
    });
}

#[test]
fn each_theme_style_is_built_from_its_set() {
    let ctx = egui::Context::default();
    apply_style(&ctx, egui::ThemePreference::System);
    for (theme, set) in [(egui::Theme::Dark, &DARK), (egui::Theme::Light, &LIGHT)] {
        let v = &ctx.style_of(theme).visuals;
        assert_eq!(v.dark_mode, set.dark);
        assert_eq!(v.panel_fill, set.bg_panel);
        assert_eq!(v.extreme_bg_color, set.bg_input);
        assert_eq!(v.selection.bg_fill, set.selection);
        assert_eq!(v.hyperlink_color, set.accent);
        assert_eq!(v.widgets.noninteractive.fg_stroke.color, set.text_secondary);
        assert_eq!(v.widgets.inactive.fg_stroke.color, set.text);
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze theme::`
Expected: compile errors (`Colors`, `DARK`, `colors` not found). Add a `Colors` struct and two consts filled from the old constants with placeholder light values to get to real assertion failures, then continue.

- [ ] **Step 3: Implement** the interfaces above in `theme.rs`.
  - `DARK` uses the values in the test.
  - `LIGHT` uses the spec's table. Also: `border_hover #B9B3AA`; `bg_terminal` and `banner` the same as `DARK`'s (only drawn inside the dark frame); `canvas #E6E3DE`; `backdrop` black alpha 60; `shadow_window` black alpha 40; `shadow_popup` black alpha 30; `page_note` gray 90 (it sits on a white PDF page).
  - Turn `style(style: &mut Style)` into `style(style: &mut Style, c: &Colors)`. It reads every color from `c` and sets `v.dark_mode = c.dark`.
  - `use_dark` sets the style to `ctx.style_of(Theme::Dark)` (already built by `apply_style`).
  - `app.rs:204` calls `theme::apply_style(ctx, egui::ThemePreference::Dark)`, so behavior is unchanged until Task 5.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze theme::` then `cargo test -p blaze`
Expected: all pass.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/theme.rs crates/blaze/src/app.rs
git commit -m "Theme: dark and light color sets, styles for both"
```

---

### Task 2: Shared widgets, sidebar and the center area

**Files:**
- Modify: `crates/blaze/src/ui/widgets.rs`, `crates/blaze/src/ui/sidebar.rs`, `crates/blaze/src/ui/session_view.rs`, `crates/blaze/src/logo.rs`
- Modify: `crates/blaze/src/testutil.rs` (shared test helpers)

**Interfaces:**
- Consumes: `colors(ui)`, `use_dark(ui)`, `Colors` fields (Task 1).
- Produces:
  - In `crate::testutil`, used by Tasks 2–4:
    - `pub fn shapes(preference: egui::ThemePreference, f: impl FnOnce(&mut egui::Ui)) -> Vec<egui::Shape>`: installs the fonts, calls `apply_style(ctx, preference)`, draws one warm-up frame (fonts take effect the next frame), then draws `f` and returns the painted shapes;
    - `pub fn has_fill(shapes: &[egui::Shape], color: Color32) -> bool`;
    - `pub fn has_text_color(shapes: &[egui::Shape], color: Color32) -> bool`.
    - The last two look through `Shape::Rect` fills, `Shape::Text` galley colors (including the per-section colors of a layout job) and nested `Shape::Vec`.
  - Widgets that take only a `Painter` gain a `c: &Colors` parameter: `dot`, `accent_bar`, `row_background`, `check_mark`. The rest look colors up with `colors(ui)`.
  - `logo.rs` stops using theme colors. It gets its own `const BOLT: Color32 = #E8955F` and `const BOLT_DEEP: Color32 = #C8743F`: the logo keeps one look in both themes, and the window icon stays dark.

- [ ] **Step 1: Write the failing tests** (in `session_view.rs`)

```rust
#[test]
fn the_welcome_screen_follows_the_theme() {
    // welcome() fills its panel with bg_window and writes its title in text.
    for (pref, set) in [(ThemePreference::Light, &LIGHT), (ThemePreference::Dark, &DARK)] {
        let s = shapes(pref, |ui| welcome(ui, &mut Vec::new()));
        assert!(has_fill(&s, set.bg_window), "{pref:?}");
        assert!(has_text_color(&s, set.text), "{pref:?}");
    }
}

#[test]
fn the_terminal_frame_stays_dark_in_a_light_window() {
    let s = shapes(ThemePreference::Light, |ui| {
        terminal_frame_ui(ui, |ui| not_running(ui, "id", true, &mut Vec::new()));
    });
    assert!(has_fill(&s, DARK.bg_terminal));
    assert!(has_text_color(&s, DARK.text));        // "This session isn't running."
    assert!(has_fill(&s, DARK.accent));            // the Resume button
    assert!(!has_text_color(&s, LIGHT.text), "light text inside the dark frame");
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze session_view::`
Expected: `terminal_frame_ui` not found. After adding it as a plain frame, the tests fail on the light-window assertions.

- [ ] **Step 3: Implement**
  - Add `fn terminal_frame_ui(ui: &mut Ui, add: impl FnOnce(&mut Ui))`. It calls `use_dark(ui)`, then paints the `bg_terminal` frame with today's margins (left 14, right 6, top 8, bottom 6), then runs `add`.
  - `body()` uses it inside its `CentralPanel`. The panel's own frame becomes `Frame::NONE`, so the fill comes from the dark `Ui`.
  - `ended_banner` fills with `colors(ui).banner`.
  - Replace every color constant in the four files with `colors(ui).<field>`, or with the `c` passed in.
  - Update `logo.rs`'s tests to use `BOLT` / `BOLT_DEEP`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze`
Expected: all pass. `grep -nE "\b(BG_|TEXT|BORDER|ACCENT|RUNNING|NEEDS_YOU|ERROR|ON_ACCENT|OK_|BAD_|CODE_)[A-Z_]*\b" crates/blaze/src/ui/widgets.rs crates/blaze/src/ui/sidebar.rs crates/blaze/src/ui/session_view.rs crates/blaze/src/logo.rs` prints nothing.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/ui/widgets.rs crates/blaze/src/ui/sidebar.rs crates/blaze/src/ui/session_view.rs crates/blaze/src/logo.rs crates/blaze/src/testutil.rs
git commit -m "Theme: widgets, sidebar and center area follow the theme; terminal frame stays dark"
```

---

### Task 3: Files panel, quick open and the add-project dialog

**Files:**
- Modify: `crates/blaze/src/ui/files_panel.rs` (including `dock_style` and the token color mapping near line 541), `crates/blaze/src/ui/quick_open.rs`, `crates/blaze/src/ui/add_project.rs`

**Interfaces:**
- Consumes: `colors(ui)`, `Colors` (Task 1); the widget signatures from Task 2.
- Produces: the token → color mapping takes the set: `fn format(token: Token, fonts: &CodeFonts, c: &Colors) -> TextFormat` (keep the current name and fonts parameter; add `c`).

- [ ] **Step 1: Write the failing test** (in `files_panel.rs`)

```rust
#[test]
fn the_code_view_uses_the_themes_code_colors() {
    // One file with highlighted spans, drawn in Light then Dark with the same spans.
    // The line-number gutter and a string token change color; nothing is re-highlighted.
    for (pref, set) in [(ThemePreference::Light, &LIGHT), (ThemePreference::Dark, &DARK)] {
        let s = shapes(pref, |ui| text_view(ui, path, &file, Some(&spans), &font));
        assert!(has_text_color(&s, set.code_gutter), "{pref:?}");
        assert!(has_text_color(&s, set.code_string), "{pref:?}");
    }
}
```

Build `file` with `crate::files::load::load` on a temp `.rs` file containing `let s = "hi";`. Build `spans` with `Highlighter::new().highlight(...)` (see `files/highlight.rs` tests). Use `testutil::shapes` and `testutil::has_text_color` from Task 2.

- [ ] **Step 2: Run it to see it fail**

Run: `cargo test -p blaze the_code_view_uses_the_themes_code_colors`
Expected: FAIL in the Light case (the dark `CODE_GUTTER` is drawn).

- [ ] **Step 3: Implement.** Replace every color constant in the three files with `colors(ui).<field>` (or `c` where only a painter or the style is at hand). `dock_style(base: &egui::Style)` takes `c: &Colors` as a second parameter. Modal backdrops use `c.backdrop`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p blaze`
Expected: all pass. The same grep as Task 2 over these three files prints nothing.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/ui/files_panel.rs crates/blaze/src/ui/quick_open.rs crates/blaze/src/ui/add_project.rs
git commit -m "Theme: files panel, quick open and add-project follow the theme"
```

---

### Task 4: Previews, and the old constants go

**Files:**
- Modify: `crates/blaze/src/ui/preview/bar.rs`, `table.rs`, `image.rs`, `pdf.rs`, `outline.rs`
- Modify: `crates/blaze/src/theme.rs` (delete the old color constants)

**Interfaces:**
- Consumes: `colors(ui)`, `Colors` (Task 1); `testutil::shapes`, `has_fill`, `has_text_color` (Task 2).
- Produces: none new. `bar_in(ui, rect, ..)` and `checkerboard(painter, ..)` take `c: &Colors` where they only have a painter.

- [ ] **Step 1: Write the failing tests**

```rust
// bar.rs
#[test]
fn the_preview_bar_follows_the_theme() {
    for (pref, set) in [(ThemePreference::Light, &LIGHT), (ThemePreference::Dark, &DARK)] {
        let s = shapes(pref, |ui| bar(ui, "640 × 480 · PNG", |_| {}));
        assert!(has_fill(&s, set.bg_panel_alt), "{pref:?}");
        assert!(has_text_color(&s, set.text_muted), "{pref:?}");
        assert!(!has_text_color(&s, other(set).text_muted), "{pref:?}");
    }
}

// pdf.rs
#[test]
fn the_pdf_backdrop_uses_the_canvas_color() {
    // A 1-page PDF info, no picture yet: the area behind the page is canvas.
    let s = shapes(ThemePreference::Light, |ui| show(ui, path, &mut file, &mut Vec::new(), &font));
    assert!(has_fill(&s, LIGHT.canvas));
    assert!(!has_fill(&s, DARK.canvas));
}
```

`other(set)` is the opposite set (a small test helper). The bar fills with `bg_panel_alt` and writes its text in `text_muted` today. The pdf test builds the `OpenFile` the way `pdf.rs`'s existing tests do.

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze ui::preview::`
Expected: both FAIL in the Light case.

- [ ] **Step 3: Implement.**
  - Replace every color constant in the five files.
  - The PDF backdrop uses `c.canvas`, and the page-error text uses `c.page_note`.
  - Then delete the old `pub const` colors from `theme.rs`. Keep the sizes, `RADIUS` and the fonts.
  - Fix any compile errors this shows; each is a leftover use.

- [ ] **Step 4: Run the tests and the leftover check**

Run: `cargo test -p blaze`
Expected: all pass.

Run: `grep -rnE "Color32::from_(rgb|gray|black_alpha|rgba)|hex\(0x" crates/blaze/src --include=*.rs | grep -v "src/theme.rs\|src/logo.rs\|mod tests\|#\[test\]"`
Expected: only the image tints and white PDF pages (`Color32::WHITE` doesn't match), and lines inside test modules. Any other hit is a leftover: move it into the sets.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/ui/preview crates/blaze/src/theme.rs
git commit -m "Theme: previews follow the theme; old color constants removed"
```

---

### Task 5: The setting, the footer button and the README

**Files:**
- Modify: `crates/blaze/src/config.rs` (`UiState`), `crates/blaze/src/ui/sidebar.rs` (`totals`), `crates/blaze/src/app.rs` (start-up and the action), `README.md`

**Interfaces:**
- Consumes: `apply_style` (Task 1).
- Produces:
  - `config.rs`: `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum ThemeChoice { #[default] System, Light, Dark }`. It saves as `"system"`, `"light"`, `"dark"`. It loads through `deserialize_with` that accepts any TOML value and gives `System` for anything but those three strings. `UiState` gets `pub theme: ThemeChoice` (default System).
  - Methods on `ThemeChoice`:
    - `next(self) -> Self`: System → Light → Dark → System;
    - `preference(self) -> egui::ThemePreference`;
    - `title_bar(self) -> egui::SystemTheme`: System → `SystemDefault`, Light → `Light`, Dark → `Dark`.
  - `sidebar.rs`:
    - `fn theme_label(t: ThemeChoice) -> &'static str`: `"◐ System"`, `"☀ Light"`, `"☾ Dark"`;
    - `fn theme_tooltip(t: ThemeChoice) -> &'static str`: `"Follows your system setting. Click for Light."`, `"Always light. Click for Dark."`, `"Always dark. Click to follow your system."`.
  - `Action::CycleTheme` in the app's action enum. Applying it:
    - sets `cfg.ui.theme = cfg.ui.theme.next()`;
    - calls `ctx.set_theme(choice.preference())`;
    - sends `ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(choice.title_bar()))`;
    - sets `cfg_dirty = true`.

- [ ] **Step 1: Write the failing tests**

```rust
// config.rs
#[test]
fn the_theme_saves_and_loads() {
    let mut c = Config::default();
    c.ui.theme = ThemeChoice::Light;
    let text = toml::to_string(&c).unwrap();
    assert!(text.contains("theme = \"light\""), "{text}");
    assert_eq!(toml::from_str::<Config>(&text).unwrap().ui.theme, ThemeChoice::Light);
}

#[test]
fn a_missing_theme_means_system() {
    let c: Config = toml::from_str("[ui]\nright_open = false\n").unwrap();
    assert_eq!(c.ui.theme, ThemeChoice::System);
}

#[test]
fn a_bad_theme_keeps_the_other_settings() {
    for bad in ["\"purple\"", "5", "\"\"", "\"LIGHT \"", "[1, 2]"] {
        let text = format!("[[projects]]\nid = \"p\"\nname = \"Garden\"\npath = \"/tmp/garden\"\n\n[ui]\ntheme = {bad}\nright_open = false\n");
        let c: Config = toml::from_str(&text).unwrap_or_else(|e| panic!("{bad}: {e}"));
        assert_eq!(c.ui.theme, ThemeChoice::System, "{bad}");
        assert_eq!(c.projects.len(), 1, "{bad}");
        assert!(!c.ui.right_open, "{bad}");
    }
}

#[test]
fn theme_choice_maps_to_egui_and_the_title_bar() {
    use egui::{SystemTheme, ThemePreference};
    assert_eq!(ThemeChoice::System.preference(), ThemePreference::System);
    assert_eq!(ThemeChoice::Light.preference(), ThemePreference::Light);
    assert_eq!(ThemeChoice::Dark.preference(), ThemePreference::Dark);
    assert_eq!(ThemeChoice::System.title_bar(), SystemTheme::SystemDefault);
    assert_eq!(ThemeChoice::Light.title_bar(), SystemTheme::Light);
    assert_eq!(ThemeChoice::Dark.title_bar(), SystemTheme::Dark);
}

// sidebar.rs
#[test]
fn the_theme_button_cycles_system_light_dark() {
    let order: Vec<_> = std::iter::successors(Some(ThemeChoice::System), |t| Some(t.next())).take(4).collect();
    assert_eq!(order, [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System]);
    assert_eq!(theme_label(ThemeChoice::System), "◐ System");
    assert_eq!(theme_label(ThemeChoice::Light), "☀ Light");
    assert_eq!(theme_label(ThemeChoice::Dark), "☾ Dark");
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p blaze config:: sidebar::`
Expected: compile errors (`ThemeChoice` not found). With stubs in place, the bad-value test fails at the parse.

- [ ] **Step 3: Implement** the interfaces above.
  - Start-up (`app.rs`): once the config has loaded, call `theme::apply_style(ctx, cfg.ui.theme.preference())` and send `ViewportCommand::SetTheme(cfg.ui.theme.title_bar())`. Replace Task 1's `Dark` call.
  - The button sits in `totals`, in the right-to-left group just before the memory readout, separated by `" · "` in `text_faint`. Draw it with `text_button(ui, theme_label(..), colors(ui).text_faint)`, plus `.on_hover_text(theme_tooltip(..))`. A click pushes `Action::CycleTheme`.
  - If the ◐ ☀ ☾ glyphs show as boxes with the bundled fonts, drop the symbol and keep the word. In that case, update the label test and add a `Task 5: Ruling:` line to the ledger.
  - README: replace "dark only" wording, if any, with one bullet under the feature list: the System / Light / Dark button in the sidebar footer, saved as `theme` in `config.toml`, terminal always dark.

- [ ] **Step 4: Run everything**

Run: `cargo fmt --all -- --check && cargo test --workspace`, then clippy for the three targets (Global Constraints).
Expected: all green, clippy clean.

- [ ] **Step 5: Commit**

```bash
git add crates/blaze/src/config.rs crates/blaze/src/ui/sidebar.rs crates/blaze/src/app.rs README.md
git commit -m "Theme: System/Light/Dark setting with a footer button"
```

**Owner's hand-check list** (from the spec):
- Light and Dark look right across the app, including previews and dialogs.
- The button switches everything at once, and the choice survives a restart.
- On System, changing the Windows setting while Blaze is open switches Blaze.
- The terminal stays dark and Claude reads as before.
