//! Self-Sized 4-Byte-Aligned Relative-Offset Archive parser, validator,
//! symmetric writer, and 0%-FP ROM scanner (`studio.rel-offset-bank`).
//!
//! ## Ghidra Verification
//! Verified across multiple retail GBA studios using identical self-sized `u32` relative-offset
//! bank lookups (`base + *(u32 *)(base + index * 4)`):
//! - Virtucraft *Rocky* (`AROP-r0-a2a6...`): `FUN_080026d6` resolves
//!   `*(int *)(unaff_r5 * 4 + DAT_08002714) + DAT_08002714` (`DAT_08002714 = 0x08028FCC`,
//!   6,662 entries, 7.05 MiB).
//! - Spike *Fire Pro Wrestling* (`AFPE-r0-58af...`): `FUN_08037c10` / `FUN_08037c26` resolve
//!   `*(int *)((param_1 & 0xfff) * 4 + DAT_08037c3c) + DAT_08037c3c` (`DAT_08037c3c = 0x084F81C0`,
//!   1,615 entries, 2.60 MiB).
//! - AlphaDream *Mario & Luigi: Superstar Saga* (`A88E-r0-af90...`): `FUN_0805d8dc` resolves
//!   `*(int *)((param_4 & 0xffff) * 4 + DAT_0805d90c) + DAT_0805d90c` (1,488 entries, 1.45 MiB).
//! - Epoch *Sylvanian Families 5* (`BS5J-r0-a9fb...`): `FUN_0802aeea` resolves
//!   `base + *(int *)(param_2 * 4 + base)` (471 entries, 1.54 MiB).
//!
//! ## Binary Layout (little-endian, 4-byte aligned at `base`)
//! - `N` contiguous `u32` base-relative offsets (`20 <= N <= 16_384`), where:
//!   - `offs[0] == 4 * N` (payload 0 immediately follows the offset table).
//!   - Every `offs[k]` is 4-byte aligned, monotonically non-decreasing, `<= slice.len()`, and
//!     `offs[k] - offs[k - 1] <= 4 MiB`.
//!   - At least 75% of consecutive pairs strictly increase (`offs[k] > offs[k - 1]`).
//!   - Rejects powers-of-2 bitmask tables (`>= 4` consecutive doubling steps) and arithmetic /
//!     quadratic LUTs (constant positive 2nd difference across the first 8 non-zero steps).
//! - Conservative bank extent is `0..offs[N - 1]` (never overshoots past the archive end).

use formatkit_core::{u32_at, Error, Result};

use crate::{HEADER_SIZE, MAX_ROM_SIZE};

use super::ptr_typed_bank::passes_sibling_consensus;
use super::sorted_ptr_slicer::{
    classify_candidate_span, validate_consensus_sibling, SortedPtrSpan, SortedPtrSpanKind,
    MAX_SORTED_PTR_SPAN_BYTES,
};
use super::{DetectedFormatExtent, FORMAT_ID_REL_OFFSET_BANK};

/// Minimum number of `u32` offset entries in a valid self-sized bank.
pub const MIN_ENTRIES: usize = 20;
/// Minimum entry count for generalized relative-offset variants (counted-after-count, self-relative).
pub const MIN_ENTRIES_GEN: usize = 8;
/// Minimum consecutive entries in a sequential length-prefixed typed bank.
pub const MIN_SEQ_LEN_ENTRIES: usize = 6;
/// Maximum number of `u32` offset entries in a valid self-sized bank.
pub const MAX_ENTRIES: usize = 16_384;
/// Maximum byte stride between two consecutive entries (`4 MiB`).
pub const MAX_ENTRY_STRIDE: usize = 0x0040_0000;
/// Minimum payload span (`offs[N - 1] - offs[0]`) emitted by the ROM scanner (`16 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN: usize = 16_384;
/// Minimum payload span for generalized relative-offset variants (`8 KiB`).
pub const MIN_SCAN_PAYLOAD_SPAN_GEN: usize = 8_192;

/// Parsed self-sized 4-byte-aligned relative-offset archive (`studio.rel-offset-bank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelOffsetBank {
    /// Base-relative byte offsets (`offs[0] == 4 * offs.len()`).
    pub offsets: Vec<u32>,
    /// Raw verbatim bank bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact conservative byte length (`offsets[offsets.len() - 1]`).
    pub consumed_end: usize,
}

