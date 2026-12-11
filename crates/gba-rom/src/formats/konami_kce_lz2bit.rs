//! Code-anchored Konami KCE 2-bit-tag LZ archive parser, decompressor, and ROM scanner
//! (`studio.konami-kce-lz2bit`).
//!
//! Supports all 3 engine variants (`v1`, `v2_nohdr`, `v2_hdr`), both container layouts
//! (Layout 1A 5-byte `(ptr: u32 LE, flags: u8)` tables and Layout 1B null-terminated
//! `(flags: u8, ptr: u32 LE)` descriptor blocks), and 32 MiB dual-bank 2-in-1 cartridges.

use std::collections::HashSet;

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_konami_lz2bit, validate_konami_lz2bit, KONAMI_LZ2BIT_ARM_SIG, KONAMI_LZ2BIT_THUMB_SIG,
};

use super::{DetectedFormatExtent, FORMAT_ID_KONAMI_KCE_LZ2BIT};

const GBA_ROM_BASE: u32 = 0x0800_0000;
const CODE_SCAN_LIMIT: usize = 0x20_0000;
const BANK_SCAN_START: usize = 0x1000;
const DUAL_BANK_ROM_LEN: usize = 0x200_0000;
const DUAL_BANK_HALF_LEN: usize = 0x100_0000;
const MAX_TABLE_1A_ENTRIES: usize = 4000;
const MIN_TABLE_1A_ENTRIES: usize = 2;
const MIN_DESC_1B_ENTRIES: usize = 8;

/// Engine variant for Konami KCE 2-bit-tag LZ archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KonamiLz2BitVariant {
    /// Thumb core (`chunks = flg >> 4`, must be `>= 1`, continuous stream).
    V1,
    /// Thumb core (`chunks = (flg >> 4) + 1`, continuous stream).
    V2NoHdr,
    /// ARM IWRAM core (`chunks = (flg >> 4) + 1`, 1-byte header flag per chunk).
    V2Hdr,
}

impl KonamiLz2BitVariant {
    const fn subkind_1a(self) -> &'static str {
        match self {
            Self::V1 => "kce_lz2bit_1a_v1",
            Self::V2NoHdr => "kce_lz2bit_1a_v2_nohdr",
            Self::V2Hdr => "kce_lz2bit_1a_v2_hdr",
        }
    }
}

/// Container layout for a Konami KCE 2-bit-tag LZ archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KonamiLz2BitLayout {
    /// 5-byte-entry table `(ptr: u32 LE, flags: u8)` immediately followed by payloads.
    Table1A,
    /// Null-terminated `(flags: u8, ptr: u32 LE)` descriptor block (`v1` only).
    Descriptor1B,
}

/// Metadata for one non-null compressed entry inside a [`KonamiLz2BitArchive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiLz2BitEntry {
    /// Byte offset of this entry's compressed payload relative to the start of the archive.
    pub rel_offset: usize,
    /// Raw entry flags byte from the archive table.
    pub flags: u8,
    /// Number of decoded chunks (`1..=16`).
    pub chunks: usize,
    /// Uncompressed size per chunk (`0x800` or `0x1000`).
    pub chunk_size: usize,
    /// Exact compressed byte length of this entry.
    pub compressed_len: usize,
}

impl KonamiLz2BitEntry {
    /// Total uncompressed byte length (`chunks * chunk_size`).
    #[must_use]
    pub const fn uncompressed_len(&self) -> usize {
        self.chunks * self.chunk_size
    }
}

/// Parsed Konami KCE 2-bit-tag LZ archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiLz2BitArchive {
    /// Container layout variant (`Table1A` or `Descriptor1B`).
    pub layout: KonamiLz2BitLayout,
    /// Compression engine variant (`V1`, `V2NoHdr`, or `V2Hdr`).
    pub variant: KonamiLz2BitVariant,
    /// Archive entries (`None` represents a null slot in Layout 1A).
    pub entries: Vec<Option<KonamiLz2BitEntry>>,
    /// Exact raw archive bytes preserved for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length (`raw.len()`).
    pub consumed_end: usize,
}

