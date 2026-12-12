//! Pointer-guided ASCII and Shift-JIS null-terminated string pool harvester.
//!
//! Walks verified Wait State 0 (`0x08000000`) ROM pointer tables discovered by
//! [`crate::scan_pointer_tables`], follows every unique non-null target offset,
//! and validates null-terminated printable ASCII or strict JIS X 0208 Shift-JIS
//! string pools before merging tightly-packed string spans into clean extents.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{scan_pointer_tables, PointerTable, PointerTableScanOptions};

use super::{FORMAT_ID_TEXT_ASCII_TABLE, FORMAT_ID_TEXT_SJIS_TABLE};

/// Maximum content length (excluding NUL terminator) for a single pointer-guided string.
pub const MAX_PTR_STRING_LEN: usize = 4096;
/// Minimum content length (excluding NUL terminator) for a single pointer-guided string.
pub const MIN_PTR_STRING_LEN: usize = 2;
/// Minimum unique valid string targets required per pointer table.
pub const MIN_UNIQUE_TEXT_TARGETS: usize = 8;
/// Maximum alignment padding gap (bytes) allowed when merging consecutive string spans.
pub const MAX_MERGE_GAP_BYTES: usize = 4;
/// Minimum merged byte length required for an emitted text table extent.
pub const MIN_TEXT_EXTENT_BYTES: usize = 64;

/// Text encoding kind for a pointer-guided text table extent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PtrTextEncoding {
    /// Null-terminated printable ASCII string pool (`text.ascii-table`).
    Ascii,
    /// Null-terminated Shift-JIS (JIS X 0208) string pool (`text.sjis-table`).
    ShiftJis,
}

impl PtrTextEncoding {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(self) -> &'static str {
        match self {
            Self::Ascii => FORMAT_ID_TEXT_ASCII_TABLE,
            Self::ShiftJis => FORMAT_ID_TEXT_SJIS_TABLE,
        }
    }

    /// Short ID prefix used in generated asset map entry identifiers.
    #[must_use]
    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::Ascii => "text_ascii",
            Self::ShiftJis => "text_sjis",
        }
    }
}

/// A verified, contiguous null-terminated ASCII or Shift-JIS string pool extent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtrTextExtent {
    /// Encoding classification (`text.ascii-table` or `text.sjis-table`).
    pub encoding: PtrTextEncoding,
    /// ROM file offset where the text extent begins.
    pub offset: usize,
    /// Exact byte length of the text extent (ends with NUL terminator).
    pub size: usize,
    /// Number of decoded pointer-referenced strings merged into this extent.
    pub string_count: usize,
}

impl PtrTextExtent {
    /// Canonical `formatkit.asset-map.v1` format identifier.
    #[must_use]
    pub const fn format_id(&self) -> &'static str {
        self.encoding.format_id()
    }
}

#[derive(Debug, Clone, Copy)]
struct StringProbe {
    /// End offset of the string including its NUL terminator (`rom[end - 1] == 0`).
    end: usize,
    /// Valid printable ASCII string with at least one ASCII letter (`A-Z`/`a-z`).
    is_ascii: bool,
    /// Valid Shift-JIS byte sequence (ASCII, half-width katakana, and/or valid 2-byte SJIS).
    is_sjis: bool,
    /// Contains at least one genuine multi-byte JIS X 0208 character (`0x8140..=0x9FFC` or `0xE040..=0xEAA4`).
    has_sjis_multibyte: bool,
}

#[inline]
fn is_allowed_ascii_byte(b: u8) -> bool {
    (0x20..=0x7E).contains(&b) || b == b'\n' || b == b'\r' || b == b'\t'
}

#[inline]
fn is_sjis_lead_byte(b: u8) -> bool {
    (0x81..=0x9F).contains(&b) || (0xE0..=0xEF).contains(&b)
}

#[inline]
fn is_sjis_trail_byte(b: u8) -> bool {
    (0x40..=0x7E).contains(&b) || (0x80..=0xFC).contains(&b)
}

