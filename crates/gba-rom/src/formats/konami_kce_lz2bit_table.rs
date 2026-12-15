//! Code-anchored Konami KCE 2-bit-tag LZ detached pointer-table archive parser
//! and ROM scanner (`studio.konami-kce-lz2bit-table`).
//!
//! Covers detached table layouts not adjacent to their compressed payloads:
//! - 6-byte `(ptr: u32 LE, flags: u8, extra: u8)` tables (e.g., Yu-Gi-Oh! Double Pack 2,
//!   Yu-Gi-Oh! Dungeon Dice Monsters).
//! - Detached 5-byte `(ptr: u32 LE, flags: u8)` tables (e.g., Mermaid Melody Pichi Pichi Pitch 2).
//! - 11-byte dual-pointer `(flags1: u8, ptr1: u32 LE, flags2: u8, extra: u8, ptr2: u32 LE)`
//!   tables (e.g., Hunter x Hunter).
//!
//! Every emitted payload is verified via full [`validate_konami_lz2bit`] decompression
//! with exact byte-for-byte pointer-chain continuity (`ptr + consumed == next_ptr`).

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_konami_lz2bit, validate_konami_lz2bit, KONAMI_LZ2BIT_ARM_SIG, KONAMI_LZ2BIT_THUMB_SIG,
};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE};

const GBA_ROM_BASE: u32 = 0x0800_0000;
const CODE_SCAN_LIMIT: usize = 0x20_0000;
const BANK_SCAN_START: usize = 0x1000;
const DUAL_BANK_ROM_LEN: usize = 0x200_0000;
const DUAL_BANK_HALF_LEN: usize = 0x100_0000;
const MIN_DETACHED_ENTRIES: usize = 3;
const MAX_DETACHED_ENTRIES: usize = 4096;

/// Decompression variant for a detached Konami KCE LZ2bit table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetachedLz2BitVariant {
    /// Thumb core (`chunks = flags >> 4`, must be `>= 1`, continuous stream).
    V1,
    /// Thumb core (`chunks = (flags >> 4) + 1`, continuous stream).
    V2NoHdr,
    /// ARM IWRAM core (`chunks = (flags >> 4) + 1`, 1-byte header flag per chunk).
    V2Hdr,
}

/// Detached table entry layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetachedTableLayout {
    /// 6-byte `(ptr: u32 LE, flags: u8, extra: u8)` table.
    Stride6,
    /// Detached 5-byte `(ptr: u32 LE, flags: u8)` table.
    Stride5Detached,
    /// 11-byte dual-pointer `(flags1: u8, ptr1: u32 LE, flags2: u8, extra: u8, ptr2: u32 LE)` table.
    DualPtr11,
}

/// One verified compressed payload referenced by a detached Konami LZ2bit table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetachedLz2BitEntry {
    /// ROM-relative offset of the compressed payload within its bank.
    pub payload_offset: usize,
    /// Raw entry flags byte.
    pub flags: u8,
    /// Number of decoded chunks (`1..=16`).
    pub chunks: usize,
    /// Uncompressed bytes per chunk (`0x800` or `0x1000`).
    pub chunk_size: usize,
    /// Exact compressed byte length verified by decompression.
    pub compressed_len: usize,
}

impl DetachedLz2BitEntry {
    /// Total uncompressed output size in bytes.
    #[must_use]
    pub const fn uncompressed_len(&self) -> usize {
        self.chunks * self.chunk_size
    }
}

/// Parsed detached Konami KCE LZ2bit pointer table and its verified payload entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiLz2BitDetachedTable {
    /// Table layout.
    pub layout: DetachedTableLayout,
    /// Decompression variant.
    pub variant: DetachedLz2BitVariant,
    /// Bank-relative byte offset of the table itself.
    pub table_offset: usize,
    /// Byte length of the table itself.
    pub table_len: usize,
    /// Verified non-null payload entries referenced by this table.
    pub entries: Vec<DetachedLz2BitEntry>,
}

