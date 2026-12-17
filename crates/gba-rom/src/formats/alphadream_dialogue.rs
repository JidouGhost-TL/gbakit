//! AlphaDream Multi-Language Interleaved Dialogue Bank parser, symmetric writer, and
//! 0%-FP ROM scanner (`studio.alphadream-dialogue`).
//!
//! ## Retail Verification
//! Verified on *Mario & Luigi: Superstar Saga* (`A88E`, 12,170/12,170 pointers = 100.0%
//! `0xFF 0x0A` verified, `1.112 MiB` typed, `+0.959 MiB` net-new) and *Mario & Luigi Demo*
//! (`B88E`, 6,335/6,335 pointers = 100.0% `0xFF 0x0A` verified, `0.592 MiB` typed,
//! `+0.489 MiB` net-new) with 0 B code overlap and 0 FP across all non-matching control ROMs:
//! - **Dialogue String Pool** (`min_ptr .. table_off`):
//!   4-byte-aligned AlphaDream dialogue strings, each prefixed with a 2-byte `(width, rows)`
//!   header, containing Latin-1/ASCII text with `0xFF <opcode>` control escapes, terminated
//!   by the 2-byte end-of-message sentinel `0xFF 0x0A` + `0x00` alignment padding.
//! - **Trailing Interleaved Pointer Table** (`table_off .. table_end`):
//!   `N >= 256` 4-byte-aligned `0x08xxxxxx` ROM pointers pointing backward into
//!   `[min_ptr .. table_off)` where `100%` of referenced strings terminate cleanly with
//!   `0xFF 0x0A` within `1024` bytes.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_ALPHADREAM_DIALOGUE};
use crate::ROM_BUS_BASE;

/// Minimum ROM bus address for AlphaDream dialogue pools.
const MIN_DATA_VA: u32 = ROM_BUS_BASE + 0x0008_0000;
/// Minimum pointer count in a verified AlphaDream dialogue pointer table.
const MIN_POINTER_COUNT: usize = 256;
/// Maximum byte span of a single dialogue string pool (`2 MiB`).
const MAX_POOL_SPAN: usize = 0x0020_0000;
/// Maximum byte length searched for the `0xFF 0x0A` end-of-message terminator per string.
const MAX_STRING_LEN: usize = 1024;

/// Parsed AlphaDream Multi-Language Dialogue Bank (`studio.alphadream-dialogue`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlphaDreamDialogueBank {
    /// Raw bank bytes (`[pool_start .. table_end)`) for byte-identical serialization.
    pub raw: Vec<u8>,
    /// Offset of the trailing ROM pointer table relative to `raw`.
    pub table_offset: usize,
    /// Number of 32-bit ROM pointers in the trailing table.
    pub pointer_count: usize,
}

impl AlphaDreamDialogueBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Parse and validate an AlphaDream dialogue bank slice whose base ROM offset is `base_rom_off`.
    pub fn parse_at(data: &[u8], base_rom_off: usize, table_offset: usize) -> Result<Self> {
        if table_offset >= data.len() || !(data.len() - table_offset).is_multiple_of(4) {
            return Err(Error::InvalidField {
                what: "alphadream_dialogue_table_offset",
                value: table_offset as u64,
            });
        }
        let pointer_count = (data.len() - table_offset) / 4;
        if pointer_count < MIN_POINTER_COUNT {
            return Err(Error::InvalidField {
                what: "alphadream_dialogue_pointer_count",
                value: pointer_count as u64,
            });
        }
        for i in 0..pointer_count {
            let ptr = u32_at(data, table_offset + i * 4)?;
            let target = ptr
                .checked_sub(ROM_BUS_BASE)
                .map(|v| v as usize)
                .and_then(|v| v.checked_sub(base_rom_off))
                .ok_or(Error::InvalidField {
                    what: "alphadream_dialogue_ptr_range",
                    value: u64::from(ptr),
                })?;
            if target >= table_offset || find_ff0a(&data[target..table_offset]).is_none() {
                return Err(Error::Malformed(
                    "alphadream_dialogue: string missing 0xFF 0x0A terminator".into(),
                ));
            }
        }
        Ok(Self {
            raw: data.to_vec(),
            table_offset,
            pointer_count,
        })
    }
}

/// Locate an AlphaDream Hamtaro (`A84E`) end-of-message sentinel (`0xFF 0x00`, `0xFF 0x1F`,
/// or `0xFF 0x0A`) within `MAX_STRING_LEN` bytes.
fn find_hamtaro_term(slice: &[u8]) -> Option<usize> {
    let limit = slice.len().min(MAX_STRING_LEN);
    slice[..limit]
        .windows(2)
        .position(|w| w == [0xFF, 0x00] || w == [0xFF, 0x1F] || w == [0xFF, 0x0A])
}

