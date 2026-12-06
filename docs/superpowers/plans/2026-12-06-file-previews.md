# File Previews Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Code tabs in Blaze's files panel show previews of images, SVG, PDF, CSV/TSV, Word
and PowerPoint files, without freezing the UI or risking a crash.

**Architecture:**
- The files thread still reads each file and decides its kind.
- CSV is parsed in Blaze.
- Everything else (images, SVG, PDF, Word, PowerPoint) is decoded by a helper process: the
  same `blaze` program started with `--preview-helper`. It talks over stdin/stdout.
- A Blaze-side "preview" thread owns the helper. It is given the list of things the visible
  tabs want, sends one request at a time, ends the helper after a 10 s time limit or when
  idle for 30 s, and turns pixels into egui textures.
- Each tab keeps its pictures in `OpenFile.preview` and draws them.

**Tech Stack:**
- Rust 2024, egui 0.38 (glow), egui_dock 0.23, egui_extras 0.38 (table only)
- `image` 0.25, `resvg` 0.50, `hayro` 0.9 (`embed-fonts`), `csv` 1.4, `zip` 9, `roxmltree` 0.21
- `serde_json` for the helper messages

**Spec:** `docs/superpowers/specs/2026-12-06-file-previews-design.md` (approved, plus the Word
and PowerPoint addendum).

## Global Constraints

- Workspace `rust-version = "1.95"`. All new crates must build with it. Checked: hayro 1.92,
  image 1.88, resvg 1.85, csv 1.73, zip 1.89, roxmltree 1.60, egui_extras 1.95.
- New crates must be permissively licensed. All the above are MIT and/or Apache-2.0 (csv:
  Unlicense/MIT).
- `image`: `default-features = false`, features `["png", "jpeg", "gif", "webp", "bmp", "ico"]`
  (no rayon thread pool).
- `resvg`: `default-features = false`, features `["text", "system-fonts", "raster-images"]`.
- `zip`: `default-features = false`, features `["deflate-flate2-zlib-rs"]`.
- `egui_extras`: `default-features = false`.
- Limits:
  - images and PDFs: up to 100 MB (`PREVIEW_LIMIT`);
  - images: up to 50 megapixels (`MAX_PIXELS`);
  - CSV: the existing 20 MB `SHOW_LIMIT`;
  - Word and PowerPoint: each XML part up to 50 MB (`MAX_PART`);
  - image steps: 512, 1024, 2048 and 4096 px on the long side; 4096 is the most ever kept;
  - PDF pages: at most 4096 × 8192 px.
- Timing: the helper time limit is 10 s per request (`TIME_LIMIT`). The helper is closed after
  30 s without work. Hidden previews drop their pictures after 30 s (`HIDE_AFTER`).
- The Blaze window process never runs `image`, `resvg`, `hayro`, `zip` or `roxmltree` code.
  Only the helper does. CSV (`csv` crate) runs in Blaze.
- Blaze writes nothing to disk for previews. Blaze never writes to `~/.claude`.
- The UI thread never waits on preview work.
- Wording shown to the user (exact):
  - `This file took too long to draw.`
  - `Couldn't show this file (the previewer stopped).`
  - `This PDF is password-protected. Blaze can't show it.`
  - `Couldn't read this file: it may be password-protected, or an old .doc/.ppt file.`
  - `This PDF has no pages.`
  - `This file is empty.`
- Colors and fonts come from `crate::theme`. Write code comments and UI text in plain
  words.
- Tests and fixtures use made-up data only; the repo is public.
- Commits: plain messages, **no** `Co-Authored-By` or any Claude attribution.
- Never trigger GitHub Actions. Verify locally:
  - `cargo test -p blaze`;
  - `cargo clippy --all-targets -- -D warnings`, also with `--target x86_64-unknown-linux-gnu`
    and `--target aarch64-apple-darwin`.
- In the Bash tool, run `export PATH="$HOME/.cargo/bin:$PATH"` first. Use the Edit/Write tools
  (not Python heredocs) for code that contains backslashes.
