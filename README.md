# Blaze

A lightweight, native desktop workspace for developing with Claude Code (Rust + egui, no webview).
Full spec: [`docs/BLAZE_SPEC.md`](docs/BLAZE_SPEC.md).

## Layout

```
Cargo.toml              workspace
crates/
  blaze-term/           egui terminal widget on alacritty_terminal + its PTY   (Milestone 1)
  blaze-sessions/       discover + parse Claude Code sessions                  (Milestone 2, stub)
  blaze/                the app                                                (Milestone 3, stub)
assets/fonts/           bundled fonts (OFL), see assets/fonts/README.md
docs/                   spec
```

## Try the terminal widget

```sh
cargo run -p blaze-term --example demo              # your shell (PowerShell on Windows)
cargo run -p blaze-term --example demo -- claude    # any program + args
cargo test -p blaze-term                            # unit tests + real-PTY tests
```

Keys: Ctrl+Shift+C copy, Ctrl+Shift+V (or Ctrl+V) paste, Shift+PgUp/PgDn scroll, right-click menu.
Shift+Enter sends ESC+CR, which Claude Code treats as "new line".

## Milestones

- [x] 1. Terminal spike (`blaze-term` demo)
- [ ] 2. Sessions library
- [ ] 3. App shell
- [ ] 4. Files
- [ ] 5. Polish

## Notes

- PTY: alacritty_terminal's own `tty` module (ConPTY on Windows). `portable-pty` is not used.
- Box-drawing and block characters are drawn as shapes, so borders and the Claude logo join cleanly.
- Characters no bundled font has (CJK, emoji) fall back to system fonts (eframe `system_fonts`).
- Programs started in the terminal get `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=blaze`.
