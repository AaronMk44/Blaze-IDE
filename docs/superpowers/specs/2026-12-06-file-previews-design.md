# File previews: images, PDF and CSV

Date: 2026-12-06. Status: waiting for the owner's approval.

## Why

Claude often writes or changes screenshots, icons, SVGs, PDFs and CSV data. Today the
files panel shows these as "Binary file — 245 KB", or as raw text (SVG, CSV). To see what
changed, you have to leave Blaze. The owner asked for previews of images, PDFs and CSVs in
the code tabs.

The spec (`docs/BLAZE_SPEC.md` §4.3 item 4) already lists image previews as "optional, low
priority". This design does them, and adds PDF and CSV.

## Goals

1. Open an image, PDF or CSV/TSV from the tree or quick-open, and its tab shows a preview
   instead of "Binary file" or raw text.
2. Previews refresh on their own when the file changes on disk, like code tabs do today.
   Scroll and zoom stay where they were. The old picture stays until the new one is ready,
   so there's no flicker.
3. Blaze stays light. With no preview tab open, memory use is the same as today. A preview
   costs memory close to what is on screen, and that memory is freed when its tab closes.
4. The window never freezes. All reading, decoding and drawing of files runs off the UI
   thread.
5. A broken or hostile file can't take Blaze down. This matters more than usual: Blaze
   sits in a job object (M5) that ends every program it started when it dies. So a crash
   would end every running Claude session.

## Non-goals

- Editing anything.
- Playing animated GIFs or animated WebP (the first frame is shown).
- PDF text selection, search, links, forms, outlines and password-protected PDFs.
- Sorting, filtering or editing CSV tables.
- Excel, Word, video and audio files.
- Image details beyond size, format and file size (no EXIF panel).

## Anti-goals (would make it a failure even if it works)

- A big or broken file freezes or crashes Blaze.
- Memory stays high after the preview tab is closed.
- Blaze writes anything to disk for previews (no thumbnail cache).
- A slow PDF page holds up the file tree or other tabs.

## Constraints

- Rust 1.100 toolchain. The workspace minimum is 1.95; hayro needs 1.92. Fine.
- egui 0.38 with the glow (OpenGL) renderer. Pictures go to the GPU as textures.
- New crates must be permissively licensed, since the repo is public:

  | Crate | Version | License | Used for |
  | --- | --- | --- | --- |
  | `image` | 0.25 | MIT OR Apache-2.0 | PNG, JPEG, GIF, WebP, BMP, ICO |
  | `resvg` | 0.50 | Apache-2.0 OR MIT | SVG |
  | `hayro` | 0.9 | Apache-2.0 OR MIT | PDF |
  | `csv` | 1.4 | Unlicense OR MIT | CSV/TSV |

- hayro already depends on `image` (PNG only), so we share one copy.
- Test files in the repo must be made up. No private data (the repo is public).

## Approaches considered

| | How it works | Trade-off | Verdict |
| --- | --- | --- | --- |
| **A** | New preview kinds plug into the existing file loading. A background thread decodes and draws. Only what's on screen is kept. | Most code, but memory stays small and the UI never stalls. | **Chosen** (my call; the owner left the "how" to me) |
| B | egui's built-in image loaders (`egui_extras`) | One line per image, but it decodes on the UI thread at full size: a 6000×4000 photo is about 96 MB. Nothing for PDF or CSV. | Rejected |
| C | The OS draws PDFs (Windows.Data.Pdf, macOS PDFKit, nothing on Linux) | Three code paths, one OS left out. | Rejected; the owner picked hayro |

Within A, where the decoding runs:

| | How it works | Trade-off | Verdict |
| --- | --- | --- | --- |
| **Helper process** | Blaze starts a copy of itself that decodes images, SVGs and PDFs, and sends the pixels back. | A bad or stuck file only ends the helper. More work: passing data between processes, a time limit, restarts. | **Chosen (owner)** |
| Same process, with guards | A preview thread with size limits, a big stack, memory limits and `catch_unwind`. | Less work, but a stack overflow, running out of memory or a page that never finishes can't be caught. One bad file could end every Claude session. | Rejected |

## Decisions

Marked **(owner)** when the owner decided, **(mine)** when it's my call and they can
change it.

### Which files get a preview

- **(mine)** Picked by file extension, not case-sensitive:
  - images: `png`, `jpg`, `jpeg`, `gif`, `webp`, `bmp`, `ico`, `svg`;
  - PDF: `pdf`;
  - tables: `csv` (comma, or `;` if the first line has more `;` than `,`), `tsv` (tab).
- **(mine)** A file that fails to decode shows a clear note, e.g. "Couldn't show this
  image: <reason>". SVG and CSV fall back to the normal text view with that note on top.
- **(mine)** Size limits:
  - images and PDFs: up to 100 MB on disk;
  - images also: up to 50 megapixels (above that, decoding a photo needs too much memory
    for a moment);
  - CSV/TSV: the same 20 MB limit as text files today.
  - Past a limit, the tab shows the existing "Too large to show — 120 MB" note.

### Images