- App window captures ("capture the window" steps):
  - Use a made-up project in `%TEMP%` whose saved tabs (`open_tabs` in Blaze's config)
    already list the files, so nothing needs clicking.
  - Capture only the Blaze window with `PrintWindow(hwnd, hdc, 3)`. Never capture the
    screen, never move the cursor, never click.
  - Delete the capture and the temp project afterwards.
  - If a check needs clicks, add it to the owner's hand-check list (Task 16) instead.
- Parsed PDFs and Word/PowerPoint files are freed in two ways: the helper keeps at most two
  parsed PDFs, and the worker closes the helper after 30 s without work. There is no
  separate "forget this file" message. This is simpler than the design's wording and frees
  the same memory.

## Review Focus

1. **A file Claude is still writing.** Half a PNG or PDF gives an error note. The next change
   on disk (a new version) asks again and shows the preview. Test:
   `an_error_stops_asking_for_that_version_but_a_new_version_asks_again` (Task 11).
2. **Extreme shapes.** A 20000×3 banner or a 100×10000 pt page never makes a 0-pixel side and
   stays under the caps. Tests: `long_side_keeps_the_shape` (Task 3) and
   `tall_pages_stay_under_the_cap` (Task 6).
3. **Non-ASCII file names** (`café/图.png`) work through the helper messages. Tests:
   `a_path_with_non_ascii_letters_round_trips` (Task 3) and
   `serve_reads_files_with_non_ascii_names` (Task 9).
4. **An Office file that isn't a zip** (an old `.doc` renamed, or a password-protected file)
   shows the clear note, not a crash. Test: `a_file_that_is_not_a_zip_says_so` (Task 7).
5. **Empty or header-only CSV.** Shows `This file is empty.` or `0 rows · 3 columns`. Tests:
   `an_empty_file_has_no_rows` (Task 2) and `a_header_only_table_has_zero_rows` (Task 14).

---

### Task 1: File kinds and `Content::Preview`

**Files:**
- Create: `crates/blaze/src/preview/mod.rs`
- Modify: `crates/blaze/src/main.rs` (add `mod preview;`)
- Modify: `crates/blaze/src/files/load.rs`
- Modify: `crates/blaze/src/workers/files.rs` (the colorer)
- Modify: `crates/blaze/src/ui/files_panel.rs` (`code_view`)

**Interfaces:**
- Produces, in `preview/mod.rs`:
  ```rust
  #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
  pub enum PreviewKind { Image, Svg, Pdf, Word, Slides }
  /// By extension, not case-sensitive: png jpg jpeg gif webp bmp ico → Image, svg → Svg,
  /// pdf → Pdf, docx → Word, pptx → Slides.
  pub fn preview_kind(path: &Path) -> Option<PreviewKind>
  ```
- Produces, in `files/load.rs`:
  ```rust
  pub const PREVIEW_LIMIT: u64 = 100 * 1024 * 1024;
  pub enum Content {
      Text(TextFile),
      /// Drawn by the preview helper. `source` is the text of an SVG (if under SHOW_LIMIT).
      Preview { kind: PreviewKind, size: u64, source: Option<TextFile> },
      Binary { size: u64 }, TooLarge { size: u64 }, Missing, Error(String),
  }
  impl Content { pub fn text(&self) -> Option<&TextFile> } // Text, or Preview.source
  struct Limits { highlight: u64, show: u64, preview: u64 } // private; `load` uses the consts
  fn load_with_limits(path: &Path, limits: &Limits) -> Content
  ```

- [ ] **Step 1: Record the baseline.** Run `cargo build --release -p blaze` and note the size
  of `target/release/blaze.exe`. Start it with an empty temp `CLAUDE_CONFIG_DIR` and read its
  private memory after 10 s, using `Get-Process blaze | Select PrivateMemorySize64`. Write
  both numbers in the task's commit message body. (Expected: about 15.2 MB and 44 MB.)
- [ ] **Step 2: Write the failing tests.**
  - In `preview/mod.rs`, `preview_kinds_come_from_the_extension`:
    - `a.png`, `b.JPG`, `c.jpeg`, `d.gif`, `e.webp`, `f.bmp`, `g.ico` → `Some(Image)`;
    - `logo.SVG` → `Some(Svg)`; `r.pdf` → `Some(Pdf)`; `w.docx` → `Some(Word)`;
      `s.pptx` → `Some(Slides)`;
    - `a.rs`, `Makefile`, `old.doc`, `t.csv` → `None`.
  - In `load.rs`:
    - `images_are_sized_not_read`: 16 bytes in `a.png` →
      `Content::Preview { kind: Image, size: 16, source: None }`.
    - `svg_keeps_its_source`: `icon.svg` with `<svg/>` → `Preview { kind: Svg, .. }`, and
      `content.text()` has the one line `<svg/>`.
    - `previews_have_their_own_size_limit`: `Limits { highlight: 10, show: 50, preview: 1000 }`.
      A 100-byte `.png` gives `Preview`. With `preview: 50`, it gives `TooLarge { size: 100 }`.
    - `big_svg_previews_without_source`: show 50, preview 1000, a 100-byte `.svg` →
      `Preview { source: None, .. }`.
  - Update `big_files_skip_colors_and_huge_ones_are_not_read` to use `Limits`.
- [ ] **Step 3: Run `cargo test -p blaze preview_kind load::`.** Expected: fails to compile
  (`preview_kind`, `Content::Preview` and `Limits` are missing).
- [ ] **Step 4: Implement.**
  - `load_with_limits` checks `preview_kind` before the text path. For non-SVG kinds it reads
    only the metadata. For SVG it reads the text when the file is at most `limits.show` bytes.
  - The colorer in `workers/files.rs` uses `job.content.text()` instead of matching
    `Content::Text`. The `Cmd::Load` handler sends a coloring job when
    `content.text().is_some_and(|f| f.highlight)`.
  - `code_view` gets a temporary arm `Some(Content::Preview { .. }) => note(ui, "Loading
    preview…")`. Task 11 replaces it.
- [ ] **Step 5: Run `cargo test -p blaze`.** Expected: all pass.
- [ ] **Step 6: Commit:** `Previews: tell preview files apart when loading`.

### Task 2: CSV and TSV tables

**Files:**
- Create: `crates/blaze/src/files/table.rs`
- Modify: `crates/blaze/src/files/mod.rs`, `crates/blaze/src/files/load.rs`
- Modify: `Cargo.toml` (workspace `csv = "1.4"`), `crates/blaze/Cargo.toml`
- Modify: `crates/blaze/src/ui/files_panel.rs` (temporary arm)

**Interfaces:**
- Produces, in `files/table.rs`:
  ```rust
  /// Cells packed into one string. `ends[i]` is where cell i ends in `text`;
  /// `rows[r]` is the index of row r's first cell (one extra entry at the end).
  pub struct Table { text: String, ends: Vec<u32>, rows: Vec<u32>, columns: usize }
  impl Table {
      pub fn parse(raw: &str, separator: u8) -> Table
      pub fn rows(&self) -> usize                          // header row included
      pub fn columns(&self) -> usize                       // the widest row
      pub fn cell(&self, row: usize, col: usize) -> &str   // "" past the row's end
  }
  /// csv → b';' if `first_line` has more ';' than ',', else b','; tsv → b'\t'; else None.
  pub fn separator(path: &Path, first_line: &str) -> Option<u8>
  ```
- Produces, in `load.rs`: `Content::Table { table: Table, text: TextFile }`. `Content::text()`
  also returns `Some` for it.

- [ ] **Step 1: Write the failing tests** in `table.rs`:
  - `quoted_cells_keep_commas_and_quotes`: parsing
    `"name,note\n\"Lee, A\",\"said \"\"hi\"\"\"\n"` with `b','` gives `rows() == 2`,
    `cell(1, 0) == "Lee, A"` and `cell(1, 1) == "said \"hi\""`.
  - `short_rows_read_as_empty_cells_and_long_rows_add_columns`: `"a,b,c\n1\n1,2,3,4\n"` →
    `columns() == 4`, `cell(1, 1) == ""`, `cell(2, 3) == "4"`, `cell(0, 3) == ""`.
  - `semicolons_are_picked_when_they_outnumber_commas`:
    - `separator("x.csv", "a;b;c,d") == Some(b';')`;
    - `separator("x.CSV", "a,b") == Some(b',')`;
    - `separator("x.tsv", "a\tb") == Some(b'\t')`;
    - `separator("x.txt", "a,b") == None`.
  - `an_empty_file_has_no_rows`: `parse("", b',')` → `rows() == 0` and `columns() == 0`.
  - `crlf_line_endings_are_not_part_of_cells`: `"a,b\r\n1,2\r\n"` → `cell(1, 1) == "2"`.
  - In `load.rs`:
    - `csv_files_load_as_a_table_and_text`: `people.csv` with 3 lines gives `Content::Table`
      with `table.rows() == 3`, and `text()` has 3 lines.
    - `a_csv_with_nul_bytes_stays_binary`.
- [ ] **Step 2: Run `cargo test -p blaze table`.** Expected: fails to compile.
- [ ] **Step 3: Implement.**
  - `Table::parse`: `csv::ReaderBuilder` with `has_headers(false)`, `flexible(true)` and
    `delimiter(separator)`. Read `ByteRecord`s; each field goes in with
    `String::from_utf8_lossy`. On a csv error, keep the rows read so far.
  - `load`: when `separator` gives `Some`, build the `TextFile` as today, then parse the table
    from the same raw text.
  - `code_view` gets a temporary arm `Content::Table { text, .. }` → `text_view`. Task 14
    replaces it.
- [ ] **Step 4: Run `cargo test -p blaze`.** Expected: all pass.
- [ ] **Step 5: Commit:** `Previews: read CSV and TSV files into tables`.

### Task 3: Shared preview types and helper messages

**Files:**
- Modify: `crates/blaze/src/preview/mod.rs`
- Create: `crates/blaze/src/preview/outline.rs`, `crates/blaze/src/preview/protocol.rs`
- Modify: `crates/blaze/Cargo.toml` (move `serde_json` from dev-dependencies to dependencies)

**Interfaces:**
- Produces, in `preview/mod.rs`:
  ```rust
  /// Decoded pixels: RGBA, not premultiplied, row by row.
  #[derive(Clone, Debug, PartialEq)]
  pub struct Rgba { pub width: u32, pub height: u32, pub pixels: Vec<u8> }
  pub const STEPS: [u32; 4] = [512, 1024, 2048, 4096];
  /// The smallest step ≥ `drawn_px` (4096 if none), but never above `original_px` (min 1).
  pub fn size_step(drawn_px: f32, original_px: u32) -> u32
  /// Scale (w, h) so the long side is `long_side`, keeping the shape. Never larger than
  /// (w, h); each side at least 1.
  pub fn fit_long_side(width: u32, height: u32, long_side: u32) -> (u32, u32)
  ```
- Produces, in `preview/outline.rs` (all `#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]`):
  ```rust
  pub enum Outline { Document(Vec<Block>), Slides(Vec<Slide>) }
  pub struct Slide { pub title: Vec<Run>, pub body: Vec<Block>, pub notes: Vec<Block> }
  pub enum Block {
      Heading { level: u8, runs: Vec<Run> },
      Paragraph { runs: Vec<Run>, list_level: Option<u8> },
      Table { rows: Vec<Vec<String>> },
      /// `entry` is the picture's path inside the zip; `size_pt` its shown size, if known.
      Picture { entry: String, size_pt: Option<[f32; 2]> },
      /// "[chart]", "[diagram]".
      Placeholder(String),
  }
  pub struct Run { pub text: String, pub bold: bool, pub italic: bool }
  impl Outline { pub fn word_count(&self) -> usize } // whitespace-separated words, all text
  ```
- Produces, in `preview/protocol.rs` (`Serialize, Deserialize, Clone, Debug, PartialEq`; `Job`
  also `Eq, Hash`):
  ```rust
  pub enum Job {
      Inspect,
      Draw { long_side: u32 },
      Page { index: usize, width: u32 },
      Embedded { entry: String, long_side: u32 },
  }
  pub struct Request { pub path: PathBuf, pub version: u64, pub kind: PreviewKind, pub job: Job }
  /// `Pixels` is followed by width × height × 4 bytes of `Rgba` pixels.
  pub enum Reply { Info(Info), Pixels { width: u32, height: u32 }, Failed(String) }
  pub enum Info {
      Image { width: u32, height: u32, format: String },
      /// Page sizes in PDF points, rotation applied.
      Pdf { pages: Vec<[f32; 2]> },
      Outline(Outline),
  }
  pub const MAX_PAYLOAD: usize = 4096 * 8192 * 4;
  /// One line of JSON `{"msg": .., "bytes": n}`, then n raw bytes. Flushes.
  pub fn write_message<T: Serialize>(out: &mut impl Write, msg: &T, payload: &[u8]) -> io::Result<()>
  /// `Ok(None)` at a clean end of input. Payload over MAX_PAYLOAD → `InvalidData`.
  pub fn read_message<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<(T, Vec<u8>)>>
  ```

- [ ] **Step 1: Write the failing tests:**
  - `steps_round_up_and_stop_at_the_original`:
    - `size_step(300.0, 5000) == 512`;
    - `size_step(513.0, 5000) == 1024`;
    - `size_step(3000.0, 5000) == 4096`;
    - `size_step(9000.0, 20000) == 4096`;
    - `size_step(300.0, 200) == 200`.
  - `long_side_keeps_the_shape`:
    - `fit_long_side(4000, 1000, 1024) == (1024, 256)`;
    - `fit_long_side(100, 50, 1024) == (100, 50)`;
    - `fit_long_side(20000, 3, 512) == (512, 1)`.
  - `messages_survive_a_round_trip_with_pixels`: write a `Request`, then
    `Reply::Pixels { width: 2, height: 1 }` with 8 payload bytes, into one `Vec`. Reading back
    gives both, equal and with the payload. A third read gives `None`.
  - `a_path_with_non_ascii_letters_round_trips`: a `Request` whose path is `café/图.png`.
  - `an_oversized_payload_is_refused`: input `{"msg":{"Failed":"x"},"bytes":999999999999}\n`
    → `Err` with kind `InvalidData`.
  - `word_count_counts_words_in_every_block`: a document with heading `Hello world`,
    paragraph `a b c` and table `[["x y"]]` → `7`.
- [ ] **Step 2: Run `cargo test -p blaze preview::`.** Expected: fails to compile.
- [ ] **Step 3: Implement** the functions above.
- [ ] **Step 4: Run `cargo test -p blaze preview::`.** Expected: pass.
- [ ] **Step 5: Commit:** `Previews: shared types and helper messages`.

### Task 4: Helper — images

**Files:**
- Create: `crates/blaze/src/preview/helper/mod.rs` (module list only, for now),
  `crates/blaze/src/preview/helper/raster.rs`
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml` (`image`, features from Global Constraints)

**Interfaces:**
- Consumes: `Rgba`, `fit_long_side`, `Info` (Task 3).
- Produces:
  ```rust
  pub const MAX_PIXELS: u64 = 50_000_000;
  /// Size after the EXIF turn, and "PNG" / "JPEG" / "GIF" / "WebP" / "BMP" / "ICO".
  pub fn inspect(bytes: &[u8]) -> Result<Info, String>
  /// Decoded, turned upright, shrunk so the long side ≤ `long_side` (never enlarged).
  pub fn draw(bytes: &[u8], long_side: u32) -> Result<Rgba, String>
  ```

- [ ] **Step 1: Write the failing tests.** Make the test images in memory with `image`'s
  encoders.
  - `a_png_reports_its_size_and_format`: an 8×4 red PNG → `Info::Image { 8, 4, "PNG" }`.
  - `drawing_shrinks_to_the_long_side`: a 40×20 PNG with `draw(.., 10)` → 10×5, and the first
    pixel is `[255, 0, 0, 255]`.
  - `drawing_never_grows_an_image`: 8×4 with `draw(.., 512)` → 8×4.
  - `transparent_pixels_stay_transparent`: a pixel with alpha 0 still has alpha 0.
  - `a_photo_turned_by_exif_comes_out_upright`:
    - Encode an 8×4 JPEG. Insert this APP1 segment right after the first two bytes
      (`FF D8`):
      `FF E1 00 22 45 78 69 66 00 00 4D 4D 00 2A 00 00 00 08 00 01 01 12 00 03 00 00 00 01 00 06 00 00 00 00 00 00`
      (EXIF orientation 6).
    - `inspect` → 4×8, and `draw(.., 512)` → 4×8.
  - `a_huge_image_is_refused_before_decoding`:
    - Use a 54-byte BMP header with width 10000, height 10000, 24 bits per pixel and no
      pixel data.
    - `draw` → `Err` containing `too large`.
  - `broken_bytes_give_an_error_not_a_panic`: `b"\x89PNG\r\n\x1a\n garbage"` → `Err`.
- [ ] **Step 2: Run `cargo test -p blaze raster`.** Expected: fails to compile.
- [ ] **Step 3: Implement.**
  - `ImageReader::new(Cursor::new(bytes)).with_guessed_format()` sniffs the content, not the
    extension.
  - Check `into_dimensions()` against `MAX_PIXELS` before decoding.
  - Set `Limits::max_alloc = Some(512 MB)`.
  - Use `into_decoder()` → `orientation()` → `DynamicImage::from_decoder` →
    `apply_orientation`, then `thumbnail` when it's bigger than the target, then `to_rgba8()`.
  - Error text: `This image is too large to show ({n} megapixels).` and
    `Couldn't show this image: {reason}`.
- [ ] **Step 4: Run `cargo test -p blaze raster`.** Expected: pass.
- [ ] **Step 5: Commit:** `Preview helper: decode images at a size step`.

### Task 5: Helper — SVG

**Files:**
- Create: `crates/blaze/src/preview/helper/svg.rs`
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml` (`resvg`, features from Global Constraints)

**Interfaces:**
- Consumes: `Rgba`, `Info` (Task 3).
- Produces:
  ```rust
  /// Size in px, rounded up, format "SVG".
  pub fn inspect(bytes: &[u8]) -> Result<Info, String>
  /// Drawn so the long side is exactly `long_side` (vector: it may grow).
  pub fn draw(bytes: &[u8], long_side: u32) -> Result<Rgba, String>
  ```

- [ ] **Step 1: Write the failing tests:**
  - `an_svg_reports_its_size`: a 10×20 green rect → `Info::Image { 10, 20, "SVG" }`.
  - `an_svg_is_drawn_sharp_at_the_asked_size`: `draw(.., 100)` → 50×100, with pixel (0, 0)
    equal to `[0, 255, 0, 255]`.
  - `half_transparent_fill_is_not_premultiplied`: `fill="#ff0000" fill-opacity="0.5"` →
    the first pixel has red ≥ 250 and alpha between 120 and 135.
  - `svg_text_does_not_fail`: `<text x="1" y="15">Hi</text>` → `Ok`.
  - `not_an_svg_gives_an_error`: `b"hello"` → `Err`.
  - `deeply_nested_svg_is_refused_not_crashing`: 5000 nested `<g>` → `Err`.
- [ ] **Step 2: Run `cargo test -p blaze helper::svg`.** Expected: fails to compile.
- [ ] **Step 3: Implement.**
  - Use `usvg::Tree::from_data` with `resources_dir = None`.
  - Load system fonts only when the bytes contain `<text`, once per process: a
    `static OnceLock<Arc<fontdb::Database>>` assigned to `Options::fontdb`.
  - Render into a `tiny_skia::Pixmap` with `Transform::from_scale`, then demultiply into
    `Rgba`.
- [ ] **Step 4: Run the tests.** Expected: pass.
- [ ] **Step 5: Commit:** `Preview helper: draw SVGs`.

### Task 6: Helper — PDF

**Files:**
- Create: `crates/blaze/src/preview/helper/pdf.rs`
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml`
  (`hayro = { version = "0.9", features = ["embed-fonts"] }`)

**Interfaces:**
- Consumes: `Rgba`, `Info` (Task 3).
- Produces:
  ```rust
  pub const KEEP: usize = 2;                        // parsed documents kept, newest used
  pub const MAX_PAGE: (u32, u32) = (4096, 8192);
  pub struct Pdfs { /* (path, version, hayro::hayro_syntax::Pdf), newest first */ }
  impl Pdfs {
      pub fn new() -> Self
      pub fn inspect(&mut self, path: &Path, version: u64) -> Result<Info, String>
      /// White background. Width `width` unless that breaks MAX_PAGE, then scaled down.
      pub fn draw_page(&mut self, path: &Path, version: u64, index: usize, width: u32) -> Result<Rgba, String>
  }
  ```

- [ ] **Step 1: Write the test fixture** in the test module. This builder writes a valid
  PDF with a correct xref table:
  ```rust
  /// `pages` pages of `w`×`h` pt, each with a red box at (10,10,50,50) and "Hello" in
  /// Helvetica 24 at (10,100). `extra_trailer` goes inside the trailer dict.
  fn sample_pdf(pages: usize, w: f32, h: f32, extra: &[&str], extra_trailer: &str) -> Vec<u8> {
      let content = b"1 0 0 rg 10 10 50 50 re f BT /F1 24 Tf 10 100 Td (Hello) Tj ET";
      let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 5 + i)).collect();
      let mut objs: Vec<Vec<u8>> = vec![
          b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
          format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")).into_bytes(),
          [format!("<< /Length {} >>\nstream\n", content.len()).into_bytes(),
           content.to_vec(), b"\nendstream".to_vec()].concat(),
          b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
      ];
      for _ in 0..pages {
          objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
              /Contents 3 0 R /Resources << /Font << /F1 4 0 R >> >> >>").into_bytes());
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
      for o in offsets { out.extend(format!("{o:010} 00000 n \n").bytes()); }
      out.extend(format!("trailer\n<< /Size {} /Root 1 0 R {extra_trailer} >>\nstartxref\n{xref}\n%%EOF\n",
          objs.len() + 1).bytes());
      out
  }
  ```
- [ ] **Step 2: Write the failing tests** (files go in a `TempDir`):
  - `page_sizes_come_from_the_file`: 2 pages of 200×150 → `Info::Pdf { pages: [[200, 150], [200, 150]] }`.
  - `a_page_is_drawn_at_the_asked_width`: `draw_page(.., 0, 400)` → 400×300. Pixel (70, 250)
    is `[255, 0, 0, 255]`; pixel (2, 2) is white.
  - `standard_fonts_draw_text`: more than 200 non-white pixels where y < 120 and x > 20.
    These are the "Hello" text, drawn by `embed-fonts`.
  - `tall_pages_stay_under_the_cap`: a 100×10000 pt page drawn at width 4096 → width ≤ 4096,
    height ≤ 8192, both ≥ 1.
  - `garbage_is_not_a_pdf`: the file `not a pdf` → `Err("Couldn't read this PDF.")`.
  - `a_missing_page_is_an_error`: `draw_page(.., 5, 400)` on a 1-page file → `Err`.
  - `a_pdf_without_pages_has_an_empty_list`: `sample_pdf(0, ..)` →
    `Info::Pdf { pages: [] }` (or an `Err`; the UI handles both; it must not panic).
  - `a_locked_pdf_says_so`:
    - Extra object 6: `<< /Filter /Standard /V 1 /R 2 /O <` + 64 zeros + `> /U <` + 64 zeros
      + `> /P -4 >>`.
    - Trailer: `/Encrypt 6 0 R /ID [<00000000000000000000000000000000> <00000000000000000000000000000000>]`.
    - Expected: `Err("This PDF is password-protected. Blaze can't show it.")`.
  - `a_new_version_is_read_again`:
    - inspect v1 (2 pages);
    - overwrite the file with 1 page;
    - inspect v2 → 1 page.
- [ ] **Step 3: Run `cargo test -p blaze helper::pdf`.** Expected: fails to compile.
- [ ] **Step 4: Implement.**
  - `Pdf::new(std::fs::read(path)?)`. `LoadPdfError::Decryption` gives the password message;
    `Invalid` gives `Couldn't read this PDF.`
  - Page sizes come from `page.render_dimensions()`.
  - Draw with `hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(),
    &RenderSettings::default(), &PixmapSettings { x_scale: s, y_scale: s, bg_color: WHITE })`.
    `WHITE` is `hayro::vello_cpu::color::palette::css::WHITE`.
  - Then `pixmap.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::Alpha)`.
  - A new `(path, version)` replaces an older entry for that path. Keep at most `KEEP`
    documents.
- [ ] **Step 5: Run the tests.** Expected: pass.
- [ ] **Step 6: Commit:** `Preview helper: draw PDF pages with hayro`.

### Task 7: Helper — Word outline

**Files:**
- Create: `crates/blaze/src/preview/helper/office/mod.rs`,
  `crates/blaze/src/preview/helper/office/docx.rs`
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml` (`zip` per Global Constraints,
  `roxmltree = "0.21"`)

**Interfaces:**
- Consumes: `Outline`, `Block`, `Run`, `Info` (Task 3); `raster::draw` (Task 4).
- Produces, in `office/mod.rs`:
  ```rust
  pub const MAX_PART: u64 = 50 * 1024 * 1024;
  pub const NOT_A_ZIP: &str =
      "Couldn't read this file: it may be password-protected, or an old .doc/.ppt file.";
  pub struct Package { /* zip::ZipArchive<BufReader<File>> */ }
  pub struct Rel { pub target: String /* full entry name */, pub kind: String /* last part of Type */ }
  impl Package {
      pub fn open(path: &Path) -> Result<Package, String>        // not a zip → NOT_A_ZIP
      pub fn bytes(&mut self, name: &str, limit: u64) -> Result<Option<Vec<u8>>, String> // None if absent
      pub fn text(&mut self, name: &str) -> Result<Option<String>, String>  // bytes(name, MAX_PART)
      pub fn rels(&mut self, part: &str) -> Result<HashMap<String, Rel>, String>
  }
  /// "word/document.xml" + "media/a.png" → "word/media/a.png";
  /// "ppt/slides/slide1.xml" + "../media/b.png" → "ppt/media/b.png"; "/ppt/x.xml" → "ppt/x.xml".
  pub fn resolve(part: &str, target: &str) -> String
  pub fn inspect(path: &Path, kind: PreviewKind) -> Result<Info, String>   // Word | Slides → Info::Outline
  /// EMF/WMF and other unknown formats → Err("This picture's format isn't supported.")
  pub fn draw_embedded(path: &Path, entry: &str, long_side: u32) -> Result<Rgba, String>
  ```
- Produces, in `docx.rs`: `pub fn outline(pkg: &mut Package) -> Result<Outline, String>`, which
  returns `Outline::Document`.

**Word rules** (from the addendum):
- Walk the children of `w:body` in order. Look inside `w:sdt/w:sdtContent`.
- `w:p` (paragraph): find the style name from `w:pPr/w:pStyle/@w:val` via `word/styles.xml`
  (`w:style[@w:styleId]/w:name/@w:val`, lowercased).
  - `title` → `Heading { level: 1 }`.
  - `heading N` (1–6) → `Heading { level: N }`.
  - Otherwise, `w:pPr/w:numPr` → `Paragraph { list_level: Some(w:ilvl or 0) }`.
  - Otherwise `Paragraph { list_level: None }`.
  - Skip paragraphs with no text and no picture.
- Runs: `w:r` under the paragraph, not inside `w:del`.
  - `w:t` gives text; `w:tab` → a space; `w:br` / `w:cr` → `\n`.
  - Bold or italic when `w:rPr/w:b` (or `w:i`) is present and its `w:val` isn't `0` / `false`.
  - Merge neighbouring runs with the same bold and italic.
- Pictures: `a:blip/@r:embed` → `word/_rels/document.xml.rels` →
  `Picture { entry, size_pt: wp:extent cx, cy ÷ 12700 }`, placed after its paragraph.
- `c:chart` → `Placeholder("[chart]")`; `dgm:relIds` → `Placeholder("[diagram]")`.
- `w:tbl` → `Table`: one row per `w:tr`. Each `w:tc` becomes its paragraphs' text joined
  with `\n`.

- [ ] **Step 1: Write the failing tests.**
  - Test helper: `fn package(dir: &TempDir, name: &str, parts: &[(&str, &[u8])]) -> PathBuf`.
    It writes a zip with `zip::ZipWriter`. Add the `deflate` writing support as a
    dev-dependency feature only if `ZipWriter` needs it.
  - Tests:
    - `resolve_handles_relative_and_absolute_targets` (the three examples above).
    - `headings_come_from_paragraph_styles`: `styles.xml` maps `Heading1` →
      `heading 1` and `Title` → `Title`.
    - `bold_and_italic_runs_are_kept_and_merged`.
    - `list_items_get_their_level`.
    - `deleted_text_is_hidden_and_inserted_text_shown`.
    - `tables_become_plain_text_cells`.
    - `pictures_point_at_their_zip_entry`; then `draw_embedded` on a PNG entry gives pixels.
    - `charts_show_a_placeholder`.
    - `a_file_that_is_not_a_zip_says_so`: the bytes `D0 CF 11 E0 A1 B1 1A E1` + 100 zeros as
      `x.docx` → `Err(NOT_A_ZIP)`.
    - `an_oversized_part_is_refused`: `bytes(name, 10)` on a 100-byte entry → `Err`.
- [ ] **Step 2: Run `cargo test -p blaze office`.** Expected: fails to compile.
- [ ] **Step 3: Implement** with `roxmltree::Document::parse`. Match on local names, plus
  each element's namespace URI where two namespaces share a local name (`w:t` vs `a:t`).
  Read entries with `.take(limit + 1)`; more than `limit` bytes → `Err`.
- [ ] **Step 4: Run the tests.** Expected: pass.
- [ ] **Step 5: Commit:** `Preview helper: read Word documents as an outline`.

### Task 8: Helper — PowerPoint outline

**Files:**
- Create: `crates/blaze/src/preview/helper/office/pptx.rs`

**Interfaces:**
- Consumes: `Package`, `Rel`, `resolve` (Task 7); outline types (Task 3).
- Produces: `pub fn outline(pkg: &mut Package) -> Result<Outline, String>`, which returns
  `Outline::Slides`.

**PowerPoint rules:**
- Slide order: `ppt/presentation.xml` `p:sldIdLst/p:sldId/@r:id` →
  `ppt/_rels/presentation.xml.rels`.
- Walk `p:cSld/p:spTree` in order. Look inside `p:grpSp`.
  - `p:sp` with `p:nvSpPr/p:nvPr/p:ph/@type` equal to `title` or `ctrTitle` → the slide
    title's runs.
  - Other `p:sp` → each `p:txBody/a:p` becomes a `Paragraph`. `list_level` is
    `Some(a:pPr/@lvl or 0)` when the shape has a `p:ph` whose type isn't `subTitle`;
    otherwise `None`. Skip empty paragraphs.
  - Runs: `a:r` and `a:fld` (`a:rPr/@b="1"`, `@i="1"`); `a:br` → `\n`.
  - `p:pic` → `Picture`. The entry comes from the slide's rels; `size_pt` is
    `p:spPr/a:xfrm/a:ext` cx, cy ÷ 12700.
  - `p:graphicFrame`:
    - with `a:tbl` → `Table` (cells: the text of their `a:p`, joined with `\n`);
    - with `c:chart` → `"[chart]"`;
    - with `dgm:relIds` → `"[diagram]"`.
- Notes: a slide rel of kind `notesSlide` points to the notes part. Read the paragraphs of
  its `p:sp` with `p:ph type="body"`, with `list_level: None`.
- Hidden slides are listed too.

- [ ] **Step 1: Write the failing tests.** Build the files with Task 7's `package` helper.
  - `slides_come_in_presentation_order`: `sldIdLst` lists `rId3` then `rId2`, and `rId3` →
    `slides/slide2.xml`. So slide 2's title comes first.
  - `titles_and_bullets_are_split`:
    - a title placeholder gives the title;
    - a body placeholder paragraph with `lvl="1"` → `Some(1)`;
    - a plain text box → `None`.
  - `speaker_notes_are_read`.
  - `group_shapes_are_looked_inside`.
  - `slide_pictures_resolve_relative_paths`: `../media/image1.png` → `ppt/media/image1.png`.
  - `slide_tables_are_read`.
  - `a_presentation_without_slides_is_empty` → `Outline::Slides(vec![])`.
- [ ] **Step 2: Run `cargo test -p blaze pptx`.** Expected: fails to compile.
- [ ] **Step 3: Implement**, then wire `office::inspect` for `PreviewKind::Slides`.
- [ ] **Step 4: Run the tests.** Expected: pass.
- [ ] **Step 5: Commit:** `Preview helper: read PowerPoint files as slide cards`.

### Task 9: The helper loop and `--preview-helper`

**Files:**
- Modify: `crates/blaze/src/preview/helper/mod.rs`, `crates/blaze/src/main.rs`
- Create: `crates/blaze/tests/preview_helper.rs`

**Interfaces:**
- Consumes: Tasks 3–8.
- Produces:
  ```rust
  pub const HELPER_FLAG: &str = "--preview-helper";
  /// Entry point of the helper process. Silences the panic hook, runs `serve` over stdin and
  /// stdout on a thread with a 64 MB stack, and returns the process exit code.
  pub fn run_helper() -> i32
  /// Answer requests until the input ends. One reply per request, in order.
  pub fn serve(input: impl BufRead, output: impl Write) -> io::Result<()>
  /// Run `f`; a panic becomes `Reply::Failed("Couldn't show this file (the previewer hit a bug).")`.
  fn guarded(f: impl FnOnce() -> (Reply, Vec<u8>)) -> (Reply, Vec<u8>)
  ```
- Dispatch:

  | Request | Handled by |
  | --- | --- |
  | `Inspect` + `Image` | `raster::inspect(&read(path)?)` |
  | `Inspect` + `Svg` | `svg::inspect` |
  | `Inspect` + `Pdf` | `pdfs.inspect` |
  | `Inspect` + `Word` / `Slides` | `office::inspect` |
  | `Draw` | `raster::draw` / `svg::draw` |
  | `Page` | `pdfs.draw_page` |
  | `Embedded` | `office::draw_embedded` |
  | Anything else | `Failed` |

  The helper checks the file size against `PREVIEW_LIMIT` again before reading it.

- [ ] **Step 1: Write the failing tests.**
  - Unit tests in `helper/mod.rs`, with in-memory input and output:
    - `serve_answers_each_request_in_order`: Inspect then Draw for a PNG in a `TempDir` →
      `Info::Image`, then `Pixels` with a payload of w × h × 4 bytes.
    - `a_request_for_a_missing_file_fails_politely` → `Reply::Failed`.
    - `serve_reads_files_with_non_ascii_names`: `café 图.png`.
    - `guarded_turns_a_panic_into_an_error_reply`.
  - Integration test `tests/preview_helper.rs`:
    - Start `env!("CARGO_BIN_EXE_blaze")` with `--preview-helper`, stdin/stdout piped.
    - Write a PNG made with `image`.
    - Send a hand-written JSON line: `{"msg":{"path":..,"version":1,"kind":"Image","job":{"Draw":{"long_side":512}}},"bytes":0}`.
    - Check the reply header and payload length (`a_real_helper_draws_a_png`).
    - `the_helper_exits_when_its_input_closes`: drop stdin → `wait` returns within 5 s.
- [ ] **Step 2: Run `cargo test -p blaze helper`.** Expected: fails.
- [ ] **Step 3: Implement.** In `main.rs`, before `forget_parent_claude` and the job object:
  if the first argument is `HELPER_FLAG`, call `std::process::exit(preview::helper::run_helper())`.
- [ ] **Step 4: Run `cargo test -p blaze`.** Expected: all pass, including the integration test.
- [ ] **Step 5: Commit:** `Preview helper: run as blaze --preview-helper`.

### Task 10: The preview worker (Blaze side)

**Files:**
- Create: `crates/blaze/src/workers/preview.rs`
- Modify: `crates/blaze/src/workers/mod.rs`, `crates/blaze/src/testutil.rs`

**Interfaces:**
- Consumes: protocol (Task 3), `serve` and `HELPER_FLAG` (Task 9).
- Produces:
  ```rust
  #[derive(Clone, Debug, PartialEq, Eq, Hash)]
  pub struct Want { pub path: PathBuf, pub version: u64, pub kind: PreviewKind, pub job: Job }
  #[derive(Clone)] pub struct Picture { pub texture: egui::TextureHandle, pub size: [u32; 2] }
  #[derive(Clone)] pub enum Done { Info(Info), Picture(Picture) }
  pub struct Event { pub want: Want, pub result: Result<Done, String> }
  pub const TOO_SLOW: &str = "This file took too long to draw.";
  pub const STOPPED: &str = "Couldn't show this file (the previewer stopped).";
  pub struct HelperProcess {
      pub to_helper: Box<dyn Write + Send>,
      pub from_helper: Box<dyn Read + Send>,
      /// None for a helper running inside this process (tests).
      pub child: Option<std::process::Child>,
  }
  impl HelperProcess {
      /// stdin/stdout piped, stderr null; on Windows also CREATE_NO_WINDOW (0x0800_0000).
      pub fn start(command: Command) -> io::Result<Self>
  }
  pub type Launcher = Box<dyn Fn() -> io::Result<HelperProcess> + Send>;
  pub fn this_program() -> Launcher      // current_exe() + HELPER_FLAG
  pub struct Timing { pub time_limit: Duration, pub idle: Duration } // Default: 10 s, 30 s
  pub struct PreviewWorker { /* tx: Sender<Vec<Want>>, rx: Receiver<Event>, last sent list, pid */ }
  impl PreviewWorker {
      pub fn spawn(ctx: egui::Context, launch: Launcher, timing: Timing) -> Self
      /// The things visible tabs want, most important first. Sent only when it changed.
      pub fn want(&mut self, wants: Vec<Want>)
      pub fn rx(&self) -> &Receiver<Event>
      /// The helper's process id while one runs (0 = none). For the memory readout.
      pub fn helper_pid(&self) -> Arc<AtomicU32>
  }
  /// The first want that isn't done. Pure, for tests.
  fn next_want<'a>(wanted: &'a [Want], done: &HashSet<Want>) -> Option<&'a Want>
  /// Forget done wants that left the list, so they can be asked again later.
  fn prune_done(done: &mut HashSet<Want>, wanted: &[Want])
  ```
- Produces, in `testutil.rs`:
  `pub fn in_process_helper() -> (Launcher, Arc<AtomicBool> /* set when serve returns */)`.
  It is built on `std::io::pipe()` and a thread running `preview::helper::serve`.

**Behavior:**
- The worker thread always takes the newest list (it drains the channel before each pick).
- Wants that left the list are never sent. The helper starts on demand.
- A reader thread forwards `read_message::<Reply>` results, so the wait can use
  `recv_timeout(time_limit)`.
- When the time limit passes: kill and wait for the child, drop the pipes, and send
  `Err(TOO_SLOW)`.
- When the helper's output ends or breaks: drop it and send `Err(STOPPED)`.
- When the list has been empty for `idle`: drop `to_helper`, wait up to 1 s, then kill.
  Set the pid to 0.
- Turn pixels into a texture with `ctx.load_texture(format!("preview:{}", path.display()),
  ColorImage::from_rgba_unmultiplied([w, h], &payload), TextureOptions::LINEAR)`.
- Call `ctx.request_repaint()` after each event.

- [ ] **Step 1: Write the failing tests:**
  - `the_first_wanted_thing_not_done_is_next` and
    `done_wants_are_forgotten_once_they_leave_the_list` (pure functions).
  - `a_wanted_picture_comes_back_as_a_texture`: in-process helper, an 8×4 PNG,
    `Draw { long_side: 512 }` → `Ok(Done::Picture)` with size `[8, 4]`, within 5 s.
  - `info_comes_back_for_inspect`.
  - `a_helper_that_hangs_is_stopped_after_the_time_limit`:
    - Time limit 500 ms. The launcher's first call starts a stand-in:
      `powershell -NoProfile -Command Start-Sleep 30` on Windows, `sleep 30` elsewhere.
      Later calls use the in-process helper.
    - Expected: `Err(TOO_SLOW)` within 5 s, then the next want succeeds.
  - `a_helper_that_crashes_gives_the_stopped_note`: stand-in `cmd /c exit 3`
    (`sh -c "exit 3"` elsewhere) → `Err(STOPPED)`.
  - `the_helper_is_closed_when_idle`: idle 300 ms. After a result and `want(vec![])`, the
    in-process flag is set within 3 s.
- [ ] **Step 2: Run `cargo test -p blaze workers::preview`.** Expected: fails to compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests 3 times in a row.** Expected: pass every time; this catches
  timing flakes.
- [ ] **Step 5: Commit:** `Previews: a worker that owns the helper, with a time limit`.

### Task 11: Tab state and app wiring

**Files:**
- Create: `crates/blaze/src/preview/state.rs`, `crates/blaze/src/ui/preview/mod.rs`
- Modify: `crates/blaze/src/files/project.rs` (`OpenFile.preview`), `crates/blaze/src/app.rs`,
  `crates/blaze/src/ui/mod.rs`, `crates/blaze/src/ui/files_panel.rs`

**Interfaces:**
- Consumes: `Want`, `Done`, `Picture`, `PreviewWorker` (Task 10).
- Produces, in `preview/state.rs`:
  ```rust
  pub const HIDE_AFTER: Duration = Duration::from_secs(30);
  #[derive(Clone, Debug, PartialEq, Eq, Hash)]
  pub enum Shot { Whole, Page(usize), Embedded(String) }
  pub fn shot_of(job: &Job) -> Option<Shot>             // Inspect → None
  pub struct Shown { pub version: u64, pub job: Job, pub picture: Picture }
  #[derive(Default)]
  pub struct ViewChoices { pub zoom: Option<f32> /* None = fit */, pub show_source: bool }
  #[derive(Default)]
  pub struct PreviewState {
      pub info: Option<(u64, Info)>,
      /// Inspect/Draw failures: the whole preview shows this note.
      pub error: Option<(u64, String)>,
      /// Page/Embedded failures: only that page or picture shows it.
      pub shot_errors: HashMap<Shot, (u64, String)>,
      pub pictures: HashMap<Shot, Shown>,
      pub last_seen: Option<Instant>,
      pub view: ViewChoices,
  }
  impl PreviewState {
      /// Keeps the newest; a result older than what's held is ignored. An older picture
      /// stays until the newer one for the same Shot arrives.
      pub fn received(&mut self, want: &Want, result: Result<Done, String>)
      pub fn wants_info(&self, version: u64) -> bool      // no info and no error for `version`
      pub fn failed(&self, version: u64) -> Option<&str>
      /// False if this exact (version, job) is shown, or failed for this version.
      pub fn needs(&self, version: u64, shot: &Shot, job: &Job) -> bool
      pub fn seen(&mut self, now: Instant)
      /// Drop pictures (not info) when unseen for HIDE_AFTER. True if any were dropped.
      pub fn drop_if_hidden(&mut self, now: Instant) -> bool
  }
  ```
- Produces, in `ui/preview/mod.rs`:
  ```rust
  /// The tab body for Content::Preview. This task: inspect + loading/error notes only.
  pub fn show(ui: &mut Ui, path: &Path, file: &mut OpenFile, kind: PreviewKind, size: u64,
              wants: &mut Vec<Want>, font: &TermFont)
  ```
- Changes:
  - `CodeTabs.open` becomes `&mut HashMap<PathBuf, OpenFile>`, and `CodeTabs` gets
    `wants: &mut Vec<Want>`.
  - `files_panel::show` returns the wants. `App::ui` passes them to `self.preview.want(..)`.
  - `App` gets `preview: PreviewWorker`, spawned with `this_program()` and
    `Timing::default()`.
  - `App::drain_preview_events` routes each event to every `ProjectFiles` whose `open` has
    the want's path.
  - `ProjectFiles::drop_hidden_previews(now)` runs every frame.

- [ ] **Step 1: Write the failing tests** in `state.rs`. Textures come from
  `egui::Context::default().load_texture(..)`.
  - `a_newer_version_replaces_pictures_only_when_it_arrives`.
  - `old_results_are_ignored`: a v1 result after v2 info → still the v2 info.
  - `an_error_stops_asking_for_that_version_but_a_new_version_asks_again`:
    - an Inspect error for v1 → `wants_info(1) == false`;
    - `wants_info(2) == true`.
  - `a_page_error_only_marks_that_page`: a `Page(3)` error leaves `error == None`, and
    `needs(v, Page(3), ..) == false`.
  - `a_new_size_keeps_the_old_picture_until_it_arrives`: holding `Draw { long_side: 512 }`
    → `needs(.., Draw { long_side: 1024 }) == true`, and the 512 picture is still there.
  - `hidden_previews_drop_their_pictures_after_30_seconds_but_keep_their_info`: `seen(t0)`;
    `drop_if_hidden(t0 + 29 s) == false`; `drop_if_hidden(t0 + 31 s) == true`; info kept.
- [ ] **Step 2: Run `cargo test -p blaze preview::state`.** Expected: fails to compile.
- [ ] **Step 3: Implement** the state, the stub `ui::preview::show` (it wants `Inspect` while
  `wants_info`, and shows `Loading preview…` or the error via `note`), and the wiring.
  `code_view` sends `Content::Preview` to it.
- [ ] **Step 4: Run `cargo test -p blaze`, then capture the window** with a saved tab on a PNG; the tab shows
  `Loading preview…` and then no error. Take the screenshot with `PrintWindow` only, then
  delete it. Expected: tests pass, and the app runs with no helper errors in the log.
- [ ] **Step 5: Commit:** `Previews: tab state and wiring to the worker`.

### Task 12: Image and SVG view

**Files:**
- Create: `crates/blaze/src/ui/preview/zoom.rs`, `crates/blaze/src/ui/preview/bar.rs`,
  `crates/blaze/src/ui/preview/image.rs`
- Modify: `crates/blaze/src/ui/preview/mod.rs`; `crates/blaze/src/ui/files_panel.rs` (make
  `text_view` `pub(crate)` for SVG Source)

**Interfaces:**
- Produces, in `zoom.rs`. Zoom 1.0 means one image pixel per physical screen pixel, so "1:1"
  shows real pixels.
  ```rust
  pub const MIN_ZOOM: f32 = 0.05; pub const MAX_ZOOM: f32 = 8.0; pub const ZOOM_STEP: f32 = 1.25;
  pub fn fit_zoom(image_px: Vec2, area_pt: Vec2, pixels_per_point: f32) -> f32 // ≤ 1.0
  pub fn zoom_by(zoom: f32, steps: f32) -> f32          // × ZOOM_STEP^steps, clamped
  /// New scroll offset so the content point under the cursor stays under it.
  pub fn keep_point_under_cursor(offset: Vec2, cursor_in_view: Vec2, old: f32, new: f32) -> Vec2
  pub fn percent(zoom: f32) -> String                    // "63%"
  ```
- Produces, in `bar.rs`:
  ```rust
  pub const BAR_HEIGHT: f32 = 32.0;
  pub fn bar(ui: &mut Ui, left: &str, right: impl FnOnce(&mut Ui))
  /// Segmented switch, e.g. ["Picture", "Source"]. Returns true when changed.
  pub fn switch(ui: &mut Ui, options: &[&str], selected: &mut usize) -> bool
  /// "1920 × 1080 · PNG · 245.0 KB · 63%" (size via `format_size`).
  pub fn image_bar_text(width: u32, height: u32, format: &str, size: u64, zoom: f32) -> String
  ```
- Produces, in `image.rs`: `pub fn show(ui, path, file: &mut OpenFile, kind, size, wants, font)`.

**Behavior:**
- Opens at fit (`view.zoom == None`). Buttons on the bar: `Fit`, `1:1`, `−`, `+`.
  Ctrl+wheel zooms around the cursor.
- `ScrollArea::both` lets the user drag to pan when the image is bigger than the tab.
- A checkerboard of 8 pt squares (`BG_HOVER` / `BORDER`) is drawn under the image area only.
- Wants:
  - `Draw { long_side: size_step(drawn_long_side_px, original_long_side) }` for images;
  - `size_step(drawn_long_side_px, 4096)` for SVG;
  - asked only while `state.needs(..)`.
- Draw the best picture held, scaled to the current zoom.
- SVG: `Picture | Source` switch (`view.show_source`). Source shows `text_view` with the file's
  spans.
- Call `state.seen(now)` each frame the tab is drawn.

- [ ] **Step 1: Write the failing tests:**
  - `fit_never_enlarges_small_images`: `fit_zoom(vec2(100, 50), vec2(800, 600), 1.0) == 1.0`.
  - `fit_shrinks_big_images_to_the_area`: `fit_zoom(vec2(4000, 1000), vec2(800, 600), 2.0) == 0.4`.
  - `zooming_is_clamped`: `zoom_by(8.0, 1.0) == 8.0` and `zoom_by(0.05, -1.0) == 0.05`.
  - `zooming_keeps_the_point_under_the_cursor`:
    `keep_point_under_cursor(vec2(0, 0), vec2(100, 100), 1.0, 2.0) == vec2(100, 100)`.
  - `image_bar_reads_size_format_and_zoom`:
    `image_bar_text(1920, 1080, "PNG", 250_880, 0.63) == "1920 × 1080 · PNG · 245.0 KB · 63%"`.
  - `the_image_bar_is_painted`: run one egui frame with an `OpenFile` holding
    `Info::Image`. The painted text in `output.shapes` contains `Fit` and `1:1`. Use the same
    method as `code_lines_start_at_the_left_edge`, and clear `output.textures_delta`.
- [ ] **Step 2: Run `cargo test -p blaze ui::preview`.** Expected: fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test -p blaze`, then capture the app window.** Open a PNG and an
  SVG in a made-up temp project, take a `PrintWindow` capture, look at it, then delete it.
  Expected: the picture shows at fit, with the bar.