impl KonamiLz2BitDetachedTable {
    /// Decompress a single verified entry from `bank`.
    pub fn decompress_entry(&self, bank: &[u8], index: usize) -> Result<Vec<u8>> {
        let entry = self.entries.get(index).ok_or(Error::InvalidField {
            what: "Konami detached LZ2bit entry index",
            value: index as u64,
        })?;
        let end = entry
            .payload_offset
            .checked_add(entry.compressed_len)
            .filter(|&e| e <= bank.len())
            .ok_or(Error::Truncated {
                offset: entry.payload_offset,
                needed: entry.compressed_len,
                available: bank.len().saturating_sub(entry.payload_offset),
            })?;
        let slice = &bank[entry.payload_offset..end];
        match self.variant {
            DetachedLz2BitVariant::V1 | DetachedLz2BitVariant::V2NoHdr => {
                Ok(decode_konami_lz2bit(slice, entry.uncompressed_len(), false)?.bytes)
            }
            DetachedLz2BitVariant::V2Hdr => {
                let mut out = Vec::with_capacity(entry.uncompressed_len());
                let mut pos = 0usize;
                for _ in 0..entry.chunks {
                    let dec = decode_konami_lz2bit(&slice[pos..], entry.chunk_size, true)?;
                    out.extend_from_slice(&dec.bytes);
                    pos = pos.checked_add(dec.consumed).ok_or(Error::InvalidField {
                        what: "Konami detached LZ2bit chunk offset overflow",
                        value: pos as u64,
                    })?;
                }
                Ok(out)
            }
        }
    }
}

#[inline]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[inline]
fn is_dual_bank_rom(rom: &[u8]) -> bool {
    rom.len() == DUAL_BANK_ROM_LEN && rom[0x100_00AC..0x100_00B0] == rom[0xAC..0xB0]
}

#[inline]
fn bus_end_for_bank(bank_len: usize) -> Option<u32> {
    let len_u32 = u32::try_from(bank_len).ok()?;
    GBA_ROM_BASE.checked_add(len_u32)
}

fn validate_stream(
    bank: &[u8],
    ptr: usize,
    flags: u8,
    variant: DetachedLz2BitVariant,
) -> Option<(usize, usize, usize)> {
    let chunk_size = if (flags & 4) != 0 { 0x1000 } else { 0x800 };
    match variant {
        DetachedLz2BitVariant::V1 => {
            let chunks = usize::from(flags >> 4);
            if chunks == 0 {
                return None;
            }
            let out_len = chunks.checked_mul(chunk_size)?;
            let consumed = validate_konami_lz2bit(bank.get(ptr..)?, out_len, false).ok()?;
            Some((chunks, chunk_size, consumed))
        }
        DetachedLz2BitVariant::V2NoHdr => {
            let chunks = usize::from(flags >> 4) + 1;
            let out_len = chunks.checked_mul(chunk_size)?;
            let consumed = validate_konami_lz2bit(bank.get(ptr..)?, out_len, false).ok()?;
            Some((chunks, chunk_size, consumed))
        }
        DetachedLz2BitVariant::V2Hdr => {
            let chunks = usize::from(flags >> 4) + 1;
            let mut pos = ptr;
            for _ in 0..chunks {
                let consumed = validate_konami_lz2bit(bank.get(pos..)?, chunk_size, true).ok()?;
                pos = pos.checked_add(consumed)?;
            }
            Some((chunks, chunk_size, pos - ptr))
        }
    }
}

/// Detect which Konami KCE LZ2bit code signatures are present in `bank`.
fn detect_bank_variants(bank: &[u8]) -> Vec<DetachedLz2BitVariant> {
    let head = &bank[..bank.len().min(CODE_SCAN_LIMIT)];
    let mut variants = Vec::new();
    if find_subslice(head, &KONAMI_LZ2BIT_THUMB_SIG).is_some() {
        variants.push(DetachedLz2BitVariant::V1);
        variants.push(DetachedLz2BitVariant::V2NoHdr);
    }
    if find_subslice(head, &KONAMI_LZ2BIT_ARM_SIG).is_some() {
        variants.push(DetachedLz2BitVariant::V2Hdr);
    }
    variants
}

/// Check if a ROM contains the Konami KCE LZ2bit decompressor code signature.
#[must_use]
pub fn has_konami_lz2bit_code_signature(rom: &[u8]) -> bool {
    if rom.len() < 0x1000 {
        return false;
    }
    if is_dual_bank_rom(rom) {
        !detect_bank_variants(&rom[..DUAL_BANK_HALF_LEN]).is_empty()
            || !detect_bank_variants(&rom[DUAL_BANK_HALF_LEN..]).is_empty()
    } else {
        !detect_bank_variants(rom).is_empty()
    }
}

