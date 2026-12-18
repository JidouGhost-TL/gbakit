//! Generalized `(offset, size)` Pair-Table Archive parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.offset-size-pair-table`).
//!
//! ## Supported Binary Layouts (little-endian, 4-byte aligned)
//! 1. **Table-start relative (`RelStart`)**:
//!    - Uncounted: `N` contiguous `(u32 offset, u32 size)` pairs where `offset[0] == N * 8`.
//!    - Count-prefixed: `u32 count` followed by `count` `(u32 offset, u32 size)` pairs where
//!      `offset[0] == 4 + count * 8` or `8 + count * 8`.
//! 2. **Table-end relative (`RelEnd`)**:
//!    - Optional leading `u32 count == N`, followed by `N` `(u32 offset, u32 size)` pairs where
//!      `offset[0] == 0` and offsets are relative to `table_end`.
//! 3. **Absolute GBA ROM pointer (`AbsRom` / `AbsRomSizeFirst`)**:
//!    - `N` contiguous `(u32 rom_ptr, u32 size)` or `(u32 size, u32 rom_ptr)` pairs where
//!      `rom_ptr` lies in `0x080000C0..0x08000000 + rom.len()`, and the table is disjoint from
//!      its contiguous payload span.
//!
//! ## Zero-FP Invariants
//! - `8 <= N <= 16_384` entries; every entry has `0 < size[i] <= 4 MiB`.
//! - Tight payload contiguity: for every consecutive pair `i`,
//!   `offset[i] + size[i] <= offset[i + 1] <= offset[i] + size[i] + 32` (at most 32 B padding).
//! - Scanner requires payload span `>= 8 KiB`, non-trivial payload (not all `0x00`/`0xFF`),
//!   and strict rejection of ARM/Thumb code prologues and `BX rN` stubs.

use formatkit_core::{u32_at, Error, Result};

use super::rel_offset_bank::{has_arm_thumb_code_prologues, payload_is_non_trivial};
use super::{DetectedFormatExtent, FORMAT_ID_OFFSET_SIZE_PAIR_TABLE};

/// Minimum number of `(offset, size)` pairs in a valid pair-table archive.
pub const MIN_ENTRIES: usize = 8;
/// Maximum number of `(offset, size)` pairs in a valid pair-table archive.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte size of a single entry (`4 MiB`).
pub const MAX_ENTRY_SIZE: usize = 0x0040_0000;
/// Maximum alignment padding allowed between consecutive payload entries (`32 B`).
pub const MAX_INTER_ENTRY_PAD: usize = 32;
/// Minimum payload span emitted by the ROM scanner (`8 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 8_192;
/// GBA ROM bus base address (`0x0800_0000`).
const ROM_BUS_BASE: u32 = 0x0800_0000;
/// End of the 192-byte GBA ROM header.
const ROM_HEADER_END: u32 = 0x0000_00C0;

/// Addressing mode of a parsed `(offset, size)` pair-table archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairTableMode {
    /// Offsets are relative to the start of the archive (`table_start`).
    RelStart { has_count_prefix: bool },
    /// Offsets are relative to the end of the pair table (`table_end`).
    RelEnd { has_count_prefix: bool },
    /// Offsets are absolute `0x08xxxxxx` GBA ROM addresses (`(ptr, size)` order).
    AbsRom,
    /// Offsets are absolute `0x08xxxxxx` GBA ROM addresses (`(size, ptr)` order).
    AbsRomSizeFirst,
}

/// One `(offset, size)` descriptor entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairTableEntry {
    /// Byte offset (interpreted according to [`PairTableMode`]).
    pub offset: u32,
    /// Payload size in bytes.
    pub size: u32,
}

/// Parsed `(offset, size)` pair-table archive (`studio.offset-size-pair-table`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffsetSizePairTable {
    /// Addressing mode of the descriptor table.
    pub mode: PairTableMode,
    /// Descriptor entries (`MIN_ENTRIES <= len <= MAX_ENTRIES`).
    pub entries: Vec<PairTableEntry>,
    /// Raw verbatim bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length of the self-contained slice (or table length for `AbsRom`).
    pub consumed_end: usize,
}