- [ ] **Step 5: Commit:** `Previews: image and SVG view with zoom`.

### Task 13: PDF view

**Files:**
- Create: `crates/blaze/src/ui/preview/pdf.rs`
- Modify: `crates/blaze/src/ui/preview/mod.rs`

**Interfaces:**
- Consumes: `bar`, `zoom_by`, `percent` (Task 12); `PreviewState` (Task 11).
- Produces. Zoom 1.0 means one PDF point per screen point; the default is fit width.
  ```rust
  pub const PAGE_GAP: f32 = 16.0;
  /// (top, height) of each page at `zoom`, with PAGE_GAP before each page.
  pub fn page_tops(pages_pt: &[[f32; 2]], zoom: f32) -> Vec<(f32, f32)>
  /// Pages touching [view_top, view_top + view_height], plus one each side.
  pub fn visible_pages(tops: &[(f32, f32)], view_top: f32, view_height: f32) -> Range<usize>
  /// The page at the middle of the view (0-based).
  pub fn current_page(tops: &[(f32, f32)], view_top: f32, view_height: f32) -> usize
  /// Physical px, rounded up to a multiple of 256, at most 4096.
  pub fn page_width_px(page_w_pt: f32, zoom: f32, pixels_per_point: f32) -> u32
  pub fn show(ui, path, file: &mut OpenFile, wants, font)
  ```

