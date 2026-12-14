//! Digital Eclipse 12-byte Master Asset Table parser, validator, symmetric writer,
//! and 0%-FP ROM scanner (`studio.digitaleclipse-asset-table`).
//!
//! ## Ghidra Verification
//! Verified from retail Digital Eclipse GBA decompilation:
//! - *Spyro 2: Season of Flame* (`A2SE-r0-75c1...`): `FUN_08009f74` indexes the 12-byte
//!   master asset table `_DAT_08009ff8 = 0x0817B728` by `id * 12`:
//!   - `+0x00`: `rom_ptr: u32 LE` (GBA ROM bus pointer, strictly increasing)
//!   - `+0x04`: `uncompressed_size: u32 LE` (`4..=2 MiB`)
//!   - `+0x08`: `compression_mode: u32 LE`:
//!     - `0`: raw uncompressed asset (stored byte size == `uncompressed_size`)
//!     - `1`: BIOS RLE (`0x30`) or Huffman (`0x24`/`0x28`) compressed asset
//!     - `2`: BIOS LZ77 (`0x10`) compressed asset whose 24-bit BIOS header size == `uncompressed_size`
//! - Also verified on *Spyro: Attack of the Rhynocs* (`AOWE`), *Tron 2.0: Killer App* (`BTNE`),
//!   *Spyro Superpack* (`B8SE`, sub-ROM at `0x800000`), and *Crash & Spyro Super Pack Volume 2*
//!   (`B52P`).
//!
//! To avoid overlapping with `compress.bios-lz77` / `compress.bios-huffman` / `compress.bios-rle`,
//! the scanner emits the 12-byte master table itself plus merged contiguous spans of raw
//! (`compression_mode == 0`) asset entries.

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_DE_ASSET_TABLE};

/// GBA Wait State 0 ROM bus base address.
pub const ROM_BASE: u32 = 0x0800_0000;
/// Byte stride of one Digital Eclipse master asset table entry.
pub const ENTRY_SIZE: usize = 12;
/// Minimum number of verified entries required for a table match (`0%` FP guard).
pub const MIN_TABLE_ENTRIES: usize = 16;
/// Maximum size of a single asset entry (`2 MiB`).
pub const MAX_ENTRY_SIZE: u32 = 2 * 1024 * 1024;

/// Compression mode field (`+0x08`) of a Digital Eclipse 12-byte asset table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeAssetMode {
    /// Mode `0`: raw uncompressed asset (tile bank, palette, map, or data).
    Raw,
    /// Mode `1`: BIOS RLE (`0x30`) or BIOS Huffman (`0x24`/`0x28`).
    BiosRleOrHuff,
    /// Mode `2`: BIOS LZ77 (`0x10`).
    BiosLz77,
}

impl DeAssetMode {
    const fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Raw),
            1 => Some(Self::BiosRleOrHuff),
            2 => Some(Self::BiosLz77),
            _ => None,
        }
    }

    const fn as_u32(self) -> u32 {
        match self {
            Self::Raw => 0,
            Self::BiosRleOrHuff => 1,
            Self::BiosLz77 => 2,
        }
    }
}

/// One 12-byte entry in a Digital Eclipse Master Asset Table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeAssetEntry {
    /// ROM bus pointer (`0x08xxxxxx`).
    pub rom_ptr: u32,
    /// Uncompressed byte size (also exact stored size when `mode == DeAssetMode::Raw`).
    pub size: u32,
    /// Compression mode (`0`, `1`, or `2`).
    pub mode: DeAssetMode,
}

/// Parsed Digital Eclipse 12-byte Master Asset Table (`studio.digitaleclipse-asset-table`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeAssetTable {
    /// Strictly pointer-ordered asset entries.
    pub entries: Vec<DeAssetEntry>,
    /// Exact consumed byte length (`entries.len() * 12`).
    pub consumed_end: usize,
}

impl DeAssetTable {
    /// Exact consumed byte length of this table.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this table back to its exact original little-endian bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.entries.len() * ENTRY_SIZE);
        for e in &self.entries {
            out.extend_from_slice(&e.rom_ptr.to_le_bytes());
            out.extend_from_slice(&e.size.to_le_bytes());
            out.extend_from_slice(&e.mode.as_u32().to_le_bytes());
        }
        Ok(out)
    }
}