- **(mine)** A small bar on top of the tab: `1920 × 1080 · PNG · 245 KB · 63%` on the
  left, and `Fit`, `1:1`, `−`, `+` on the right.
- **(mine)** Opens at "Fit" (whole image in the tab, never scaled up past 100%).
  Ctrl+mouse wheel zooms around the cursor. When the image is bigger than the tab, scroll
  bars and drag-to-pan move it.
- **(mine)** Transparent images sit on a grey checkerboard, so transparent areas are
  visible.
- **(mine)** GIF and WebP: first frame only.
- **(mine)** JPEG photos are turned the right way using their EXIF orientation.
- **(mine)** SVG: drawn as a picture by default, with a `Picture | Source` switch in the
  bar. Source is today's text view, with colors.

### Keeping image memory small

- **(mine, from "downscale big images to the panel size")** The tab asks for the image at
  the size it is drawn on screen (in real screen pixels), rounded up to a step:
  512, 1024, 2048 or 4096 pixels on the long side, and never bigger than the original.
- When zoom or the tab size needs a different step, the background thread decodes again at
  the new step. The old texture stays on screen until the new one arrives.
- Zooming back out drops to a smaller step, so memory goes back down.
- 4096 is the most ever kept. At 1:1 on a larger image, the picture is scaled up slightly.
- SVGs are drawn at the asked size, so they stay sharp up to the same 4096-pixel cap.
  Past that they look slightly soft, like other images. **(mine)**
- The decoded pixels go straight to the GPU. Blaze doesn't keep its own copy.
- Expected memory per image tab: about 2–10 MB at Fit, at most 64 MB at 1:1 of a very
  large image.

### PDF **(owner: hayro, pure Rust)**

- **(mine)** Pages are stacked top to bottom on a dark background, with a gap, each page
  white with a soft shadow. Default zoom is "fit width".
- **(mine)** Bar on top: `Page 3 of 12` on the left, `−`, `120%`, `+` and `Fit width` on
  the right. Ctrl+mouse wheel zooms.
- **(mine)** The page sizes are read when the file opens, so the scroll bar is right
  before any page is drawn. A page not drawn yet shows as a plain white box.
- **(mine)** Only the pages on screen, plus one above and one below, are drawn and kept.
  Pages further away are dropped.
- **(mine)** Pages are drawn at the size they are shown (real screen pixels), capped at
  4096 × 8192 pixels per page.
- **(mine)** hayro's `embed-fonts` option is on (+240 KB). Without it, PDFs that use the
  14 standard fonts without including them (Helvetica, Times, Courier and so on) would
  show no text.
- **(mine)** Password-protected PDFs show "This PDF is password-protected. Blaze can't
  show it." (hayro can't read them).

### CSV / TSV

- **(mine)** Shown as a table by default, with a `Table | Text` switch in the bar. Text is
  today's view.
- **(mine)** The first row is the header. It stays on top while you scroll down.
- **(mine)** A row-number column on the left. Rows with fewer cells than the header show
  empty cells; rows with more add columns.
- **(mine)** Column widths come from the first 200 rows, between 60 and 320 px. Longer
  cells are cut with "…"; hovering shows the full text.
- **(mine)** Only the rows on screen are drawn, so a 20 MB file scrolls smoothly.
- **(mine)** Bar: `1,204 rows · 8 columns`.
- **(mine)** Cells are stored packed together (one big string plus offsets), not as one
  `String` per cell. A 20 MB file would otherwise take several times that in memory.

### The preview helper **(owner: separate helper process)**

- **(mine)** The helper is the same `blaze` program started with a hidden argument
  (`blaze --preview-helper`). No second file to ship.
- **(mine)** All image, SVG and PDF code runs only in the helper, including reading image
  sizes and PDF page sizes. The Blaze window process never runs `image`, `resvg` or
  `hayro` code.
- **(mine)** CSV parsing stays in Blaze, on the files thread. The `csv` crate is a simple
  reader with no deep nesting, so it's not worth the trip.
- **(mine)** Blaze and the helper talk over the helper's stdin and stdout, one request at a
  time. Requests: "what is this file" (image size and format, or PDF page sizes), "draw
  it at this size" / "draw page N at this width", and "forget this file". Replies: the
  info, the pixels (RGBA), or an error message.
- **(mine)** The helper starts when the first preview needs it. It quits after 30 seconds
  with nothing to do. Since it's Blaze's child, the job object ends it if Blaze dies.
- **(mine)** Time limit: if one request takes more than 10 seconds, Blaze ends the helper.
  That tab shows "This file took too long to draw." The next request starts a new helper.
- **(mine)** If the helper crashes, the tab that was waiting shows "Couldn't show this
  file (the previewer stopped)." Blaze doesn't retry that file version on its own, so a
  bad file can't cause a crash loop. A new version of the file (it changed on disk) is
  tried again.
- **(mine)** Inside the helper, decoding also runs in `catch_unwind`. A panic becomes an
  error reply, and the helper keeps running.
- **(mine)** The helper keeps parsed PDFs, so drawing another page doesn't parse the file
  again. Blaze tells it to forget a file when its tab closes or has been hidden for
  30 seconds. Quitting when idle frees everything.