impl OffsetSizePairTable {
    /// Exact consumed byte length.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of descriptor entries.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_rel_start(slice: &[u8], min_span: usize) -> Option<(PairTableMode, Vec<PairTableEntry>, usize)> {
    if slice.len() < MIN_ENTRIES * 8 {
        return None;
    }
    let w0 = u32_at(slice, 0).ok()? as usize;
    let w1 = u32_at(slice, 4).ok()? as usize;

    // Case 1: uncounted (`w0 == N * 8`)
    if (MIN_ENTRIES * 8..=MAX_ENTRIES * 8).contains(&w0)
        && w0.is_multiple_of(8)
        && (1..=MAX_ENTRY_SIZE).contains(&w1)
    {
        let n = w0 / 8;
        if let Some(end0) = w0.checked_add(w1) {
            if n * 8 <= slice.len() && end0 <= slice.len() {
                let mut entries = Vec::with_capacity(n);
                entries.push(PairTableEntry {
                    offset: w0 as u32,
                    size: w1 as u32,
                });
                let mut prev_end = end0;
                let mut ok = true;
                for k in 1..n {
                    let o = u32_at(slice, k * 8).ok()? as usize;
                    let s = u32_at(slice, k * 8 + 4).ok()? as usize;
                    if o < prev_end
                        || o > prev_end.saturating_add(MAX_INTER_ENTRY_PAD)
                        || !(1..=MAX_ENTRY_SIZE).contains(&s)
                    {
                        ok = false;
                        break;
                    }
                    let next_end = match o.checked_add(s) {
                        Some(v) if v <= slice.len() => v,
                        _ => {
                            ok = false;
                            break;
                        }
                    };
                    entries.push(PairTableEntry {
                        offset: o as u32,
                        size: s as u32,
                    });
                    prev_end = next_end;
                }
                if ok && prev_end.saturating_sub(w0) >= min_span {
                    let payload = &slice[w0..prev_end];
                    if payload_is_non_trivial(payload) && !has_arm_thumb_code_prologues(payload) {
                        return Some((
                            PairTableMode::RelStart {
                                has_count_prefix: false,
                            },
                            entries,
                            prev_end,
                        ));
                    }
                }
            }
        }
    }

    // Case 2: count-prefixed (`w0 == N`, `w1 == 4 + N * 8` or `8 + N * 8`)
    let cnt = w0;
    if (MIN_ENTRIES..=MAX_ENTRIES).contains(&cnt) && slice.len() >= 4 + cnt * 8 {
        let o0 = w1;
        let s0 = u32_at(slice, 8).ok()? as usize;
        if (o0 == 4 + cnt * 8 || o0 == 8 + cnt * 8) && (1..=MAX_ENTRY_SIZE).contains(&s0) {
            if let Some(end0) = o0.checked_add(s0) {
                if end0 <= slice.len() {
                    let mut entries = Vec::with_capacity(cnt);
                    entries.push(PairTableEntry {
                        offset: o0 as u32,
                        size: s0 as u32,
                    });
                    let mut prev_end = end0;
                    let mut ok = true;
                    for k in 1..cnt {
                        let o = u32_at(slice, 4 + k * 8).ok()? as usize;
                        let s = u32_at(slice, 8 + k * 8).ok()? as usize;
                        if o < prev_end
                            || o > prev_end.saturating_add(MAX_INTER_ENTRY_PAD)
                            || !(1..=MAX_ENTRY_SIZE).contains(&s)
                        {
                            ok = false;
                            break;
                        }
                        let next_end = match o.checked_add(s) {
                            Some(v) if v <= slice.len() => v,
                            _ => {
                                ok = false;
                                break;
                            }
                        };
                        entries.push(PairTableEntry {
                            offset: o as u32,
                            size: s as u32,
                        });
                        prev_end = next_end;
                    }
                    if ok && prev_end.saturating_sub(o0) >= min_span {
                        let payload = &slice[o0..prev_end];
                        if payload_is_non_trivial(payload)
                            && !has_arm_thumb_code_prologues(payload)
                        {
                            return Some((
                                PairTableMode::RelStart {
                                    has_count_prefix: true,
                                },
                                entries,
                                prev_end,
                            ));
                        }
                    }
                }
            }
        }
    }