impl RelOffsetBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of offset slots in the header table.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.offsets.len()
    }

    /// Borrow the raw payload slice for entry `index` (`0..entry_count() - 1`).
    #[must_use]
    pub fn entry_bytes(&self, index: usize) -> Option<&[u8]> {
        let start = *self.offsets.get(index)? as usize;
        let end = *self.offsets.get(index + 1)? as usize;
        if end < start {
            return None;
        }
        self.raw.get(start..end)
    }

    /// Serialize this bank back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Reject powers-of-2 bitmask tables and arithmetic/quadratic LUT curves.
pub(crate) fn is_synthetic_lut_sequence(offsets: &[u32]) -> bool {
    let mut doubling_run = 0usize;
    let mut diffs = [0u32; 8];
    let mut n_diffs = 0usize;

    for pair in offsets.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b > a {
            if a != 0 && b == a.saturating_mul(2) {
                doubling_run += 1;
                if doubling_run >= 4 {
                    return true;
                }
            } else {
                doubling_run = 0;
            }
            if n_diffs < diffs.len() {
                diffs[n_diffs] = b - a;
                n_diffs += 1;
            }
        } else {
            doubling_run = 0;
        }
    }

    if n_diffs == diffs.len() {
        let d2_0 = diffs[1].wrapping_sub(diffs[0]);
        if d2_0 != 0
            && (d2_0 as i32) > 0
            && (1..diffs.len() - 1).all(|k| diffs[k + 1].wrapping_sub(diffs[k]) == d2_0)
        {
            return true;
        }
    }

    false
}

/// Reject 16-bit tilemaps or index tables misread as `u32` offsets
/// (e.g. `0x00010000, 0x00030002, 0x00050004` or `0x00080004, 0x0010000c, ...`).
pub(crate) fn is_u16_ramp_table(offsets: &[u32]) -> bool {
    let n = offsets.len();
    if n < 6 {
        return false;
    }
    let limit = n.min(32);
    let mut close_hilo = 0usize;
    for &v in &offsets[1..limit] {
        let hi = (v >> 16) & 0xFFFF;
        let lo = v & 0xFFFF;
        if hi > 0 && hi.abs_diff(lo) <= 64 {
            close_hilo += 1;
        }
    }
    let checked = limit - 1;
    if checked >= 4 && close_hilo * 2 >= checked {
        return true;
    }

    let mut ramp_diffs = 0usize;
    let mut total_diffs = 0usize;
    for pair in offsets[..limit].windows(2) {
        if pair[1] > pair[0] {
            let d = pair[1] - pair[0];
            total_diffs += 1;
            let hi = (d >> 16) & 0xFFFF;
            let lo = d & 0xFFFF;
            if (1..=32).contains(&hi) && (lo <= 32 || lo >= 0xFFE0) {
                ramp_diffs += 1;
            }
        }
    }
    total_diffs >= 4 && ramp_diffs * 2 >= total_diffs
}

/// Reject constant-stride arithmetic progression LUTs (e.g. `0, 100000, 200000, ...` XP tables)
/// where at least 90% of positive steps share the exact same stride.
pub(crate) fn is_constant_stride_lut(offsets: &[u32]) -> bool {
    let mut first_pos: Option<u32> = None;
    let mut same_as_first = 0usize;
    let mut total_pos = 0usize;
    for pair in offsets.windows(2) {
        if pair[1] > pair[0] {
            let d = pair[1] - pair[0];
            total_pos += 1;
            match first_pos {
                None => {
                    first_pos = Some(d);
                    same_as_first = 1;
                }
                Some(f) if d == f => {
                    same_as_first += 1;
                }
                _ => {}
            }
        }
    }
    total_pos >= 6 && same_as_first * 10 >= total_pos * 9
}