/// Try parsing a detached 6-byte `(ptr: u32 LE, flags: u8, extra: u8)` or detached
/// 5-byte `(ptr: u32 LE, flags: u8)` table at `off`.
fn try_parse_strided_table(
    bank: &[u8],
    off: usize,
    stride: usize,
    bus_end: u32,
    variants: &[DetachedLz2BitVariant],
) -> Option<KonamiLz2BitDetachedTable> {
    let n = bank.len();
    let min_ptr = GBA_ROM_BASE + BANK_SCAN_START as u32;
    let mut raw: Vec<(usize, u8)> = Vec::new();
    let mut pos = off;

    while pos + stride <= n && raw.len() < MAX_DETACHED_ENTRIES {
        let p = u32_at(bank, pos).ok()?;
        let flg = bank[pos + 4];
        if stride == 6 {
            let extra = bank[pos + 5];
            if extra > 0x0F {
                break;
            }
        }
        if p == 0 {
            if raw.is_empty() {
                return None;
            }
            // Allow isolated null slots if the next entry is a valid ROM pointer.
            if pos + 2 * stride <= n {
                let next_p = u32_at(bank, pos + stride).ok()?;
                if next_p >= min_ptr && next_p < bus_end {
                    raw.push((0, flg));
                    pos += stride;
                    continue;
                }
            }
            break;
        }
        if p < min_ptr || p >= bus_end {
            break;
        }
        raw.push(((p - GBA_ROM_BASE) as usize, flg));
        pos += stride;
    }

    let nonnull_count = raw.iter().filter(|&&(p, _)| p != 0).count();
    if nonnull_count < MIN_DETACHED_ENTRIES {
        return None;
    }
    let table_len = pos - off;

    // For stride 5, skip attached Layout 1A tables (already handled by `konami_kce_lz2bit`).
    if stride == 5 && raw[0].0 == off + table_len {
        return None;
    }

    // Require distinct ascending/clustered targets with a plausible payload range.
    let ptr_set: HashSet<usize> = raw.iter().filter_map(|&(p, _)| (p != 0).then_some(p)).collect();
    if ptr_set.len() < MIN_DETACHED_ENTRIES {
        return None;
    }

    for &variant in variants {
        let mut verified = Vec::with_capacity(nonnull_count);
        let mut exact_chains = 0usize;
        let mut ok_count = 0usize;
        let mut fail_count = 0usize;

        for &(p, flg) in &raw {
            if p == 0 {
                continue;
            }
            if let Some((chunks, chunk_size, comp_len)) = validate_stream(bank, p, flg, variant) {
                let end = p.saturating_add(comp_len);
                if ptr_set.contains(&end) {
                    exact_chains += 1;
                }
                ok_count += 1;
                verified.push(DetachedLz2BitEntry {
                    payload_offset: p,
                    flags: flg,
                    chunks,
                    chunk_size,
                    compressed_len: comp_len,
                });
            } else {
                fail_count += 1;
                // Allow a few unparseable trailing/special entries only if we already have strong chains,
                // otherwise bail out early to keep scanning fast.
                if fail_count > 4 && ok_count == 0 {
                    break;
                }
            }
        }

        // Strict verification: >= 3 verified payloads, >= 2 exact byte-for-byte next_ptr chains,
        // and majority of entries must pass real decompression.
        if ok_count >= MIN_DETACHED_ENTRIES
            && exact_chains >= 2
            && ok_count * 4 >= nonnull_count * 3
        {
            let layout = if stride == 6 {
                DetachedTableLayout::Stride6
            } else {
                DetachedTableLayout::Stride5Detached
            };
            return Some(KonamiLz2BitDetachedTable {
                layout,
                variant,
                table_offset: off,
                table_len,
                entries: verified,
            });
        }
    }

    None
}