impl KonamiLz2BitArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this archive back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Decompress a single entry by index. Returns `Ok(None)` for null slots.
    pub fn decompress_entry(&self, index: usize) -> Result<Option<Vec<u8>>> {
        let Some(slot) = self.entries.get(index) else {
            return Err(Error::InvalidField {
                what: "Konami LZ2bit entry index",
                value: index as u64,
            });
        };
        let Some(entry) = slot else {
            return Ok(None);
        };
        let end = entry
            .rel_offset
            .checked_add(entry.compressed_len)
            .filter(|&e| e <= self.raw.len())
            .ok_or(Error::Truncated {
                offset: entry.rel_offset,
                needed: entry.compressed_len,
                available: self.raw.len().saturating_sub(entry.rel_offset),
            })?;
        let slice = &self.raw[entry.rel_offset..end];
        match self.variant {
            KonamiLz2BitVariant::V1 | KonamiLz2BitVariant::V2NoHdr => {
                let dec = decode_konami_lz2bit(slice, entry.uncompressed_len(), false)?;
                Ok(Some(dec.bytes))
            }
            KonamiLz2BitVariant::V2Hdr => {
                let mut out = Vec::with_capacity(entry.uncompressed_len());
                let mut pos = 0usize;
                for _ in 0..entry.chunks {
                    let dec = decode_konami_lz2bit(&slice[pos..], entry.chunk_size, true)?;
                    out.extend_from_slice(&dec.bytes);
                    pos = pos.checked_add(dec.consumed).ok_or(Error::InvalidField {
                        what: "Konami LZ2bit chunk offset overflow",
                        value: pos as u64,
                    })?;
                }
                Ok(Some(out))
            }
        }
    }

    /// Decompress every non-null entry in order.
    pub fn decompress_all(&self) -> Result<Vec<Vec<u8>>> {
        let mut decoded = Vec::new();
        for idx in 0..self.entries.len() {
            if let Some(bytes) = self.decompress_entry(idx)? {
                decoded.push(bytes);
            }
        }
        Ok(decoded)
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

fn validate_entry_stream(
    bank: &[u8],
    ptr: usize,
    flags: u8,
    variant: KonamiLz2BitVariant,
    is_1b: bool,
) -> Option<(usize, usize, usize)> {
    let chunk_size = if (flags & 4) != 0 { 0x1000 } else { 0x800 };
    if is_1b {
        let raw_chunks = usize::from((flags >> 4) & 7);
        let chunks = if raw_chunks == 0 { 8 } else { raw_chunks };
        let out_len = chunks.checked_mul(chunk_size)?;
        let consumed = validate_konami_lz2bit(bank.get(ptr..)?, out_len, false).ok()?;
        return Some((chunks, chunk_size, consumed));
    }

    match variant {
        KonamiLz2BitVariant::V1 => {
            let chunks = usize::from(flags >> 4);
            if chunks == 0 {
                return None;
            }
            let out_len = chunks.checked_mul(chunk_size)?;
            let consumed = validate_konami_lz2bit(bank.get(ptr..)?, out_len, false).ok()?;
            Some((chunks, chunk_size, consumed))
        }
        KonamiLz2BitVariant::V2NoHdr => {
            let chunks = usize::from(flags >> 4) + 1;
            let out_len = chunks.checked_mul(chunk_size)?;
            let consumed = validate_konami_lz2bit(bank.get(ptr..)?, out_len, false).ok()?;
            Some((chunks, chunk_size, consumed))
        }
        KonamiLz2BitVariant::V2Hdr => {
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

fn try_parse_1a_at(
    bank: &[u8],
    off: usize,
    variant: KonamiLz2BitVariant,
) -> Option<KonamiLz2BitArchive> {
    let n = bank.len();
    if off.checked_add(10)? > n {
        return None;
    }
    let b3 = bank[off + 3];
    if b3 != 0x08 && b3 != 0x09 {
        return None;
    }
    let bus_end = bus_end_for_bank(n)?;
    let p0 = u32_at(bank, off).ok()?;
    let min_p0 = GBA_ROM_BASE.checked_add(u32::try_from(off).ok()?)?.checked_add(10)?;
    if p0 < min_p0 || p0 >= bus_end {
        return None;
    }
    let diff = (p0 - GBA_ROM_BASE) as usize - off;
    if !diff.is_multiple_of(5) {
        return None;
    }
    let cnt = diff / 5;
    if !(MIN_TABLE_1A_ENTRIES..=MAX_TABLE_1A_ENTRIES).contains(&cnt) {
        return None;
    }

    let payload_start = off.checked_add(diff)?;
    let payload_start_bus = GBA_ROM_BASE.checked_add(u32::try_from(payload_start).ok()?)?;
    let mut raw_entries: Vec<(usize, u8)> = Vec::with_capacity(cnt);
    let mut ptr_set: HashSet<usize> = HashSet::with_capacity(cnt);

    for i in 0..cnt {
        let entry_off = off + i * 5;
        let p = u32_at(bank, entry_off).ok()?;
        let flg = bank[entry_off + 4];
        if p == 0 {
            raw_entries.push((0, flg));
            continue;
        }
        if p < payload_start_bus || p >= bus_end {
            return None;
        }
        let rel = (p - GBA_ROM_BASE) as usize;
        raw_entries.push((rel, flg));
        ptr_set.insert(rel);
    }

    let mut parsed_entries: Vec<Option<KonamiLz2BitEntry>> = Vec::with_capacity(cnt);
    let mut nonnull = 0usize;
    let mut exact = 0usize;
    let mut max_end = payload_start;

    for (p, flg) in raw_entries {
        if p == 0 {
            parsed_entries.push(None);
            continue;
        }
        nonnull += 1;
        let (chunks, chunk_size, comp_len) = validate_entry_stream(bank, p, flg, variant, false)?;
        let end = p.checked_add(comp_len)?;
        if end > max_end {
            max_end = end;
        }
        if ptr_set.contains(&end) {
            exact += 1;
        }
        parsed_entries.push(Some(KonamiLz2BitEntry {
            rel_offset: p - off,
            flags: flg,
            chunks,
            chunk_size,
            compressed_len: comp_len,
        }));
    }

    if nonnull < 2 || (exact == 0 && nonnull < 3) {
        return None;
    }

    let size = max_end.checked_sub(off)?;
    Some(KonamiLz2BitArchive {
        layout: KonamiLz2BitLayout::Table1A,
        variant,
        entries: parsed_entries,
        raw: bank[off..max_end].to_vec(),
        consumed_end: size,
    })
}

fn try_parse_1b_at(bank: &[u8], off: usize) -> Option<KonamiLz2BitArchive> {
    let n = bank.len();
    if off.checked_add(20)? > n {
        return None;
    }
    let b4 = bank[off + 4];
    if (b4 != 0x08 && b4 != 0x09) || bank[off] == 0 {
        return None;
    }
    let bus_end = bus_end_for_bank(n)?;
    let p0 = u32_at(bank, off + 1).ok()?;
    let min_p = GBA_ROM_BASE.checked_add(u32::try_from(off).ok()?)?.checked_add(15)?;
    if p0 < min_p || p0 >= bus_end {
        return None;
    }
    let p0_rel = (p0 - GBA_ROM_BASE) as usize;

    let mut pos = off;
    let mut raw_entries: Vec<(u8, usize)> = Vec::new();
    while pos + 5 <= n {
        if bank[pos] == 0 {
            pos += 1;
            if pos >= p0_rel {
                break;
            }
            continue;
        }
        let flg = bank[pos];
        let w = u32_at(bank, pos + 1).ok()?;
        if w >= min_p && w < bus_end {
            raw_entries.push((flg, (w - GBA_ROM_BASE) as usize));
            pos += 5;
        } else {
            break;
        }
    }

    if raw_entries.len() < MIN_DESC_1B_ENTRIES {
        return None;
    }
    let min_ptr = raw_entries.iter().map(|&(_, p)| p).min()?;
    if pos.abs_diff(min_ptr) > 4 {
        return None;
    }

    let ptr_set: HashSet<usize> = raw_entries.iter().map(|&(_, p)| p).collect();
    let mut parsed_entries: Vec<Option<KonamiLz2BitEntry>> = Vec::with_capacity(raw_entries.len());
    let mut exact = 0usize;
    let mut max_end = pos;

    for (flg, p) in raw_entries {
        let (chunks, chunk_size, comp_len) =
            validate_entry_stream(bank, p, flg, KonamiLz2BitVariant::V1, true)?;
        let end = p.checked_add(comp_len)?;
        if end > max_end {
            max_end = end;
        }
        if ptr_set.contains(&end) {
            exact += 1;
        }
        parsed_entries.push(Some(KonamiLz2BitEntry {
            rel_offset: p - off,
            flags: flg,
            chunks,
            chunk_size,
            compressed_len: comp_len,
        }));
    }

    if exact < parsed_entries.len() / 2 {
        return None;
    }

    let size = max_end.checked_sub(off)?;
    Some(KonamiLz2BitArchive {
        layout: KonamiLz2BitLayout::Descriptor1B,
        variant: KonamiLz2BitVariant::V1,
        entries: parsed_entries,
        raw: bank[off..max_end].to_vec(),
        consumed_end: size,
    })
}

fn scan_bank_1a(
    bank: &[u8],
    bank_base: usize,
    variant: KonamiLz2BitVariant,
) -> Vec<DetectedFormatExtent> {
    let n = bank.len();
    let Some(bus_end) = bus_end_for_bank(n) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut off = BANK_SCAN_START;

    while off + 10 <= n {
        let b3 = bank[off + 3];
        if b3 == 0x08 || b3 == 0x09 {
            if let Ok(p0) = u32_at(bank, off) {
                let min_p0 = GBA_ROM_BASE.saturating_add(off as u32).saturating_add(10);
                if p0 >= min_p0 && p0 < bus_end {
                    let diff = (p0 - GBA_ROM_BASE) as usize - off;
                    if diff.is_multiple_of(5)
                        && (MIN_TABLE_1A_ENTRIES..=MAX_TABLE_1A_ENTRIES).contains(&(diff / 5))
                    {
                        if let Some(size) = validate_1a_fast(bank, off, diff, bus_end, variant) {
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_KONAMI_KCE_LZ2BIT,
                                subkind: variant.subkind_1a(),
                                offset: bank_base + off,
                                size,
                            });
                            off += size;
                            continue;
                        }
                    }
                }
            }
        }
        off += 1;
    }
    found
}

fn validate_1a_fast(
    bank: &[u8],
    off: usize,
    diff: usize,
    bus_end: u32,
    variant: KonamiLz2BitVariant,
) -> Option<usize> {
    let cnt = diff / 5;
    let payload_start = off.checked_add(diff)?;
    let payload_start_bus = GBA_ROM_BASE.checked_add(u32::try_from(payload_start).ok()?)?;

    let mut entries: Vec<(usize, u8)> = Vec::with_capacity(cnt);
    let mut ptr_set: HashSet<usize> = HashSet::with_capacity(cnt);
    for i in 0..cnt {
        let pos = off + i * 5;
        let p = u32_at(bank, pos).ok()?;
        let flg = bank[pos + 4];
        if p == 0 {
            entries.push((0, flg));
            continue;
        }
        if p < payload_start_bus || p >= bus_end {
            return None;
        }
        let rel = (p - GBA_ROM_BASE) as usize;
        entries.push((rel, flg));
        ptr_set.insert(rel);
    }

    let mut nonnull = 0usize;
    let mut exact = 0usize;
    let mut max_end = payload_start;

    for (p, flg) in entries {
        if p == 0 {
            continue;
        }
        nonnull += 1;
        let (_, _, comp_len) = validate_entry_stream(bank, p, flg, variant, false)?;
        let end = p.checked_add(comp_len)?;
        if end > max_end {
            max_end = end;
        }
        if ptr_set.contains(&end) {
            exact += 1;
        }
    }

    if nonnull >= 2 && (exact >= 1 || nonnull >= 3) {
        max_end.checked_sub(off)
    } else {
        None
    }
}

fn scan_bank_1b(bank: &[u8], bank_base: usize) -> Vec<DetectedFormatExtent> {
    let n = bank.len();
    let Some(bus_end) = bus_end_for_bank(n) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut off = BANK_SCAN_START;

    while off + 20 <= n {
        let b4 = bank[off + 4];
        if (b4 == 0x08 || b4 == 0x09) && bank[off] != 0 {
            if let Ok(p0) = u32_at(bank, off + 1) {
                let min_p = GBA_ROM_BASE.saturating_add(off as u32).saturating_add(15);
                if p0 >= min_p && p0 < bus_end {
                    if let Some(size) = validate_1b_fast(bank, off, p0, min_p, bus_end) {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_KONAMI_KCE_LZ2BIT,
                            subkind: "kce_lz2bit_1b_v1",
                            offset: bank_base + off,
                            size,
                        });
                        off += size;
                        continue;
                    }
                }
            }
        }
        off += 1;
    }
    found
}