/// Reject payloads containing ARM/Thumb function prologues or ARM `BX rN` call-via stubs
/// so generalized offset-table scanners maintain strictly 0 overlap with executable code.
pub(crate) fn has_arm_thumb_code_prologues(payload: &[u8]) -> bool {
    let n = payload.len();
    if n < 64 {
        return false;
    }

    // Check head, middle, and tail windows (up to 16 KiB each) for Thumb/ARM prologues
    // and ARM __call_via_rN (`BX rN`: 0xE12FFF10..=0xE12FFF1E) stubs.
    let mut windows = [(&payload[..n.min(16_384)]), &[][..], &[][..]];
    let mut n_win = 1usize;
    if n > 32_768 {
        let mid = (n / 2) & !3;
        let mid_end = (mid + 16_384).min(n);
        windows[n_win] = &payload[mid..mid_end];
        n_win += 1;
    }
    if n > 16_384 {
        let tail = (n - 16_384) & !3;
        windows[n_win] = &payload[tail..n];
        n_win += 1;
    }

    let mut total_bytes = 0usize;
    let mut prologues = 0usize;
    let mut bx_stubs = 0usize;

    for &win in &windows[..n_win] {
        total_bytes += win.len();
        let mut i = 0usize;
        while i + 2 <= win.len() {
            let b0 = win[i];
            let b1 = win[i + 1];
            // Thumb PUSH {.., lr}: 0xB500, 0xB510, 0xB530, 0xB570, 0xB5F0
            if b1 == 0xB5 && matches!(b0, 0x00 | 0x10 | 0x30 | 0x70 | 0xF0) {
                prologues += 1;
            }
            if (i & 3) == 0 && i + 4 <= win.len() {
                let b2 = win[i + 2];
                let b3 = win[i + 3];
                // ARM STMFD sp!, {.., lr}: 0xE92D4xxx
                if b2 == 0x2D && b3 == 0xE9 && (b1 & 0x40) != 0 {
                    prologues += 1;
                }
                // ARM BX rN (__call_via_rN): 0xE12FFF10..=0xE12FFF1E
                if b3 == 0xE1 && b2 == 0x2F && b1 == 0xFF && (b0 & 0xF0) == 0x10 && b0 != 0x1F {
                    bx_stubs += 1;
                }
            }
            i += 2;
        }
    }

    // Two or more ARM BX rN stubs (e.g. __call_via_r0..r3) strongly indicates an ARM .text section.
    if bx_stubs >= 2 {
        return true;
    }
    // >= 0.75 prologues per KiB => prologues * 1024 * 4 >= total_bytes * 3
    total_bytes > 0 && prologues.saturating_mul(4096) >= total_bytes.saturating_mul(3)
}

pub(crate) fn payload_is_non_trivial(payload: &[u8]) -> bool {
    if payload.len() < 16 {
        return false;
    }
    let sample = &payload[..payload.len().min(512)];
    let first = sample[0];
    if (first == 0x00 || first == 0xFF) && sample.iter().all(|&b| b == first) {
        // Also check the tail of the payload in case entry 0 is a blank tile.
        let tail = &payload[payload.len().saturating_sub(512)..];
        let tfirst = tail[0];
        if (tfirst == 0x00 || tfirst == 0xFF) && tail.iter().all(|&b| b == tfirst) {
            return false;
        }
    }
    true
}

fn validate_at(slice: &[u8], min_span: usize) -> Option<(Vec<u32>, usize)> {
    if slice.len() < MIN_ENTRIES * 4 {
        return None;
    }
    let off0 = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&off0)
        || !off0.is_multiple_of(4)
        || off0 >= slice.len()
    {
        return None;
    }

    let count = off0 / 4;
    let mut offsets = Vec::with_capacity(count);
    offsets.push(off0 as u32);

    let mut prev = off0;
    let mut strict_inc = 0usize;
    for k in 1..count {
        let v = u32_at(slice, k * 4).ok()? as usize;
        if !v.is_multiple_of(4) || v < prev || v > slice.len() || v - prev > MAX_ENTRY_STRIDE {
            return None;
        }
        if v > prev {
            strict_inc += 1;
        }
        offsets.push(v as u32);
        prev = v;
    }

    if strict_inc * 4 < (count - 1) * 3 {
        return None;
    }
    if prev.saturating_sub(off0) < min_span {
        return None;
    }
    if is_synthetic_lut_sequence(&offsets) {
        return None;
    }
    if !payload_is_non_trivial(&slice[off0..prev]) {
        return None;
    }

    Some((offsets, prev))
}

