//! Namco *Kotoba no Puzzle: Mojipittan Advance* (`A8MJ`) 13-bit packed dictionary pool
//! parser, writer, and ROM scanner (`studio.namco-mojipittan-dict`).
//!
//! ## Format Structure
//! - Data pool (`0x01CEBA0..0x0402013` in `A8MJ`, `2.200 MiB`): concatenation of `244,872`
//!   variable-length MSB-first 13-bit-per-symbol Japanese dictionary strings, each terminated
//!   by the 13-bit sentinel `0x1FFF` (`0b1_1111_1111_1111`) and zero-padded (`0..=7` bits)
//!   to the next byte boundary.
//! - Immediately followed (after up to 16 bytes of `0x00` alignment padding) by a contiguous
//!   NULL-bucketed ROM pointer table (`0x0402020..0x04F430C` in `A8MJ`, `244,872` strictly
//!   monotonically increasing GBA ROM pointers `0x08xxxxxx` separated by `0x00000000` bucket
//!   delimiters).
//!
//! Verification checks **100%** of the pointer-indexed entries for exact `0x1FFF` + zero-pad
//! bitstream termination.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_NAMCO_MOJIPITTAN_DICT};
use crate::HEADER_SIZE;

const ROM_BASE: u32 = 0x0800_0000;
/// Minimum number of strictly monotonic pointer-indexed entries required to identify
/// a Mojipittan packed dictionary pool.
const MIN_DICT_ENTRIES: usize = 1_000;
/// Maximum allowed gap (in bytes) between the start of the last entry and the start of
/// the pointer table.
const MAX_LAST_ENTRY_LEN: usize = 64;

/// Parsed Namco Mojipittan 13-bit packed dictionary pool (`studio.namco-mojipittan-dict`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamcoMojipittanDict {
    /// Raw pool bytes (`pool_start..pool_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact byte length of the pool.
    pub consumed_end: usize,
}