    None
}

fn validate_rel_end(slice: &[u8], min_span: usize) -> Option<(PairTableMode, Vec<PairTableEntry>, usize)> {
    if slice.len() < MIN_ENTRIES * 8 {
        return None;
    }
    let w0 = u32_at(slice, 0).ok()? as usize;
    let w1 = u32_at(slice, 4).ok()? as usize;

    // Determine whether a leading `u32 count` precedes `offset[0] == 0`.
    let (has_count_prefix, base_off, expected_count) = if w0 == 0 {
        (false, 0usize, None)
    } else if (MIN_ENTRIES..=MAX_ENTRIES).contains(&w0) && w1 == 0 {
        (true, 4usize, Some(w0))
    } else {
        return None;
    };

    let s0 = u32_at(slice, base_off + 4).ok()? as usize;
    if !(1..=MAX_ENTRY_SIZE).contains(&s0) {
        return None;
    }

    let mut entries = Vec::new();
    entries.push(PairTableEntry {
        offset: 0,
        size: s0 as u32,
    });
    let mut prev_end = s0;
    let max_n = expected_count.unwrap_or(MAX_ENTRIES);

    while entries.len() < max_n {
        let pos = base_off + entries.len() * 8;
        if pos + 8 > slice.len() {
            break;
        }
        let o = u32_at(slice, pos).ok()? as usize;
        let s = u32_at(slice, pos + 4).ok()? as usize;
        if o < prev_end
            || o > prev_end.saturating_add(MAX_INTER_ENTRY_PAD)
            || !(1..=MAX_ENTRY_SIZE).contains(&s)
        {
            break;
        }
        let next_end = o.checked_add(s)?;
        entries.push(PairTableEntry {
            offset: o as u32,
            size: s as u32,
        });
        prev_end = next_end;
    }

    if let Some(exp) = expected_count {
        if entries.len() != exp {
            return None;
        }
    }
    if entries.len() < MIN_ENTRIES || prev_end < min_span {
        return None;
    }

    let tbl_end = base_off.checked_add(entries.len() * 8)?;
    let total_end = tbl_end.checked_add(prev_end)?;
    if total_end > slice.len() {
        return None;
    }

    let payload = &slice[tbl_end..total_end];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some((
        PairTableMode::RelEnd { has_count_prefix },
        entries,
        total_end,
    ))
}

struct AbsRomMatch {
    table_len: usize,
    payload_offset: usize,
    payload_len: usize,
    entries: Vec<PairTableEntry>,
}