#[inline]
fn is_genuine_jis_x_0208(code: u16) -> bool {
    (0x8140..=0x9FFC).contains(&code) || (0xE040..=0xEAA4).contains(&code)
}

/// Probe a single null-terminated string starting at `offset` in `rom`.
fn probe_string_at(rom: &[u8], offset: usize) -> Option<StringProbe> {
    if offset >= rom.len() {
        return None;
    }
    let max_end = offset
        .saturating_add(MAX_PTR_STRING_LEN)
        .saturating_add(1)
        .min(rom.len());
    let window = &rom[offset..max_end];
    let nul_rel = window.iter().position(|&b| b == 0)?;
    if !(MIN_PTR_STRING_LEN..=MAX_PTR_STRING_LEN).contains(&nul_rel) {
        return None;
    }
    let content = &window[..nul_rel];

    // Check ASCII validity + letter requirement
    let mut all_ascii = true;
    let mut has_ascii_letter = false;
    for &b in content {
        if !is_allowed_ascii_byte(b) {
            all_ascii = false;
            break;
        }
        if b.is_ascii_alphabetic() {
            has_ascii_letter = true;
        }
    }
    let is_ascii = all_ascii && has_ascii_letter;

    // Check Shift-JIS validity + genuine JIS X 0208 multi-byte presence
    let (is_sjis, has_sjis_multibyte) = if all_ascii {
        (true, false)
    } else {
        let (ok, mb_bytes) = check_sjis_bytes(content);
        (ok, mb_bytes > 0)
    };

    if !is_ascii && !is_sjis {
        return None;
    }

    Some(StringProbe {
        end: offset + nul_rel + 1,
        is_ascii,
        is_sjis,
        has_sjis_multibyte,
    })
}

/// Returns `(is_valid_sjis, genuine_jis_x_0208_multibyte_bytes)`.
fn check_sjis_bytes(content: &[u8]) -> (bool, usize) {
    let mut i = 0usize;
    let mut mb_bytes = 0usize;
    while i < content.len() {
        let b = content[i];
        if is_allowed_ascii_byte(b) || (0xA1..=0xDF).contains(&b) {
            i += 1;
        } else if is_sjis_lead_byte(b) {
            if i + 1 >= content.len() {
                return (false, 0);
            }
            let b2 = content[i + 1];
            if !is_sjis_trail_byte(b2) {
                return (false, 0);
            }
            let code = (u16::from(b) << 8) | u16::from(b2);
            if is_genuine_jis_x_0208(code) {
                mb_bytes += 2;
            }
            i += 2;
        } else {
            return (false, 0);
        }
    }
    (true, mb_bytes)
}

/// Scan `rom` for pointer-guided ASCII and Shift-JIS text table extents using
/// default strict [`PointerTableScanOptions`].
#[must_use]
pub fn scan_ptr_text(rom: &[u8]) -> Vec<PtrTextExtent> {
    let tables = scan_pointer_tables(rom, PointerTableScanOptions::default());
    scan_ptr_text_from_tables(rom, &tables)
}