**Behavior:**
- Pages are white with a soft shadow on `BG_TERMINAL`. A page not drawn yet is a plain white
  box.
- Bar: `Page 3 of 12` on the left; `−`, `120%`, `+` and `Fit width` on the right.
  Ctrl+wheel zooms.
- Each frame:
  - want `Page { index, width: page_width_px(..) }` for each visible page that `needs` it;
  - drop `Page` pictures outside `visible_pages`.
- `Info::Pdf { pages: [] }` → `This PDF has no pages.`

- [ ] **Step 1: Write the failing tests:**
  - `pages_stack_with_gaps`: two 100×200 pages at zoom 1 → `[(16, 200), (232, 200)]`.
  - `visible_pages_include_one_more_each_side`:
    - 10 pages of 200 pt;
    - view top 1000, height 300 → `3..7`;
    - view top 0 → `0..3`;
    - at the end, the range stops at 10.
  - `the_current_page_is_the_one_in_the_middle`.
  - `page_widths_round_up_and_stop_at_4096`:
    - `page_width_px(612.0, 1.0, 1.5) == 1024`;
    - `page_width_px(5000.0, 1.0, 2.0) == 4096`.
  - `pdf_bar_says_which_page`: painted text `Page 1 of 2`.
- [ ] **Step 2: Run `cargo test -p blaze ui::preview::pdf`.** Expected: fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test -p blaze`, then capture the window with a made-up 3-page PDF
  (build one with the Task 6 fixture through a test, or any made-up PDF).** Expected: pages
  show, and the bar says `Page 1 of 3`.
- [ ] **Step 5: Commit:** `Previews: PDF view, drawing only the pages in view`.

### Task 14: CSV table view

**Files:**
- Create: `crates/blaze/src/ui/preview/table.rs`
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml`
  (`egui_extras = { version = "0.38", default-features = false }`),
  `crates/blaze/src/ui/files_panel.rs` (the `Content::Table` arm)