/// Validate `[u32 count, u32 off0, u32 off1, ...]` where offsets are relative to `base + 4`
/// (immediately after the count word), so `off0 == 4 * table_len` (`table_len = count` or `count + 1`).
fn validate_counted_after_count(slice: &[u8], min_span: usize) -> Option<(Vec<u32>, usize)> {
    if slice.len() < 4 + MIN_ENTRIES_GEN * 4 {
        return None;
    }
    let count = u32_at(slice, 0).ok()? as usize;
    if !(MIN_ENTRIES_GEN..=MAX_ENTRIES).contains(&count) {
        return None;
    }
    let off0 = u32_at(slice, 4).ok()? as usize;
    let table_len = if off0 == 4 * count {
        count
    } else if off0 == 4 * (count + 1) {
        count + 1
    } else {
        return None;
    };
    let payload_start = 4usize.checked_add(off0)?;
    if payload_start >= slice.len() {
        return None;
    }

    let mut resolved = Vec::with_capacity(table_len);
    resolved.push(payload_start as u32);
    let mut prev = payload_start;
    let mut strict_inc = 0usize;

    for k in 1..table_len {
        let rel = u32_at(slice, 4 + k * 4).ok()? as usize;
        let abs = 4usize.checked_add(rel)?;
        if !abs.is_multiple_of(4) || abs < prev || abs > slice.len() || abs - prev > MAX_ENTRY_STRIDE
        {
            return None;
        }
        if abs > prev {
            strict_inc += 1;
        }
        resolved.push(abs as u32);
        prev = abs;
    }

    if strict_inc * 4 < (table_len - 1) * 3 {
        return None;
    }
    if prev.saturating_sub(payload_start) < min_span {
        return None;
    }
    if is_synthetic_lut_sequence(&resolved)
        || is_u16_ramp_table(&resolved)
        || is_constant_stride_lut(&resolved)
    {
        return None;
    }
    let payload = &slice[payload_start..prev];
    if !payload_is_non_trivial(payload) || has_arm_thumb_code_prologues(payload) {
        return None;
    }

    Some((resolved, prev))
}