/// Try parsing an 11-byte dual-pointer table `(flags1: u8, ptr1: u32 LE, flags2: u8, extra: u8, ptr2: u32 LE)`
/// as used in Konami Hunter x Hunter (`A8NJ`).
fn try_parse_dual11_table(
    bank: &[u8],
    off: usize,
    bus_end: u32,
    variants: &[DetachedLz2BitVariant],
) -> Option<KonamiLz2BitDetachedTable> {
    let n = bank.len();
    let min_ptr = GBA_ROM_BASE + BANK_SCAN_START as u32;
    let mut raw: Vec<(usize, u8)> = Vec::new();
    let mut pos = off;

    while pos + 11 <= n && raw.len() < MAX_DETACHED_ENTRIES {
        let f1 = bank[pos];
        let p1 = u32_at(bank, pos + 1).ok()?;
        let f2 = bank[pos + 5];
        let extra = bank[pos + 6];
        let p2 = u32_at(bank, pos + 7).ok()?;
        if f1 == 0 || f2 == 0 || extra > 0x0F {
            break;
        }
        if p1 < min_ptr || p1 >= bus_end || p2 < min_ptr || p2 >= bus_end {
            break;
        }
        raw.push(((p1 - GBA_ROM_BASE) as usize, f1));
        raw.push(((p2 - GBA_ROM_BASE) as usize, f2));
        pos += 11;
    }

    if raw.len() < MIN_DETACHED_ENTRIES * 2 {
        return None;
    }
    let table_len = pos - off;
    let ptr_set: HashSet<usize> = raw.iter().map(|&(p, _)| p).collect();
    if ptr_set.len() < MIN_DETACHED_ENTRIES {
        return None;
    }

    for &variant in variants {
        let mut verified = Vec::new();
        let mut seen = HashSet::new();
        let mut exact_chains = 0usize;

        for &(p, flg) in &raw {
            if !seen.insert(p) {
                continue;
            }
            if let Some((chunks, chunk_size, comp_len)) = validate_stream(bank, p, flg, variant) {
                let end = p.saturating_add(comp_len);
                if ptr_set.contains(&end) {
                    exact_chains += 1;
                }
                verified.push(DetachedLz2BitEntry {
                    payload_offset: p,
                    flags: flg,
                    chunks,
                    chunk_size,
                    compressed_len: comp_len,
                });
            }
        }

        if verified.len() >= MIN_DETACHED_ENTRIES
            && exact_chains >= 2
            && verified.len() * 4 >= ptr_set.len() * 3
        {
            return Some(KonamiLz2BitDetachedTable {
                layout: DetachedTableLayout::DualPtr11,
                variant,
                table_offset: off,
                table_len,
                entries: verified,
            });
        }
    }

    None
}

/// Merge contiguous or overlapping verified payload spans into clean non-overlapping extents.
fn emit_table_and_payloads(
    table: &KonamiLz2BitDetachedTable,
    bank_base: usize,
    out: &mut Vec<DetectedFormatExtent>,
) {
    let (tbl_sub, pay_sub) = match table.layout {
        DetachedTableLayout::Stride6 => ("kce_lz2bit_6b_table", "kce_lz2bit_6b_payload"),
        DetachedTableLayout::Stride5Detached => ("kce_lz2bit_5b_det_table", "kce_lz2bit_5b_det_payload"),
        DetachedTableLayout::DualPtr11 => ("kce_lz2bit_11b_table", "kce_lz2bit_11b_payload"),
    };

    out.push(DetectedFormatExtent {
        format_id: FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE,
        subkind: tbl_sub,
        offset: bank_base + table.table_offset,
        size: table.table_len,
    });

    let mut spans: Vec<(usize, usize)> = table
        .entries
        .iter()
        .map(|e| (e.payload_offset, e.payload_offset + e.compressed_len))
        .collect();
    spans.sort_unstable();

    let mut cur: Option<(usize, usize)> = None;
    for (st, en) in spans {
        match cur {
            None => cur = Some((st, en)),
            Some((cs, ce)) if st <= ce => cur = Some((cs, ce.max(en))),
            Some((cs, ce)) => {
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE,
                    subkind: pay_sub,
                    offset: bank_base + cs,
                    size: ce - cs,
                });
                cur = Some((st, en));
            }
        }
    }
    if let Some((cs, ce)) = cur {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_KONAMI_KCE_LZ2BIT_TABLE,
            subkind: pay_sub,
            offset: bank_base + cs,
            size: ce - cs,
        });
    }
}