fn validate_abs_rom_at(
    rom: &[u8],
    table_offset: usize,
    size_first: bool,
    min_span: usize,
) -> Option<AbsRomMatch> {
    if table_offset + MIN_ENTRIES * 8 > rom.len() {
        return None;
    }
    let rom_end_bus = ROM_BUS_BASE.checked_add(rom.len() as u32)?;
    let min_bus = ROM_BUS_BASE + ROM_HEADER_END;

    let read_pair = |pos: usize| -> Option<(u32, u32)> {
        let a = u32_at(rom, pos).ok()?;
        let b = u32_at(rom, pos + 4).ok()?;
        if size_first {
            Some((b, a))
        } else {
            Some((a, b))
        }
    };

    let (p0, s0) = read_pair(table_offset)?;
    if p0 < min_bus || p0 >= rom_end_bus || s0 == 0 || (s0 as usize) > MAX_ENTRY_SIZE {
        return None;
    }
    let mut prev_end = p0.checked_add(s0)?;
    if prev_end > rom_end_bus {
        return None;
    }

    let mut entries = Vec::new();
    entries.push(PairTableEntry {
        offset: p0,
        size: s0,
    });

    while entries.len() < MAX_ENTRIES {
        let pos = table_offset + entries.len() * 8;
        if pos + 8 > rom.len() {
            break;
        }
        let (pk, sk) = read_pair(pos)?;
        if pk < prev_end
            || pk > prev_end.saturating_add(MAX_INTER_ENTRY_PAD as u32)
            || sk == 0
            || (sk as usize) > MAX_ENTRY_SIZE
        {
            break;
        }
        let next_end = match pk.checked_add(sk) {
            Some(v) if v <= rom_end_bus => v,
            _ => break,
        };
        entries.push(PairTableEntry {
            offset: pk,
            size: sk,
        });
        prev_end = next_end;
    }

    if entries.len() < MIN_ENTRIES {
        return None;
    }
    let pay_start = (p0 - ROM_BUS_BASE) as usize;
    let pay_end = (prev_end - ROM_BUS_BASE) as usize;
    let pay_len = pay_end.checked_sub(pay_start)?;
    if pay_len < min_span || pay_end > rom.len() {
        return None;
    }

    let tbl_len = entries.len() * 8;
    let tbl_end = table_offset + tbl_len;
    // Table and payload must be disjoint.
    if !(tbl_end <= pay_start || pay_end <= table_offset) {
        return None;
    }

    let payload = &rom[pay_start..pay_end];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some(AbsRomMatch {
        table_len: tbl_len,
        payload_offset: pay_start,
        payload_len: pay_len,
        entries,
    })
}

/// Compute the byte end offset (relative to the archive start) of entry `idx` for a self-contained
/// `RelStart` or `RelEnd` table.
fn self_contained_entry_end(mode: PairTableMode, entries: &[PairTableEntry], idx: usize) -> Option<(usize, usize)> {
    let e = entries.get(idx)?;
    match mode {
        PairTableMode::RelStart { .. } => {
            let pay_start = entries.first()?.offset as usize;
            let end = (e.offset as usize).checked_add(e.size as usize)?;
            let pay_span = end.checked_sub(pay_start)?;
            Some((end, pay_span))
        }
        PairTableMode::RelEnd { has_count_prefix } => {
            let base_off: usize = if has_count_prefix { 4 } else { 0 };
            let tbl_end = base_off.checked_add(entries.len().checked_mul(8)?)?;
            let pay_span = (e.offset as usize).checked_add(e.size as usize)?;
            let end = tbl_end.checked_add(pay_span)?;
            Some((end, pay_span))
        }
        PairTableMode::AbsRom | PairTableMode::AbsRomSizeFirst => None,
    }
}

