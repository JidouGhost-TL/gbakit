# `gba-rom`

Checked Game Boy Advance ROM header parsing, Wait State 0 (`0x0800_0000`) bus mapping, safe extent relocation, pointer/record table scanning, archive handlers, and studio format scanners.

## Key APIs

- `AgbHeader`, `HEADER_SIZE`, `MAX_ROM_SIZE`, `ROM_BUS_BASE`, `fix_header_checksum`, `bus_to_rom_offset`, `rom_offset_to_bus`
- `replace_extent_in_rom`, `ExtentReplaceOptions`, `ExtentReplaceReport`, `detect_rom_padding`
- `scan_pointer_tables`, `scan_multicart_subroms`, `scan_embedded_multiboot`, `scan_archives`, `scan_all_studio_formats`, `scan_ppu_transfers`

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-codec`, `formatkit-layout`, `formatkit-pixel`, `formatkit-schema`, and `gba-compress`.

See the [root README](../../README.md) and [GBA Hardware Reference](../../docs/reference/hardware.md).