fn validate_1b_fast(
    bank: &[u8],
    off: usize,
    p0: u32,
    min_p: u32,
    bus_end: u32,
) -> Option<usize> {
    let n = bank.len();
    let p0_rel = (p0 - GBA_ROM_BASE) as usize;
    let mut pos = off;
    let mut entries: Vec<(u8, usize)> = Vec::new();

    while pos + 5 <= n {
        if bank[pos] == 0 {
            pos += 1;
            if pos >= p0_rel {
                break;
            }
            continue;
        }
        let flg = bank[pos];
        let w = u32_at(bank, pos + 1).ok()?;
        if w >= min_p && w < bus_end {
            entries.push((flg, (w - GBA_ROM_BASE) as usize));
            pos += 5;
        } else {
            break;
        }
    }

    if entries.len() < MIN_DESC_1B_ENTRIES {
        return None;
    }
    let min_ptr = entries.iter().map(|&(_, p)| p).min()?;
    if pos.abs_diff(min_ptr) > 4 {
        return None;
    }

    let ptr_set: HashSet<usize> = entries.iter().map(|&(_, p)| p).collect();
    let mut exact = 0usize;
    let mut max_end = pos;

    for (flg, p) in &entries {
        let (_, _, comp_len) =
            validate_entry_stream(bank, *p, *flg, KonamiLz2BitVariant::V1, true)?;
        let end = p.checked_add(comp_len)?;
        if end > max_end {
            max_end = end;
        }
        if ptr_set.contains(&end) {
            exact += 1;
        }
    }

    if exact >= entries.len() / 2 {
        max_end.checked_sub(off)
    } else {
        None
    }
}