/// Trim a `studio.offset-size-pair-table` extent `(offset, size)` so that it ends at or before
/// `limit_end` (`offset < limit_end < offset + size`), landing cleanly on the last complete entry
/// boundary with at least [`MIN_ENTRIES`] entries and at least [`MIN_SCAN_PAYLOAD_SPAN`] payload
/// bytes.
///
/// Returns `Some(trimmed_size)` when a valid prefix exists, or `None` otherwise.
#[must_use]
pub fn trim_to_limit(rom: &[u8], offset: usize, size: usize, limit_end: usize) -> Option<usize> {
    let full_end = offset.checked_add(size)?;
    if full_end > rom.len() || limit_end <= offset || limit_end >= full_end {
        return None;
    }
    let max_size = limit_end - offset;
    let slice = &rom[offset..full_end];

    // 1. Self-contained RelStart or RelEnd archive.
    if let Ok(parsed) = parse(slice) {
        if parsed.consumed_end() == size {
            let mut best: Option<usize> = None;
            for k in MIN_ENTRIES..=parsed.entries.len() {
                if let Some((end, pay_span)) =
                    self_contained_entry_end(parsed.mode, &parsed.entries, k - 1)
                {
                    if end <= max_size && pay_span >= MIN_SCAN_PAYLOAD_SPAN {
                        best = Some(end);
                    } else if end > max_size {
                        break;
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
    }

    // 2. AbsRom payload extent: locate referencing pair table and find largest prefix <= limit_end.
    if size >= MIN_SCAN_PAYLOAD_SPAN && offset >= ROM_HEADER_END as usize {
        if let Some(target_ptr) = ROM_BUS_BASE.checked_add(offset as u32) {
            let needle = target_ptr.to_le_bytes();
            let mut pos = 0usize;
            while pos + 4 <= rom.len() {
                if rom[pos..pos + 4] == needle {
                    for (tbl_off, size_first) in [
                        (Some(pos), false),
                        (pos.checked_sub(4), true),
                    ] {
                        let Some(tbl_off) = tbl_off else { continue };
                        if let Some(m) =
                            validate_abs_rom_at(rom, tbl_off, size_first, MIN_SCAN_PAYLOAD_SPAN)
                        {
                            if m.payload_offset == offset && m.payload_len == size {
                                let mut best: Option<usize> = None;
                                for k in MIN_ENTRIES..=m.entries.len() {
                                    let e = m.entries[k - 1];
                                    let entry_end = (e.offset - ROM_BUS_BASE) as usize + e.size as usize;
                                    let trimmed = entry_end.saturating_sub(offset);
                                    if trimmed <= max_size && trimmed >= MIN_SCAN_PAYLOAD_SPAN {
                                        best = Some(trimmed);
                                    } else if trimmed > max_size {
                                        break;
                                    }
                                }
                                if best.is_some() {
                                    return best;
                                }
                            }
                        }
                    }
                }
                pos += 4;
            }
        }
    }

    None
}

/// Parse and validate a self-contained `(offset, size)` pair-table archive (`RelStart` or `RelEnd`)
/// starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<OffsetSizePairTable> {
    if let Some((mode, entries, consumed_end)) = validate_rel_start(slice, 64) {
        return Ok(OffsetSizePairTable {
            mode,
            entries,
            raw: slice[..consumed_end].to_vec(),
            consumed_end,
        });
    }
    if let Some((mode, entries, consumed_end)) = validate_rel_end(slice, 64) {
        return Ok(OffsetSizePairTable {
            mode,
            entries,
            raw: slice[..consumed_end].to_vec(),
            consumed_end,
        });
    }
    Err(Error::InvalidField {
        what: "studio.offset-size-pair-table header or pair table",
        value: slice.len() as u64,
    })
}

/// Validate a self-contained `(offset, size)` pair-table archive slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

fn validate_in_rom_direct(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let end = offset
        .checked_add(size)
        .filter(|&e| e <= rom.len())
        .ok_or(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        })?;
    let slice = &rom[offset..end];

    // 1. Self-contained RelStart or RelEnd archive (full extent or entry-aligned trimmed prefix).
    if let Ok(parsed) = parse(slice) {
        if parsed.consumed_end() == size {
            return Ok(());
        }
    }
    if size >= MIN_SCAN_PAYLOAD_SPAN {
        if let Ok(full) = parse(&rom[offset..]) {
            if size < full.consumed_end() {
                for k in MIN_ENTRIES..=full.entries.len() {
                    if let Some((entry_end, pay_span)) =
                        self_contained_entry_end(full.mode, &full.entries, k - 1)
                    {
                        if entry_end == size && pay_span >= MIN_SCAN_PAYLOAD_SPAN {
                            return Ok(());
                        }
                        if entry_end > size {
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2. AbsRom directory table at `offset`.
    for size_first in [false, true] {
        if let Some(m) = validate_abs_rom_at(rom, offset, size_first, MIN_SCAN_PAYLOAD_SPAN) {
            if m.table_len == size {
                return Ok(());
            }
        }
    }

    // 3. AbsRom payload extent at `(offset, size)` — locate its referencing pair table in `rom`.
    if size >= MIN_SCAN_PAYLOAD_SPAN && offset >= ROM_HEADER_END as usize {
        if let Some(target_ptr) = ROM_BUS_BASE.checked_add(offset as u32) {
            let needle = target_ptr.to_le_bytes();
            let mut pos = 0usize;
            while pos + 4 <= rom.len() {
                if rom[pos..pos + 4] == needle {
                    // Could be `(ptr, size)` at `pos` OR `(size, ptr)` at `pos - 4`.
                    if let Some(m) =
                        validate_abs_rom_at(rom, pos, false, MIN_SCAN_PAYLOAD_SPAN)
                    {
                        if m.payload_offset == offset
                            && (m.payload_len == size
                                || m.entries.iter().enumerate().skip(MIN_ENTRIES - 1).any(
                                    |(_, e)| {
                                        let entry_end =
                                            (e.offset - ROM_BUS_BASE) as usize + e.size as usize;
                                        entry_end.saturating_sub(offset) == size
                                    },
                                ))
                        {
                            return Ok(());
                        }
                    }
                    if pos >= 4 {
                        if let Some(m) =
                            validate_abs_rom_at(rom, pos - 4, true, MIN_SCAN_PAYLOAD_SPAN)
                        {
                            if m.payload_offset == offset
                                && (m.payload_len == size
                                    || m.entries.iter().enumerate().skip(MIN_ENTRIES - 1).any(
                                        |(_, e)| {
                                            let entry_end = (e.offset - ROM_BUS_BASE) as usize
                                                + e.size as usize;
                                            entry_end.saturating_sub(offset) == size
                                        },
                                    ))
                            {
                                return Ok(());
                            }
                        }
                    }
                }
                pos += 4;
            }
        }
    }

    Err(Error::InvalidField {
        what: "studio.offset-size-pair-table validate_in_rom failed",
        value: offset as u64,
    })
}

/// Validate either a self-contained (`RelStart`/`RelEnd`) extent OR an `AbsRom` directory/payload
/// extent inside `rom` (with bank-switched multi-cart sub-ROM fallback).
pub fn validate_in_rom(rom: &[u8], offset: usize, size: usize) -> Result<()> {
    let Some(end) = offset.checked_add(size) else {
        return Err(Error::InvalidField {
            what: "studio.offset-size-pair-table validate_in_rom failed",
            value: offset as u64,
        });
    };
    if end > rom.len() {
        return Err(Error::Truncated {
            offset,
            needed: size,
            available: rom.len().saturating_sub(offset),
        });
    }
    if validate_in_rom_direct(rom, offset, size).is_ok() {
        return Ok(());
    }
    for sub in crate::scan_multicart_subroms(rom) {
        let Some(sub_end) = sub.offset.checked_add(sub.length) else {
            continue;
        };
        if sub_end <= rom.len() && offset >= sub.offset && end <= sub_end {
            let sub_slice = &rom[sub.offset..sub_end];
            if validate_in_rom_direct(sub_slice, offset - sub.offset, size).is_ok() {
                return Ok(());
            }
        }
    }
    Err(Error::InvalidField {
        what: "studio.offset-size-pair-table validate_in_rom failed",
        value: offset as u64,
    })
}

/// Scan a GBA ROM for verified 0%-FP `(offset, size)` pair-table archives.
#[must_use]
pub fn scan_offset_size_pair_tables(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_tbl = MIN_ENTRIES * 8;
    if rom.len() < min_tbl + MIN_SCAN_PAYLOAD_SPAN {
        return found;
    }

    // Pass 1: RelStart (uncounted & count-prefixed)
    let mut off = 0usize;
    while off + min_tbl <= rom.len() {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        let maybe_uncounted = (MIN_ENTRIES * 8..=MAX_ENTRIES * 8).contains(&w0) && w0.is_multiple_of(8);
        let maybe_counted = (MIN_ENTRIES..=MAX_ENTRIES).contains(&w0);
        if maybe_uncounted || maybe_counted {
            if let Some((_mode, _entries, consumed_end)) =
                validate_rel_start(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_OFFSET_SIZE_PAIR_TABLE,
                    subkind: "offset-size-pair-rel-start",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
                continue;
            }
        }
        off += 4;
    }

    // Pass 2: RelEnd (`offset[0] == 0`, with optional leading `u32 count`)
    let mut off = 0usize;
    while off + min_tbl <= rom.len() {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;
        if w0 == 0 {
            if let Some((_mode, entries, consumed_end)) =
                validate_rel_end(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
            {
                // Include preceding `u32 count` word if it matches `entries.len()`.
                let (start, total_size) = if off >= 4 {
                    let prev_w = u32::from_le_bytes([
                        rom[off - 4],
                        rom[off - 3],
                        rom[off - 2],
                        rom[off - 1],
                    ]) as usize;
                    if prev_w == entries.len() {
                        (off - 4, consumed_end + 4)
                    } else {
                        (off, consumed_end)
                    }
                } else {
                    (off, consumed_end)
                };
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_OFFSET_SIZE_PAIR_TABLE,
                    subkind: "offset-size-pair-rel-end",
                    offset: start,
                    size: total_size,
                });
                off = (start + total_size + 3) & !3;
                continue;
            }
        }
        off += 4;
    }

    // Pass 3: AbsRom `(0x08xxxxxx, size)` and `(size, 0x08xxxxxx)`
    // Track claimed table ranges from `(ptr, size)` so `(size, ptr)` cannot match a 4-byte-shifted
    // interior slice of an equal-entry-size `(ptr, size)` table.
    let rom_end_bus = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let min_bus = ROM_BUS_BASE + ROM_HEADER_END;
    let mut claimed_abs_tables: Vec<(usize, usize)> = Vec::new();
    for size_first in [false, true] {
        let mut off = 0usize;
        while off + min_tbl <= rom.len() {
            if size_first
                && claimed_abs_tables
                    .iter()
                    .any(|&(s, e)| off >= s && off < e)
            {
                off += 4;
                continue;
            }
            let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
            let w1 = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
            let (p0, s0) = if size_first { (w1, w0) } else { (w0, w1) };
            if p0 >= min_bus && p0 < rom_end_bus && s0 > 0 && (s0 as usize) <= MAX_ENTRY_SIZE {
                if let Some(m) = validate_abs_rom_at(rom, off, size_first, MIN_SCAN_PAYLOAD_SPAN) {
                    if !size_first {
                        claimed_abs_tables.push((off, off + m.table_len));
                    }
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_OFFSET_SIZE_PAIR_TABLE,
                        subkind: "offset-size-pair-abs-dir",
                        offset: off,
                        size: m.table_len,
                    });
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_OFFSET_SIZE_PAIR_TABLE,
                        subkind: "offset-size-pair-abs-data",
                        offset: m.payload_offset,
                        size: m.payload_len,
                    });
                    off = (off + m.table_len + 3) & !3;
                    continue;
                }
            }
            off += 4;
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_payload_bytes(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| ((i.wrapping_mul(37).wrapping_add(seed as usize)) & 0x7F) as u8)
            .collect()
    }

    #[test]
    fn roundtrip_rel_start_uncounted_and_counted() {
        for counted in [false, true] {
            let n = 10usize;
            let entry_sz = 1024usize;
            let mut blob = Vec::new();
            let mut cursor = if counted { 4 + n * 8 } else { n * 8 };
            if counted {
                blob.extend_from_slice(&(n as u32).to_le_bytes());
            }
            for _ in 0..n {
                blob.extend_from_slice(&(cursor as u32).to_le_bytes());
                blob.extend_from_slice(&(entry_sz as u32).to_le_bytes());
                cursor += entry_sz;
            }
            blob.extend_from_slice(&synthetic_payload_bytes(n * entry_sz, 11));

            let parsed = parse(&blob).expect("parse rel_start pair table");
            assert_eq!(parsed.entry_count(), n);
            assert_eq!(parsed.consumed_end(), blob.len());
            assert_eq!(parsed.to_bytes().expect("to_bytes"), blob);
            assert_eq!(
                parsed.mode,
                PairTableMode::RelStart {
                    has_count_prefix: counted
                }
            );
        }
    }

    #[test]
    fn roundtrip_rel_end_and_scan() {
        let n = 10usize;
        let entry_sz = 1024usize;
        let mut blob = Vec::new();
        blob.extend_from_slice(&(n as u32).to_le_bytes());
        for k in 0..n {
            blob.extend_from_slice(&((k * entry_sz) as u32).to_le_bytes());
            blob.extend_from_slice(&(entry_sz as u32).to_le_bytes());
        }
        blob.extend_from_slice(&synthetic_payload_bytes(n * entry_sz, 23));

        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x100]);

        let hits = scan_offset_size_pair_tables(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, blob.len());
        validate_in_rom(&rom, hits[0].offset, hits[0].size).expect("validate_in_rom rel_end");
    }

    #[test]
    fn abs_rom_scan_and_validate_in_rom() {
        let n = 10usize;
        let entry_sz = 1024usize;
        let pay_off = 0x400usize;
        let tbl_off = 0x100usize;

        let mut rom = vec![0xFFu8; pay_off + n * entry_sz + 0x100];
        for k in 0..n {
            let ptr = ROM_BUS_BASE + (pay_off + k * entry_sz) as u32;
            rom[tbl_off + k * 8..tbl_off + k * 8 + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[tbl_off + k * 8 + 4..tbl_off + k * 8 + 8]
                .copy_from_slice(&(entry_sz as u32).to_le_bytes());
        }
        let pay = synthetic_payload_bytes(n * entry_sz, 41);
        rom[pay_off..pay_off + pay.len()].copy_from_slice(&pay);

        let hits = scan_offset_size_pair_tables(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, tbl_off);
        assert_eq!(hits[0].size, n * 8);
        assert_eq!(hits[1].offset, pay_off);
        assert_eq!(hits[1].size, n * entry_sz);

        for h in &hits {
            validate_in_rom(&rom, h.offset, h.size).expect("validate_in_rom abs_rom");
        }
    }

    #[test]
    fn scanner_rejects_arm_thumb_code_payload() {
        let n = 10usize;
        let entry_sz = 1024usize;
        let mut rom = vec![0xFFu8; 0x100];
        let mut cursor = n * 8;
        for _ in 0..n {
            rom.extend_from_slice(&(cursor as u32).to_le_bytes());
            rom.extend_from_slice(&(entry_sz as u32).to_le_bytes());
            cursor += entry_sz;
        }
        // Fill payload with Thumb PUSH {r4, lr} (`0xB510`) prologues.
        let mut code = vec![0x00u8; n * entry_sz];
        for chunk in code.as_chunks_mut::<64>().0 {
            chunk[0] = 0x10;
            chunk[1] = 0xB5;
        }
        rom.extend_from_slice(&code);
        assert!(scan_offset_size_pair_tables(&rom).is_empty());
    }

    #[test]
    fn trim_to_limit_and_validate_prefix_rel_start() {
        let n = 16usize;
        let entry_sz = 1024usize;
        let mut blob = Vec::new();
        let mut cursor = n * 8;
        for _ in 0..n {
            blob.extend_from_slice(&(cursor as u32).to_le_bytes());
            blob.extend_from_slice(&(entry_sz as u32).to_le_bytes());
            cursor += entry_sz;
        }
        blob.extend_from_slice(&synthetic_payload_bytes(n * entry_sz, 77));

        let mut rom = vec![0xFFu8; 0x200];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x200]);

        // Higher-priority asset overlaps midway through entry 12 (0-indexed).
        let overlap_start = 0x200 + n * 8 + 12 * entry_sz + 128;
        let trimmed = trim_to_limit(&rom, 0x200, blob.len(), overlap_start)
            .expect("should trim cleanly to entry 12 start");
        assert_eq!(trimmed, n * 8 + 12 * entry_sz);
        validate_in_rom(&rom, 0x200, trimmed).expect("trimmed prefix must validate in rom");
        // Non-entry-aligned size must still fail validation.
        assert!(validate_in_rom(&rom, 0x200, trimmed - 64).is_err());
    }

    #[test]
    fn validate_in_rom_handles_usize_max_without_overflow() {
        let rom = vec![0u8; 0x1000];
        assert!(validate_in_rom(&rom, usize::MAX, 1).is_err());
        assert!(validate_in_rom(&rom, 1, usize::MAX).is_err());
    }
}
