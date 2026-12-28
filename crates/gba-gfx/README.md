# `gba-gfx`

Game Boy Advance PPU graphics decoding, encoding, ripping, and write-back: `BGR555` palettes, 4bpp/8bpp tiles, text BG screenblocks, OAM sprites, Mode 3/4 framebuffers, PPU layer splitting, and 1bpp/2bpp font glyphs.

## Key APIs

- `decode_palette`, `decode_tile_4bpp`, `decode_tile_8bpp`, `encode_tile_4bpp`, `ScrEntry`, `screen_block_entry_index`
- `decode_glyph_1bpp`, `decode_glyph_2bpp`, `render_palette_swatch_rgba`, `RawPngEncoder`
- `replace::compress_gfx`, `replace::detect_stream_at`, `replace::GfxCompression`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-image`, `formatkit-pixel`, `gba-compress`, and `gba-rom`.

See the [root README](../../README.md) and [GBA Hardware Reference](../../docs/reference/hardware.md).
