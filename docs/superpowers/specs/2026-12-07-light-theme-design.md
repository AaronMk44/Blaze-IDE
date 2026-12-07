# Light theme — design

Status: the owner's choices are in; waiting for the owner to approve this document.

## Why

The owner asked whether Blaze's light/dark switch works. There isn't one: the spec says
"Dark only for v1" (`docs/BLAZE_SPEC.md` §6) and every color is a fixed value in `theme.rs`.
The owner wants a light theme, before the Windows installer.

## What the person gets

- Three settings: **System**, **Light**, **Dark**. System is the default and follows the Windows
  light/dark setting, changing live when Windows changes. Light and Dark ignore Windows.
- A button in the left sidebar's footer, on the right next to the memory readout, shows the
  current setting (for example `◐ System`). A click cycles System → Light → Dark → System.
  Its tooltip says what the next click does.
- The choice is saved as `theme = "system" | "light" | "dark"` under `[ui]` in `config.toml`.
  Switching takes effect at once; no restart.
- In light mode everything turns light **except the terminal**: sidebar, session header,
  files panel (tree, tabs, code viewer), previews (bars, table, outline, image checkerboard,
  the backdrop behind PDF pages), quick open, the add-project dialog, menus, tooltips and
  text inputs. The Windows title bar follows the theme too.
- The middle area's other screens go light too (owner's choice): the welcome screen (no
  projects yet), the empty "New session" screen and the "folder is missing" screen.
- Only the terminal frame stays dark in both modes: the terminal itself, and the
  "not running" and "session ended" bars inside it, with their buttons and links. Claude
  Code's own colors are unchanged.

## Goals, non-goals, anti-goals

- Goals: a readable light mode for daytime; follows Windows by default; one-click override.
- Non-goals: a light terminal; custom colors or theme files; changing Claude Code's own theme
  (Blaze never writes to `~/.claude`); a light window icon.
- Anti-goals (a failure even if it "works"):
  - dark mode looking any different from today;
  - any text that is hard to read in light mode;
  - needing a restart to switch;
  - a bad `theme` value in `config.toml` stopping Blaze from loading the rest of its settings.

## Approaches considered

1. **Two color sets, chosen from egui's active theme (picked).** egui 0.38 already supports
   System/Light/Dark and follows the OS. Blaze sets the preference; every draw asks egui which
   theme is active and uses the matching set of Blaze colors.
2. egui's stock light style only — rejected: Blaze's own colors (panels, accent, tabs, code
   colors) are drawn directly and would stay dark.
3. Rewriting the UI around egui's style system — rejected: a large rewrite with nothing gained.

The owner chose: terminal stays dark; System/Light/Dark with a footer button; Claude (me)
picks the light colors and the owner reviews them in the app.

## How it's built (decided)

- **Preference.** `ctx.set_theme(ThemePreference::System | Light | Dark)` from the saved
  choice. Code reads the active theme with `ctx.theme()`.
- **Colors.** `theme.rs` gets a `Colors` struct with one field per color, and two values:
  `DARK` (exactly today's values) and `LIGHT` (new). Colors are looked up **per `Ui`**:
  `colors(ui) -> &'static Colors`, chosen by `ui.visuals().dark_mode`. (Builder-check finding,
  Claude's call: a whole-window lookup by `ctx.theme()` couldn't draw the dark terminal frame
  inside a light window.) Where only a `Painter` or context is at hand, the caller passes the
  `&Colors` it already looked up. Colors are never read from a global, so tests can draw both
  themes at once. The ~35 constants (`BG_PANEL`, `TEXT`, `ACCENT`, `CODE_*`, …) become
  fields; their ~277 uses in 12 files read them from the current set. Sizes, fonts and
  `RADIUS` stay constants.
- **egui's widgets.** The existing `style()` function takes a `&Colors` and is applied to both
  `Theme::Dark` and `Theme::Light` with `ctx.style_mut_of`.
- **The dark terminal frame.** The terminal frame's `Ui` always gets the dark style (egui's
  dark-mode style built from `DARK`), so the buttons, links and colors inside it come out
  dark on their own, whatever the window's theme.
- **Code colors.** Highlighted spans store token kinds, not colors, so the code viewer looks
  up the color when drawing; switching needs no re-highlighting.