- **(mine)** On the Blaze side, a "preview" thread owns the helper. It sends requests,
  reads replies, turns pixels into textures with `egui::Context::load_texture`, and hands
  them to the tab. Dropping the texture handle frees it. A slow PDF page never holds up the
  tree, text files or the UI.
- **(mine)** Requests for an old version of a file, a closed tab, or a PDF page that has
  scrolled away are dropped before they reach the helper.
- **(mine)** The memory number in the sidebar footer adds the helper's memory while it
  runs, so the number stays honest.

### Tabs that are open but not on screen **(mine)**

- A preview tab can be open but hidden: another tab is in front, the files panel is
  closed, or another project is shown.
- A preview that hasn't been on screen for 30 seconds drops its pixels. It keeps the image
  size or PDF page sizes, so when you come back the layout is right at once and the pixels
  return a moment later.
- Quick switches between tabs (under 30 seconds) never blink.
- CSV tables are not dropped. They are plain data in Blaze, at most a little over 2× the
  file size, and parsing again would make the tab blink.

### Refresh on change

- Uses what's there: the watcher bumps the open file's version, the files thread reads it
  again, and the tab asks for new pixels for the new version.
- The tab keeps its zoom, scroll, `Picture | Source` and `Table | Text` choices.

## Testing

- Tests come first for each piece:
  - picking the kind from the extension;
  - choosing the size step;
  - CSV parsing (quotes, `""` inside quotes, uneven rows, `;` detection, TSV);
  - decoding a tiny PNG made in the test at a given step, and checking its pixels;
  - drawing a tiny SVG and checking its pixels;
  - drawing a tiny hand-written PDF (one filled box, and one line of Helvetica text), and
    checking the pixels and that text pixels exist;
  - which PDF pages are on screen for a given scroll position;
  - that a broken file gives an error note and no panic;
  - the helper messages, written and read back;
  - with a real helper process: a tiny PNG comes back as pixels;
  - a helper that stops answering is ended after the time limit, and the next request
    works;
  - a helper that crashes gives the "previewer stopped" note, and the same file version
    isn't retried;
  - hidden previews drop their pixels after 30 seconds;
  - bar text, checked the same way as earlier UI tests (painted text in `output.shapes`).
- Measure memory in a release build before and after opening a large image, a 20-page PDF
  and a 20 MB CSV, then after closing them. Report the numbers.
- Measure the size of `blaze.exe` before and after the new crates.
- The owner checks it by hand in the app (clicking needs a person), with a list of what to
  try.

## Left to the builder

- hayro's exact API: how to parse, read page sizes and draw at a given size.
- The exact byte format of the helper messages, and how tests stand in a helper that hangs
  or crashes. Keep test-only behavior out of the real helper where possible, e.g. by
  letting the preview thread start any program, so a test can start a stand-in.
- What "100%" means on high-DPI screens, and how a half-written file is handled during a
  refresh (show the error, then the next change tries again).
- `image` crate features: turn off defaults (no `rayon` thread pool, no AVIF and so on)
  and turn on only the formats listed above.
- `resvg` features: text support needs system fonts. Load them once on the preview thread,
  only the first time an SVG has text.
- How requests are queued and skipped, as long as the UI never waits and stale work is
  dropped.
- Exact colors, spacing and toolbar layout, using the existing theme constants.

## Addendum: Word and PowerPoint (added 2026-12-06)

The owner asked for Word and PowerPoint previews, and picked a **readable outline (owner)**
over the real layout. No pure-Rust library draws these files like Office does. The real
look would need Office or LibreOffice installed.

- **(mine)** Files: `.docx` and `.pptx`. Old `.doc` / `.ppt`, password-protected files,
  `.xlsx` and OpenDocument files are left out. They show "Couldn't read this file: it may
  be password-protected, or an old .doc/.ppt file."
- **(mine)** Reading happens in the helper, like PDFs: these are zip files of XML from
  outside Blaze. It uses `zip` (MIT) plus `roxmltree`, which resvg already uses, so no
  new XML crate. Each XML part is read only up to 50 MB, so a "zip bomb" can't blow up.
- **(mine)** Word shows, in order: headings (from the paragraph style: Title, Heading 1–6),
  paragraphs with bold and italic, list items (indented by level, all shown as "•"),
  tables (plain text cells) and pictures. Charts and diagrams show as "[chart]" /
  "[diagram]". Text boxes, headers, footers, footnotes and comments are left out.
  Deleted tracked changes are hidden; inserted ones are shown.
- **(mine)** PowerPoint shows one card per slide, in slide order: "Slide 3", the title,
  the text (bulleted in content placeholders), tables, pictures, and the speaker notes under
  a "Notes" line.
- **(mine)** The text sits in a column at most 720 px wide. Pictures are scaled to the
  column width. They use the same size steps and 4096-pixel cap as images, and the helper
  draws them.
- **(mine)** Bar: `Word · 2,340 words · outline view` or
  `PowerPoint · 14 slides · outline view`.
- Size limit, refresh on change and hidden-tab rules are the same as for PDFs.