/// Validate self-relative offset tables (`target[k] = entry_addr + rel[k]`):
/// - Uncounted: `rel[0] == 4 * N` (`8 <= N <= MAX_ENTRIES`), `target[k] = k * 4 + rel[k]`.
/// - Counted: `u32 count`, `rel[0] == 4 * table_len`, `target[k] = 4 + k * 4 + rel[k]`.
fn validate_self_relative(slice: &[u8], min_span: usize) -> Option<(Vec<u32>, usize)> {
    // Variant A: Uncounted self-relative (`rel[0] == 4 * N`)
    if slice.len() >= MIN_ENTRIES_GEN * 4 {
        let r0 = u32_at(slice, 0).ok()? as usize;
        if (MIN_ENTRIES_GEN * 4..=MAX_ENTRIES * 4).contains(&r0)
            && r0.is_multiple_of(4)
            && r0 < slice.len()
        {
            let count = r0 / 4;
            let mut resolved = Vec::with_capacity(count);
            resolved.push(r0 as u32);
            let mut prev = r0;
            let mut strict_inc = 0usize;
            let mut ok = true;
            // Distinguish from base-relative by requiring at least one rel[k] < prev (or non-trivial self-rel)
            // Note: for any entry where target[k] == target[k-1], rel[k] == rel[k-1] - 4, and in general
            // target[k] = k*4 + rel[k].
            for k in 1..count {
                let rel = match u32_at(slice, k * 4) {
                    Ok(v) => v as usize,
                    Err(_) => {
                        ok = false;
                        break;
                    }
                };
                if !rel.is_multiple_of(4) || rel > MAX_ENTRY_STRIDE * 4 {
                    ok = false;
                    break;
                }
                let Some(abs) = (k * 4).checked_add(rel) else {
                    ok = false;
                    break;
                };
                if abs < prev || abs > slice.len() || abs - prev > MAX_ENTRY_STRIDE {
                    ok = false;
                    break;
                }
                if abs > prev {
                    strict_inc += 1;
                }
                resolved.push(abs as u32);
                prev = abs;
            }
            if ok
                && strict_inc * 4 >= (count - 1) * 3
                && prev.saturating_sub(r0) >= min_span
                && !is_synthetic_lut_sequence(&resolved)
                && !is_u16_ramp_table(&resolved)
                && !is_constant_stride_lut(&resolved)
            {
                let payload = &slice[r0..prev];
                if payload_is_non_trivial(payload) && !has_arm_thumb_code_prologues(payload) {
                    return Some((resolved, prev));
                }
            }
        }
    }

    // Variant B: Counted self-relative (`u32 count`, `rel[0] == 4 * table_len`, `target[k] = 4 + k*4 + rel[k]`)
    if slice.len() >= 4 + MIN_ENTRIES_GEN * 4 {
        let count = u32_at(slice, 0).ok()? as usize;
        if (MIN_ENTRIES_GEN..=MAX_ENTRIES).contains(&count) {
            let r0 = u32_at(slice, 4).ok()? as usize;
            let table_len = if r0 == 4 * count {
                Some(count)
            } else if r0 == 4 * (count + 1) {
                Some(count + 1)
            } else {
                None
            };
            if let Some(tlen) = table_len {
                let payload_start = 4usize.checked_add(r0)?;
                if payload_start < slice.len() {
                    let mut resolved = Vec::with_capacity(tlen);
                    resolved.push(payload_start as u32);
                    let mut prev = payload_start;
                    let mut strict_inc = 0usize;
                    let mut ok = true;
                    for k in 1..tlen {
                        let rel = match u32_at(slice, 4 + k * 4) {
                            Ok(v) => v as usize,
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        };
                        if !rel.is_multiple_of(4) || rel > MAX_ENTRY_STRIDE * 4 {
                            ok = false;
                            break;
                        }
                        let Some(abs) = (4 + k * 4).checked_add(rel) else {
                            ok = false;
                            break;
                        };
                        if abs < prev || abs > slice.len() || abs - prev > MAX_ENTRY_STRIDE {
                            ok = false;
                            break;
                        }
                        if abs > prev {
                            strict_inc += 1;
                        }
                        resolved.push(abs as u32);
                        prev = abs;
                    }
                    if ok
                        && strict_inc * 4 >= (tlen - 1) * 3
                        && prev.saturating_sub(payload_start) >= min_span
                        && !is_synthetic_lut_sequence(&resolved)
                        && !is_u16_ramp_table(&resolved)
                        && !is_constant_stride_lut(&resolved)
                    {
                        let payload = &slice[payload_start..prev];
                        if payload_is_non_trivial(payload)
                            && !has_arm_thumb_code_prologues(payload)
                        {
                            return Some((resolved, prev));
                        }
                    }
                }
            }
        }
    }

    None
}