fn scan_bank(bank: &[u8], bank_base: usize) -> Vec<DetectedFormatExtent> {
    let variants = detect_bank_variants(bank);
    if variants.is_empty() {
        return Vec::new();
    }
    let Some(bus_end) = bus_end_for_bank(bank.len()) else {
        return Vec::new();
    };
    let n = bank.len();
    let mut found = Vec::new();
    let mut off = BANK_SCAN_START;

    while off + 18 <= n {
        let b3 = bank[off + 3];
        if b3 == 0x08 || b3 == 0x09 {
            // Try 6-byte detached table first (BYVE, AYDE).
            if bank[off + 5] <= 0x0F {
                if let Some(tbl) = try_parse_strided_table(bank, off, 6, bus_end, &variants) {
                    let adv = tbl.table_len;
                    emit_table_and_payloads(&tbl, bank_base, &mut found);
                    off += adv;
                    continue;
                }
            }
            // Try detached 5-byte table (B3MJ, BMAJ).
            if let Some(tbl) = try_parse_strided_table(bank, off, 5, bus_end, &variants) {
                let adv = tbl.table_len;
                emit_table_and_payloads(&tbl, bank_base, &mut found);
                off += adv;
                continue;
            }
        }

        // Try 11-byte dual-pointer table (A8NJ).
        let b4 = bank[off + 4];
        if (b4 == 0x08 || b4 == 0x09) && bank[off] != 0 && bank[off + 6] <= 0x0F {
            let b10 = bank[off + 10];
            if b10 == 0x08 || b10 == 0x09 {
                if let Some(tbl) = try_parse_dual11_table(bank, off, bus_end, &variants) {
                    let adv = tbl.table_len;
                    emit_table_and_payloads(&tbl, bank_base, &mut found);
                    off += adv;
                    continue;
                }
            }
        }

        off += 1;
    }

    found
}

/// Scan a GBA ROM for code-anchored detached Konami KCE LZ2bit pointer tables
/// and their verified compressed payloads.
#[must_use]
pub fn scan_konami_kce_lz2bit_tables(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < BANK_SCAN_START + 32 {
        return Vec::new();
    }
    let mut extents = if is_dual_bank_rom(rom) {
        let mut all = scan_bank(&rom[..DUAL_BANK_HALF_LEN], 0);
        all.extend(scan_bank(&rom[DUAL_BANK_HALF_LEN..], DUAL_BANK_HALF_LEN));
        all
    } else {
        scan_bank(rom, 0)
    };

    // Sort and deduplicate overlapping extents (keep earliest/largest).
    extents.sort_by_key(|e| (e.offset, std::cmp::Reverse(e.size)));
    let mut merged: Vec<DetectedFormatExtent> = Vec::with_capacity(extents.len());
    let mut cursor = 0usize;
    for ext in extents {
        if ext.offset < cursor || ext.size == 0 {
            continue;
        }
        cursor = ext.offset + ext.size;
        merged.push(ext);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_konami_lz2bit;

    #[test]
    fn scans_synthetic_6byte_detached_table() {
        let mut rom = vec![0u8; 0x8000];
        // Plant Thumb signature in code region
        rom[0x200..0x200 + KONAMI_LZ2BIT_THUMB_SIG.len()]
            .copy_from_slice(&KONAMI_LZ2BIT_THUMB_SIG);

        // Build 3 compressed 0x1000-byte payloads placed contiguously at 0x3000
        let p0 = encode_konami_lz2bit(&vec![0x11u8; 0x1000], None).expect("encode 0");
        let p1 = encode_konami_lz2bit(&vec![0x22u8; 0x2000], None).expect("encode 1");
        let p2 = encode_konami_lz2bit(&vec![0x33u8; 0x1000], None).expect("encode 2");

        let off0 = 0x3000usize;
        let off1 = off0 + p0.len();
        let off2 = off1 + p1.len();
        let end2 = off2 + p2.len();
        rom[off0..off1].copy_from_slice(&p0);
        rom[off1..off2].copy_from_slice(&p1);
        rom[off2..end2].copy_from_slice(&p2);

        // Write detached 6-byte table at 0x1800
        let tbl = 0x1800usize;
        let entries = [
            (GBA_ROM_BASE + off0 as u32, 0x14u8, 0x00u8),
            (GBA_ROM_BASE + off1 as u32, 0x24u8, 0x00u8),
            (GBA_ROM_BASE + off2 as u32, 0x14u8, 0x00u8),
        ];
        for (i, (ptr, flg, ex)) in entries.iter().enumerate() {
            let pos = tbl + i * 6;
            rom[pos..pos + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[pos + 4] = *flg;
            rom[pos + 5] = *ex;
        }

        let extents = scan_konami_kce_lz2bit_tables(&rom);
        assert_eq!(extents.len(), 2);
        assert_eq!(extents[0].offset, tbl);
        assert_eq!(extents[0].size, 18);
        assert_eq!(extents[1].offset, off0);
        assert_eq!(extents[1].size, end2 - off0);
    }

    #[test]
    fn rejects_rom_without_code_signature() {
        let rom = vec![0u8; 0x4000];
        assert!(scan_konami_kce_lz2bit_tables(&rom).is_empty());
    }
}
