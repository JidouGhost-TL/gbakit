//! Majesco / Digital Factory Boxing Sprite & Tilemap Bank scanner (`studio.majesco-boxing-bank`).
//!
//! Verified against retail *Boxing Fever* (`ABOE`, `1,004` 8-slice 4bpp nibble-RLE sprites
//! (`4.332 MiB`) + `997` 2-bit-opcode RLE tilemaps (`0.214 MiB`) = `4.546 MiB`).
//!
//! ## Format Specification
//! A 4-byte-aligned ROM pointer table (`>= 32` entries) references a contiguous pool of
//! 4-byte-aligned compressed graphics entries, each of which is either:
//! 1. **Majesco 8-slice 4bpp nibble-RLE sprite** (`gba_compress::decode_majesco_nibble_rle`):
//!    8 row-slices terminated by `(b >> 4) == 0`, each emitting an identical non-zero multiple
//!    of 8 pixels (`tile_count * 8`).
//! 2. **Majesco 2-bit-opcode RLE tilemap**: stream of control bytes `b` (`op = b >> 6`,
//!    `cnt = b & 0x3F`, `cnt >= 1`):
//!    - `op == 0`: emit `cnt` blank tile entries
//!    - `op == 1`: emit `cnt` sequential tile indices
//!    - `op == 2`: copy `cnt` literal `u16` tile entries (`cnt * 2` bytes)
//!    - `op == 3`: repeat one `u16` tile entry (`2` bytes) `cnt` times.
//!
//!    Each tilemap decodes cleanly to `0x280` (`640`, 32×20 screen) or `0x980` (`2,432`) tiles.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;
use gba_compress::decode_majesco_nibble_rle;

use super::{DetectedFormatExtent, FORMAT_ID_MAJESCO_BOXING_BANK};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum consecutive ROM pointers required for a candidate table.
const MIN_TABLE_PTRS: usize = 32;

/// Minimum contiguous verified entries required to emit a bank extent.
const MIN_BANK_ENTRIES: usize = 4;

/// Minimum byte size of an emitted bank extent.
const MIN_BANK_BYTES: usize = 256;

/// Valid tilemap output lengths for Majesco 2-bit-opcode RLE tilemaps.
const TILEMAP_TARGETS: [usize; 2] = [0x280, 0x980];

/// Verify a Majesco 2-bit-opcode RLE tilemap decoding to exact `target_tiles`.
///
/// Returns `Some(consumed_bytes)` on exact match.
fn decode_majesco_tilemap_len(input: &[u8], target_tiles: usize) -> Option<usize> {
    let mut pos = 0usize;
    let mut out = 0usize;
    while out < target_tiles {
        let b = *input.get(pos)?;
        pos += 1;
        let op = b >> 6;
        let cnt = (b & 0x3F) as usize;
        if cnt == 0 {
            return None;
        }
        out += cnt;
        match op {
            0 | 1 => {}
            2 => {
                pos = pos.checked_add(cnt * 2)?;
                if pos > input.len() {
                    return None;
                }
            }
            3 => {
                pos = pos.checked_add(2)?;
                if pos > input.len() {
                    return None;
                }
            }
            _ => unreachable!(),
        }
    }
    if out == target_tiles {
        Some(pos)
    } else {
        None
    }
}

/// Try to parse one 4-byte-aligned Majesco sprite or tilemap at `slice[0]`.
///
/// Returns `Some(aligned_size)` if the entry decodes cleanly.
fn parse_entry_len(slice: &[u8], expected_span: Option<usize>) -> Option<usize> {
    if let Ok((_, consumed)) = decode_majesco_nibble_rle(slice) {
        let aligned = (consumed + 3) & !3;
        if aligned <= slice.len() {
            if let Some(exp) = expected_span {
                if aligned == exp {
                    return Some(aligned);
                }
            } else {
                return Some(aligned);
            }
        }
    }
    for &target in &TILEMAP_TARGETS {
        if let Some(consumed) = decode_majesco_tilemap_len(slice, target) {
            let aligned = (consumed + 3) & !3;
            if aligned <= slice.len() {
                if let Some(exp) = expected_span {
                    if aligned == exp {
                        return Some(aligned);
                    }
                } else {
                    return Some(aligned);
                }
            }
        }
    }
    None
}

