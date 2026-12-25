# Bundled fonts

EasyLabs ships these typefaces so that the interface looks the same on every computer.
Both are licensed under the SIL Open Font License 1.1; each folder holds the licence
text that came with the release. The files are unmodified copies from the upstream release
archives. `SHA256SUMS` lists their checksums.

| Use | Typeface | Release | Source | Archive SHA-256 |
|---|---|---|---|---|
| Interface text and headings | Inter | v4.1 | https://github.com/rsms/inter/releases/tag/v4.1 | `9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e` |
| Source code | JetBrains Mono | v2.304 | https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304 | `6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf` |

Static instances are bundled rather than the variable fonts, so that every weight in use is
a separate, plainly named file.

The window cannot use other typefaces yet. Without these files it draws with the fonts built
into the interface library egui.
