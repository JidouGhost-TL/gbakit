# Game Boy Advance Hardware Rules Reference

Clean-room summary of the Game Boy Advance (AGB-001) hardware contracts that govern `gbakit`'s ROM, compression, graphics, audio, and save crates.

---

## Memory Map and ROM Bus Addressing

The GBA ARM7TDMI CPU uses a flat 32-bit little-endian address space with no MMU.

| Region | Address Range | Size | Bus Width | Notes |
| --- | --- | ---: | ---: | --- |
| **System BIOS ROM** | `0x0000_0000..=0x0000_3FFF` | 16 KiB | 32-bit | Executable BIOS routines (`SWI`); read-protected outside BIOS. |
| **External Work RAM (EWRAM)** | `0x0200_0000..=0x0203_FFFF` | 256 KiB | 16-bit | MultiBoot payload destination (`0x0200_0000`). |
| **Internal Work RAM (IWRAM)** | `0x0300_0000..=0x0300_7FFF` | 32 KiB | 32-bit | Fast 1-cycle ARM code/stack/audio mixer buffers. |
| **I/O Registers (MMIO)** | `0x0400_0000..=0x0400_03FF` | 1 KiB | 16/32-bit | LCD, DMA, timers, sound, keypad, serial, waitstates. |
| **Palette RAM (PRAM)** | `0x0500_0000..=0x0500_03FF` | 1 KiB | 16-bit | 512 B BG palette (256 × BGR555) + 512 B OBJ palette (256 × BGR555). |
| **Video RAM (VRAM)** | `0x0600_0000..=0x0601_7FFF` | 96 KiB | 16-bit | 64 KiB BG (charblocks/screenblocks) + 32 KiB OBJ tiles (tiled modes). |
| **Object Attribute Memory (OAM)** | `0x0700_0000..=0x0700_03FF` | 1 KiB | 32-bit | 128 × 8-byte sprite attributes + 32 interleaved affine matrices. |
| **Game Pak ROM (Wait State 0)** | `0x0800_0000..=0x09FF_FFFF` | Up to 32 MiB | 16-bit | Primary cartridge ROM window (`ROM_BUS_BASE = 0x0800_0000`). |
| **Game Pak ROM (Wait State 1)** | `0x0A00_0000..=0x0BFF_FFFF` | Up to 32 MiB | 16-bit | Mirror with configurable waitstate timing. |
| **Game Pak ROM (Wait State 2)** | `0x0C00_0000..=0x0DFF_FFFF` | Up to 32 MiB | 16-bit | Mirror; `0x0D00_0000..` also used for EEPROM DMA access on `<= 16 MiB` carts (`0x0DFF_FF00..` on `32 MiB` carts). |
| **Game Pak SRAM / Flash** | `0x0E00_0000..=0x0E00_FFFF` | 64 KiB | 8-bit | 8-bit bus only (SRAM 32 KiB, Flash 64 KiB, or 2 × 64 KiB bank-switched Flash 1M). |

### Bus Address ↔ File Offset Conversion

- For a standard ROM (`<= 32 MiB`, `MAX_ROM_SIZE = 0x0200_0000`):
  - `bus_addr = 0x0800_0000 + file_offset`
  - `file_offset = bus_addr - 0x0800_0000` (when `0x0800_0000 <= bus_addr < 0x0800_0000 + rom.len()`)
- Cartridge ROMs are power-of-2 sizes (`1 MiB`, `2 MiB`, `4 MiB`, `8 MiB`, `16 MiB`, `32 MiB`). `gbakit rom expand` pads up to 32 MiB without shifting existing offsets.

---

## 192-Byte AGB Cartridge Header (`0x000..0x0C0`)

Parsed and validated by `gba_rom::AgbHeader` (`HEADER_SIZE = 0xC0`):