/// Scan a GBA ROM image for code-anchored Konami KCE 2-bit-tag LZ archives.
pub fn scan_konami_kce_lz2bit(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let code = &rom[..rom.len().min(CODE_SCAN_LIMIT)];
    let has_thumb = find_subslice(code, &KONAMI_LZ2BIT_THUMB_SIG).is_some();
    let has_arm = find_subslice(code, &KONAMI_LZ2BIT_ARM_SIG).is_some();
    if !has_thumb && !has_arm {
        return Vec::new();
    }

    let banks: Vec<(usize, &[u8])> = if is_dual_bank_rom(rom) {
        vec![
            (0, &rom[..DUAL_BANK_HALF_LEN]),
            (DUAL_BANK_HALF_LEN, &rom[DUAL_BANK_HALF_LEN..]),
        ]
    } else {
        vec![(0, rom)]
    };

    if has_arm {
        let mut out = Vec::new();
        for (base, bdata) in banks {
            out.extend(scan_bank_1a(bdata, base, KonamiLz2BitVariant::V2Hdr));
        }
        return out;
    }

    let mut hits_v1 = Vec::new();
    let mut hits_v2 = Vec::new();
    for (base, bdata) in banks {
        hits_v1.extend(scan_bank_1a(bdata, base, KonamiLz2BitVariant::V1));
        hits_v1.extend(scan_bank_1b(bdata, base));
        hits_v2.extend(scan_bank_1a(bdata, base, KonamiLz2BitVariant::V2NoHdr));
    }

    let sum_v1: u64 = hits_v1.iter().map(|e| e.size as u64).sum();
    let sum_v2: u64 = hits_v2.iter().map(|e| e.size as u64).sum();
    if sum_v1 >= sum_v2 {
        hits_v1
    } else {
        hits_v2
    }
}

