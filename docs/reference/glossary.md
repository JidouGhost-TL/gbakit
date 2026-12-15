# GBA & Preservation Glossary

Quick definitions for Game Boy Advance hardware, ROM-hacking, and preservation terms used throughout `gbakit`.

---

## Hardware & Cartridge Terms

### AGB Header (192-byte header)
The first 192 bytes (`0x00..0xC0`) of every GBA ROM. It stores the ARM entry branch, the 156-byte boot logo (`0x04..0xA0`), the 12-byte ASCII title, the 4-character Game Code, the 2-character Maker Code, and the `0xBD` header complement checksum.

### Game Code (`BPEE`, `AHRE`, etc.)
A 4-character ASCII identifier at header offset `0xAC..0xB0` that uniquely identifies a retail title and region. The first 3 characters name the game family; the 4th character identifies the region (`E` = USA/North America, `P` = Europe, `J` = Japan, `D` = Germany, `F` = France, `I` = Italy, `S` = Spain).

### `0xBD` Complement Checksum
An 8-bit checksum stored at ROM offset `0xBD`, computed over header bytes `0xA0..0xBD` as `-(sum + 0x19) & 0xFF`. Real GBA hardware and accurate emulators refuse to boot a ROM if this byte does not match. `gbakit checksum --fix` and `gbakit assets replace-batch` recompute it automatically.

### Wait State 0 (`0x08000000` bus address)
The primary CPU memory address where the GBA maps the cartridge ROM (`0x08000000..0x09FFFFFF`). A raw file offset `0x12340` inside a `.gba` file corresponds to CPU address `0x08012340`. `gbakit` scans for `0x08xxxxxx` pointers when locating tables and relocating resized assets.

### `0xFF` Free Space & ROM Expansion
Unused bytes at the end of a GBA cartridge are typically filled with `0xFF` (the erased state of NOR flash/mask ROM). When a translated string, graphic, or audio sample grows larger than its original slot, `gbakit` can relocate it into `0xFF` free space. If a ROM has no free space left, `gbakit rom expand --next-pow2` extends it to the next power of two (up to the 32 MiB GBA bus limit).

---

## Graphics & PPU Terms

### PPU (Picture Processing Unit)
The GBA's 2D graphics hardware. It composites up to four background layers (`BG0`–`BG3`) and up to 128 hardware sprites (`OBJ`) from four memory regions: **VRAM** (`96 KiB` at `0x06000000`, tile pixel data and tilemaps), **PRAM** (`1 KiB` at `0x05000000`, 512 BGR555 colors), **OAM** (`1 KiB` at `0x07000000`, sprite attributes and affine matrices), and **LCD I/O** (`1 KiB` at `0x04000000`, display mode, layer enables, and scroll registers).

### `4bpp` / `8bpp` Tiles
8×8-pixel graphics blocks stored in GBA VRAM. `4bpp` (4 bits per pixel) tiles use 32 bytes per tile and index 16 colors from one of 16 palette banks; `8bpp` (8 bits per pixel) tiles use 64 bytes per tile and index all 256 colors in palette RAM. Color index `0` is transparent.

### `BGR555` Palette
The GBA's 15-bit color format (`0bbbbbgggggrrrrr`, 2 bytes little-endian per color), giving 5 bits (0–31) each for Red, Green, and Blue.

### BG Screenblock Tilemap
A grid of 16-bit entries in VRAM that places 8×8 tiles onto a background layer. Each entry packs a 10-bit tile index (`0..1023`), horizontal/vertical flip bits, and a 4-bit palette bank (`0..15`). Because multiple screen cells can reference the same tile index, `gbakit assets tile-usage` audits shared tiles and `--allocate` assigns free tile slots when localized cells diverge.

---

## Audio Terms

### M4A / Sappy
Nintendo's standard GBA audio engine (MusicPlayer2000 / MP2000), used by hundreds of retail titles including *Pokémon* and *Fire Emblem*. `gbakit` supports M4A plus 20 other retail GBA sound engines (21 engines total).

### DirectSound & DMG PSG
The GBA's two sound generators. **DirectSound** provides two 8-bit signed PCM DMA channels mixed in software by the ARM7TDMI CPU; **DMG PSG** provides the four legacy Game Boy tone/wave/noise channels.

### SoundFont 2 (`.sf2`)
An open instrument-bank format supported by DAWs and MIDI players. `gbakit audio soundfont` compiles a GBA ROM's extracted DirectSound samples and voicegroups directly into a playable `.sf2` file.

---

## Battery Save Terms

### `SRAM`, `EEPROM`, and `Flash`
The three non-volatile save chip types used in GBA cartridges:
- **SRAM** (`32 KiB`, SDK tag `SRAM_V113`): Battery-backed static RAM.
- **EEPROM** (`512 B` or `8 KiB`, SDK tags `EEPROM_V122` / `EEPROM_V124`): Serial electrically erasable memory. Some emulators and dumps store EEPROM in 8-byte reversed blocks (`eeprom_rev8`), which `gbakit` reverses automatically when reading and writing.
- **Flash** (`64 KiB` `FLASH512` or `128 KiB` `FLASH1M`, SDK tags `FLASH_V126` / `FLASH1M_V103`): Banked flash memory.

### `CopyGroup` Mirror Slots
Redundant backup copies of a save slot maintained by many GBA games. If the primary slot fails its checksum, the game falls back to the mirror. `gbakit save fix` and `gbakit save set` update checksums and synchronize declared `CopyGroup` mirrors transactionally.

---

## Patching & FormatKit Terms

### `IPS` vs. `BPS` (and `UPS`)
Binary patch formats for distributing ROM modifications without distributing copyrighted ROMs:
- **IPS:** Simple offset/length hunks, but limited to a 24-bit (`16 MiB`) address ceiling and no built-in source ROM hash check.
- **BPS:** Supports full `32 MiB` GBA ROMs, delta compression, and built-in CRC-32 verification of both the source and target ROMs. Prefer BPS for 32 MiB ROMs and public releases.

### Declarative Asset Map (`formatkit.asset-map.v1`)
A JSON document produced by `gbakit map generate` that partitions a ROM into explicit, non-overlapping byte extents with format IDs, SHA-256 digests, status tags (`mapped`, `identified`, `padding`, `opaque`, `unmapped`), and cross-asset relations (such as linking a tileset to its palette).

### `gba.data.schema` (`formatkit.schema/1`)
FormatKit's declarative binary-table schema format. It describes fixed-stride record tables (items, moves, character stats) and battery saves so `gbakit` can decode, validate, and round-trip edit them as JSON or RFC-4180 CSV without custom scripts.

### `VWF` & `.tbl` Charmaps
- **VWF (Variable-Width Font):** A proportional font where narrow letters (`i`, `l`) occupy fewer pixels than wide letters (`m`, `w`), controlled by a per-glyph pixel width table. `gbakit text font-widths` can recompute width tables automatically from an edited font PNG.
- **`.tbl` Charmap:** A plain-text table mapping ROM byte sequences to readable characters (for example, `BB=A`), used because many GBA games use custom text encodings rather than ASCII or Shift-JIS.

---

## See Also

- [Quickstart: Inspect and map your first GBA ROM](../getting-started/quickstart.md)
- [Architecture: How gbakit Works](../concepts/architecture.md)
- [CLI Reference](./cli-reference.md)