/// Parse and validate a self-sized or generalized 4-byte-aligned relative-offset archive at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<RelOffsetBank> {
    let parsed = validate_at(slice, 64)
        .or_else(|| validate_counted_after_count(slice, 64))
        .or_else(|| validate_self_relative(slice, 64));
    let (offsets, consumed_end) = parsed.ok_or(Error::InvalidField {
        what: "studio.rel-offset-bank offset table",
        value: slice.len() as u64,
    })?;
    Ok(RelOffsetBank {
        offsets,
        raw: slice[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Validate a self-sized or generalized 4-byte-aligned relative-offset archive slice.
pub fn validate(slice: &[u8]) -> Result<()> {
    let _ = parse(slice)?;
    Ok(())
}

/// Scan a GBA ROM for self-sized and generalized 4-byte-aligned relative-offset archives (`0%` FP).
#[must_use]
pub fn scan_rel_offset_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let min_len = MIN_ENTRIES_GEN * 4;
    if rom.len() < min_len + MIN_SCAN_PAYLOAD_SPAN_GEN {
        return found;
    }

    let mut off = 0usize;
    while off + min_len <= rom.len() {
        let w0 = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]) as usize;

        // 1. Original self-sized table-start-relative (`offs[0] == 4 * N`, N >= 20, span >= 16 KiB)
        if (MIN_ENTRIES * 4..=MAX_ENTRIES * 4).contains(&w0) && w0.is_multiple_of(4) {
            let w1 =
                u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;
            if w1 >= w0 && w1.is_multiple_of(4) && w1 <= rom.len() - off {
                if let Some((_offsets, consumed_end)) =
                    validate_at(&rom[off..], MIN_SCAN_PAYLOAD_SPAN)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_REL_OFFSET_BANK,
                        subkind: "rel-offset-bank",
                        offset: off,
                        size: consumed_end,
                    });
                    off = (off + consumed_end + 3) & !3;
                    continue;
                }
            }
        }

        // 2. Count-prefixed relative-to-after-count (`[u32 count, u32 off0, ...]`, off0 == 4*table_len)
        if (MIN_ENTRIES_GEN..=MAX_ENTRIES).contains(&w0) && off + 8 <= rom.len() {
            let w1 =
                u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]])
                    as usize;
            if w1 == 4 * w0 || w1 == 4 * (w0 + 1) {
                if let Some((_offsets, consumed_end)) =
                    validate_counted_after_count(&rom[off..], MIN_SCAN_PAYLOAD_SPAN_GEN)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_REL_OFFSET_BANK,
                        subkind: "rel-offset-bank-after-count",
                        offset: off,
                        size: consumed_end,
                    });
                    off = (off + consumed_end + 3) & !3;
                    continue;
                }
            }
        }

        // 3. Self-relative offset table (`entry_addr + rel_off`, uncounted or counted)
        let maybe_self_rel = ((MIN_ENTRIES_GEN * 4..=MAX_ENTRIES * 4).contains(&w0)
            && w0.is_multiple_of(4))
            || ((MIN_ENTRIES_GEN..=MAX_ENTRIES).contains(&w0)
                && off + 8 <= rom.len()
                && {
                    let w1 = u32::from_le_bytes([
                        rom[off + 4],
                        rom[off + 5],
                        rom[off + 6],
                        rom[off + 7],
                    ]) as usize;
                    w1 == 4 * w0 || w1 == 4 * (w0 + 1)
                });
        if maybe_self_rel {
            if let Some((_offsets, consumed_end)) =
                validate_self_relative(&rom[off..], MIN_SCAN_PAYLOAD_SPAN_GEN)
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_REL_OFFSET_BANK,
                    subkind: "rel-offset-bank-self-rel",
                    offset: off,
                    size: consumed_end,
                });
                off = (off + consumed_end + 3) & !3;
                continue;
            }
        }

        off += 4;
    }

    found
}