/// Parse a Konami KCE 2-bit-tag LZ archive located at `offset` within `rom`.
pub fn parse_in_rom(
    rom: &[u8],
    offset: usize,
    expected_size: usize,
) -> Result<KonamiLz2BitArchive> {
    let end = offset
        .checked_add(expected_size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: expected_size,
            available: rom.len().saturating_sub(offset),
        })?;

    let (bank, rel_off) = if is_dual_bank_rom(rom) {
        if offset >= DUAL_BANK_HALF_LEN {
            (&rom[DUAL_BANK_HALF_LEN..], offset - DUAL_BANK_HALF_LEN)
        } else {
            (&rom[..DUAL_BANK_HALF_LEN], offset)
        }
    } else {
        (rom, offset)
    };

    let code = &rom[..rom.len().min(CODE_SCAN_LIMIT)];
    let has_arm = find_subslice(code, &KONAMI_LZ2BIT_ARM_SIG).is_some();
    let has_thumb = find_subslice(code, &KONAMI_LZ2BIT_THUMB_SIG).is_some();

    let candidates: &[KonamiLz2BitVariant] = if has_arm {
        &[KonamiLz2BitVariant::V2Hdr]
    } else if has_thumb {
        &[KonamiLz2BitVariant::V1, KonamiLz2BitVariant::V2NoHdr]
    } else {
        &[
            KonamiLz2BitVariant::V1,
            KonamiLz2BitVariant::V2NoHdr,
            KonamiLz2BitVariant::V2Hdr,
        ]
    };

    for &variant in candidates {
        if let Some(arch) = try_parse_1a_at(bank, rel_off, variant) {
            if arch.consumed_end() == expected_size {
                return Ok(arch);
            }
        }
        if variant == KonamiLz2BitVariant::V1 {
            if let Some(arch) = try_parse_1b_at(bank, rel_off) {
                if arch.consumed_end() == expected_size {
                    return Ok(arch);
                }
            }
        }
    }

    let _ = end;
    Err(Error::InvalidField {
        what: "Konami KCE LZ2bit archive at ROM offset",
        value: offset as u64,
    })
}

