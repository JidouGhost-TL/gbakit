//! Griptonite / BIOS-`0x00` pointer-paired uncompressed tileset/BG and companion
//! palette parser, symmetric writer, and ROM scanner (`studio.griptonite-raw-bg`).
//!
//! Structure:
//! - Descriptor tables (80-byte Griptonite room/scene descriptors or contiguous `u32`
//!   pointer arrays) store adjacent 4-byte-aligned GBA ROM pointer pairs `(p0, p1)`.
//! - At `off0 = p0 - 0x0800_0000`:
//!   - 4-byte GBA BIOS-compatible raw header: `u8 compression_type == 0x00`,
//!     little-endian `u24 payload_size = hdr >> 8` (`128..=0x20_0000`, 4-byte aligned).
//!   - `payload_size` uncompressed bytes (4bpp/8bpp tiles, tilemaps, or palettes),
//!     4-byte padded so `ALIGN4(off0 + 4 + payload_size) == off1`.
//! - Optional companion BGR555 palette at `off1 = p1 - 0x0800_0000`:
//!   - When the descriptor continues with `(p2 == 0, p3)` where `p3 - p1` is `0x20`
//!     (16 colors) or `0x200` (256 colors), every `u16` color has bit 15 clear
//!     (`< 0x8000`), and at least 2 distinct colors are present.

use std::collections::{BTreeMap, HashSet};

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_RAW_BG};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Minimum ROM bus address for raw-BG asset payloads (past code/header region).
const MIN_PAYLOAD_VA: u32 = 0x0804_0000;
/// Upper bound of the descriptor/pointer-table scan window (first 4 MiB).
const DESCRIPTOR_SCAN_LIMIT: usize = 0x0040_0000;
/// Minimum payload byte length (`128` bytes).
pub const MIN_PAYLOAD_SIZE: usize = 128;
/// Maximum payload byte length (`2 MiB`).
pub const MAX_PAYLOAD_SIZE: usize = 0x0020_0000;
/// 16-color GBA BGR555 palette byte length.
pub const PALETTE_16_BYTES: usize = 0x20;
/// 256-color GBA BGR555 palette byte length.
pub const PALETTE_256_BYTES: usize = 0x200;

/// Metadata for a single detected `studio.griptonite-raw-bg` entry in a ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteRawBgEntry {
    /// ROM offset of the `(p0, p1)` pointer pair in the descriptor table.
    pub table_offset: usize,
    /// ROM offset of the 4-byte `0x00` BIOS-style header (`p0 - 0x0800_0000`).
    pub offset: usize,
    /// Raw 32-bit little-endian header word (`(payload_size << 8) | 0x00`).
    pub header_u32: u32,
    /// ROM offset of the raw payload bytes (`offset + 4`).
    pub payload_offset: usize,
    /// Exact payload byte length (`header_u32 >> 8`).
    pub payload_size: usize,
    /// 4-byte-aligned end offset of the raw blob (`p1 - 0x0800_0000`).
    pub aligned_end: usize,
    /// Optional ROM offset of the verified companion BGR555 palette (`aligned_end`).
    pub pal_offset: Option<usize>,
    /// Byte length of the verified companion BGR555 palette (`0`, `32`, or `512`).
    pub pal_size: usize,
}

/// Parsed `studio.griptonite-raw-bg` blob (4-byte raw header + uncompressed payload +
/// optional trailing 32-byte or 512-byte BGR555 companion palette).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteRawBg {
    /// Raw 32-bit little-endian header word (`(payload.len() << 8) | 0x00`).
    pub header_u32: u32,
    /// Raw uncompressed payload bytes.
    pub payload: Vec<u8>,
    /// Optional contiguous BGR555 companion palette (`32` or `512` bytes).
    pub palette: Option<Vec<u8>>,
    /// Exact consumed byte length (`4 + payload.len() + align_pad + palette.len()`).
    pub consumed_end: usize,
}

impl GriptoniteRawBg {
    /// Exact consumed byte length of this asset.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode the optional companion BGR555 palette into RGB888 triples.
    pub fn palette_rgb888(&self) -> Result<Option<Vec<(u8, u8, u8)>>> {
        match &self.palette {
            Some(pal) => bgr555_to_rgb888(pal).map(Some),
            None => Ok(None),
        }
    }

