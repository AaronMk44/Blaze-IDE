# Blaze

A lightweight, native desktop workspace for developing with Claude Code (Rust + egui, no webview).
Full spec: [`docs/BLAZE_SPEC.md`](docs/BLAZE_SPEC.md).

## Layout

```
Cargo.toml              workspace
crates/
  blaze-term/           egui terminal widget on alacritty_terminal + its PTY   (Milestone 1)
  blaze-sessions/       discover + parse Claude Code sessions (read-only)      (Milestone 2)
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

## Try the sessions library

```sh
cargo run -p blaze-sessions --example list -- <folder>   # sessions started in <folder>, newest first
cargo run -p blaze-sessions --example list               # every folder with Claude history
cargo test -p blaze-sessions                             # fixture + temp-folder tests
```

It only reads `~/.claude/projects` (or `$CLAUDE_CONFIG_DIR/projects`). It never writes there.

## Milestones

- [x] 1. Terminal spike (`blaze-term` demo)
- [x] 2. Sessions library (`blaze-sessions` + `list` example)
- [ ] 3. App shell
- [ ] 4. Files
- [ ] 5. Polish

## Notes

- PTY: alacritty_terminal's own `tty` module (ConPTY on Windows). `portable-pty` is not used.
- Box-drawing and block characters are drawn as shapes, so borders and the Claude logo join cleanly.
- Characters no bundled font has (CJK, emoji) fall back to system fonts (eframe `system_fonts`).
- Programs started in the terminal get `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=blaze`.
- Sessions (checked against the real files on the dev machine):
  - A session belongs to the folder in its first recorded `cwd`. The `~/.claude/projects` folder
    name is only a fast first guess, because two folders can encode to the same name and old
    Windows sessions use a lowercase drive letter (`c--…`).
  - Title: `/rename` title, else Claude's AI title (`ai-title` record), else the first prompt
    you typed. Real files have no `summary` records; old ones are still read if present.
  - Reads the start of the file until the first typed prompt, plus the last 64 KB. Real files
    re-write their title up to ~32 KB from the end, so 16 KB was not enough.
  - Results are cached by file size and modification time.
