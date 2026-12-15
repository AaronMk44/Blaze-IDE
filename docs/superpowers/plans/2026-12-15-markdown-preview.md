# Markdown Preview (Batch C) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `.md` and `.markdown` files open rendered, in the same centred column as the Word preview, with a **Preview | Text** switch.

**Architecture:**
- The files worker parses Markdown with `pulldown-cmark` while it loads the file, into a small Markdown model kept in a new `Content::Markdown { doc, text }`. This is the same pattern CSV uses with `Content::Table`.
- A new drawer, `ui/preview/markdown.rs`, draws that model. It reuses the outline view's column, heading sizes and tables, through a `column` helper pulled out of `outline::show`.
  - Code blocks take their colours from the whole file's existing highlight: the Markdown grammar colours fenced code by its language.
- Project pictures go through the preview helper with a new `Job::Linked`. Web pictures are never fetched.
- Plan-level choice: Markdown gets its own model (`files/markdown.rs`) instead of new variants in the Word/PowerPoint `Outline`. That model crosses the helper process and has 45 constructor sites in the Office parser. Keeping it untouched means no risk to those previews. The look is shared through the drawing helpers.

**Tech Stack:** Rust 2024 (rust-version 1.95), egui/eframe 0.38, syntect via `two_face`. New dependency: `pulldown-cmark` 0.13 with `default-features = false`.

**Spec:** `docs/superpowers/specs/2026-12-15-markdown-preview-design.md`

## Global Constraints

- Opens rendered: `.md` and `.markdown`, extension not case-sensitive.
- Files over `HIGHLIGHT_LIMIT` (2 MB) open as plain text, as today.
- Copy:
  - Switch labels: `Preview` and `Text`.
  - Bar: `Markdown · N words`, using `thousands()` and `1 word` for one.
  - A picture that isn't shown reads `[image: <alt>]`, or `[image]` with no alt text.
  - An empty file reads `This file is empty.`
- Text mode is today's code tab, with line picking and the right-click menu (Add to Claude). The choice is kept per tab in `preview.view.show_source`, as CSV does.
- Never fetch anything from the web.
  - Web pictures show as `[image: alt]`, linked to their address.
  - Only `http:`, `https:` and `mailto:` links open, in the browser.
  - Other schemes are never followed. That includes `javascript:`, `file:`, `data:` and editor URLs.
- Raw HTML is shown as text and never run. HTML blocks that are only a comment (`<!-- … -->`) are hidden, as GitHub does.
- Front matter shows as a small code block. Mermaid and other diagram blocks show as code blocks.
- Pictures and file links resolve only inside the project folder. A path outside it is treated like a web picture or link that isn't followed.
- Look:
  - The outline view's column (`COLUMN` = 720, centred) and `heading_size`.
  - Theme colours only (`crate::theme`), in both themes.
  - Task boxes are drawn and can't be clicked.
- Commits:
  - Run the project's private-word check on the staged diff and commit only on 0 hits.
  - No Claude attribution.
  - Never read the owner's real Blaze config, `~/.ssh`, `~/.claude` or global git config.
- Checks before each commit: `cargo fmt`, `cargo test -p blaze`, and `cargo clippy --workspace --all-targets -- -D warnings` on the default target, `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin`.

## Review Focus

1. **Windows `\\?\` project folders.** Blaze stores folders with this prefix, and Windows doesn't treat `/` as a separator in such paths. A link like `docs/setup.md` must still open the file. Test: Task 2, `links_resolve_under_a_verbatim_windows_folder`.
2. **HTML-heavy READMEs** (`<p align="center"><img src="logo.png"></p>`, `<!-- notes -->`, `<br>`). They must show as text, hide comments, never fetch or run anything, and never panic. Test: Task 1, `html_is_text_and_comments_are_hidden`.
3. **Odd link text:** `my%20notes.md`, `guide.md#install`, `src/main.rs#L12`, `page.md?raw=1`, `javascript:alert(1)`. Each should go where a browser would, or nowhere. Test: Task 2, `odd_links_resolve_like_a_browser`.
4. **A file Claude keeps rewriting.** Each save is a new version. The preview must refresh and keep its scroll place, not jump to the top. Test: Task 3, `a_new_version_keeps_the_scroll_place`.
5. **A huge changelog or log saved as `.md`.** Blaze must stay responsive. Over 2 MB it opens as text. Test: Task 1, `a_huge_markdown_file_opens_as_text`.