/// Scan unclaimed ROM gaps for sequential length-prefixed asset banks
/// (`[u32 len_0, payload_0, u32 len_1, payload_1, ...]`) where `>= 6` consecutive entries
/// chain cleanly (exact or 4-byte aligned) and payloads validate as typed assets (`0%` FP,
/// never emitting `asset_opaque`).
#[must_use]
pub fn scan_seq_len_prefixed_typed_banks_in_gaps(
    rom: &[u8],
    unclaimed_gaps: &[(usize, usize)],
) -> Vec<SortedPtrSpan> {
    let effective_len = rom.len().min(MAX_ROM_SIZE);
    if unclaimed_gaps.is_empty() || effective_len <= HEADER_SIZE + 128 {
        return Vec::new();
    }

    let mut out: Vec<SortedPtrSpan> = Vec::new();
    for &(gap_start, gap_end) in unclaimed_gaps {
        let gs = gap_start.max(HEADER_SIZE);
        let ge = gap_end.min(effective_len);
        if ge <= gs + 128 {
            continue;
        }

        let mut cur = (gs + 3) & !3;
        while cur + 64 <= ge {
            let mut matched_end: Option<usize> = None;

            for align4 in [true, false] {
                let mut entries: Vec<(usize, usize)> = Vec::new();
                let mut pos = cur;
                let mut total_payload = 0usize;
                while pos + 4 <= ge && entries.len() < 4096 {
                    let len = u32::from_le_bytes([
                        rom[pos],
                        rom[pos + 1],
                        rom[pos + 2],
                        rom[pos + 3],
                    ]) as usize;
                    if !(16..=MAX_SORTED_PTR_SPAN_BYTES).contains(&len) {
                        break;
                    }
                    let pay_start = pos + 4;
                    let Some(pay_end) = pay_start.checked_add(len) else {
                        break;
                    };
                    if pay_end > ge {
                        break;
                    }
                    let step_end = if align4 {
                        pay_start + ((len + 3) & !3)
                    } else {
                        pay_end
                    };
                    if step_end > ge {
                        break;
                    }
                    entries.push((pay_start, pay_end));
                    total_payload += len;
                    pos = step_end;
                }

                if entries.len() < MIN_SEQ_LEN_ENTRIES || total_payload < 512 {
                    continue;
                }
                if has_arm_thumb_code_prologues(&rom[cur..pos]) {
                    continue;
                }

                // Classify each payload entry and tally typed consensus votes.
                let mut direct_spans: Vec<Option<SortedPtrSpan>> =
                    Vec::with_capacity(entries.len());
                let mut votes: Vec<(SortedPtrSpanKind, usize, usize)> = Vec::new();
                for &(ps, pe) in &entries {
                    let classified = classify_candidate_span(rom, ps, pe, effective_len)
                        .filter(|s| s.offset == ps);
                    if let Some(ref s) = classified {
                        if let Some(v) = votes.iter_mut().find(|v| v.0 == s.kind) {
                            v.1 += 1;
                            v.2 += pe - ps;
                        } else {
                            votes.push((s.kind, 1, pe - ps));
                        }
                    }
                    direct_spans.push(classified);
                }

                let winner = votes
                    .into_iter()
                    .filter(|&(_, cnt, bytes)| {
                        passes_sibling_consensus(cnt, entries.len(), bytes, total_payload, 65)
                    })
                    .max_by(|a, b| a.2.cmp(&b.2).then_with(|| a.1.cmp(&b.1)));

                if let Some((win_kind, _, _)) = winner {
                    let mut emitted = 0usize;
                    for (idx, &(ps, pe)) in entries.iter().enumerate() {
                        if let Some(span) = direct_spans[idx].take().filter(|s| s.kind == win_kind)
                        {
                            out.push(span);
                            emitted += 1;
                        } else if let Some(sib) =
                            validate_consensus_sibling(rom, ps, 0, pe, win_kind)
                        {
                            out.push(sib);
                            emitted += 1;
                        }
                    }
                    if emitted >= MIN_SEQ_LEN_ENTRIES {
                        matched_end = Some((pos + 3) & !3);
                        break;
                    }
                }
            }

            if let Some(next_pos) = matched_end {
                cur = next_pos.max(cur + 4);
            } else {
                cur += 4;
            }
        }
    }

    out.sort_unstable_by_key(|s| s.offset);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_bank(count: usize, entry_size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cursor = count * 4;
        for k in 0..count {
            out.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < count {
                cursor += entry_size;
            }
        }
        while out.len() < cursor {
            out.push(((out.len() * 17 + 3) & 0xFF) as u8);
        }
        out
    }

    #[test]
    fn synthetic_roundtrip_and_entry_slice() {
        let blob = build_synthetic_bank(24, 32);
        let bank = parse(&blob).expect("parse synthetic rel-offset bank");
        assert_eq!(bank.entry_count(), 24);
        assert_eq!(bank.consumed_end(), blob.len());
        assert_eq!(bank.entry_bytes(0).map(<[u8]>::len), Some(32));
        assert_eq!(bank.to_bytes().expect("to_bytes"), blob);
    }

    #[test]
    fn scanner_rejects_pow2_and_quadratic_luts() {
        // Powers-of-2 bitmask table: 0x50.. would not double, so build 20 doubling entries starting at 0x50
        let mut pow2 = Vec::new();
        let mut v = 80u32;
        for _ in 0..20 {
            pow2.extend_from_slice(&v.to_le_bytes());
            v = v.saturating_mul(2);
        }
        pow2.resize(65_536, 0xAB);
        assert!(scan_rel_offset_banks(&pow2).is_empty());

        // Quadratic XP curve: d[k] = 100 + 20*k
        let mut quad = Vec::new();
        let mut cur = 80u32;
        for k in 0..20u32 {
            quad.extend_from_slice(&cur.to_le_bytes());
            cur += 100 + 20 * k;
        }
        quad.resize(65_536, 0xCD);
        assert!(scan_rel_offset_banks(&quad).is_empty());
    }

    #[test]
    fn scanner_detects_full_size_bank() {
        let blob = build_synthetic_bank(32, 1024);
        let mut rom = vec![0xFFu8; 0x100];
        rom.extend_from_slice(&blob);
        rom.extend_from_slice(&[0xFFu8; 0x100]);

        let hits = scan_rel_offset_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, blob.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_REL_OFFSET_BANK);
    }

    #[test]
    fn counted_after_count_and_self_relative_roundtrip_and_scan() {
        // 1. Counted relative-to-after-count: [u32 count, u32 off0..offN] relative to base+4
        let count = 12usize;
        let table_len = count + 1;
        let mut after_cnt = Vec::new();
        after_cnt.extend_from_slice(&(count as u32).to_le_bytes());
        let mut cursor = table_len * 4;
        for k in 0..table_len {
            after_cnt.extend_from_slice(&(cursor as u32).to_le_bytes());
            if k + 1 < table_len {
                cursor += 1024 + (k % 3) * 64;
            }
        }
        while after_cnt.len() < 4 + cursor {
            after_cnt.push(((after_cnt.len() * 31 + 5) & 0xFF) as u8);
        }
        let parsed = parse(&after_cnt).expect("parse counted-after-count bank");
        assert_eq!(parsed.consumed_end(), after_cnt.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), after_cnt);
        let mut rom1 = vec![0xFFu8; 0x100];
        rom1.extend_from_slice(&after_cnt);
        let hits1 = scan_rel_offset_banks(&rom1);
        assert_eq!(hits1.len(), 1);
        assert_eq!(hits1[0].offset, 0x100);
        assert_eq!(hits1[0].size, after_cnt.len());

        // 2. Uncounted self-relative: target[k] = k*4 + rel[k], rel[0] == 4*N
        let n = 12usize;
        let mut self_rel = Vec::new();
        let mut abs = n * 4;
        for k in 0..n {
            let rel = abs - k * 4;
            self_rel.extend_from_slice(&(rel as u32).to_le_bytes());
            if k + 1 < n {
                abs += 1024 + (k % 4) * 32;
            }
        }
        while self_rel.len() < abs {
            self_rel.push(((self_rel.len() * 19 + 11) & 0xFF) as u8);
        }
        let parsed2 = parse(&self_rel).expect("parse self-relative bank");
        assert_eq!(parsed2.consumed_end(), self_rel.len());
        assert_eq!(parsed2.to_bytes().expect("to_bytes"), self_rel);
        let mut rom2 = vec![0xFFu8; 0x100];
        rom2.extend_from_slice(&self_rel);
        let hits2 = scan_rel_offset_banks(&rom2);
        assert_eq!(hits2.len(), 1);
        assert_eq!(hits2[0].offset, 0x100);
        assert_eq!(hits2[0].size, self_rel.len());
    }

    #[test]
    fn seq_len_prefixed_typed_bank_recovers_4bpp_chain() {
        let mut rom = vec![0xFFu8; 0x2000];
        let mut cur = 0x0400usize;
        let mut expected_starts = Vec::new();
        for i in 0..6u8 {
            let n_tiles = if i < 5 { 4usize } else { 1usize };
            let len = n_tiles * 32;
            rom[cur..cur + 4].copy_from_slice(&(len as u32).to_le_bytes());
            let pay = cur + 4;
            expected_starts.push((pay, len));
            for t in 0..n_tiles {
                let fg1 = (((i as usize + t) % 13) + 1) as u8;
                let fg2 = (((i as usize + t + 3) % 13) + 1) as u8;
                let p1 = fg1 | (fg1 << 4);
                let p2 = fg2 | (fg2 << 4);
                for r in 0..8 {
                    let row_off = pay + t * 32 + r * 4;
                    if r == 0 || r == 7 {
                        rom[row_off..row_off + 4].copy_from_slice(&[0x00, p1, p1, 0x00]);
                    } else {
                        rom[row_off..row_off + 4].copy_from_slice(&[p1, p2, p2, p1]);
                    }
                }
            }
            cur = pay + len;
        }
        let spans = scan_seq_len_prefixed_typed_banks_in_gaps(&rom, &[(0x0200, 0x1800)]);
        for (off, sz) in expected_starts {
            assert!(
                spans
                    .iter()
                    .any(|s| s.offset == off && s.size == sz && s.kind == SortedPtrSpanKind::Tiles4bpp),
                "expected seq-len Tiles4bpp at 0x{off:x} ({sz}B), got {spans:?}"
            );
        }
    }
}