    /// Serialize back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let sz = self.payload.len();
        if !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&sz) || (sz & 3) != 0 {
            return Err(Error::InvalidField {
                what: "griptonite raw-bg payload size",
                value: sz as u64,
            });
        }
        let expected_hdr = (sz as u32) << 8;
        if self.header_u32 != expected_hdr {
            return Err(Error::InvalidField {
                what: "griptonite raw-bg header mismatch",
                value: self.header_u32 as u64,
            });
        }
        let pal_len = self.palette.as_ref().map_or(0, Vec::len);
        if pal_len != 0 && pal_len != PALETTE_16_BYTES && pal_len != PALETTE_256_BYTES {
            return Err(Error::InvalidField {
                what: "griptonite raw-bg companion palette length",
                value: pal_len as u64,
            });
        }
        let total = 4usize
            .checked_add(sz)
            .and_then(|v| v.checked_add(pal_len))
            .ok_or(Error::InvalidField {
                what: "griptonite raw-bg serialized size overflow",
                value: sz as u64,
            })?;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.header_u32.to_le_bytes());
        out.extend_from_slice(&self.payload);
        if let Some(pal) = &self.palette {
            out.extend_from_slice(pal);
        }
        Ok(out)
    }
}

/// Decode a little-endian GBA BGR555 palette slice into `(r, g, b)` RGB888 triples.
pub fn bgr555_to_rgb888(pal_bytes: &[u8]) -> Result<Vec<(u8, u8, u8)>> {
    if !pal_bytes.len().is_multiple_of(2) {
        return Err(Error::InvalidField {
            what: "BGR555 palette byte length must be even",
            value: pal_bytes.len() as u64,
        });
    }
    let count = pal_bytes.len() / 2;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let c = u16_at(pal_bytes, i * 2)?;
        let r = (((c & 0x1F) as u32) * 255 / 31) as u8;
        let g = ((((c >> 5) & 0x1F) as u32) * 255 / 31) as u8;
        let b = ((((c >> 10) & 0x1F) as u32) * 255 / 31) as u8;
        out.push((r, g, b));
    }
    Ok(out)
}

/// Returns `true` if `buf[off..off + byte_len]` is a valid 16-color or 256-color
/// GBA BGR555 palette (bit 15 clear on every entry, `>= 2` distinct colors).
#[must_use]
pub fn is_valid_bgr555_palette(buf: &[u8], off: usize, byte_len: usize) -> bool {
    if byte_len != PALETTE_16_BYTES && byte_len != PALETTE_256_BYTES {
        return false;
    }
    let Some(end) = off.checked_add(byte_len) else {
        return false;
    };
    let Some(slice) = buf.get(off..end) else {
        return false;
    };
    let mut distinct = HashSet::new();
    for &chunk in slice.as_chunks::<2>().0 {
        let c = u16::from_le_bytes(chunk);
        if c >= 0x8000 {
            return false;
        }
        distinct.insert(c);
    }
    distinct.len() >= 2
}

/// Reject all-`0x00` or all-`0xFF` padding blobs by sampling up to 64 positions.
#[must_use]
fn is_nontrivial(buf: &[u8]) -> bool {
    let Some(&first) = buf.first() else {
        return false;
    };
    if first != 0x00 && first != 0xFF {
        return true;
    }
    let step = (buf.len() / 64).max(1);
    let mut idx = 0usize;
    while idx < buf.len() {
        if buf[idx] != first {
            return true;
        }
        idx = match idx.checked_add(step) {
            Some(next) => next,
            None => break,
        };
    }
    false
}

/// Returns `true` if any of the first 4 little-endian `u32` words looks like a GBA
/// ROM (`0x0800_0000..0x0A00_0000`), EWRAM (`0x0200_0000..0x0204_0000`), or IWRAM
/// (`0x0300_0000..0x0300_8000`) pointer (rejects C-struct / vtable false positives).
#[must_use]
fn has_gba_pointer_in_head(payload: &[u8]) -> bool {
    let Some(head) = payload.get(..16) else {
        return true;
    };
    for &chunk in head.as_chunks::<4>().0 {
        let w = u32::from_le_bytes(chunk);
        let is_rom = (0x0800_0000..0x0A00_0000).contains(&w);
        let is_ewram = (0x0200_0000..0x0204_0000).contains(&w);
        let is_iwram = (0x0300_0000..0x0300_8000).contains(&w);
        if is_rom || is_ewram || is_iwram {
            return true;
        }
    }
    false
}