---

### Task 1: Parse Markdown when the file loads

**Files:**
- Create: `crates/blaze/src/files/markdown.rs`
- Modify: `crates/blaze/src/files/mod.rs` (add `pub mod markdown;`)
- Modify: `crates/blaze/src/files/load.rs` (`Content`, `Content::text`, `load_text`)
- Modify: `crates/blaze/src/ui/files_panel.rs` (`code_view` arm, temporary)
- Modify: `Cargo.toml`, `crates/blaze/Cargo.toml` (dependency)

**Interfaces:**
- Produces, in `crates/blaze/src/files/markdown.rs` (all `#[derive(Clone, Debug, PartialEq)]`; `Content` needs `Debug` and `PartialEq`):
  ```rust
  pub fn is_markdown(path: &Path) -> bool;               // md / markdown, any case
  pub fn parse(file: &TextFile) -> Doc;                  // parses file.text
  pub struct Doc { pub blocks: Vec<Block>, pub words: usize }
  impl Doc { pub fn heading(&self, anchor: &str) -> Option<usize> } // index into blocks
  pub struct Block { pub kind: Kind, pub indent: u8, pub quote: u8 } // list depth, quote depth
  pub enum Kind {
      Heading { level: u8, text: Vec<Inline>, anchor: String },
      Paragraph { text: Vec<Inline>, marker: Option<Marker> },
      Code { lang: String, lines: Vec<CodeLine> },
      Table { rows: Vec<Vec<String>> },                  // header row first
      Rule,
      Image { src: String, alt: String },
  }
  pub enum Marker { Bullet, Number(u64), Task(bool) }
  pub struct Inline { pub text: String, pub bold: bool, pub italic: bool,
                      pub strike: bool, pub code: bool, pub link: Option<String> }
  pub struct CodeLine { pub line: usize, pub col: usize } // line index and byte column in the TextFile
  ```
- Produces, in `load.rs`: `Content::Markdown { doc: Doc, text: TextFile }`. `Content::text()` returns `Some(text)` for it, so the highlighter colours it.