**Interfaces:**
- Consumes: `Table` (Task 2), `bar` and `switch` (Task 12), `ViewChoices` (Task 11).
- Produces:
  ```rust
  pub const SAMPLE_ROWS: usize = 200;
  pub const MIN_COLUMN: f32 = 60.0; pub const MAX_COLUMN: f32 = 320.0;
  /// From the first SAMPLE_ROWS rows (header included), clamped to MIN..MAX.
  pub fn column_widths(table: &Table, measure: impl Fn(&str) -> f32) -> Vec<f32>
  pub fn thousands(n: usize) -> String                  // 1204 → "1,204"
  /// "1,204 rows · 8 columns"; rows exclude the header; "1 row", "1 column".
  pub fn table_bar_text(table: &Table) -> String
  pub fn show(ui: &mut Ui, path: &Path, table: &Table, text: &TextFile,
              spans: Option<&Vec<Vec<Span>>>, view: &mut ViewChoices, font: &TermFont)
  ```

**Behavior:**
- Use `egui_extras::TableBuilder`, striped, inside a horizontal `ScrollArea`.
- A row-number column first. The header is row 0 and stays on top.
- Draw only the rows in view with `body.rows(row_h, rows - 1, ..)`.
- Cells are cut with `…`; hovering a cut cell shows its full text.
- The `Table | Text` switch uses `view.show_source`; Text is `text_view`.
- An empty file → `This file is empty.`