| Offset | Size | Field | Rules |
| --- | ---: | --- | --- |
| `0x00` | 4 | ARM entry point | Typically a 32-bit ARM branch (`0xEAxxxxxx`) jumping past the header. |
| `0x04` | 156 | Nintendo logo bitmap | Compressed 1bpp logo verified by the GBA BIOS boot sequence. |
| `0xA0` | 12 | Game title | Uppercase ASCII, `0x00`-padded. |
| `0xAC` | 4 | Game code | 4-byte ASCII (`[type, id0, id1, region]`, e.g., `BPEE`, `AWRE`). |
| `0xB0` | 2 | Maker code | 2-byte ASCII publisher ID (e.g., `"01"` for Nintendo). |
| `0xB2` | 1 | Fixed value | Must be `0x96` (verified by BIOS). |
| `0xB3` | 1 | Main unit code | `0x00` for standard AGB. |
| `0xB4` | 1 | Device type | Usually `0x00` (bit 7 indicates debug hardware). |
| `0xB5` | 7 | Reserved | Zero-filled (`0x00`). |
| `0xBC` | 1 | Software version | Revision byte (`0x00` = v1.0, `0x01` = v1.1, ...). |
| `0xBD` | 1 | **Header complement checksum** | Computed over `0xA0..=0xBC` (see below). Verified by BIOS at boot! |
| `0xBE` | 2 | Reserved | Zero-filled (`0x0000`). |

### Header Complement Checksum (`0xBD`)

```text
chk = 0
for byte in rom[0xA0..=0xBC]:
    chk = (chk - byte) & 0xFF
chk = (chk - 0x19) & 0xFF
```

Equivalently: `(-(sum(rom[0xA0..=0xBC]) + 0x19)) & 0xFF`. If `rom[0xBD]` does not match, real GBA hardware refuses to boot past the logo screen. `gbakit checksum --fix` and `gbakit assets replace-batch` recompute `0xBD` automatically.

---

## PPU Graphics Formats (`gba-gfx`)

- **Display:** `240 × 160` pixels, `59.7275 Hz`, 15-bit `BGR555` color (`bit 0..4` = R, `bit 5..9` = G, `bit 10..14` = B, `bit 15` = unused).
- **Tiles (8×8 pixels):**
  - **4bpp (16-color):** `32` bytes/tile, 2 pixels/byte (low nibble = left pixel, high nibble = right pixel). Index `0` is transparent.
  - **8bpp (256-color):** `64` bytes/tile, 1 pixel/byte. Index `0` is transparent.
- **Text BG Screenblocks (`ScrEntry`, 2 bytes LE per cell):**
  - Bits `0..=9`: 10-bit tile index (`0..1023`).
  - Bit `10`: horizontal flip (`h_flip`).
  - Bit `11`: vertical flip (`v_flip`).
  - Bits `12..=15`: 4-bit palette bank (`0..15`, 4bpp mode only).
  - Screenblocks are arranged in `32×32` tile (`2 KiB`) quadrants (`256×256`, `512×256`, `256×512`, `512×512` px).
- **OAM Sprites:** 128 entries of 3 × 16-bit attributes (`ATTR0`, `ATTR1`, `ATTR2`) plus 32 interleaved 8.8 signed fixed-point affine parameter sets (`PA`, `PB`, `PC`, `PD`).
- **Bitmap Modes:** Mode 3 (`240×160` direct BGR555, single frame), Mode 4 (`240×160` 8bpp paletted, double-buffered), Mode 5 (`160×128` direct BGR555, double-buffered).
- **LCD I/O (`0x0400_0000`):** `DISPCNT` (`+0x00`), `BG0CNT..BG3CNT` (`+0x08..+0x0E`), scroll registers (`+0x10..+0x1E`), affine params (`+0x20..+0x3E`), windows and alpha blending (`+0x40..+0x54`). Used by `gbakit ppu split`.

---

## BIOS Compression SWIs (`0x10..=0x18`, `gba-compress`)

All GBA BIOS decompression routines read a 4-byte little-endian header:
- Byte `0`: compression type (high nibble `0x10`, `0x20`, `0x30`, `0x80`) + sub-parameter (low nibble).
- Bytes `1..=3`: 24-bit little-endian decompressed byte length.

