//! Brownie Brown `0x1A`-tagged Shift-JIS script bank scanner (`studio.brownie-sjis-script`).
//!
//! Clean-room structural parser verified on *Sennen Kazoku* (`BKAJ`, Brownie Brown / Nintendo),
//! which stores `20,000+` dialogue and event script records (`~2.8 MiB`) as contiguous
//! 4-byte-aligned Shift-JIS strings interspersed with `0x1A <opcode>` control sequences and
//! terminated by `[0x1A, 0xFF]` + `0..=3` NUL alignment bytes.
//!
//! ## Zero-FP Architecture
//! - `0x1A` is never a valid Shift-JIS lead (`0x81..=0x9F`, `0xE0..=0xEA`) or trail
//!   (`0x40..=0xFC`) byte, making `[0x1A, 0xFF]` an unambiguous record terminator.
//! - Every record in a bank must end on `[0x1A, 0xFF]` followed by `0..=3` `0x00` bytes
//!   to 4-byte alignment, and satisfy per-record Shift-JIS / `0x1A`-opcode grammar density.
//! - Every emitted bank requires `>= 6` contiguous records (`>= 4` strong Shift-JIS records
//!   with `>= 8` Shift-JIS bytes each), total size `>= 512 B`, and overall Shift-JIS byte
//!   density `>= 35%`, anchored on 4-byte-aligned GBA ROM pointer targets.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use formatkit_core::u32_at;

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_BROWNIE_SJIS_SCRIPT};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum ROM offset for script banks (avoids early code/vector area).
const MIN_BANK_OFFSET: usize = 0x2_0000;

/// Maximum byte length of a single `0x1A FF`-terminated script record.
const MAX_RECORD_LEN: usize = 4096;

/// Minimum contiguous records required to emit a script bank.
const MIN_BANK_RECORDS: usize = 6;

/// Minimum strong Shift-JIS records (`>= 8` Shift-JIS bytes) required per bank.
const MIN_STRONG_RECORDS: usize = 4;

/// Minimum total byte size of an emitted script bank.
const MIN_BANK_BYTES: usize = 512;

/// Minimum overall Shift-JIS byte percentage (`35%`) across a bank.
const MIN_BANK_SJIS_PCT: usize = 35;

#[inline]
fn is_sjis_pair(b0: u8, b1: u8) -> bool {
    ((0x81..=0x9F).contains(&b0) || (0xE0..=0xEA).contains(&b0))
        && (0x40..=0xFC).contains(&b1)
        && b1 != 0x7F
}

/// Statistics for one parsed `0x1A FF`-terminated Shift-JIS script record.
#[derive(Debug, Clone, Copy)]
struct ParsedRecord {
    /// Total 4-byte-aligned byte length of this record (including `1A FF` and NUL pad).
    len: usize,
    /// Number of valid 2-byte Shift-JIS bytes in the record body.
    sjis_bytes: usize,
    /// Number of `0x1A` control tags (including the terminating `0x1A 0xFF`).
    tag1a_count: usize,
}

/// Parse a single 4-byte-aligned `0x1A FF`-terminated script record starting at `slice[0]`.
fn parse_record(slice: &[u8]) -> Option<ParsedRecord> {
    if slice.len() < 4 {
        return None;
    }
    let search_lim = slice.len().min(MAX_RECORD_LEN);
    let term_pos = slice[..search_lim]
        .windows(2)
        .position(|w| w[0] == 0x1A && w[1] == 0xFF)?;

    let raw_end = term_pos + 2;
    let aligned_end = align_up_4(raw_end);
    if aligned_end > slice.len() {
        return None;
    }
    // All alignment padding bytes after `1A FF` must be 0x00.
    if slice[raw_end..aligned_end].iter().any(|&b| b != 0) {
        return None;
    }

    let body = &slice[..term_pos];
    let mut sjis_bytes = 0usize;
    let mut ascii_bytes = 0usize;
    let mut tag1a_count = 1usize; // counts the terminating 1A FF
    let mut i = 0usize;

    while i < body.len() {
        let b = body[i];
        if b == 0x1A {
            tag1a_count += 1;
            i = (i + 2).min(body.len());
        } else if i + 1 < body.len() && is_sjis_pair(b, body[i + 1]) {
            sjis_bytes += 2;
            i += 2;
        } else if (0x20..=0x7E).contains(&b) || b == 0x0A || b == 0x00 {
            ascii_bytes += 1;
            i += 1;
        } else {
            i += 1;
        }
    }

    let body_len = body.len();
    let is_control_stub =
        aligned_end <= 64 && tag1a_count >= 3 && !body.is_empty() && body[0] == 0x1A;
    let explained = sjis_bytes + ascii_bytes + (tag1a_count.saturating_sub(1)) * 4;
    let is_valid_text = sjis_bytes >= 4 && explained * 100 >= body_len * 55;

    if !is_control_stub && !is_valid_text {
        return None;
    }

    Some(ParsedRecord {
        len: aligned_end,
        sjis_bytes,
        tag1a_count,
    })
}