- [ ] **Step 1: Write the failing tests:**
  - `columns_are_as_wide_as_their_text_within_limits`: with `measure = |s| s.len() as f32 * 10.0`:
    - a 2-char column → 60;
    - a 10-char column → 100;
    - a 100-char column → 320.
  - `thousands_get_commas`: `0`, `999`, `1,204`, `1,000,000`.
  - `table_bar_counts_rows_without_the_header`: 3 rows by 2 columns →
    `"2 rows · 2 columns"`; 2 rows by 1 column → `"1 row · 1 column"`.
  - `a_header_only_table_has_zero_rows`: `"a,b,c\n"` → `"0 rows · 3 columns"`.
- [ ] **Step 2: Run `cargo test -p blaze ui::preview::table`.** Expected: fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test -p blaze`, then capture the window with a made-up CSV of
  5,000 rows.** Expected: the header stays while scrolling, and scrolling stays smooth.
- [ ] **Step 5: Commit:** `Previews: CSV and TSV as a table`.

### Task 15: Word and PowerPoint outline view

**Files:**
- Create: `crates/blaze/src/ui/preview/outline.rs`
- Modify: `crates/blaze/src/ui/preview/mod.rs`

**Interfaces:**
- Consumes: outline types (Task 3), `bar` (Task 12), `thousands` (Task 14), `PreviewState`
  (Task 11).
- Produces:
  ```rust
  pub const COLUMN: f32 = 720.0;
  /// "Word · 2,340 words · outline view" / "PowerPoint · 14 slides · outline view" ("1 slide", "1 word").
  pub fn outline_bar_text(outline: &Outline) -> String
  pub fn heading_size(level: u8) -> f32                 // 1 → 20, 2 → 17, 3 → 15, else 13 (bold)
  pub fn show(ui, path, file: &mut OpenFile, wants, font)
  ```

**Behavior:**
- A vertical scroll area holds a centered column at most `COLUMN` wide.
- Runs become one `LayoutJob` per paragraph (bold/italic from the theme fonts).
- Lists are indented 18 pt per level, with `•`.
- Tables are a bordered grid of wrapped text.
- Pictures:
  - want `Embedded { entry, long_side: size_step(drawn_px, 4096) }`;
  - until the picture arrives, show a placeholder box with the `size_pt` shape (16:9 if
    unknown);
  - a picture error shows `[picture]` in faint text.
- Slides: one card per slide (`BG_PANEL_ALT`, `BORDER`, radius `RADIUS`):
  - a small `Slide N` label;
  - the title (or nothing), then the body;
  - the notes under a faint `Notes` divider.

- [ ] **Step 1: Write the failing tests:**
  - `word_bar_counts_words`: 2,340 words → `"Word · 2,340 words · outline view"`; 1 →
    `"1 word"`.
  - `slides_bar_counts_slides`: 14 → `"PowerPoint · 14 slides · outline view"`; 1 →
    `"1 slide"`.
  - `heading_sizes_shrink_with_level`.
  - `slide_cards_are_painted`: one frame with two slides → painted text has `Slide 1`,
    `Slide 2` and the first title.
- [ ] **Step 2: Run `cargo test -p blaze ui::preview::outline`.** Expected: fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test -p blaze`, then capture the window with a made-up `.docx` and
  `.pptx`** (build them with the Task 7 test helper, or save from Office with made-up text).
  Expected: a readable outline and slide cards.