impl NamcoMojipittanDict {
    /// Exact consumed byte length of this pool.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this pool back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Returns `true` if `chunk` (`len >= 2`) ends with 13 consecutive `1` bits (`0x1FFF`)
/// followed by `0..=7` trailing `0` pad bits in its final byte.
#[must_use]
pub fn ends_with_13bit_term(chunk: &[u8]) -> bool {
    if chunk.len() < 2 {
        return false;
    }
    let last = chunk[chunk.len() - 1];
    if last == 0 {
        return false;
    }
    let tz = last.trailing_zeros(); // 0..=7
    let mut tail24 = 0u32;
    let start = chunk.len().saturating_sub(3);
    for &b in &chunk[start..] {
        tail24 = (tail24 << 8) | (b as u32);
    }
    ((tail24 >> tz) & 0x1FFF) == 0x1FFF
}

/// Parse and validate a Namco Mojipittan 13-bit packed dictionary pool slice.
pub fn parse(slice: &[u8]) -> Result<NamcoMojipittanDict> {
    if slice.len() < 2 || !ends_with_13bit_term(slice) {
        return Err(Error::InvalidField {
            what: "namco_mojipittan_dict_terminator",
            value: slice.len() as u64,
        });
    }
    Ok(NamcoMojipittanDict {
        raw: slice.to_vec(),
        consumed_end: slice.len(),
    })
}

/// Scan a GBA ROM image for a Namco Mojipittan 13-bit packed dictionary pool verified
/// 100% against its immediately-following monotonic NULL-bucketed ROM pointer table.
pub fn scan_namco_mojipittan_dict(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_DICT_ENTRIES * 6 {
        return found;
    }

    let rom_end_addr = ROM_BASE.saturating_add(rom.len() as u32);
    let mut pos = (HEADER_SIZE + 3) & !3;

    // Fast stride scan for a candidate pointer table start: 4 consecutive strictly
    // increasing ROM pointers targeting addresses < pos.
    while pos + 16 <= rom.len() {
        let Ok(p0) = u32_at(rom, pos) else { break };
        if p0 >= ROM_BASE + HEADER_SIZE as u32 && p0 < ROM_BASE + pos as u32 {
            let Ok(p1) = u32_at(rom, pos + 4) else { break };
            let Ok(p2) = u32_at(rom, pos + 8) else { break };
            let Ok(p3) = u32_at(rom, pos + 12) else { break };
            if p1 > p0
                && p2 > p1
                && p3 > p2
                && p3 < ROM_BASE + pos as u32
                && (p1 - p0) <= MAX_LAST_ENTRY_LEN as u32
                && (p2 - p1) <= MAX_LAST_ENTRY_LEN as u32
                && (p3 - p2) <= MAX_LAST_ENTRY_LEN as u32
            {
                // Walk the full monotonic NULL-bucketed pointer table starting at `pos`.
                let table_start = pos;
                let mut ptrs = Vec::with_capacity(4096);
                let mut prev = 0u32;
                let mut cur = table_start;
                let mut consec_zeros = 0usize;

                while cur + 4 <= rom.len() {
                    let Ok(v) = u32_at(rom, cur) else { break };
                    if v == 0 {
                        consec_zeros += 1;
                        if consec_zeros > 16 {
                            break;
                        }
                    } else if v >= ROM_BASE + HEADER_SIZE as u32
                        && v < ROM_BASE + table_start as u32
                        && v < rom_end_addr
                        && v > prev
                    {
                        consec_zeros = 0;
                        prev = v;
                        ptrs.push((v - ROM_BASE) as usize);
                    } else {
                        break;
                    }
                    cur += 4;
                }

                if ptrs.len() >= MIN_DICT_ENTRIES {
                    let pool_start = ptrs[0];
                    let last_start = *ptrs.last().unwrap_or(&0);
                    if last_start < table_start && (table_start - last_start) <= MAX_LAST_ENTRY_LEN
                    {
                        // Verify 100% of entries 0..N-1 end with exact 13-bit 0x1FFF + zero-pad.
                        let all_mid_ok = ptrs
                            .windows(2)
                            .all(|w| ends_with_13bit_term(&rom[w[0]..w[1]]));

                        if all_mid_ok {
                            // Trim trailing 0x00 alignment padding after the final entry.
                            let mut pool_end = table_start;
                            while pool_end > last_start + 2 && rom[pool_end - 1] == 0 {
                                pool_end -= 1;
                            }
                            if ends_with_13bit_term(&rom[last_start..pool_end])
                                && pool_end > pool_start
                            {
                                found.push(DetectedFormatExtent {
                                    format_id: FORMAT_ID_NAMCO_MOJIPITTAN_DICT,
                                    subkind: "namco_mojipittan_dict",
                                    offset: pool_start,
                                    size: pool_end - pool_start,
                                });
                                pos = cur;
                                continue;
                            }
                        }
                    }
                }

                // Skip past this table run so we don't re-scan every interior offset.
                pos = cur.max(pos + 4);
                continue;
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_verified_13bit_dict_pool_and_rejects_corrupted_entry() {
        let mut rom = vec![0u8; 0x4000];
        let pool_start = 0x200usize;
        let mut cursor = pool_start;
        let mut ptrs = Vec::new();

        // Build 1,024 valid 13-bit 0x1FFF-terminated entries.
        let sample_entries: [&[u8]; 3] = [
            &[0x08, 0xD8, 0x46, 0xFF, 0xFE],
            &[0xFF, 0xF8],
            &[0x96, 0xAF, 0xFF, 0xC0],
        ];
        for i in 0..1024usize {
            let ent = sample_entries[i % sample_entries.len()];
            ptrs.push(cursor);
            rom[cursor..cursor + ent.len()].copy_from_slice(ent);
            cursor += ent.len();
        }
        let pool_end = cursor;
        // Align pointer table to 16-byte boundary with 0x00 padding.
        let table_start = (pool_end + 15) & !15;
        let mut tpos = table_start;
        for (i, &p) in ptrs.iter().enumerate() {
            if i > 0 && i % 100 == 0 {
                rom[tpos..tpos + 4].copy_from_slice(&0u32.to_le_bytes());
                tpos += 4;
            }
            let addr = ROM_BASE + p as u32;
            rom[tpos..tpos + 4].copy_from_slice(&addr.to_le_bytes());
            tpos += 4;
        }

        let hits = scan_namco_mojipittan_dict(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, pool_start);
        assert_eq!(hits[0].size, pool_end - pool_start);

        let parsed = parse(&rom[pool_start..pool_end]).expect("parse");
        assert_eq!(parsed.consumed_end(), pool_end - pool_start);

        // Corrupt one entry's terminator: scanner must reject the entire pool.
        rom[ptrs[500] + 1] = 0x00;
        assert!(scan_namco_mojipittan_dict(&rom).is_empty());
    }
}