- **Terminal.** `blaze-term`'s palette is unchanged. A separate canvas color for preview
  backdrops (today they reuse `BG_TERMINAL`) follows the theme.
- **Leftover colors.** The hard-coded colors outside `theme.rs` move into the sets: the
  "session ended" bar's `0x1C1D21` fill becomes a field (only ever drawn inside the dark
  terminal frame, so in practice it stays dark), `pdf.rs`'s gray page-error text, and modal
  backdrops and shadows (lighter in light mode). Kept as-is: `Color32::TRANSPARENT`,
  `Color32::WHITE` used as an image tint, white PDF pages, and `logo.rs`'s icon background
  (the window icon stays dark).
- **Title bar.** When the choice changes, send `ViewportCommand::SetTheme` (System follows the
  OS) so the Windows title bar matches.
- **Config.** `UiState` gets `theme: ThemeChoice` (`system` by default, lowercase in TOML).
  A missing value means System. An unknown value also means System, and every other setting
  in the file still loads.

## Light colors (starting values)

Warm off-white in the same style as the dark set; the orange accent, green and red are
deeper so they read on white. The builder may tune these within the contrast rules below;
the owner reviews them in the app.

| Color | Light | Color | Light |
|---|---|---|---|
| BG_WINDOW | `#EEECE8` | TEXT | `#1F2023` |
| BG_PANEL | `#F7F6F3` | TEXT_SECONDARY | `#3A3C41` |
| BG_PANEL_ALT | `#F1EFEB` | TEXT_MUTED | `#5C5F66` |
| BG_SELECTED | `#E4E1DB` | TEXT_FAINT | `#76797F` |
| BG_HOVER | `#ECE9E4` | ACCENT / NEEDS_YOU / CODE_KEYWORD | `#B85A24` |
| BG_INPUT | `#FFFFFF` | ACCENT_DEEP | `#9A4719` |
| BORDER | `#DDD9D2` | ON_ACCENT | `#FFFFFF` |
| BORDER_INPUT | `#CFCAC2` | RUNNING | `#2B7D4E` |
| OK_FILL / OK_BORDER | `#E6F2EA` / `#A9D3B6` | ERROR | `#B83A38` |
| BAD_FILL / BAD_BORDER | `#F8E6E6` / `#E2B1B1` | Selection | `#CFE0F7` |
| CODE_GUTTER | `#8A8780` | CODE_COMMENT | `#7A776F` |
| CODE_STRING | `#4A7023` | CODE_NUMBER | `#A84B27` |
| CODE_TYPE | `#2C62A0` | CODE_FUNCTION | `#80600E` |
| Preview canvas | `#E6E3DE` | | |

**Contrast rules for the light set** (WCAG ratio, against `BG_PANEL`, and for code colors
against the code viewer's background):
- `TEXT`, `TEXT_SECONDARY`, `TEXT_MUTED`, and the code colors for strings, numbers, types,
  functions and keywords: at least 4.5.
- `TEXT_FAINT`, `ACCENT`, `RUNNING`, `ERROR`, `CODE_GUTTER`, `CODE_COMMENT`: at least 3.
- `ON_ACCENT` on `ACCENT`: at least 4.5.

## Tests

No test builds the whole `App` (it needs an eframe start-up context and starts the workers
and the preview helper). Tests cover the pieces instead (Claude's call):

- The dark set equals today's values, color by color. Written first, before any color moves,
  so it pins today's look.
- The light set meets every contrast rule above.
- `colors(ui)` gives the light set in a light window, and the dark set inside a `Ui` given
  the dark terminal style in that same light window.
- egui's style for each theme is built from the matching set (panel fill, text input fill,
  selection).
- Config: the theme saves and loads; missing → System; unknown → System, other settings kept.
- The footer button: label for each setting, and the cycle order.
- One frame of a single view (the files panel's code view or a preview) in Light and in
  Dark uses that theme's panel and text colors.

## The owner checks by hand

- Light and Dark both look right across the app, including previews and dialogs.
- Switching with the button changes everything at once, and survives a restart.
- On System, changing the Windows setting while Blaze is open switches Blaze.
- The terminal stays dark and Claude reads as before.

## Left to the builder

- Final light values within the contrast rules.
- The footer button's symbols, if the bundled fonts lack `◐ ☀ ☾` (plain text is fine).
- The order of the mechanical edits, file by file.
