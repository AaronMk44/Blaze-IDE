# Markdown preview (batch C)

Batch C of the owner's "build all" list (2026-12-14). This is a short design for a small change.

## Why

Claude writes plans, specs, READMEs and notes in Markdown. Reading them as raw text in a code tab is slow: `**`, `#` and `|` get in the way, and tables are hard to follow. The owner wants to read them the way they will look.

## Today

- `.md` files open as syntax-coloured text in a code tab.
- SVG, CSV and TSV already have a **Preview | Text** switch in the tab's bar. Word and PowerPoint files show as a readable outline in a centred 720 px column: headings, paragraphs, lists, tables and pictures, in Blaze's colours.

## What gets built

- `.md` and `.markdown` files open rendered, with a **Preview | Text** switch in the bar, like CSV's "Table | Text".
  - Text mode is today's code tab. Line picking and "Add lines to Claude" still work there.
  - The choice is kept per tab.
- What it draws:
  - Headings, and paragraphs with bold, italic, strikethrough, `inline code` and links.
  - Bullet, numbered and task lists, nested. Task boxes are shown as ☐ / ☑ and can't be clicked.
  - Block quotes.
  - Code blocks in the code font, coloured like code tabs, scrolling sideways when long.
  - Tables (GitHub style), horizontal rules and pictures.
- The look is the same as the Word outline view: one centred column in Blaze's theme. The bar shows the word count ("1,234 words").
- **Pictures:**
  - A picture that is a file in the project (`![chart](docs/chart.png)`) is shown through Blaze's existing picture decoder.
  - My call: web pictures are **not downloaded**. They show as "[image: alt text]" with their link. Opening a README shouldn't contact any server.
- **Links** work with a plain click, as in a browser:
  - Web links open in your browser.
  - A link to a project file opens it in a tab.
  - `#a-heading` scrolls to that heading.
- **My calls on everything else:**
  - Raw HTML is shown as text, never run.
  - Front matter (`---` … `---` at the top) shows as a small code block.
  - Mermaid and other diagram blocks show as code blocks.
- When the file changes on disk (Claude editing it), the preview refreshes and keeps its scroll position, like the other previews.

## Not in this batch

- Editing.
- Drawing Mermaid diagrams, and maths.
- A table-of-contents side list.
- Find in the preview: Ctrl+F comes with batch D (search).

## Approaches considered

- **Blaze's own renderer, chosen.** A Markdown parser (`pulldown-cmark`, small, pure Rust) feeds Blaze's existing outline view, extended with code blocks, quotes, links and inline code.
  - Markdown, Word and PowerPoint then look the same.
  - Pictures go through the existing decoder (a separate helper process).
  - Nothing is fetched from the web.
- **The `egui_commonmark` crate, dropped.** It is faster to wire in and works with egui 0.38. But:
  - It looks different from the rest of Blaze.
  - It loads pictures inside Blaze's own process, skipping the helper that keeps a bad file from crashing Blaze.
  - It has to be upgraded in step with egui.
- **Rendering to HTML in a web view, dropped.** That would add a browser engine to a small native app.

## Left to the builder

- How the outline model grows (new block and run kinds) while Word and PowerPoint keep working.
- Where the parsed document is cached, so it is parsed once per file version.
- Tests:
  - each Markdown element becomes the right block;
  - links: web, file and `#heading`;
  - web pictures are never fetched;
  - HTML is shown as text;
  - the switch is kept;
  - the preview refreshes on change.