/// Harvest pointer-guided ASCII and Shift-JIS text table extents from an already-scanned
/// list of verified [`PointerTable`]s.
#[must_use]
pub fn scan_ptr_text_from_tables(rom: &[u8], tables: &[PointerTable]) -> Vec<PtrTextExtent> {
    if rom.is_empty() || tables.is_empty() {
        return Vec::new();
    }

    let mut probe_cache: HashMap<usize, Option<StringProbe>> = HashMap::new();
    let mut ascii_spans: Vec<(usize, usize)> = Vec::new();
    let mut sjis_spans: Vec<(usize, usize, bool)> = Vec::new();

    for table in tables {
        if table.non_null_count < MIN_UNIQUE_TEXT_TARGETS
            || table.distinct_targets < MIN_UNIQUE_TEXT_TARGETS
        {
            continue;
        }

        let mut table_seen: HashMap<usize, Option<StringProbe>> = HashMap::new();
        let mut ascii_ends: HashSet<usize> = HashSet::new();
        let mut sjis_ends: HashSet<usize> = HashSet::new();
        let mut ascii_entries = 0usize;
        let mut sjis_entries = 0usize;
        let mut unique_ascii = 0usize;
        let mut unique_sjis = 0usize;
        let mut pool_has_sjis_mb = false;
        let mut invalid_both = 0usize;
        let max_invalid_both = table.non_null_count / 4; // >25% invalid => cannot reach 75%

        let mut bailed = false;
        for entry in &table.entries {
            let Some(off) = entry.target_offset else {
                continue;
            };
            let probe = if let Some(&cached) = table_seen.get(&off) {
                cached
            } else {
                let p = *probe_cache
                    .entry(off)
                    .or_insert_with(|| probe_string_at(rom, off));
                table_seen.insert(off, p);
                if let Some(sp) = p {
                    if sp.is_ascii {
                        unique_ascii += 1;
                        ascii_ends.insert(sp.end);
                    }
                    if sp.is_sjis {
                        unique_sjis += 1;
                        sjis_ends.insert(sp.end);
                    }
                    if sp.has_sjis_multibyte {
                        pool_has_sjis_mb = true;
                    }
                }
                p
            };

            if let Some(sp) = probe {
                if sp.is_ascii {
                    ascii_entries += 1;
                }
                if sp.is_sjis {
                    sjis_entries += 1;
                }
            } else {
                invalid_both += 1;
                if invalid_both > max_invalid_both {
                    bailed = true;
                    break;
                }
            }
        }
        if bailed {
            continue;
        }

        let qualifies_ascii = unique_ascii >= MIN_UNIQUE_TEXT_TARGETS
            && ascii_ends.len() >= MIN_UNIQUE_TEXT_TARGETS
            && ascii_entries.saturating_mul(4) >= table.non_null_count.saturating_mul(3);
        let qualifies_sjis = !qualifies_ascii
            && pool_has_sjis_mb
            && unique_sjis >= MIN_UNIQUE_TEXT_TARGETS
            && sjis_ends.len() >= MIN_UNIQUE_TEXT_TARGETS
            && sjis_entries.saturating_mul(4) >= table.non_null_count.saturating_mul(3);

        if qualifies_ascii {
            for (&off, &probe_opt) in &table_seen {
                if let Some(sp) = probe_opt {
                    if sp.is_ascii {
                        ascii_spans.push((off, sp.end));
                    }
                }
            }
        } else if qualifies_sjis {
            for (&off, &probe_opt) in &table_seen {
                if let Some(sp) = probe_opt {
                    if sp.is_sjis {
                        sjis_spans.push((off, sp.end, sp.has_sjis_multibyte));
                    }
                }
            }
        }
    }

    let mut extents = Vec::new();
    merge_ascii_spans(rom, &mut ascii_spans, &mut extents);
    merge_sjis_spans(rom, &mut sjis_spans, &mut extents);

    extents.sort_by(|a, b| {
        a.offset
            .cmp(&b.offset)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.encoding.cmp(&b.encoding))
    });
    extents
}

fn merge_ascii_spans(
    rom: &[u8],
    spans: &mut [(usize, usize)],
    out: &mut Vec<PtrTextExtent>,
) {
    if spans.is_empty() {
        return;
    }
    spans.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    let mut cur_start = spans[0].0;
    let mut cur_end = spans[0].1;
    let mut count = 1usize;

    for &(start, end) in &spans[1..] {
        if start == cur_start && end <= cur_end {
            continue;
        }
        if start <= cur_end {
            cur_end = cur_end.max(end);
            count += 1;
        } else if start - cur_end <= MAX_MERGE_GAP_BYTES
            && rom[cur_end..start].iter().all(|&b| b == 0)
        {
            cur_end = end;
            count += 1;
        } else {
            emit_extent_if_valid(
                rom,
                PtrTextEncoding::Ascii,
                cur_start,
                cur_end,
                count,
                false,
                out,
            );
            cur_start = start;
            cur_end = end;
            count = 1;
        }
    }
    emit_extent_if_valid(
        rom,
        PtrTextEncoding::Ascii,
        cur_start,
        cur_end,
        count,
        false,
        out,
    );
}