/// Parse a standalone `studio.griptonite-raw-bg` slice (4-byte `0x00` BIOS-style header,
/// uncompressed payload, and optional trailing 32-byte or 512-byte BGR555 palette).
pub fn parse(slice: &[u8]) -> Result<GriptoniteRawBg> {
    if slice.len() < 4 + MIN_PAYLOAD_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4 + MIN_PAYLOAD_SIZE,
            available: slice.len(),
        });
    }
    let hdr = u32_at(slice, 0)?;
    if (hdr & 0xFF) != 0 {
        return Err(Error::InvalidField {
            what: "griptonite raw-bg compression type must be 0x00",
            value: (hdr & 0xFF) as u64,
        });
    }
    let sz = (hdr >> 8) as usize;
    if !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&sz) || (sz & 3) != 0 {
        return Err(Error::InvalidField {
            what: "griptonite raw-bg payload size",
            value: sz as u64,
        });
    }
    let payload_end = 4usize.checked_add(sz).ok_or(Error::InvalidField {
        what: "griptonite raw-bg payload end overflow",
        value: sz as u64,
    })?;
    let aligned_end = align_up_4(payload_end);
    if aligned_end > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: aligned_end,
            available: slice.len(),
        });
    }
    let payload = &slice[4..payload_end];
    if has_gba_pointer_in_head(payload) {
        return Err(Error::InvalidField {
            what: "griptonite raw-bg payload head contains GBA pointer",
            value: 0,
        });
    }
    let sample_len = sz.min(4096);
    if !is_nontrivial(&payload[..sample_len]) {
        return Err(Error::InvalidField {
            what: "griptonite raw-bg payload is trivial padding",
            value: sz as u64,
        });
    }

    let rem = slice.len() - aligned_end;
    let (palette, consumed_end) = if (rem == PALETTE_16_BYTES || rem == PALETTE_256_BYTES)
        && is_valid_bgr555_palette(slice, aligned_end, rem)
    {
        (Some(slice[aligned_end..aligned_end + rem].to_vec()), aligned_end + rem)
    } else {
        (None, aligned_end)
    };

    Ok(GriptoniteRawBg {
        header_u32: hdr,
        payload: payload.to_vec(),
        palette,
        consumed_end,
    })
}

/// Detect all verified `studio.griptonite-raw-bg` pointer-paired uncompressed assets
/// and optional companion BGR555 palettes in `rom`.
#[must_use]
pub fn detect_griptonite_raw_bg(rom: &[u8]) -> Vec<GriptoniteRawBgEntry> {
    let n = rom.len();
    if n < 8 {
        return Vec::new();
    }
    let end_addr = (ROM_BASE as u64).saturating_add(n as u64);
    let scan_limit = (n - 8).min(DESCRIPTOR_SCAN_LIMIT);
    let word_count = (scan_limit / 4).saturating_add(2).min(n / 4);
    if word_count < 2 {
        return Vec::new();
    }

    let mut by_o0: BTreeMap<usize, GriptoniteRawBgEntry> = BTreeMap::new();

    for i in 0..(word_count - 1) {
        let Some(p0) = read_u32_le(rom, i * 4) else {
            continue;
        };
        if p0 < MIN_PAYLOAD_VA || (p0 as u64) >= end_addr || (p0 & 3) != 0 {
            continue;
        }
        let Some(p1) = read_u32_le(rom, (i + 1) * 4) else {
            continue;
        };
        if p1 <= p0 || (p1 as u64) >= end_addr || (p1 & 3) != 0 {
            continue;
        }
        let diff = p1 - p0;
        if !(68..=0x0020_0004).contains(&diff) {
            continue;
        }

        let o0 = (p0 - ROM_BASE) as usize;
        let o1 = (p1 - ROM_BASE) as usize;
        let Some(hdr) = read_u32_le(rom, o0) else {
            continue;
        };
        if (hdr & 0xFF) != 0 {
            continue;
        }
        let sz = (hdr >> 8) as usize;
        if !(MIN_PAYLOAD_SIZE..=MAX_PAYLOAD_SIZE).contains(&sz) || (sz & 3) != 0 {
            continue;
        }
        let Some(payload_end) = o0.checked_add(4).and_then(|v| v.checked_add(sz)) else {
            continue;
        };
        if align_up_4(payload_end) != o1 || payload_end > n {
            continue;
        }
        let Some(payload) = rom.get(o0 + 4..payload_end) else {
            continue;
        };
        if has_gba_pointer_in_head(payload) {
            continue;
        }
        let sample_len = sz.min(4096);
        if !is_nontrivial(&payload[..sample_len]) {
            continue;
        }

        let mut pal_offset = None;
        let mut pal_size = 0usize;
        if i + 3 < word_count {
            if let (Some(p2), Some(p3)) = (read_u32_le(rom, (i + 2) * 4), read_u32_le(rom, (i + 3) * 4)) {
                if p2 == 0 && (p3 as u64) <= end_addr {
                    if let Some(pal_diff) = p3.checked_sub(p1) {
                        let pal_len = pal_diff as usize;
                        if (pal_len == PALETTE_16_BYTES || pal_len == PALETTE_256_BYTES)
                            && is_valid_bgr555_palette(rom, o1, pal_len)
                        {
                            pal_offset = Some(o1);
                            pal_size = pal_len;
                        }
                    }
                }
            }
        }

        let replace = by_o0
            .get(&o0)
            .is_none_or(|prev| pal_size > prev.pal_size);
        if replace {
            by_o0.insert(
                o0,
                GriptoniteRawBgEntry {
                    table_offset: i * 4,
                    offset: o0,
                    header_u32: hdr,
                    payload_offset: o0 + 4,
                    payload_size: sz,
                    aligned_end: o1,
                    pal_offset,
                    pal_size,
                },
            );
        }
    }

    let entries: Vec<GriptoniteRawBgEntry> = by_o0.into_values().collect();
    let has_pal512 = entries.iter().any(|e| e.pal_size == PALETTE_256_BYTES);
    if entries.len() < 2 && !has_pal512 {
        return Vec::new();
    }
    entries
}

