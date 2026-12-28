# `gba-text`

Game Boy Advance text localization library: `.tbl` charmaps (8 built-in presets), pointer-table string scanning/replacement, Intelligent Systems & Camelot 16-bit Huffman text codecs, and 1bpp/2bpp VWF font sheets and width tables.

## Key APIs

- `Charmap`, `BUILTIN_CHARMAPS`, `Charmap::parse_tbl`, `Charmap::builtin`
- `scan_string_tables`, `extract_string`, `extract_lz77_string`, `replace_string_in_rom`, `replace_lz77_string_in_rom`
- `HuffmanTree`, `replace_huffman_text_in_rom`, `CamelotHuffmanBank`, `replace_camelot_text_in_rom`
- `FontSheetConfig`, `dump_font_sheet`, `replace_font_sheet_in_rom`, `read_vwf_widths`, `compute_vwf_widths_from_sheet`, `replace_vwf_widths_in_rom`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-pixel`, `gba-compress`, `gba-rom`, and `gba-gfx`.

See the [root README](../../README.md) and [Text Definitions Reference](../../docs/reference/text-definitions.md).
