# Text Definitions (`.tbl` Charmaps, Huffman Codecs, and VWF Fonts)

Complete reference for `gba-text` charmap tables (`.tbl`), the 8 built-in charmaps, pointer-table text scanning, Intelligent Systems and Camelot 16-bit Huffman text codecs, and 1bpp/2bpp VWF font sheets and width tables.

- **Implementation:** `crates/gba-text/src/charmap.rs`, `string.rs`, `huffman.rs`, `camelot.rs`, `font.rs`

---

## `.tbl` Charmap Syntax

`Charmap::parse_tbl` parses standard fan-translation `.tbl` files (UTF-8, optional UTF-8 BOM stripped, LF or CRLF line endings).

```ini
# Comment lines start with '#' or '//'
// Blank lines are ignored
00= 
0xBB=A
BC=B
FE=\n
FF={END}
8140=　
FC01={COLOR_RED}
```

### Syntax Rules

| Rule | Behavior |
| --- | --- |
| **Entry format** | `HEX=TEXT` (split on the first `=`). Both sides must be non-empty. |
| **Hex bytes** | Optional `0x` / `0X` prefix; even number of hex digits. Supports single-byte (`BB=A`) and multi-byte (`8140=　`, `FC01={COLOR_RED}`) sequences. |
| **Escapes** | `\n` (newline), `\r` (CR), `\t` (tab), and `\\` (literal backslash) are unescaped in `TEXT`. |
| **Control codes** | Brace tokens such as `{END}`, `{SCROLL}`, `{PAGE}`, `{CTRL}`, `{VAR}`, or custom tags like `{COLOR_RED}` map bidirectionally. |
| **Default terminator** | The first entry mapped to `{END}` automatically becomes the charmap's `default_terminator` (used by `extract`, `scan`, and `replace`). |
| **Unmapped bytes** | During decode, unmapped bytes are emitted as `<$XX>` (or 2-byte `<$XXXX>` for Shift-JIS fallback). During encode, `<$XX>` hex escapes are written back verbatim as raw bytes. |
| **Longest-match encoding** | `Charmap::encode` greedily matches the longest mapped text token at each position, allowing multi-character control tags and digraphs to coexist cleanly with single characters. |

---

## Built-In Charmaps (8 Presets + `ascii-offset`)

List all presets with `gbakit text tables [--json]`. Pass any name (or path to a custom `.tbl` file) to `--table`.

| Preset Name | Aliases | Default Terminator | Description |
| --- | --- | :---: | --- |
| `ascii` | — | `00` | Standard printable ASCII (`0x20..=0x7E`, `0x0A=\n`, `0x00={END}`). |
| `pokemon-gen3-en` | `poke-gen3-en`, `gen3-en` | `FF` | *Pokémon* Gen 3 English (`0x00=' '`, `0xA1..='0'-'9'`, `0xBB..='A'-'Z'`, `0xD5..='a'-'z'`, `0xFA={SCROLL}`, `0xFB={PAGE}`, `0xFC={CTRL}`, `0xFD={VAR}`, `0xFE=\n`, `0xFF={END}`). |
| `shift-jis` | `shift_jis`, `sjis` | `00` | ASCII + half-width Katakana (`0xA1..=0xDF`) + JIS X 0208 punctuation/Hiragana/Katakana/full-width (`0x8140..=0x8396`) with 2-byte `<$XXXX>` fallback. |
| `capcom-megaman-en` | `megaman-en`, `mmz-en` | `FF` | Capcom *Mega Man Zero* / *Battle Network* English (`0x00=' '`, `0x01='0'`, `0x0B='A'`, `0x25='a'`, `0xFF={END}`). |
| `breath-of-fire-en` | `bof-en` | `00` | Capcom *Breath of Fire* 1/2 English (`0x02=' '`, `0x2A='A'`, `0x48='a'`, `0x00={END}`). |
| `tactics-ogre-en` | `to-en` | `FF` | *Tactics Ogre: The Knight of Lodis* English (`0x00='A'`, `0x1A='a'`, `0x89=' '`, `0xFF={END}`). |
| `metroid-fusion-en` | `metroid-en` | `00FF` | *Metroid Fusion* 16-bit LE English (`0x0040=' '`, `0x0081='A'`, `0x00C1='a'`, `0xFF00={END}`). |
| `utf16-le` | `utf-16le`, `utf16le` | `0000` | Standard UTF-16LE null-terminated Unicode (full BMP decode/encode). |
| `ascii-offset:<delta>` | — | `00` | Dynamic shifted ASCII table (e.g., `ascii-offset:-0x20` maps `' '` → `0x00`, `'A'` → `0x21`). |

---

## Pointer-Table Text Scanning and Replacement

`gbakit text scan` locates contiguous tables of 4-byte Wait State 0 ROM pointers (`0x08xxxxxx`) whose targets decode cleanly under the selected charmap and reach a valid terminator within `DEFAULT_MAX_STRING_LEN` bytes.

```sh
# Discover string pointer tables
gbakit text scan game.gba --table pokemon-gen3-en --min-entries 8 --json

# Extract a raw or BIOS LZ77-compressed string
gbakit text extract game.gba --offset 0x1C582D --table pokemon-gen3-en --json
gbakit text extract game.gba --offset 0x200000 --table ascii --lz77 --json

# Replace a string in place or relocate to free space with automatic pointer patching
gbakit text replace game.gba --offset 0x1C582D --table pokemon-gen3-en \
  --text "HELLO WORLD" -o patched.gba --allow-relocate --json
```