/// Parse and strictly validate a Digital Eclipse 12-byte Master Asset Table slice.
pub fn parse_table(slice: &[u8]) -> Result<DeAssetTable> {
    if slice.len() < MIN_TABLE_ENTRIES * ENTRY_SIZE || !slice.len().is_multiple_of(ENTRY_SIZE) {
        return Err(Error::InvalidField {
            what: "Digital Eclipse asset table length must be >= 16 entries and multiple of 12",
            value: slice.len() as u64,
        });
    }
    let count = slice.len() / ENTRY_SIZE;
    let mut entries = Vec::with_capacity(count);
    let mut prev_ptr = 0u32;
    for i in 0..count {
        let off = i * ENTRY_SIZE;
        let rom_ptr = u32_at(slice, off)?;
        let size = u32_at(slice, off + 4)?;
        let mode_raw = u32_at(slice, off + 8)?;
        if !(ROM_BASE + 0x1000..0x0A00_0000).contains(&rom_ptr) || rom_ptr <= prev_ptr {
            return Err(Error::InvalidField {
                what: "Digital Eclipse asset table pointer invalid or non-monotonic",
                value: rom_ptr as u64,
            });
        }
        if !(4..=MAX_ENTRY_SIZE).contains(&size) {
            return Err(Error::InvalidField {
                what: "Digital Eclipse asset table entry size out of range",
                value: size as u64,
            });
        }
        let mode = DeAssetMode::from_u32(mode_raw).ok_or(Error::InvalidField {
            what: "Digital Eclipse asset table compression mode invalid",
            value: mode_raw as u64,
        })?;
        entries.push(DeAssetEntry {
            rom_ptr,
            size,
            mode,
        });
        prev_ptr = rom_ptr;
    }
    Ok(DeAssetTable {
        consumed_end: slice.len(),
        entries,
    })
}

fn infer_bank_base(table_off: usize, first_ptr: u32, rom_len: usize) -> Option<usize> {
    let rel = first_ptr.checked_sub(ROM_BASE)? as usize;
    // Check 16 MiB bank-switched multicart window first, then 8 MiB 2-in-1 window, then 0.
    if rom_len > 0x0100_0000 && table_off >= 0x0100_0000 && rel < 0x0100_0000 {
        return Some(0x0100_0000);
    }
    if rom_len >= 0x0100_0000 && table_off >= 0x0080_0000 && rel < 0x0080_0000 {
        return Some(0x0080_0000);
    }
    if rel < rom_len {
        Some(0)
    } else {
        None
    }
}

#[inline]
fn matches_bios_header(rom: &[u8], off: usize, mode: DeAssetMode, expected_size: u32) -> bool {
    if off + 4 > rom.len() {
        return false;
    }
    let tag = rom[off];
    let tag_ok = match mode {
        DeAssetMode::BiosLz77 => tag == 0x10,
        DeAssetMode::BiosRleOrHuff => matches!(tag, 0x24 | 0x28 | 0x30),
        DeAssetMode::Raw => false,
    };
    if !tag_ok {
        return false;
    }
    let hdr = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
    (hdr >> 8) == expected_size
}

