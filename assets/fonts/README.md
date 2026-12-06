# Bundled fonts

All fonts here are under the SIL Open Font License 1.1 (see `OFL.txt`).

| File | Source | Used for |
|---|---|---|
| JetBrainsMono-{Regular,Bold,Italic,BoldItalic}.ttf | github.com/JetBrains/JetBrainsMono (`fonts/ttf`) | code and terminal text |
| NotoSansSymbols-Regular.ttf | github.com/notofonts (Noto Sans Symbols) | fallback: `⎿ ⎇` and other technical symbols |
| NotoSansSymbols2-Regular.ttf | github.com/notofonts (Noto Sans Symbols 2) | fallback: `✻ ✳ ✢ ⏺ ⏵ ⏸ ✔ ✘` and braille spinners |
| Inter-{Regular,SemiBold}.ttf | github.com/rsms/inter (Inter 4.1 release) | app text: lists, labels, buttons |

Box-drawing (U+2500–257F) and block elements (U+2580–259F) are drawn by `blaze-term` itself so lines join without gaps.