When `--allow-relocate` is enabled and the encoded string exceeds `--capacity` (or the original string length), `gba-text` delegates to `gba_rom::replace_extent_in_rom` to allocate 4-byte-aligned free space (`0xFF` preferred) and rewrite all 4-byte-aligned `0x08xxxxxx` pointers to the old offset.

---

## 16-Bit Huffman Text Codecs

### Intelligent Systems 16-Bit Huffman (*Fire Emblem* GBA Lineage)

- **Tree table (`--tree`):** Contiguous array of 4-byte little-endian nodes `(left: u16, right: u16)`.
- **Root node (`--root`):** Byte offset of the root node inside the tree table (`(root - tree) % 4 == 0`).
- **Node semantics:**
  - `right == 0xFFFF`: leaf node emitting 16-bit symbol `left`:
    - `0x0000`: string terminator.
    - `0x0001..=0x00FF`: single byte `left as u8`.
    - `0x0100..=0xFFFF`: two little-endian bytes `[left as u8, (left >> 8) as u8]`.
  - Otherwise: internal node branching on LSB-first bitstream bits (`0` → `left`, `1` → `right`).
- **Safety:** Bounds-checked on every reachable node; rejects cyclic trees, trees exceeding `65,536` nodes, or depths exceeding `256`.

```sh
gbakit text huffman-extract game.gba --tree 0x15D48C --root 0x161488 --offset 0x162000 --json
gbakit text huffman-replace game.gba --tree 0x15D48C --root 0x161488 --offset 0x162000 \
  --text "New dialogue line" -o patched.gba --allow-relocate --json
```

### Camelot 255-Tree Context-Sensitive Bigram Huffman (*Golden Sun* Lineage)

- **8-byte header (`--trees` when `--offsets` is omitted):**
  - `+0x00`: `tree_data_ptr: u32` (`0x08xxxxxx` pointer to packed tree buffer).
  - `+0x04`: `offset_table_ptr: u32` (`0x08xxxxxx` pointer to `u16` relative offset table).
  - Alternatively, pass `--trees <tree_data_off>` and `--offsets <offset_table_off>` explicitly.
- **Offset table:** Up to 256 little-endian `u16` byte offsets relative to `tree_data_offset`, indexed by the previous decoded character byte `prev` (`0x00` at the start of every string). `0x8000` marks an unused context.
- **Per-context tree (`tree_addr = tree_data_offset + offset_table[prev]`):**
  - **Forward from `tree_addr`:** LSB-first pre-order bitstream (`0` = internal node, `1` = leaf node).
  - **Backward from `tree_addr`:** Reverse-ordered packed 12-bit leaf symbols (3 bytes per 2 leaves).
- **Compressed bitstream:** LSB-first; starts at `prev = 0x00`, decodes `sym: u16` via `trees[prev]`, stops on `sym == 0x0000`, otherwise emits `sym` and updates `prev = (sym & 0xFF) as u8`.

```sh
gbakit text camelot-extract game.gba --trees 0x03842C --offset 0x070000 --json
gbakit text camelot-replace game.gba --trees 0x03842C --offset 0x070000 \
  --text "New text" -o patched.gba --allow-relocate --json
```

---

## 1bpp / 2bpp VWF Font Sheets and Width Tables

`gba-text` supports dumping and replacing 1bpp (2-shade, 8 px/byte) and 2bpp (4-shade, 4 px/byte) bitmap/VWF font glyph tables as PNG or PPM (`P6`) sprite sheets, plus reading and recomputing 1-byte-per-glyph VWF advance width tables.

### Packing Geometry (`FontSheetConfig`)

- **Row stride:** `ceil(glyph_width / pixels_per_byte)` bytes per row (`8` px/byte for 1bpp, `4` px/byte for 2bpp).
- **Bytes per glyph:** `row_bytes * glyph_height`.
- **Bit order:** MSB-first by default; pass `--lsb` for LSB-first glyph packing.
- **Grid layout:** `--cols <N>` glyph columns per row in the output/input image.

### CLI Commands

```sh
# Dump a 2bpp VWF font sheet to PNG
gbakit text font-dump game.gba --offset 0x42D880 --count 256 \
  --width 16 --height 16 --bpp 2 --cols 16 -o font.png --json

# Replace the font sheet in ROM from an edited PNG/PPM
gbakit text font-replace game.gba --offset 0x42D880 --image font_edited.png \
  --count 256 --width 16 --height 16 --bpp 2 --cols 16 -o patched.gba --json

# Read existing VWF advance widths (u8 per glyph)
gbakit text font-widths game.gba --offset 0x42D780 --count 256 --json

# Recompute and patch VWF widths directly from the edited glyph sheet
gbakit text font-widths patched.gba --offset 0x42D780 --count 256 \
  --from-image font_edited.png --width 16 --height 16 --cols 16 --pad 1 \
  -o patched_with_widths.gba --json
```

## See Also

- [How to translate a GBA ROM](../guides/how-to-translate-a-rom.md)
- [CLI Reference](./cli-reference.md)
- [Asset Maps Reference](./asset-maps.md)