/// Parse a standalone Konami KCE 2-bit-tag LZ archive slice whose pointers are
/// relative to `0x08000000` (offset `0` of `slice`).
pub fn parse(slice: &[u8]) -> Result<KonamiLz2BitArchive> {
    for variant in [
        KonamiLz2BitVariant::V1,
        KonamiLz2BitVariant::V2NoHdr,
        KonamiLz2BitVariant::V2Hdr,
    ] {
        if let Some(arch) = try_parse_1a_at(slice, 0, variant) {
            return Ok(arch);
        }
        if variant == KonamiLz2BitVariant::V1 {
            if let Some(arch) = try_parse_1b_at(slice, 0) {
                return Ok(arch);
            }
        }
    }
    Err(Error::InvalidField {
        what: "Konami KCE LZ2bit archive",
        value: 0,
    })
}

/// Validate a Konami KCE 2-bit-tag LZ archive extent inside `rom`, verifying
/// structural parsing, full decompression of all entries, and exact byte-identical repacking.
pub fn validate_in_rom(rom: &[u8], offset: usize, expected_size: usize) -> Result<()> {
    let arch = parse_in_rom(rom, offset, expected_size)?;
    let _ = arch.decompress_all()?;
    let repacked = arch.to_bytes()?;
    if repacked != rom[offset..offset + expected_size] {
        return Err(Error::InvalidField {
            what: "Konami KCE LZ2bit byte-identical round-trip mismatch",
            value: offset as u64,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_konami_lz2bit;

    fn make_pattern(seed: u8, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| seed.wrapping_add(((i / 4) & 0x1F) as u8))
            .collect()
    }

    fn build_1a_archive(
        base_off: usize,
        entries: &[(Option<&[u8]>, u8)],
    ) -> Vec<u8> {
        let table_len = entries.len() * 5;
        let mut payloads = Vec::new();
        let mut table = Vec::with_capacity(table_len);
        for &(payload_opt, flg) in entries {
            if let Some(p) = payload_opt {
                let ptr = GBA_ROM_BASE + (base_off + table_len + payloads.len()) as u32;
                table.extend_from_slice(&ptr.to_le_bytes());
                table.push(flg);
                payloads.extend_from_slice(p);
            } else {
                table.extend_from_slice(&0u32.to_le_bytes());
                table.push(flg);
            }
        }
        table.extend_from_slice(&payloads);
        table
    }

    #[test]
    fn scans_and_decodes_1a_v1_v2nohdr_v2hdr_and_1b() {
        let p0 = make_pattern(0x10, 0x800);
        let p1 = make_pattern(0x20, 0x1000);
        let c0 = encode_konami_lz2bit(&p0, None).unwrap();
        let c1 = encode_konami_lz2bit(&p1, None).unwrap();

        // 1A v1 (flags: 1 chunk of 0x800 -> 0x10; 1 chunk of 0x1000 -> 0x14)
        {
            let mut rom = vec![0xFFu8; 0x8000];
            rom[0x200..0x200 + KONAMI_LZ2BIT_THUMB_SIG.len()]
                .copy_from_slice(&KONAMI_LZ2BIT_THUMB_SIG);
            let arch = build_1a_archive(
                0x2001, // intentionally unaligned!
                &[(Some(&c0), 0x10), (None, 0x00), (Some(&c1), 0x14)],
            );
            rom[0x2001..0x2001 + arch.len()].copy_from_slice(&arch);

            let hits = scan_konami_kce_lz2bit(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].subkind, "kce_lz2bit_1a_v1");
            assert_eq!(hits[0].offset, 0x2001);
            assert_eq!(hits[0].size, arch.len());
            validate_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
            let parsed = parse_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
            assert_eq!(parsed.decompress_entry(0).unwrap().unwrap(), p0);
            assert!(parsed.decompress_entry(1).unwrap().is_none());
            assert_eq!(parsed.decompress_entry(2).unwrap().unwrap(), p1);
        }

        // 1A v2_nohdr (flags: 1 chunk of 0x800 -> 0x00; 1 chunk of 0x1000 -> 0x04)
        {
            let mut rom = vec![0xFFu8; 0x8000];
            rom[0x200..0x200 + KONAMI_LZ2BIT_THUMB_SIG.len()]
                .copy_from_slice(&KONAMI_LZ2BIT_THUMB_SIG);
            let arch = build_1a_archive(0x2100, &[(Some(&c0), 0x00), (Some(&c1), 0x04)]);
            rom[0x2100..0x2100 + arch.len()].copy_from_slice(&arch);

            let hits = scan_konami_kce_lz2bit(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].subkind, "kce_lz2bit_1a_v2_nohdr");
            validate_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
        }

        // 1A v2_hdr (ARM anchor, 2 chunks of 0x800 with per-chunk 1B header -> flags 0x10)
        {
            let h0 = encode_konami_lz2bit(&p0, Some(0x01)).unwrap();
            let h1 = encode_konami_lz2bit(&make_pattern(0x30, 0x800), Some(0x00)).unwrap();
            let mut two_chunks = h0.clone();
            two_chunks.extend_from_slice(&h1);
            let h2 = encode_konami_lz2bit(&p1, Some(0x01)).unwrap();

            let mut rom = vec![0xFFu8; 0x8000];
            rom[0x300..0x300 + KONAMI_LZ2BIT_ARM_SIG.len()]
                .copy_from_slice(&KONAMI_LZ2BIT_ARM_SIG);
            let arch = build_1a_archive(0x2203, &[(Some(&two_chunks), 0x10), (Some(&h2), 0x04)]);
            rom[0x2203..0x2203 + arch.len()].copy_from_slice(&arch);

            let hits = scan_konami_kce_lz2bit(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].subkind, "kce_lz2bit_1a_v2_hdr");
            validate_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
            let parsed = parse_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
            assert_eq!(parsed.decompress_entry(0).unwrap().unwrap().len(), 0x1000);
            assert_eq!(parsed.decompress_entry(1).unwrap().unwrap(), p1);
        }

        // 1B v1 (null-terminated `(flags, ptr)` descriptor block, >= 8 entries)
        {
            let mut rom = vec![0xFFu8; 0x10000];
            rom[0x200..0x200 + KONAMI_LZ2BIT_THUMB_SIG.len()]
                .copy_from_slice(&KONAMI_LZ2BIT_THUMB_SIG);
            let base = 0x2000usize;
            // 8 entries split into 2 sub-lists of 4, terminated by 0x00 each -> 8*5 + 2 = 42 bytes
            let desc_len = 8 * 5 + 2;
            let mut payloads = Vec::new();
            let mut desc = Vec::with_capacity(desc_len);
            for i in 0..8usize {
                let raw_i = make_pattern(0x40 + i as u8, 0x800);
                let comp_i = encode_konami_lz2bit(&raw_i, None).unwrap();
                let ptr = GBA_ROM_BASE + (base + desc_len + payloads.len()) as u32;
                desc.push(0x10); // chunks = (0x10 >> 4) & 7 = 1, csz = 0x800
                desc.extend_from_slice(&ptr.to_le_bytes());
                payloads.extend_from_slice(&comp_i);
                if i == 3 || i == 7 {
                    desc.push(0x00);
                }
            }
            let total_len = desc.len() + payloads.len();
            rom[base..base + desc.len()].copy_from_slice(&desc);
            rom[base + desc.len()..base + total_len].copy_from_slice(&payloads);

            let hits = scan_konami_kce_lz2bit(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].subkind, "kce_lz2bit_1b_v1");
            assert_eq!(hits[0].offset, base);
            assert_eq!(hits[0].size, total_len);
            validate_in_rom(&rom, hits[0].offset, hits[0].size).unwrap();
        }
    }

    #[test]
    fn code_anchor_prevents_false_positives() {
        let p0 = make_pattern(0x10, 0x800);
        let c0 = encode_konami_lz2bit(&p0, None).unwrap();
        let mut rom = vec![0xFFu8; 0x8000];
        let arch = build_1a_archive(0x2000, &[(Some(&c0), 0x10), (Some(&c0), 0x10)]);
        rom[0x2000..0x2000 + arch.len()].copy_from_slice(&arch);
        // No code anchor -> 0 hits!
        assert!(scan_konami_kce_lz2bit(&rom).is_empty());
    }
}