/// Validate a standalone `studio.brownie-sjis-script` bank slice.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_BANK_BYTES || (slice.len() & 3) != 0 {
        return Err(format!(
            "brownie-sjis-script invalid slice length {}",
            slice.len()
        ));
    }

    let mut pos = 0usize;
    let mut count = 0usize;
    let mut strong = 0usize;
    let mut tot_sjis = 0usize;
    let mut tot_1a = 0usize;

    while pos < slice.len() {
        let rec = parse_record(&slice[pos..]).ok_or_else(|| {
            format!("brownie-sjis-script invalid record at offset 0x{pos:x}")
        })?;
        pos += rec.len;
        count += 1;
        if rec.sjis_bytes >= 8 {
            strong += 1;
        }
        tot_sjis += rec.sjis_bytes;
        tot_1a += rec.tag1a_count;
    }

    if count < MIN_BANK_RECORDS || strong < MIN_STRONG_RECORDS || tot_1a < MIN_BANK_RECORDS {
        return Err(format!(
            "brownie-sjis-script insufficient records (count={count}, strong={strong})"
        ));
    }
    if tot_sjis * 100 < slice.len() * MIN_BANK_SJIS_PCT {
        return Err(format!(
            "brownie-sjis-script low Shift-JIS density ({tot_sjis}/{})",
            slice.len()
        ));
    }

    Ok(())
}

/// Scan a GBA ROM image for verified Brownie Brown `0x1A`-tagged Shift-JIS script banks.
pub fn scan_brownie_sjis_script(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_BANK_OFFSET + MIN_BANK_BYTES {
        return Vec::new();
    }
    let rom_end_addr = ROM_BUS_BASE + n as u32;
    let min_target_addr = ROM_BUS_BASE + MIN_BANK_OFFSET as u32;

    // Phase 1: Collect 4-byte-aligned GBA ROM pointer targets.
    let mut ptr_targets: BTreeSet<usize> = BTreeSet::new();
    let mut off = HEADER_SIZE;
    while off + 4 <= n {
        let v = u32_at(rom, off).unwrap_or(0);
        if v >= min_target_addr && v < rom_end_addr && (v & 3) == 0 {
            let tgt = (v - ROM_BUS_BASE) as usize;
            if tgt + 4 <= n {
                ptr_targets.insert(tgt);
            }
        }
        off += 4;
    }

    if ptr_targets.len() < MIN_BANK_RECORDS {
        return Vec::new();
    }

    // Phase 2: Parse pointer-anchored records.
    let mut parsed_map: BTreeMap<usize, ParsedRecord> = BTreeMap::new();
    for &tgt in &ptr_targets {
        if let Some(rec) = parse_record(&rom[tgt..]) {
            parsed_map.insert(tgt, rec);
        }
    }

    if parsed_map.len() < MIN_BANK_RECORDS {
        return Vec::new();
    }

    // Phase 3: Walk contiguous chains of records into script banks.
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    let mut extents = Vec::new();

    for &start in parsed_map.keys() {
        if visited.contains(&start) {
            continue;
        }
        let mut cur = start;
        let mut count = 0usize;
        let mut strong = 0usize;
        let mut tot_sjis = 0usize;
        let mut chain_offsets = Vec::new();

        while cur + 4 <= n {
            if visited.contains(&cur) {
                break;
            }
            let rec = match parsed_map.get(&cur).copied() {
                Some(r) => r,
                None => match parse_record(&rom[cur..]) {
                    Some(r) => r,
                    None => break,
                },
            };
            chain_offsets.push(cur);
            cur += rec.len;
            count += 1;
            if rec.sjis_bytes >= 8 {
                strong += 1;
            }
            tot_sjis += rec.sjis_bytes;
        }

        let size = cur - start;
        if count >= MIN_BANK_RECORDS
            && strong >= MIN_STRONG_RECORDS
            && size >= MIN_BANK_BYTES
            && tot_sjis * 100 >= size * MIN_BANK_SJIS_PCT
        {
            for o in chain_offsets {
                visited.insert(o);
            }
            extents.push(DetectedFormatExtent {
                offset: start,
                size,
                format_id: FORMAT_ID_BROWNIE_SJIS_SCRIPT,
                subkind: "brownie_sjis_script",
            });
        }
    }

    extents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_validates_synthetic_brownie_sjis_bank() {
        let mut rom = vec![0xFFu8; 0x3_0000];
        let mut ptr_off = 0x2_0000usize;
        let mut cur = 0x2_2000usize;
        let bank_start = cur;

        // 8 contiguous Shift-JIS records terminated with 1A FF + 0-pad to 4B
        let sample_sjis: &[u8] = &[
            0x82, 0xA0, 0x82, 0xA2, 0x82, 0xA4, 0x82, 0xA6, 0x82, 0xA8, 0x1A, 0x03, 0x0A, 0x82,
            0xB5, 0x82, 0xDC, 0x82, 0xB5, 0x82, 0xBD, 0x81, 0x49,
        ];
        for _ in 0..24 {
            let ptr = ROM_BUS_BASE + cur as u32;
            rom[ptr_off..ptr_off + 4].copy_from_slice(&ptr.to_le_bytes());
            ptr_off += 4;
            rom[cur..cur + sample_sjis.len()].copy_from_slice(sample_sjis);
            cur += sample_sjis.len();
            rom[cur] = 0x1A;
            rom[cur + 1] = 0xFF;
            cur += 2;
            while (cur & 3) != 0 {
                rom[cur] = 0;
                cur += 1;
            }
        }
        let bank_len = cur - bank_start;

        let hits = scan_brownie_sjis_script(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_start);
        assert_eq!(hits[0].size, bank_len);
        validate(&rom[bank_start..bank_start + bank_len]).expect("validate");
    }
}