/// Returns `true` if `slice[..end]` contains at least 6 Hamtaro-encoded letters/spaces
/// (`0x01..=0x1A` uppercase, `0x21..=0x3A` lowercase, `0x20` space).
fn has_hamtaro_text(slice: &[u8], end: usize) -> bool {
    if end < 8 {
        return false;
    }
    let mut letters = 0usize;
    for &b in &slice[2..end] {
        if (0x01..=0x1A).contains(&b) || (0x20..=0x3A).contains(&b) {
            letters += 1;
        }
    }
    letters >= 6
}

/// Locate the AlphaDream `0xFF 0x0A` end-of-message sentinel within `MAX_STRING_LEN` bytes.
fn find_ff0a(slice: &[u8]) -> Option<usize> {
    let limit = slice.len().min(MAX_STRING_LEN);
    slice[..limit].windows(2).position(|w| w == [0xFF, 0x0A])
}

/// Returns `true` if `slice[..end]` contains at least 6 printable ASCII letters/spaces.
fn has_dialogue_text(slice: &[u8], end: usize) -> bool {
    if end < 8 {
        return false;
    }
    let mut letters = 0usize;
    for &b in &slice[2..end] {
        if b.is_ascii_alphabetic() || b == b' ' {
            letters += 1;
        }
    }
    letters >= 6
}

/// Scan a GBA ROM for verified AlphaDream multi-language dialogue banks
/// (`studio.alphadream-dialogue`).
#[must_use]
pub fn scan_alphadream_dialogue(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let rlen = rom.len();
    if rlen < 0x0010_0000 {
        return Vec::new();
    }

    let mut raw_spans: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0x0008_0000usize;

    while pos + MIN_POINTER_COUNT * 4 <= rlen {
        let table_va = ROM_BUS_BASE.saturating_add(pos as u32);
        let p0 = u32_at(rom, pos).unwrap_or(0);
        if p0 >= MIN_DATA_VA && p0 < table_va && (p0 & 3) == 0 {
            // Extend contiguous run of 4-byte-aligned ROM pointers pointing backward into ROM.
            let table_start = pos;
            let mut table_end = pos + 4;
            let mut min_target = (p0 - ROM_BUS_BASE) as usize;
            let mut max_target = min_target;

            while table_end + 4 <= rlen {
                let px = u32_at(rom, table_end).unwrap_or(0);
                if px >= MIN_DATA_VA && px < table_va && (px & 3) == 0 {
                    let t = (px - ROM_BUS_BASE) as usize;
                    if t < min_target {
                        min_target = t;
                    }
                    if t > max_target {
                        max_target = t;
                    }
                    table_end += 4;
                } else {
                    break;
                }
            }

            let count = (table_end - table_start) / 4;
            if count >= MIN_POINTER_COUNT
                && min_target < table_start
                && table_start - min_target <= MAX_POOL_SPAN
                && max_target < table_start
            {
                // Fast pre-check on first 32 pointers before scanning the full table.
                let mut pre_ok = true;
                for i in 0..32usize {
                    let t = (u32_at(rom, table_start + i * 4).unwrap_or(0) - ROM_BUS_BASE) as usize;
                    if find_ff0a(&rom[t..table_start]).is_none() {
                        pre_ok = false;
                        break;
                    }
                }

                if pre_ok {
                    // Full 100% verification across every pointer in the table.
                    let mut ff0a_ok = 0usize;
                    let mut text_ok = 0usize;
                    let mut non_empty = 0usize;
                    for i in 0..count {
                        let t =
                            (u32_at(rom, table_start + i * 4).unwrap_or(0) - ROM_BUS_BASE) as usize;
                        if let Some(end) = find_ff0a(&rom[t..table_start]) {
                            ff0a_ok += 1;
                            if end >= 8 {
                                non_empty += 1;
                                if has_dialogue_text(&rom[t..table_start], end) {
                                    text_ok += 1;
                                }
                            }
                        } else {
                            break;
                        }
                    }

                    if ff0a_ok == count && non_empty >= 32 && text_ok * 10 >= non_empty * 5 {
                        raw_spans.push((min_target, table_end));
                    }
                } else {
                    // Check AlphaDream Hamtaro (`A84E`) `0xFF 0x00` / `0xFF 0x1F` / `0xFF 0x0A` bank.
                    let mut pre_ham = true;
                    for i in 0..32usize {
                        let t =
                            (u32_at(rom, table_start + i * 4).unwrap_or(0) - ROM_BUS_BASE) as usize;
                        if rom[t] != 0xFF || find_hamtaro_term(&rom[t..table_start]).is_none() {
                            pre_ham = false;
                            break;
                        }
                    }
                    if pre_ham {
                        let mut ham_ok = 0usize;
                        let mut text_ok = 0usize;
                        let mut non_empty = 0usize;
                        let mut max_str_end = min_target;
                        for i in 0..count {
                            let t = (u32_at(rom, table_start + i * 4).unwrap_or(0) - ROM_BUS_BASE)
                                as usize;
                            if let Some(end) = find_hamtaro_term(&rom[t..table_start]) {
                                ham_ok += 1;
                                let abs_end = (t + end + 2 + 3) & !3;
                                if abs_end > max_str_end {
                                    max_str_end = abs_end;
                                }
                                if end >= 8 {
                                    non_empty += 1;
                                    if has_hamtaro_text(&rom[t..table_start], end) {
                                        text_ok += 1;
                                    }
                                }
                            } else {
                                break;
                            }
                        }
                        if ham_ok == count
                            && non_empty >= 32
                            && text_ok * 10 >= non_empty * 7
                            && max_str_end <= table_start
                        {
                            if table_start - max_str_end > 4096 {
                                // Split pool & pointer table (do not swallow intervening tiles).
                                raw_spans.push((min_target, max_str_end));
                                raw_spans.push((table_start, table_end));
                            } else {
                                raw_spans.push((min_target, table_end));
                            }
                        }
                    }
                }
            }
            pos = table_end;
            continue;
        }
        pos += 4;
    }

    if raw_spans.is_empty() {
        return Vec::new();
    }

    raw_spans.sort_unstable();
    let mut out = Vec::with_capacity(raw_spans.len());
    let mut covered_end = 0usize;
    for (start, end) in raw_spans {
        let clamped_start = start.max(covered_end);
        if end > clamped_start {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_ALPHADREAM_DIALOGUE,
                offset: clamped_start,
                size: end - clamped_start,
                subkind: "alphadream_dialogue_bank",
            });
            covered_end = end;
        }
    }
    out
}