/// Scan a GBA ROM image for verified `studio.griptonite-raw-bg` assets.
#[must_use]
pub fn scan_griptonite_raw_bg(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let entries = detect_griptonite_raw_bg(rom);
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(base_size) = entry.aligned_end.checked_sub(entry.offset) else {
            continue;
        };
        let Some(total_size) = base_size.checked_add(entry.pal_size) else {
            continue;
        };
        if entry
            .offset
            .checked_add(total_size)
            .is_none_or(|end| end > rom.len())
        {
            continue;
        }
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_GRIPTONITE_RAW_BG,
            subkind: if entry.pal_size > 0 {
                "griptonite_raw_bg_pal"
            } else {
                "griptonite_raw_bg"
            },
            offset: entry.offset,
            size: total_size,
        });
    }
    out
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let bytes: [u8; 4] = buf.get(off..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_nontrivial_payload(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| seed.wrapping_add((i as u8).wrapping_mul(17)).wrapping_add(1))
            .collect()
    }

    fn make_valid_bgr555_palette(colors: usize) -> Vec<u8> {
        let mut pal = Vec::with_capacity(colors * 2);
        for i in 0..colors {
            let c: u16 = ((i as u16) * 7) & 0x7FFF;
            pal.extend_from_slice(&c.to_le_bytes());
        }
        pal
    }

    #[test]
    fn detects_and_roundtrips_griptonite_scene_with_512b_palette() {
        let mut rom = vec![0u8; 0x5_0000];
        let payload = make_nontrivial_payload(512, 0x11);
        let pal = make_valid_bgr555_palette(256);

        let blob_off = 0x4_1000usize;
        let pal_off = blob_off + 4 + payload.len();
        let next_off = pal_off + pal.len();

        let hdr = (payload.len() as u32) << 8;
        rom[blob_off..blob_off + 4].copy_from_slice(&hdr.to_le_bytes());
        rom[blob_off + 4..pal_off].copy_from_slice(&payload);
        rom[pal_off..next_off].copy_from_slice(&pal);

        // 4-word Griptonite scene descriptor at 0x1000: (p0, p1, 0, p1 + 0x200)
        let tbl = 0x1000usize;
        rom[tbl..tbl + 4].copy_from_slice(&(ROM_BASE + blob_off as u32).to_le_bytes());
        rom[tbl + 4..tbl + 8].copy_from_slice(&(ROM_BASE + pal_off as u32).to_le_bytes());
        rom[tbl + 8..tbl + 12].copy_from_slice(&0u32.to_le_bytes());
        rom[tbl + 12..tbl + 16].copy_from_slice(&(ROM_BASE + next_off as u32).to_le_bytes());

        let found = scan_griptonite_raw_bg(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_GRIPTONITE_RAW_BG);
        assert_eq!(found[0].subkind, "griptonite_raw_bg_pal");
        assert_eq!(found[0].offset, blob_off);
        assert_eq!(found[0].size, 4 + 512 + 512);

        let slice = &rom[found[0].offset..found[0].offset + found[0].size];
        let parsed = parse(slice).expect("valid raw-bg + palette");
        assert_eq!(parsed.payload, payload);
        assert_eq!(parsed.palette.as_deref(), Some(pal.as_slice()));
        assert_eq!(parsed.consumed_end(), slice.len());
        assert_eq!(parsed.to_bytes().unwrap(), slice);
        let rgb = parsed.palette_rgb888().unwrap().unwrap();
        assert_eq!(rgb.len(), 256);
    }

    #[test]
    fn detects_pointer_array_pair_and_rejects_single_unpaired_blob() {
        let mut rom = vec![0u8; 0x5_0000];
        let p_a = make_nontrivial_payload(256, 0x21);
        let p_b = make_nontrivial_payload(384, 0x41);

        let off_a = 0x4_2000usize;
        let off_b = off_a + 4 + p_a.len();
        let off_c = off_b + 4 + p_b.len();

        rom[off_a..off_a + 4].copy_from_slice(&((p_a.len() as u32) << 8).to_le_bytes());
        rom[off_a + 4..off_b].copy_from_slice(&p_a);

        // Only 1 blob without 512B palette -> must be rejected by ROM-level gate
        let tbl = 0x2000usize;
        rom[tbl..tbl + 4].copy_from_slice(&(ROM_BASE + off_a as u32).to_le_bytes());
        rom[tbl + 4..tbl + 8].copy_from_slice(&(ROM_BASE + off_b as u32).to_le_bytes());
        assert!(scan_griptonite_raw_bg(&rom).is_empty());

        // Add second contiguous blob -> passes ROM-level gate (>= 2 blobs)
        rom[off_b..off_b + 4].copy_from_slice(&((p_b.len() as u32) << 8).to_le_bytes());
        rom[off_b + 4..off_c].copy_from_slice(&p_b);
        rom[tbl + 8..tbl + 12].copy_from_slice(&(ROM_BASE + off_c as u32).to_le_bytes());

        let found = scan_griptonite_raw_bg(&rom);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].offset, off_a);
        assert_eq!(found[0].size, 4 + 256);
        assert_eq!(found[1].offset, off_b);
        assert_eq!(found[1].size, 4 + 384);
        for ext in &found {
            let slice = &rom[ext.offset..ext.offset + ext.size];
            let parsed = parse(slice).unwrap();
            assert_eq!(parsed.to_bytes().unwrap(), slice);
        }
    }

    #[test]
    fn rejects_vtable_pointers_and_trivial_padding() {
        let mut rom = vec![0u8; 0x5_0000];
        let off_a = 0x4_3000usize;
        let off_b = off_a + 4 + 256;
        let off_c = off_b + 4 + 256;

        // Blob A has a GBA ROM pointer in its first 16 bytes (C-struct / vtable FP)
        rom[off_a..off_a + 4].copy_from_slice(&(256u32 << 8).to_le_bytes());
        rom[off_a + 4..off_a + 8].copy_from_slice(&0x0804_1234u32.to_le_bytes());
        rom[off_a + 8..off_b].fill(0x55);

        // Blob B is all-0xFF trivial padding
        rom[off_b..off_b + 4].copy_from_slice(&(256u32 << 8).to_le_bytes());
        rom[off_b + 4..off_c].fill(0xFF);

        let tbl = 0x3000usize;
        rom[tbl..tbl + 4].copy_from_slice(&(ROM_BASE + off_a as u32).to_le_bytes());
        rom[tbl + 4..tbl + 8].copy_from_slice(&(ROM_BASE + off_b as u32).to_le_bytes());
        rom[tbl + 8..tbl + 12].copy_from_slice(&(ROM_BASE + off_c as u32).to_le_bytes());

        assert!(scan_griptonite_raw_bg(&rom).is_empty());
        assert!(parse(&rom[off_a..off_b]).is_err());
        assert!(parse(&rom[off_b..off_c]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 12]).is_err());
    }
}