/// Validate a `studio.majesco-boxing-bank` slice by walking its contiguous 4-byte-aligned entries.
pub fn validate(slice: &[u8]) -> Result<(), String> {
    if slice.len() < MIN_BANK_BYTES {
        return Err(format!("majesco_boxing slice too small: {}", slice.len()));
    }
    let mut pos = 0usize;
    let mut entries = 0usize;
    while pos < slice.len() {
        let Some(len) = parse_entry_len(&slice[pos..], None) else {
            return Err(format!(
                "majesco_boxing invalid entry #{entries} at offset 0x{pos:X}"
            ));
        };
        pos += len;
        entries += 1;
    }
    if entries == 0 {
        return Err("majesco_boxing empty bank".to_string());
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Majesco Boxing 8-slice nibble-RLE sprite & tilemap banks.
pub fn scan_majesco_boxing_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + 512 {
        return found;
    }

    let rom_limit = ROM_BUS_BASE.saturating_add(rom.len() as u32);
    let mut verified_spans: Vec<(usize, usize)> = Vec::new();

    // Locate 4-byte-aligned pointer tables pointing into ROM.
    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + MIN_TABLE_PTRS * 4 <= rom.len() {
        let mut cnt = 0usize;
        while pos + (cnt + 1) * 4 <= rom.len() {
            let Ok(v) = u32_at(rom, pos + cnt * 4) else {
                break;
            };
            if v >= ROM_BUS_BASE + HEADER_SIZE as u32 && v < rom_limit && (v & 3) == 0 {
                cnt += 1;
            } else {
                break;
            }
        }
        if cnt < MIN_TABLE_PTRS {
            pos += 4;
            continue;
        }

        let mut targets: Vec<usize> = (0..cnt)
            .filter_map(|i| {
                let v = u32_at(rom, pos + i * 4).ok()?;
                Some((v - ROM_BUS_BASE) as usize)
            })
            .collect();
        targets.sort_unstable();
        targets.dedup();
        pos += cnt * 4;

        if targets.len() < MIN_TABLE_PTRS {
            continue;
        }

        // Quick probe: require at least 4 of the first 16 sorted unique targets to decode as
        // Majesco 8-slice nibble-RLE sprites or 2-bit-opcode RLE tilemaps.
        let mut probe_hits = 0usize;
        let probe_n = targets.len().min(16);
        for i in 0..probe_n {
            let t = targets[i];
            let exp = targets.get(i + 1).map(|&nxt| nxt - t);
            if parse_entry_len(&rom[t..], exp).is_some() {
                probe_hits += 1;
            }
        }
        if probe_hits < 4 {
            continue;
        }

        // Verify all targets in the table.
        let mut table_spans: Vec<(usize, usize)> = Vec::new();
        for i in 0..targets.len() {
            let t = targets[i];
            let exp = targets.get(i + 1).map(|&nxt| nxt - t);
            if let Some(len) = parse_entry_len(&rom[t..], exp) {
                table_spans.push((t, t + len));
            } else if i + 1 == targets.len() {
                // Final entry has no following target to bound it.
                if let Some(len) = parse_entry_len(&rom[t..], None) {
                    table_spans.push((t, t + len));
                }
            }
        }
        // Require high verification rate across the pointer table (>= 75%).
        if table_spans.len() * 4 >= targets.len() * 3 {
            verified_spans.extend(table_spans);
        }
    }

    if verified_spans.is_empty() {
        return found;
    }

    // Sort, deduplicate, and merge contiguous verified spans into bank extents.
    verified_spans.sort_unstable();
    verified_spans.dedup();

    let mut cur_start = verified_spans[0].0;
    let mut cur_end = verified_spans[0].1;
    let mut cur_count = 1usize;

    let mut flush = |start: usize, end: usize, count: usize| {
        if count >= MIN_BANK_ENTRIES && end - start >= MIN_BANK_BYTES {
            found.push(DetectedFormatExtent {
                offset: start,
                size: end - start,
                format_id: FORMAT_ID_MAJESCO_BOXING_BANK,
                subkind: "majesco_boxing_bank",
            });
        }
    };

    for &(s, e) in &verified_spans[1..] {
        if s == cur_end {
            cur_end = e;
            cur_count += 1;
        } else if s < cur_end {
            cur_end = cur_end.max(e);
        } else {
            flush(cur_start, cur_end, cur_count);
            cur_start = s;
            cur_end = e;
            cur_count = 1;
        }
    }
    flush(cur_start, cur_end, cur_count);

    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_majesco_nibble_rle;

    #[test]
    fn scans_and_validates_synthetic_majesco_bank() {
        let mut rom = vec![0u8; 0x300];
        let table_off = 0x100usize;
        let data_start = rom.len();
        let mut ptrs = Vec::new();
        for i in 0..36u8 {
            ptrs.push(ROM_BUS_BASE + rom.len() as u32);
            let tiles = vec![i.wrapping_mul(17); 32 * 4];
            let mut enc = encode_majesco_nibble_rle(&tiles).expect("encode");
            while !enc.len().is_multiple_of(4) {
                enc.push(0);
            }
            rom.extend_from_slice(&enc);
        }
        let data_end = rom.len();
        for (idx, p) in ptrs.iter().enumerate() {
            let o = table_off + idx * 4;
            rom[o..o + 4].copy_from_slice(&p.to_le_bytes());
        }

        let hits = scan_majesco_boxing_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, data_start);
        assert_eq!(hits[0].size, data_end - data_start);
        validate(&rom[hits[0].offset..hits[0].offset + hits[0].size]).expect("validate");
    }
}