fn merge_spans(mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if spans.is_empty() {
        return spans;
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut() {
            // Merge exact contiguous or <= 3-byte 4B-aligned padding gaps between raw entries.
            if s <= last.1 + 3 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

/// Scan a GBA ROM for verified Digital Eclipse 12-byte Master Asset Tables (`0%` FP).
///
/// Emits each verified 12-byte table and its merged contiguous spans of uncompressed
/// (`mode == 0`) asset entries, leaving BIOS-compressed entries (`mode == 1 | 2`) to the
/// dedicated BIOS compression scanners.
#[must_use]
pub fn scan_rom(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 0x1000 + MIN_TABLE_ENTRIES * ENTRY_SIZE {
        return Vec::new();
    }

    let mut extents: Vec<DetectedFormatExtent> = Vec::new();
    let mut i = 0x1000usize;

    while i + MIN_TABLE_ENTRIES * ENTRY_SIZE <= n {
        let p0 = u32::from_le_bytes([rom[i], rom[i + 1], rom[i + 2], rom[i + 3]]);
        let s0 = u32::from_le_bytes([rom[i + 4], rom[i + 5], rom[i + 6], rom[i + 7]]);
        let m0_raw = u32::from_le_bytes([rom[i + 8], rom[i + 9], rom[i + 10], rom[i + 11]]);

        if (ROM_BASE + 0x10000..0x0A00_0000).contains(&p0)
            && (4..=MAX_ENTRY_SIZE).contains(&s0)
            && m0_raw <= 2
        {
            let p1 = u32::from_le_bytes([rom[i + 12], rom[i + 13], rom[i + 14], rom[i + 15]]);
            let s1 = u32::from_le_bytes([rom[i + 16], rom[i + 17], rom[i + 18], rom[i + 19]]);
            let m1_raw = u32::from_le_bytes([rom[i + 20], rom[i + 21], rom[i + 22], rom[i + 23]]);

            if p1 > p0 && p1 < 0x0A00_0000 && (4..=MAX_ENTRY_SIZE).contains(&s1) && m1_raw <= 2 {
                if let Some(bank_base) = infer_bank_base(i, p0, n) {
                    let mode0 = DeAssetMode::from_u32(m0_raw).unwrap();
                    let off0 = bank_base + (p0 - ROM_BASE) as usize;
                    let first_ok = match mode0 {
                        DeAssetMode::Raw => {
                            let end0 = p0.saturating_add(s0);
                            p1 == end0 || p1 == ((end0 + 3) & !3)
                        }
                        DeAssetMode::BiosLz77 | DeAssetMode::BiosRleOrHuff => {
                            matches_bios_header(rom, off0, mode0, s0)
                        }
                    };

                    if first_ok {
                        let mut j = i;
                        let mut prev_p = 0u32;
                        let mut cnt = 0usize;
                        let mut bios_ok = 0usize;
                        let mut raw_spans: Vec<(usize, usize)> = Vec::new();

                        while j + ENTRY_SIZE <= n {
                            let pj =
                                u32::from_le_bytes([rom[j], rom[j + 1], rom[j + 2], rom[j + 3]]);
                            let sj = u32::from_le_bytes([
                                rom[j + 4],
                                rom[j + 5],
                                rom[j + 6],
                                rom[j + 7],
                            ]);
                            let mj_raw = u32::from_le_bytes([
                                rom[j + 8],
                                rom[j + 9],
                                rom[j + 10],
                                rom[j + 11],
                            ]);
                            let Some(mj) = DeAssetMode::from_u32(mj_raw) else {
                                break;
                            };
                            if !(ROM_BASE + 0x10000..0x0A00_0000).contains(&pj)
                                || pj <= prev_p
                                || !(4..=MAX_ENTRY_SIZE).contains(&sj)
                            {
                                break;
                            }
                            let Some(rel) = pj.checked_sub(ROM_BASE) else {
                                break;
                            };
                            let offj = bank_base + rel as usize;
                            if offj + 4 > n {
                                break;
                            }
                            match mj {
                                DeAssetMode::Raw => {
                                    let endj = offj.saturating_add(sj as usize);
                                    if endj > n {
                                        break;
                                    }
                                    raw_spans.push((offj, endj));
                                }
                                DeAssetMode::BiosLz77 | DeAssetMode::BiosRleOrHuff => {
                                    if !matches_bios_header(rom, offj, mj, sj) {
                                        break;
                                    }
                                    bios_ok += 1;
                                }
                            }
                            prev_p = pj;
                            cnt += 1;
                            j += ENTRY_SIZE;
                        }

                        // Count strictly contiguous raw transitions as an extra proof when bios_ok < 8.
                        let mut raw_contig = 0usize;
                        for w in raw_spans.windows(2) {
                            if w[1].0 >= w[0].1 && w[1].0 <= w[0].1 + 3 {
                                raw_contig += 1;
                            }
                        }

                        if cnt >= MIN_TABLE_ENTRIES && (bios_ok >= 8 || raw_contig >= 6) {
                            let table_end = i + cnt * ENTRY_SIZE;
                            extents.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_DE_ASSET_TABLE,
                                subkind: "asset_table",
                                offset: i,
                                size: cnt * ENTRY_SIZE,
                            });
                            for (s, e) in merge_spans(raw_spans) {
                                // Never emit a span that overlaps the table itself.
                                if e > s && (e <= i || s >= table_end) {
                                    extents.push(DetectedFormatExtent {
                                        format_id: FORMAT_ID_DE_ASSET_TABLE,
                                        subkind: "raw_asset_span",
                                        offset: s,
                                        size: e - s,
                                    });
                                }
                            }
                            i = table_end;
                            continue;
                        }
                    }
                }
            }
        }
        i += 4;
    }

    extents
}

/// Validate that `(offset, size)` in `rom` is an exact verified extent of a Digital Eclipse
/// 12-byte Master Asset Table (either the table itself or one of its merged raw asset spans).
pub fn validate_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let hits = scan_rom(rom);
    if hits.iter().any(|h| h.offset == offset && h.size == size) {
        Ok(())
    } else {
        Err(Error::InvalidField {
            what: "Digital Eclipse 12-byte asset table extent not found at offset",
            value: offset as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_rom() -> (Vec<u8>, usize, usize, usize, usize) {
        let mut rom = vec![0u8; 0x30000];
        let table_off = 0x10000usize;
        let mut data_off = 0x18000usize;
        let raw_start = data_off;

        // 10 raw entries (256 bytes each, contiguous) + 8 BIOS LZ77 entries (valid 0x10 header)
        for idx in 0..10usize {
            let entry_off = table_off + idx * ENTRY_SIZE;
            let sz = 256u32;
            rom[entry_off..entry_off + 4]
                .copy_from_slice(&(ROM_BASE + data_off as u32).to_le_bytes());
            rom[entry_off + 4..entry_off + 8].copy_from_slice(&sz.to_le_bytes());
            rom[entry_off + 8..entry_off + 12].copy_from_slice(&0u32.to_le_bytes());
            rom[data_off] = (idx as u8).wrapping_add(1);
            data_off += sz as usize;
        }
        let raw_len = data_off - raw_start;

        for idx in 0..8usize {
            let entry_off = table_off + (10 + idx) * ENTRY_SIZE;
            let uncomp_sz = 128u32;
            rom[entry_off..entry_off + 4]
                .copy_from_slice(&(ROM_BASE + data_off as u32).to_le_bytes());
            rom[entry_off + 4..entry_off + 8].copy_from_slice(&uncomp_sz.to_le_bytes());
            rom[entry_off + 8..entry_off + 12].copy_from_slice(&2u32.to_le_bytes());
            let bios_hdr = 0x10u32 | (uncomp_sz << 8);
            rom[data_off..data_off + 4].copy_from_slice(&bios_hdr.to_le_bytes());
            data_off += 64;
        }

        (rom, table_off, 18 * ENTRY_SIZE, raw_start, raw_len)
    }

    #[test]
    fn roundtrip_table_and_scanner() {
        let (rom, table_off, table_len, raw_start, raw_len) = build_synthetic_rom();
        let parsed = parse_table(&rom[table_off..table_off + table_len]).expect("parse table");
        assert_eq!(parsed.entries.len(), 18);
        assert_eq!(
            parsed.to_bytes().expect("to_bytes"),
            rom[table_off..table_off + table_len]
        );

        let hits = scan_rom(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, table_off);
        assert_eq!(hits[0].size, table_len);
        assert_eq!(hits[1].offset, raw_start);
        assert_eq!(hits[1].size, raw_len);

        validate_in_rom(&rom, table_off, table_len).expect("validate table");
        validate_in_rom(&rom, raw_start, raw_len).expect("validate raw span");
    }

    #[test]
    fn rejects_noise() {
        let noise = vec![0xA5u8; 0x20000];
        assert!(scan_rom(&noise).is_empty());
        assert!(parse_table(&noise[..12 * 16]).is_err());
    }
}