- [ ] **Step 1: Write the failing tests** in `files/markdown.rs`. Build input with a small `tf(s)` helper that calls `load::text_file` (make it `pub(crate)` if it isn't).
  - `headings_paragraphs_and_inline_styles`
    - Input: `"# Title\n\nSome **bold**, *it*, ~~old~~, `code` and [a link](https://example.com).\n"`.
    - Block 0 is `Heading { level: 1, anchor: "title", .. }`.
    - Block 1 is a `Paragraph` whose inlines include `bold`, `it`, `old`, `code` and `a link`, each with the matching flag set; the link's `link` is `Some("https://example.com")`.
    - No inline text contains `**`, `~~` or `` ` ``.
  - `lists_record_depth_and_markers`
    - Input: `"- a\n  - b\n1. c\n- [x] d\n- [ ] e\n"`.
    - Markers and indents: a → `Bullet`, indent 1. b → `Bullet`, indent 2. c → `Number(1)`, indent 1. d → `Task(true)`. e → `Task(false)`.
    - A tight list item's text is still a `Paragraph`.
  - `quotes_record_depth`: `"> a\n>> b\n"` gives quote 1 for a and quote 2 for b.
  - `code_blocks_point_at_their_source_lines`
    - Input: `"x\n\n```rust title=\"m\"\nfn main() {}\n```\n"`.
    - Result: `Code { lang: "rust", lines: [CodeLine { line: 3, col: 0 }] }`.
    - An indented (4-space) block gives `lang: ""` and `col: 4`.
    - A fenced block inside a list item (`"- a\n\n  ```\n  b\n  ```\n"`) gives `col: 2` and indent 1.
  - `front_matter_and_mermaid_are_code`
    - `"---\ntitle: x\n---\n# H\n"` → block 0 is `Code { lang: "yaml", .. }`, block 1 is the heading.
    - ```` ```mermaid ```` → `Code { lang: "mermaid", .. }`.
  - `html_is_text_and_comments_are_hidden` (Review Focus 2)
    - `"<!-- note -->\n\n<p align=\"center\"><img src=\"logo.png\"></p>\n\nA<br>b\n"`.
    - There is no block for the comment.
    - The `<p>` block is `Code { lang: "html", .. }`, with its line pointing at line 2.
    - The last paragraph's text, joined, is `"A<br>b"`.
  - `a_picture_alone_is_a_block_and_inline_ones_are_text`
    - `"![chart](img/c.png)\n"` → `Image { src: "img/c.png", alt: "chart" }`.
    - `"See ![x](a.png) here\n"` → a paragraph containing an inline with text `"[image: x]"` and link `Some("a.png")`.
    - `"[![build](https://b/x.svg)](https://ci)\n"` → inline `"[image: build]"` linked to `Some("https://ci")`.
    - `"![](a.png) b"` → inline `"[image]"`.
  - `tables_keep_the_header_first`: `"| A | B |\n|---|---|\n| 1 | **2** |\n"` → `Table { rows: [["A","B"],["1","2"]] }`.
  - `rules`: `"a\n\n---\n\nb\n"` → the middle block is `Rule`.
  - `anchors_follow_github`
    - Headings `"Setup & Run"`, `"Über uns"`, `"Setup & Run"` give anchors `setup--run`, `über-uns`, `setup--run-1`.
    - `doc.heading("Über-Uns")` → `Some(1)`. `doc.heading("nope")` → `None`.
  - `words_skip_code`: `"# Two words\n\nthree more words\n\n```\nnot counted\n```\n"` → `words == 5`.
  - `is_markdown_by_extension`: `a.md`, `B.MD` and `c.markdown` → true; `d.mdx` and `e.txt` → false.

  And in `load.rs` tests:
  - `markdown_loads_with_its_text`: writing `# Hi` to `x.md` loads as `Content::Markdown`, and `Content::text()` is `Some`.
  - `a_huge_markdown_file_opens_as_text` (Review Focus 5): with `Limits { highlight: 10, show: SHOW_LIMIT, preview: PREVIEW_LIMIT }` and 20 bytes in `x.md`, the result is `Content::Text`.

- [ ] **Step 2: Run the tests and make sure they fail**
  Run: `cargo test -p blaze -- files::markdown:: files::load::`
  Expected: compile errors (`markdown` module and `Content::Markdown` don't exist).

- [ ] **Step 3: Add the dependency and implement `parse`, `is_markdown` and `Doc::heading`**
  - Dependency: `pulldown-cmark = { version = "0.13", default-features = false }` in the workspace, used by `crates/blaze`.
  - Parser options: `ENABLE_TABLES`, `ENABLE_STRIKETHROUGH`, `ENABLE_TASKLISTS`, `ENABLE_YAML_STYLE_METADATA_BLOCKS`. Walk `into_offset_iter()`.
  - Lists and quotes are flattened into blocks carrying `indent` and `quote`. Only an item's first paragraph gets its marker.
  - Soft breaks become a space; hard breaks become `\n`.
  - Code lines: map each `Text` event's byte offset inside a code block to (line, column) by binary search on `file.lines`. Split an event that spans several lines.
  - Anchors (GitHub rule):
    - Lowercase. Keep letters, digits, `-` and `_`. Spaces become `-`. Drop everything else.
    - A repeat gets `-1`, `-2` and so on.
    - `heading()` compares after lowercasing.
  - Words: `split_whitespace` over heading, paragraph and table text. Code isn't counted.

- [ ] **Step 4: Wire `Content::Markdown` into `load.rs`**
  - In `load_text`, when `is_markdown(path)` and `bytes.len() <= limits.highlight`, return `Content::Markdown { doc: markdown::parse(&file), text: file }`.
  - Add `Content::Markdown { text, .. } => Some(text)` to `Content::text()`.
  - Fix every non-exhaustive `match` the compiler reports.
  - In `files_panel::code_view`, show `Content::Markdown` through the same `text_view` call as `Content::Text`, including picking and `goto_line`. Task 3 replaces this.

- [ ] **Step 5: Run the tests and make sure they pass**
  Run: `cargo test -p blaze -- files::markdown:: files::load::`
  Expected: all pass.

- [ ] **Step 6: Commit**: `git commit -m "Markdown preview batch: parse Markdown files when they load"`

### Task 2: Where links and pictures point, and drawing project pictures

**Files:**
- Modify: `crates/blaze/src/files/markdown.rs` (add `Target`, `target`)
- Modify: `crates/blaze/src/preview/protocol.rs` (`Job::Linked`)
- Modify: `crates/blaze/src/preview/state.rs` (`Shot::Linked`, `shot_of`)
- Modify: `crates/blaze/src/preview/helper/mod.rs` (`answer`, `check_size`)

**Interfaces:**
- Consumes: nothing from Task 1 beyond the module.
- Produces:
  ```rust
  // files/markdown.rs
  #[derive(Clone, Debug, PartialEq)]
  pub enum Target { Web(String), File { path: PathBuf, line: Option<u32> }, Heading(String), Nowhere }
  pub fn target(md: &Path, root: &Path, href: &str) -> Target;
  // preview/protocol.rs
  Job::Linked { file: PathBuf, long_side: u32 }   // Want.path stays the Markdown file;
                                                  // Want.kind is the picture's kind (Image or Svg)
  // preview/state.rs
  Shot::Linked(PathBuf)
  ```

- [ ] **Step 1: Write the failing tests**
  Tests in `files/markdown.rs`. Use `md = root/docs/guide.md`, with `root` a plain absolute folder.
  - `web_and_heading_targets`:
    - `https://x.io/a` → `Web("https://x.io/a")`.
    - `mailto:a@example.com` → `Web(..)`.
    - `#Setup` → `Heading("setup")` (lowercased).
    - `javascript:alert(1)`, `file:///etc/passwd`, `data:image/png;base64,AA` and `vscode://x` → `Nowhere`.
  - `file_targets_resolve_inside_the_project`:
    - `setup.md` → `File { path: root/docs/setup.md, line: None }`.
    - `../README.md` → `root/README.md`.
    - `/src/main.rs` → `root/src/main.rs` (a leading `/` means the project folder).
    - `../../outside.md` → `Nowhere`.
  - `odd_links_resolve_like_a_browser` (Review Focus 3):
    - `my%20notes.md` → `root/docs/my notes.md`.
    - `guide.md#install` → `File { path: …/guide.md, line: None }`.
    - `../src/main.rs#L12` → `line: Some(12)`.
    - `page.md?raw=1` → `…/page.md`.
    - `./a/./b/../c.md` → `root/docs/a/c.md`.
  - `links_resolve_under_a_verbatim_windows_folder` (Review Focus 1, `#[cfg(windows)]`): with root `\\?\C:\proj` and md `\\?\C:\proj\README.md`, the link `docs/a b.md` → `File { path: PathBuf::from(r"\\?\C:\proj\docs\a b.md"), .. }`.

  In `preview/state.rs`: `shot_of(&Job::Linked { file: "a.png".into(), long_side: 512 }) == Some(Shot::Linked("a.png".into()))`.

  In `preview/helper/mod.rs` (follow the existing `png()` and `request()` helpers):
  - `a_linked_picture_is_drawn_from_its_own_file`
    - Setup: `request.path` is `notes.md` (a small text file), `kind: Image`, `job: Linked { file: <8×4 png>, long_side: 512 }`.
    - Expected: an `Answer::Pixels` of 8×4.
  - `a_linked_picture_too_large_is_refused`: a `Linked` file bigger than `PREVIEW_LIMIT` is refused. Use a sparse file or a temporary limit, as the existing size test does.

- [ ] **Step 2: Run the tests and make sure they fail**
  Run: `cargo test -p blaze -- files::markdown:: preview::`
  Expected: compile errors (`Target`, `Job::Linked`, `Shot::Linked` missing).

- [ ] **Step 3: Implement `target`**
  1. Split off `#fragment`, then `?query`.
  2. Percent-decode (UTF-8, `%XX` only).
  3. Classify:
     - Empty path with a fragment → `Heading(fragment lowercased)`.
     - `http:`, `https:` or `mailto:` → `Web`, the original href unchanged.
     - Any other `scheme:` (letters followed by `:`; a Windows drive letter isn't a scheme in a Markdown link) → `Nowhere`.
  4. Build the path:
     - Start from the Markdown file's folder, or from `root` when the path begins with `/`.
     - Push each `/`-separated segment. Skip `.`. Pop on `..`.
     - Never push the raw string, and never `canonicalize`.
     - The result must `starts_with(root)`, or it's `Nowhere`.
  5. A fragment `L<digits>` becomes `line`.

- [ ] **Step 4: Add `Job::Linked`, `Shot::Linked` and the helper arms**
  - `answer`: `(Job::Linked { file, long_side }, Image)` → `raster::draw(&read(file)?, …)`; `(…, Svg)` → `svg::draw(&read(file)?, …)`. Both use `(*long_side).min(most)`.
  - `check_size` checks `file` for `Linked` jobs and `request.path` otherwise.
  - Fix any non-exhaustive matches on `Job` or `Shot`.

- [ ] **Step 5: Run the tests and make sure they pass**
  Run: `cargo test -p blaze -- files::markdown:: preview::`
  Expected: all pass.

- [ ] **Step 6: Commit**: `git commit -m "Markdown preview batch: where links point, and pictures from project files"`

### Task 3: Draw the preview, with the Preview | Text switch

**Files:**
- Create: `crates/blaze/src/ui/preview/markdown.rs`
- Modify: `crates/blaze/src/ui/preview/mod.rs` (`pub mod markdown;`)
- Modify: `crates/blaze/src/ui/preview/outline.rs` (pull out `column`; make `table`, `Heights` and `TOP_GAP` reusable)
- Modify: `crates/blaze/src/ui/files_panel.rs` (route `Content::Markdown`; make `line_job`, `CodeFonts` and its constructor `pub(crate)`)
- Modify: `crates/blaze/src/testutil.rs` (move `ready_ctx` and `tab_input` here from the outline tests)

**Interfaces:**
- Consumes: Task 1's `Doc`, `Block`, `Kind`, `Marker`, `Inline`, `CodeLine` and `Content::Markdown`.
- Produces:
  ```rust
  // ui/preview/outline.rs
  /// Draws items 0..count in a centred column at most COLUMN wide, inside a vertical
  /// ScrollArea with id `id`. Heights are measured unseen once per (cache.version, width);
  /// only items within one view height of the view are drawn. `draw(ui, i, measuring)`.
  /// `scroll_to`: put item i at the top this frame.
  pub(super) fn column(ui: &mut Ui, id: Id, cache: &mut Heights, count: usize,
                       scroll_to: Option<usize>, draw: &mut dyn FnMut(&mut Ui, usize, bool));
  // ui/preview/markdown.rs
  pub fn show(ui: &mut Ui, path: &Path, file: &mut OpenFile, font: &TermFont,
              menu: &MenuContext, wants: &mut Vec<Want>, actions: &mut Vec<Action>);
  ```

- [ ] **Step 1: Pull `column` out of `outline::show`, with outline's tests as the guard**
  - Move the scroll, measure, near-view and height-update loop into `column`. `outline::show` then calls it.
  - Move `ready_ctx` and `tab_input` into `testutil` (`pub fn`).
  Run: `cargo test -p blaze -- ui::preview::outline::`
  Expected: all existing outline tests pass, unchanged.

- [ ] **Step 2: Write the failing tests** in `ui/preview/markdown.rs`. Drive one frame in an 800×900 tab, like outline's `draw_frame`. Build the `OpenFile` from `Content::Markdown { doc: parse(&tf(src)), text: tf(src) }`.
  - `markdown_shows_text_not_its_marks`
    - Input: `"# Title\n\nSome **bold** text\n"`.
    - The painted texts include `Title`, and a text containing `bold`.
    - No painted text contains `**` or `# `.
  - `the_bar_counts_words_and_offers_text`: the texts include `Markdown · 4 words`, `Preview` and `Text`.
  - `text_mode_shows_the_source`: with `file.preview.view.show_source = true`, a painted text contains `**bold**`.
  - `a_line_jump_opens_the_text`: with `file.goto_line = Some(3)`, after one frame `show_source` is true and `goto_line` was taken.
  - `an_empty_file_says_so`: `""` paints `This file is empty.`
  - `code_blocks_take_the_code_colours`
    - Input: ```` "```rust\nfn main() {}\n```\n" ````.
    - Give `file.spans` a `Keyword` span over `fn` on line 1. `has_text_color(&shapes, t.code_keyword)` is true for both themes.
    - Without spans it is false, and the code is still painted.
  - `the_highlighter_colours_fenced_code_by_its_language` (in `files/highlight.rs` tests)
    - Highlighting `x.md` with ```` "```rust\nfn main() {}\n```\n" ```` gives line 1 a `Token::Keyword` span.
    - If the grammar doesn't do this, rule that code blocks are drawn plain, and delete this test and the spans half of the one above.
  - `task_boxes_show_their_state`: `"- [x] done\n"` gives `has_fill(&s, t.accent)`; `"- [ ] todo\n"` doesn't.
  - `quotes_draw_a_bar`: `"> said\n"` gives `has_fill(&s, t.border_input)`; plain text doesn't.
  - `a_new_version_keeps_the_scroll_place` (Review Focus 4)
    - Draw a 200-paragraph doc (`"line N"` each) after calling the module's `scroll_to(ctx, path, 120)` (what a `#heading` click calls).
    - Then replace the content with the same text at `version: 2` and draw again.
    - `line 120` is still painted, and `line 0` isn't.

- [ ] **Step 3: Run the tests and make sure they fail**
  Run: `cargo test -p blaze -- ui::preview::markdown:: files::highlight::`
  Expected: compile errors (module missing).

- [ ] **Step 4: Implement `markdown::show`**
  - **Bar and switch:**
    - `bar(ui, "Markdown · N words", |ui| switch(ui, &["Preview", "Text"], &mut tab))`, kept in `preview.view.show_source`.
    - A pending `goto_line` sets `show_source = true`.
  - **Text mode:** `text_view` with jump, mark and `Some(Picking { .. })`, exactly as `code_view` does for `Content::Text`. Factor that call out so both use it.
  - **Preview mode:**
    - `column(...)` over `doc.blocks`. The heights cache is keyed by `file.version`.
    - The pending scroll target lives in `ui.data` under `Id::new(("md-scroll", path))` and is set by `pub(super) fn scroll_to(ctx: &Context, path: &Path, item: usize)`.
  - **Blocks:**
    - Indent: `indent.min(6) × LIST_INDENT`.
    - Quotes: each level gets a 3 px `t.border_input` bar at the left, 12 px apart, and the text is `t.text_muted`.
    - Heading: `heading_size(level)`, semibold, same spacing as outline.
    - Paragraph: one `LayoutJob`.
      - Inline `code` uses the mono font with background `t.bg_hover`.
      - `strike` uses a strikethrough stroke in the text colour.
      - Links are `t.accent` with an underline.
      - Markers sit in the indent gutter: `•` for bullets, `N.` for numbers.
      - Task boxes are a 12 px rounded box with a `t.text_muted` stroke. When checked, the box is filled `t.accent` with `widgets::check_mark` on top.
    - Code:
      - A `Frame` with `t.bg_panel_alt` fill, `t.border` stroke and `RADIUS`, inside a horizontal `ScrollArea`.
      - Each line is `line_job(&text.line(l)[col.min(len)..], shifted spans)`. To shift spans, drop those ending at or before `col` and subtract `col` from the rest.
      - A non-empty `lang` is shown top-right in `SMALL_SIZE`, `t.text_faint`.
    - Table: `outline::table(ui, rows)`.
    - Rule: an hline in `t.border` with 10 px around it.
    - Image: in this task, `[image: alt]` text only. Task 4 adds pictures.
  - **Wiring:** route `Content::Markdown` in `code_view` to `markdown::show`, replacing Task 1's temporary arm.

- [ ] **Step 5: Run the tests and make sure they pass**
  Run: `cargo test -p blaze -- ui::preview:: files::`
  Expected: all pass.

- [ ] **Step 6: Commit**: `git commit -m "Markdown preview batch: Markdown files open rendered, with a Preview | Text switch"`

### Task 4: Pictures and links

**Files:**
- Modify: `crates/blaze/src/ui/preview/markdown.rs`
- Modify: `README.md` (the Previews bullet)

**Interfaces:**
- Consumes:
  - Task 2: `Target`, `target(md, root, href)`, `Job::Linked { file, long_side }` and `Shot::Linked(PathBuf)`.
  - Task 3: `scroll_to` and `show`.
  - Existing: `Action::OpenFile(PathBuf)`, `Action::OpenFileAt(PathBuf, Option<u32>)`, `Action::OpenWeb(String)`, `Action::RevealItem(PathBuf)` and `preview_kind`.
- Produces, in `ui/preview/markdown.rs`:
  ```rust
  pub(super) enum Follow { Act(Action), Scroll(usize), Nothing }
  pub(super) fn follow(doc: &Doc, target: Target) -> Follow;
  ```

- [ ] **Step 1: Write the failing tests**
  - `follow_goes_where_the_link_points` (files in a `TempDir`):
    - `Web(u)` → `Act(OpenWeb(u))`.
    - An existing file → `Act(OpenFileAt(p, None))`, or `Some(12)` with a line.
    - An existing folder → `Act(RevealItem(p))`.
    - A missing file → `Nothing`.
    - A known heading → `Scroll(i)`; an unknown one → `Nothing`.
    - `Nowhere` → `Nothing`.
    - Match with `matches!`, since `Action` has no `PartialEq`.
  - `a_project_picture_is_asked_from_the_helper`
    - Setup: `root` is a `TempDir` holding `img/c.png`; the Markdown file `root/notes.md` contains `"![chart](img/c.png)\n"`.
    - After one frame, `wants` holds one `Want` with `path == root/notes.md`, `kind == PreviewKind::Image` and `job == Job::Linked { file: root/img/c.png, .. }`.
  - `a_web_picture_is_never_asked_for`: `"![logo](https://example.com/x.png)\n"` leaves `wants` empty and paints `[image: logo]`.
  - `a_picture_outside_the_project_is_not_asked_for`: `"![x](../../x.png)\n"` leaves `wants` empty and paints `[image: x]`.
  - `a_missing_or_non_picture_file_shows_its_text`: `"![d](doc.pdf)\n"` leaves `wants` empty and paints `[image: d]`.
  - `clicking_a_web_link_opens_the_browser`
    - Input: `"[site](https://example.com)\n"`.
    - Frame 1 finds the galley rect of the text `site`.
    - Frame 2 sends `PointerMoved` and a primary button press at its centre; frame 3 sends the release.
    - `actions` then holds `OpenWeb("https://example.com")`.

- [ ] **Step 2: Run the tests and make sure they fail**
  Run: `cargo test -p blaze -- ui::preview::markdown::`
  Expected: the new tests fail (compile errors for `follow`, or empty `wants` and `actions`).

- [ ] **Step 3: Implement pictures**
  - `Kind::Image` resolves with `target(path, menu.root, src)`.
  - Only a `File` whose `preview_kind` is `Image` or `Svg` gets a picture. Draw it the way outline's `picture` does: a placeholder box until it arrives, `[image: alt]` text if its `Shot::Linked` failed, and nothing asked while measuring or far from the view.
  - Its shown size is the decoded size ÷ `pixels_per_point`, at most the column width. The helper never enlarges, so small icons stay small. The placeholder is `min(width, 480)` wide at 9:16.
  - Ask once per picture at the biggest size shown, as outline does, with `Job::Linked`. Keep only pictures near the view in `file.preview.pictures`.
  - Everything else shows `[image: alt]` as a link to `src`.

- [ ] **Step 4: Implement link clicks**
  - Paragraph labels get `Sense::click()`.
  - On hover over a linked section (find it with `galley.cursor_from_pos`), show the pointing-hand cursor and hover text: the URL, `Open <relative path>`, `Not found: <relative path>`, or `Not opened (only web and project links)`.
  - On click: `follow(doc, target(path, menu.root, href))`. `Act(a)` pushes `a`. `Scroll(i)` calls `scroll_to`.

- [ ] **Step 5: Run the tests and make sure they pass**
  Run: `cargo test -p blaze`
  Expected: all pass.

- [ ] **Step 6: Update the README Previews bullet.** Add: "Markdown files show rendered (headings, lists, tables, code, pictures from the project), with a Preview | Text switch; web pictures aren't downloaded."

- [ ] **Step 7: Run fmt, the 3-target clippy, then commit**: `git commit -m "Markdown preview batch: pictures from the project, and links that go somewhere"`

## Owner hand checks (after merge)

- Open a few real READMEs and plans: the look, and both themes.
- Click a link to a file, a heading and a web page.
- Keep a Markdown file open while Claude edits it: does it keep its place?