| SWI | Header Byte | Codec | Details |
| :---: | :---: | --- | --- |
| `0x10` | `0x10` | **BitUnPack** | Unpacks 1/2/4-bit packed data to wider units with optional zero-offset bias. |
| `0x11` | `0x10` | **LZ77UnCompWram** | 8-bit flag byte (MSB-first), back-references of length `3..=18`, displacement `1..=4096`. |
| `0x12` | `0x10` | **LZ77UnCompVram** | Same bitstream as `0x11`, 16-bit VRAM-safe writes (`disp >= 2` required on hardware to avoid 1-byte VRAM read-modify-write hazards). |
| `0x13` | `0x24` / `0x28` | **HuffUnComp** | 4-bit (`0x24`) or 8-bit (`0x28`) canonical BIOS Huffman tree + 32-bit LE MSB-first bitstream. |
| `0x14` | `0x30` | **RLUnCompWram** | Byte-oriented RLE (`bit 7 = 0`: `n + 1` literals; `bit 7 = 1`: `(n & 0x7F) + 3` repeated byte). |
| `0x15` | `0x30` | **RLUnCompVram** | Same bitstream as `0x14`, 16-bit VRAM-safe writes. |
| `0x16` | `0x81` | **Diff8bitUnFilterWram** | 8-bit cumulative delta unfilter. |
| `0x17` | `0x81` | **Diff8bitUnFilterVram** | 8-bit cumulative delta unfilter (16-bit VRAM-safe writes). |
| `0x18` | `0x82` | **Diff16bitUnFilter** | 16-bit little-endian cumulative delta unfilter. |

---

## Audio Hardware (`gba-sound`)

The GBA mixes two sound subsystems into stereo 9-bit PWM output (`SOUNDBIAS`, default `32,768 Hz` 9-bit):

1. **DirectSound FIFO A & B (`0x0400_00A0`, `0x0400_00A4`):**
   - Two 32-byte signed 8-bit PCM FIFOs fed by Timer 0/1 overflow and DMA1/DMA2 in sound-FIFO mode.
   - Software mixers (Nintendo M4A/Sappy, GAX, MusyX, Krawall, Konami KCE, and 16 other shipped engines) render mixed PCM buffers in IWRAM/EWRAM per VBlank (`~59.73 Hz`).
2. **DMG PSG (Channels 1–4):**
   - Channel 1: Square wave with frequency sweep & envelope.
   - Channel 2: Square wave with envelope.
   - Channel 3: 4-bit programmable Wave RAM (`2 × 16` bytes, banked or 64-sample).
   - Channel 4: LFSR polynomial noise with envelope.

---

## Save Media and Cartridge GPIO (`gbakit-save`, `gba-rom`)

Retail cartridges identify their backup chip via SDK ASCII tags embedded in ROM (scanned by `gbakit info`):

| SDK Tag Prefix | Media | Capacity | Bus / Protocol |
| --- | --- | ---: | --- |
| `EEPROM_V` | Serial EEPROM | 512 B or 8 KiB | 1-bit serial via DMA3 to `0x0D00_0000+`; 64-bit word transfers (emulators dump each 8-byte block reversed → `eeprom_rev8`). |
| `SRAM_V` / `SRAM_F_V` | SRAM / FRAM | 32 KiB | Direct 8-bit reads/writes at `0x0E00_0000..=0x0E00_7FFF`. |
| `FLASH_V` / `FLASH512_V` | Flash 512K | 64 KiB | JEDEC command sequence at `0x0E00_5555` / `0x0E00_2AAA`; 4 KiB sector erase. |
| `FLASH1M_V` | Flash 1M | 128 KiB | Two 64 KiB banks selected via command `0xB0` + bank byte at `0x0E00_0000`. |

### Cartridge GPIO (`0x0800_00C4..=0x0800_00C8`)

Cartridges with hardware peripherals (Seiko S-3511A RTC in *Pokémon* Gen 3, solar sensor in *Boktai*, gyro in *WarioWare: Twisted!*, rumble motor) map a 4-bit GPIO port inside the ROM header mirror at `0x0800_00C4` (data), `0x0800_00C6` (direction), and `0x0800_00C8` (control/enable).

## See Also

- [GBA & Preservation Glossary](./glossary.md)
- [Save Definitions Reference](./save-definitions.md)
- [Architecture: How gbakit Works](../concepts/architecture.md)