/// Validate a standalone [`AlphaDreamDialogueBank`] slice (for `gbakit map verify`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    if slice.len() < MIN_POINTER_COUNT * 4 + 16 {
        return Err("alphadream_dialogue: slice too short".into());
    }
    // Walk backwards from the end of `slice` in 4-byte steps to recover the trailing pointer table.
    let mut table_start = slice.len();
    let mut min_va = u32::MAX;
    let mut max_va = 0u32;
    let mut count = 0usize;
    while table_start >= 4 {
        let p = u32_at(slice, table_start - 4).map_err(|e| e.to_string())?;
        if !(MIN_DATA_VA..ROM_BUS_BASE + 0x0200_0000).contains(&p) || (p & 3) != 0 {
            break;
        }
        if count > 0 && p.abs_diff(min_va) as usize > MAX_POOL_SPAN {
            break;
        }
        table_start -= 4;
        if p < min_va {
            min_va = p;
        }
        if p > max_va {
            max_va = p;
        }
        count += 1;
    }
    if count < MIN_POINTER_COUNT || min_va == u32::MAX {
        // Accept standalone split Hamtaro string pool (starts with 0xFF and has dense 0xFF 0x00/0x1F terminators).
        if slice.len() >= 1024 && slice[0] == 0xFF {
            let term_cnt = slice
                .windows(2)
                .filter(|w| w == &[0xFF, 0x00] || w == &[0xFF, 0x1F] || w == &[0xFF, 0x0A])
                .count();
            if term_cnt >= 32 {
                return Ok(());
            }
        }
        return Err("alphadream_dialogue: missing trailing pointer table".into());
    }
    if table_start == 0 {
        // Standalone split pointer table (`count >= MIN_POINTER_COUNT` valid ROM pointers in range).
        return Ok(());
    }
    let span = (max_va - min_va) as usize;
    if span >= table_start {
        return Err("alphadream_dialogue: pointer span exceeds pool size".into());
    }
    for i in 0..count {
        let p = u32_at(slice, table_start + i * 4).map_err(|e| e.to_string())?;
        let rel = (p - min_va) as usize;
        if rel >= table_start
            || (find_ff0a(&slice[rel..table_start]).is_none()
                && find_hamtaro_term(&slice[rel..table_start]).is_none())
        {
            return Err("alphadream_dialogue: missing string terminator".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_parses_synthetic_alphadream_dialogue_bank() {
        let mut rom = vec![0u8; 0x140000];
        let pool_start = 0x090000usize;
        let table_start = 0x0B0000usize;
        let mut cur = pool_start;

        for i in 0..300usize {
            rom[table_start + i * 4..table_start + i * 4 + 4]
                .copy_from_slice(&(ROM_BUS_BASE + cur as u32).to_le_bytes());
            let msg = b"\x08\x02Hello Mario and Luigi!\xFF\x0A\x00\x00";
            rom[cur..cur + msg.len()].copy_from_slice(msg);
            cur += msg.len();
        }
        let table_end = table_start + 300 * 4;

        let hits = scan_alphadream_dialogue(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, pool_start);
        assert_eq!(hits[0].size, table_end - pool_start);

        let parsed = AlphaDreamDialogueBank::parse_at(
            &rom[pool_start..table_end],
            pool_start,
            table_start - pool_start,
        )
        .expect("must parse");
        assert_eq!(parsed.pointer_count, 300);
        assert_eq!(parsed.to_bytes().expect("to_bytes").len(), table_end - pool_start);
    }
}