fn merge_sjis_spans(
    rom: &[u8],
    spans: &mut [(usize, usize, bool)],
    out: &mut Vec<PtrTextExtent>,
) {
    if spans.is_empty() {
        return;
    }
    spans.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    let mut cur_start = spans[0].0;
    let mut cur_end = spans[0].1;
    let mut cur_has_mb = spans[0].2;
    let mut count = 1usize;

    for &(start, end, has_mb) in &spans[1..] {
        if start == cur_start && end <= cur_end {
            cur_has_mb |= has_mb;
            continue;
        }
        if start <= cur_end {
            cur_end = cur_end.max(end);
            cur_has_mb |= has_mb;
            count += 1;
        } else if start - cur_end <= MAX_MERGE_GAP_BYTES
            && rom[cur_end..start].iter().all(|&b| b == 0)
        {
            cur_end = end;
            cur_has_mb |= has_mb;
            count += 1;
        } else {
            emit_extent_if_valid(
                rom,
                PtrTextEncoding::ShiftJis,
                cur_start,
                cur_end,
                count,
                cur_has_mb,
                out,
            );
            cur_start = start;
            cur_end = end;
            cur_has_mb = has_mb;
            count = 1;
        }
    }
    emit_extent_if_valid(
        rom,
        PtrTextEncoding::ShiftJis,
        cur_start,
        cur_end,
        count,
        cur_has_mb,
        out,
    );
}

fn emit_extent_if_valid(
    rom: &[u8],
    encoding: PtrTextEncoding,
    start: usize,
    end: usize,
    string_count: usize,
    has_sjis_mb: bool,
    out: &mut Vec<PtrTextExtent>,
) {
    let size = end.saturating_sub(start);
    if size < MIN_TEXT_EXTENT_BYTES || end > rom.len() {
        return;
    }
    let slice = &rom[start..end];
    match encoding {
        PtrTextEncoding::Ascii => {
            if validate_ascii_table_slice(slice).is_ok() {
                out.push(PtrTextExtent {
                    encoding: PtrTextEncoding::Ascii,
                    offset: start,
                    size,
                    string_count,
                });
            }
        }
        PtrTextEncoding::ShiftJis => {
            if has_sjis_mb && validate_sjis_table_slice(slice).is_ok() {
                out.push(PtrTextExtent {
                    encoding: PtrTextEncoding::ShiftJis,
                    offset: start,
                    size,
                    string_count,
                });
            } else if !has_sjis_mb && validate_ascii_table_slice(slice).is_ok() {
                // Pure-ASCII sub-extent referenced by a mixed Shift-JIS pointer table.
                out.push(PtrTextExtent {
                    encoding: PtrTextEncoding::Ascii,
                    offset: start,
                    size,
                    string_count,
                });
            }
        }
    }
}

/// Validate a `text.ascii-table` slice: null-terminated pool of printable ASCII strings
/// (with optional NUL alignment padding) containing at least one ASCII letter.
pub fn validate_ascii_table_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_PTR_STRING_LEN + 1 {
        return Err(format!(
            "text.ascii-table slice too short ({} bytes)",
            slice.len()
        ));
    }
    if *slice.last().unwrap_or(&1) != 0 {
        return Err("text.ascii-table slice is not NUL-terminated".to_string());
    }
    let mut string_count = 0usize;
    let mut has_letter = false;
    for part in slice.split(|&b| b == 0) {
        if part.is_empty() {
            continue;
        }
        string_count += 1;
        for &b in part {
            if !is_allowed_ascii_byte(b) {
                return Err(format!(
                    "text.ascii-table contains invalid byte 0x{b:02X}"
                ));
            }
            if b.is_ascii_alphabetic() {
                has_letter = true;
            }
        }
    }
    if string_count == 0 {
        return Err("text.ascii-table contains no non-empty strings".to_string());
    }
    if !has_letter {
        return Err("text.ascii-table contains no ASCII letters".to_string());
    }
    Ok(())
}

