# `gba-compress`

Bounded, clean-room decoders and encoders for GBA BIOS compression routines (`SWI 0x10..0x18`) and third-party GBA studio codecs.

## Key APIs

- **BIOS codecs:** `decode_lz77`, `encode_lz77_vram`, `encode_lz77_wram`, `decode_lz11`, `decode_rle`, `encode_rle`, `decode_huffman`, `encode_huffman`, `decode_diff_filter`
- **Studio codecs:** `decode_hudson_lz`, `decode_konami_dict`, `decode_shinen_mode7`, `decode_rle_excl`, `decode_sgga`, `decode_at4p`, `decode_griptonite_m3`, `decode_griptonite_huff`, `decode_sting_lz16`, `decode_a2m_lzss`, `decode_natsume_le`, `decode_ez00`, `decode_nsp8`, `decode_camelot_lz`, `decode_webfoot_lz`, `decode_rnc2`, `decode_pucrunch`, `decode_bpe_marvelous`, `decode_bpe_namco`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core` and `formatkit-codec`.

See the [root README](../../README.md) and [GBA Hardware Reference](../../docs/reference/hardware.md).