- [ ] **Step 5: Commit:** `Previews: Word and PowerPoint as a readable outline`.

### Task 16: Memory readout, README, measurements and final checks

**Files:**
- Modify: `crates/blaze/src/memory.rs`, `crates/blaze/src/app.rs`, `crates/blaze/Cargo.toml`
  (windows-sys: add `Win32_Foundation`), `README.md`

**Interfaces:**
- Consumes: `PreviewWorker::helper_pid` (Task 10).
- Produces:
  ```rust
  /// Same measure as own_memory, for another process.
  pub fn process_memory(pid: u32) -> Option<u64>
  impl MemoryMeter { pub fn spawn(ctx: egui::Context, helper_pid: Arc<AtomicU32>) -> Self } // adds the helper's memory when pid != 0
  ```
- Per OS:
  - Windows: `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, then `GetProcessMemoryInfo`,
    then `CloseHandle`.
  - Linux: `/proc/{pid}/status` with `parse_rss_anon`.
  - macOS: `proc_pid_rusage(pid, ..)`.

- [ ] **Step 1: Write the failing test** `another_process_has_a_reading`: start `ping -n 5
  127.0.0.1` (`sleep 5` elsewhere). `process_memory(child.id())` gives `Some(n)` with
  `n > 0`. Then kill and wait.
- [ ] **Step 2: Run it; it fails to compile. Implement; run it; it passes.**
- [ ] **Step 3: Update `README.md`:**
  - a "Previews" line in the features list;
  - a short note on the helper process, the size limits, and the Word/PowerPoint outline;
  - no account names or private paths.
- [ ] **Step 4: Full checks.**
  - `cargo test -p blaze` and `cargo test --workspace`: all pass.
  - `cargo clippy --all-targets -- -D warnings`, and the same with
    `--target x86_64-unknown-linux-gnu` and `--target aarch64-apple-darwin`: clean.
  - Grep the branch diff, case-insensitive, for the private-word list the session keeps
    outside the repo (the owner's name, company, other projects, local folder names):
    no hits. Never write that list into the repo.
- [ ] **Step 5: Measure, in a release build, against the Task 1 baseline.** Report:
  - the size of `blaze.exe`;
  - idle private memory with no preview open (should match the baseline);
  - memory with a large photo open at fit;
  - memory with a 20-page PDF;
  - memory with a 20 MB CSV;
  - memory 35 s after closing them (it should drop back);
  - the helper's memory while it runs, and that it exits about 30 s after the last
    preview work.
- [ ] **Step 6: Write the hand-check list for the owner.** Things that need a person
  clicking:
  - Ctrl+wheel zoom and drag-to-pan;
  - switching `Picture | Source` and `Table | Text`;
  - a real phone photo turned the right way;
  - a real PDF and a real `.docx` / `.pptx`;
  - editing a previewed file and seeing it refresh;
  - a broken file showing its note.
- [ ] **Step 7: Commit:** `Previews: memory readout includes the helper; README`.