/// Validate a `text.sjis-table` slice: null-terminated pool of valid Shift-JIS strings
/// (with optional NUL alignment padding) containing at least one genuine multi-byte
/// JIS X 0208 character (`0x8140..=0x9FFC` or `0xE040..=0xEAA4`).
pub fn validate_sjis_table_slice(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_PTR_STRING_LEN + 1 {
        return Err(format!(
            "text.sjis-table slice too short ({} bytes)",
            slice.len()
        ));
    }
    if *slice.last().unwrap_or(&1) != 0 {
        return Err("text.sjis-table slice is not NUL-terminated".to_string());
    }
    let mut string_count = 0usize;
    let mut total_bytes = 0usize;
    let mut mb_bytes = 0usize;
    for part in slice.split(|&b| b == 0) {
        if part.is_empty() {
            continue;
        }
        string_count += 1;
        let (ok, mb) = check_sjis_bytes(part);
        if !ok {
            return Err("text.sjis-table contains invalid Shift-JIS byte sequence".to_string());
        }
        total_bytes += part.len();
        mb_bytes += mb;
    }
    if string_count == 0 {
        return Err("text.sjis-table contains no non-empty strings".to_string());
    }
    if mb_bytes == 0 || mb_bytes.saturating_mul(4) < total_bytes {
        return Err(
            "text.sjis-table lacks sufficient genuine multi-byte JIS X 0208 characters".to_string(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ROM_BUS_BASE;

    fn write_aligned_pool(rom: &mut [u8], table_off: usize, mut pool_off: usize, strings: &[&[u8]]) {
        for (i, s) in strings.iter().enumerate() {
            let ptr = ROM_BUS_BASE + pool_off as u32;
            let p_off = table_off + i * 4;
            rom[p_off..p_off + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[pool_off..pool_off + s.len()].copy_from_slice(s);
            rom[pool_off + s.len()] = 0;
            // 4-byte align next string with NUL padding (up to 3 zero bytes)
            let next = pool_off + s.len() + 1;
            let aligned = (next + 3) & !3;
            for b in &mut rom[next..aligned] {
                *b = 0;
            }
            pool_off = aligned;
        }
    }

    #[test]
    fn harvests_ascii_text_pool_from_pointer_table() {
        let mut rom = vec![0xFFu8; 0x2000];
        let strings: &[&[u8]] = &[
            b"NEW GAME",
            b"CONTINUE",
            b"OPTIONS",
            b"SOUND TEST",
            b"HIGH SCORES",
            b"CREDITS",
            b"STAGE SELECT",
            b"TIME ATTACK",
            b"MULTIPLAYER",
            b"PRESS START",
        ];
        write_aligned_pool(&mut rom, 0x200, 0x400, strings);

        let extents = scan_ptr_text(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].encoding, PtrTextEncoding::Ascii);
        assert_eq!(extents[0].format_id(), FORMAT_ID_TEXT_ASCII_TABLE);
        assert_eq!(extents[0].offset, 0x400);
        assert!(extents[0].size >= 64);
        assert_eq!(extents[0].string_count, strings.len());

        let slice = &rom[extents[0].offset..extents[0].offset + extents[0].size];
        assert!(validate_ascii_table_slice(slice).is_ok());
    }

    #[test]
    fn harvests_sjis_text_pool_from_pointer_table() {
        let mut rom = vec![0xFFu8; 0x2000];
        // Valid Shift-JIS Hiragana / Katakana / Kanji strings:
        // "はじめる" = 82 CD 82 B6 82 DF 82 E9
        // "つづきから" = 82 C2 82 C3 82 AB 82 A9 82 E7
        // "オプション" = 83 49 83 76 83 56 83 87 83 93
        // "セーブ" = 83 5A 81 5B 83 75
        // "ロード" = 83 8D 81 5B 83 68
        // "アイテム" = 83 41 83 43 83 65 83 80
        // "そうび" = 82 BB 82 A4 82 D1
        // "ステータス" = 83 58 83 65 81 5B 83 5E 83 58
        // "HP" (mixed ASCII inside SJIS table)
        let strings: &[&[u8]] = &[
            &[0x82, 0xCD, 0x82, 0xB6, 0x82, 0xDF, 0x82, 0xE9],
            &[0x82, 0xC2, 0x82, 0xC3, 0x82, 0xAB, 0x82, 0xA9, 0x82, 0xE7],
            &[0x83, 0x49, 0x83, 0x76, 0x83, 0x56, 0x83, 0x87, 0x83, 0x93],
            &[0x83, 0x5A, 0x81, 0x5B, 0x83, 0x75],
            &[0x83, 0x8D, 0x81, 0x5B, 0x83, 0x68],
            &[0x83, 0x41, 0x83, 0x43, 0x83, 0x65, 0x83, 0x80],
            &[0x82, 0xBB, 0x82, 0xA4, 0x82, 0xD1],
            &[0x83, 0x58, 0x83, 0x65, 0x81, 0x5B, 0x83, 0x5E, 0x83, 0x58],
            b"HP 999",
        ];
        write_aligned_pool(&mut rom, 0x200, 0x500, strings);

        let extents = scan_ptr_text(&rom);
        assert_eq!(extents.len(), 1);
        assert_eq!(extents[0].encoding, PtrTextEncoding::ShiftJis);
        assert_eq!(extents[0].format_id(), FORMAT_ID_TEXT_SJIS_TABLE);
        assert_eq!(extents[0].offset, 0x500);
        assert!(extents[0].size >= 64);

        let slice = &rom[extents[0].offset..extents[0].offset + extents[0].size];
        assert!(validate_sjis_table_slice(slice).is_ok());
    }

    #[test]
    fn rejects_binary_noise_and_invalid_utf_or_truncated_sjis() {
        let mut rom = vec![0xFFu8; 0x2000];
        // Pointer table pointing to binary noise (control bytes / invalid trail bytes)
        for i in 0..10usize {
            let target = 0x600 + i * 16;
            let ptr = ROM_BUS_BASE + target as u32;
            let p_off = 0x200 + i * 4;
            rom[p_off..p_off + 4].copy_from_slice(&ptr.to_le_bytes());
            rom[target..target + 8].copy_from_slice(&[0x81, 0x3F, 0x01, 0x02, 0xFE, 0x7F, 0x1B, 0x00]);
        }
        assert!(scan_ptr_text(&rom).is_empty());

        // Regression: 8+ pointers into a single binary/tile blob ending in one NUL with
        // mostly half-width katakana bytes (`0xDD`, `0xAA`) and 1% accidental SJIS pairs
        // must be rejected (both by distinct-NUL-endpoint check and >=25% multi-byte ratio).
        let mut tile_rom = vec![0xFFu8; 0x2000];
        let mut blob = vec![0xDDu8; 256];
        blob[10] = 0x8F;
        blob[11] = 0x62;
        blob[255] = 0x00;
        tile_rom[0x600..0x700].copy_from_slice(&blob);
        for i in 0..10usize {
            let ptr = ROM_BUS_BASE + (0x600 + i * 16) as u32;
            tile_rom[0x200 + i * 4..0x200 + (i + 1) * 4].copy_from_slice(&ptr.to_le_bytes());
        }
        assert!(scan_ptr_text(&tile_rom).is_empty());
        assert!(validate_sjis_table_slice(&blob).is_err());

        // Direct validator rejection checks
        assert!(validate_ascii_table_slice(b"NO_NUL").is_err());
        assert!(validate_ascii_table_slice(b"123456\0").is_err());
        assert!(validate_ascii_table_slice(b"BAD\x01BYTE\0").is_err());
        assert!(validate_sjis_table_slice(b"PURE ASCII ONLY\0").is_err());
        assert!(validate_sjis_table_slice(&[0x82, 0xCD, 0x82, 0x00]).is_err()); // truncated 2-byte SJIS
        assert!(validate_sjis_table_slice(&[0x82, 0x7F, 0x00]).is_err()); // invalid trail byte 0x7F
    }
}
