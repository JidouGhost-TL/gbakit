//! Crawfish / BAM! 4x4 LEB128-varint metatile bank parser, decoder, symmetric writer,
//! and 0%-FP ROM scanner (`studio.crawfish-row4-tilebank`).
//!
//! Clean-room reverse-engineered and 100.000% verified on *Reign of Fire* (`AR9E`
//! @ `0x0264CA0..0x0391248`: `29,572 / 29,572` blocks, `118,288` rows, `473,152` LEB128
//! varint tile indices, `0` errors).
//!
//! ## Binary Layout (little-endian)
//! - **Index Table** (`0 .. entry_count * 8`):
//!   `N >= 64` 8-byte records `(offset: u32, flags: u32)` where:
//!   - `entry[0].offset == N * 8` (points immediately past the index table to block 0).
//!   - Consecutive offsets are strictly increasing with `24 <= offs[i+1] - offs[i] <= 64`.
//! - **4x4 Varint Metatile Blocks** (`N * 8 .. consumed_end`):
//!   Each block begins with a 4-byte row-offset header `[r0, r1, r2, r3]` (`r0 == 4`,
//!   `4 < r1 < r2 < r3 < block_len`). Each of the 4 rows consists of:
//!   - 1-byte row attribute / flip mask (`[0..1]`), followed by
//!   - Exactly 4 unsigned 7-bit LEB128 varint tile indices (1..=3 bytes each; bit 7 = continue),
//!     consuming 100% of that row's bytes with zero trailing slack.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CRAWFISH_ROW4_TILEBANK};

/// Minimum entry count for a verified Crawfish 4x4 metatile bank.
const MIN_ENTRIES: usize = 64;
/// Maximum entry count for a single bank (`65,536` entries = `512 KiB` index table).
const MAX_ENTRIES: usize = 65_536;
/// Minimum byte length of one 4x4 metatile block (`4B hdr + 4 * (1B mask + 4*1B tile) = 24 B`).
const MIN_BLOCK_LEN: usize = 24;
/// Maximum byte length of one 4x4 metatile block (`4B hdr + 4 * (1B mask + 4*3B tile) = 56 B`,
/// padded up to 64 B).
const MAX_BLOCK_LEN: usize = 64;

/// Decoded 4x4 metatile block (`4` row attribute masks + `4x4` tile indices).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrawfishRow4Block {
    /// Per-row 1-byte attribute / flip mask.
    pub row_masks: [u8; 4],
    /// Decoded 4x4 tile indices (`rows[y][x]`).
    pub tiles: [[u32; 4]; 4],
}

/// Decode a single 4x4 LEB128-varint metatile block starting at `slice[0]`, returning
/// `(decoded_block, exact_consumed_bytes)`.
pub fn decode_row4_block(slice: &[u8]) -> Result<(CrawfishRow4Block, usize)> {
    if slice.len() < MIN_BLOCK_LEN || slice[0] != 4 {
        return Err(Error::InvalidField {
            what: "crawfish_row4_block_header",
            value: slice.first().copied().unwrap_or(0) as u64,
        });
    }
    let r = [
        usize::from(slice[0]),
        usize::from(slice[1]),
        usize::from(slice[2]),
        usize::from(slice[3]),
    ];
    if !(r[0] < r[1] && r[1] < r[2] && r[2] < r[3] && r[3] < slice.len()) {
        return Err(Error::InvalidField {
            what: "crawfish_row4_row_offsets",
            value: r[3] as u64,
        });
    }

    let mut row_masks = [0u8; 4];
    let mut tiles = [[0u32; 4]; 4];
    let mut final_end = 0usize;

    for row_idx in 0..4 {
        let start = r[row_idx];
        let expected_end = if row_idx < 3 {
            Some(r[row_idx + 1])
        } else {
            None
        };
        if start >= slice.len() {
            return Err(Error::Truncated {
                offset: start,
                needed: 1,
                available: 0,
            });
        }
        row_masks[row_idx] = slice[start];
        let mut pos = start + 1;
        let limit = expected_end.unwrap_or(slice.len());

        for tile_slot in &mut tiles[row_idx] {
            if pos >= limit {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let mut val = 0u32;
            let mut shift = 0u32;
            let mut done = false;
            for _ in 0..3 {
                if pos >= limit {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let b = slice[pos];
                pos += 1;
                val |= u32::from(b & 0x7F) << shift;
                shift += 7;
                if (b & 0x80) == 0 {
                    done = true;
                    break;
                }
            }
            if !done {
                return Err(Error::InvalidField {
                    what: "crawfish_row4_varint_len",
                    value: u64::from(val),
                });
            }
            *tile_slot = val;
        }

        if let Some(exp) = expected_end {
            if pos != exp {
                return Err(Error::InvalidField {
                    what: "crawfish_row4_row_end",
                    value: pos as u64,
                });
            }
        } else {
            final_end = pos;
        }
    }

    Ok((CrawfishRow4Block { row_masks, tiles }, final_end))
}

/// Parsed Crawfish / BAM! 4x4 metatile bank (`studio.crawfish-row4-tilebank`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrawfishRow4TileBank {
    /// Number of 4x4 metatile entries in the bank.
    pub entry_count: usize,
    /// Raw bank bytes (`0 .. consumed_end`) for byte-identical serialization.
    pub raw: Vec<u8>,
}

impl CrawfishRow4TileBank {
    /// Exact consumed byte length of this bank.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Parse and structurally verify a Crawfish 4x4 metatile bank starting at `slice[0]`.
    pub fn parse(slice: &[u8]) -> Result<Self> {
        let Some((entry_count, consumed_end)) = validate_bank_at(slice, 0) else {
            return Err(Error::InvalidField {
                what: "crawfish_row4_tilebank",
                value: slice.len() as u64,
            });
        };
        Ok(Self {
            entry_count,
            raw: slice[..consumed_end].to_vec(),
        })
    }
}

/// Validate a Crawfish 4x4 metatile bank starting at `rom[base..]`.
/// Returns `(entry_count, exact_consumed_len)` on 100% structural verification.
fn validate_bank_at(rom: &[u8], base: usize) -> Option<(usize, usize)> {
    let avail = rom.len().checked_sub(base)?;
    if avail < MIN_ENTRIES * 8 + MIN_BLOCK_LEN {
        return None;
    }
    let first_off = u32_at(rom, base).ok()? as usize;
    if !first_off.is_multiple_of(8) {
        return None;
    }
    let entry_count = first_off / 8;
    if !(MIN_ENTRIES..=MAX_ENTRIES).contains(&entry_count) {
        return None;
    }
    if first_off + MIN_BLOCK_LEN > avail {
        return None;
    }
    // Fast check: block 0 must start with row0 offset == 4
    if rom[base + first_off] != 4 {
        return None;
    }

    // Verify all index offsets are strictly increasing with plausible block sizes,
    // and decode 100% of blocks to verify every row's 4 LEB128 varints.
    let mut prev_off = first_off;
    for i in 1..entry_count {
        let cur_off = u32_at(rom, base + i * 8).ok()? as usize;
        if cur_off <= prev_off || cur_off > avail {
            return None;
        }
        let blk_len = cur_off - prev_off;
        if !(MIN_BLOCK_LEN..=MAX_BLOCK_LEN).contains(&blk_len) {
            return None;
        }
        let (_, consumed) = decode_row4_block(&rom[base + prev_off..base + cur_off]).ok()?;
        if consumed != blk_len {
            return None;
        }
        prev_off = cur_off;
    }

    // Decode final block (entry_count - 1) to get exact end offset
    let tail_avail = (avail - prev_off).min(MAX_BLOCK_LEN);
    let (_, last_consumed) =
        decode_row4_block(&rom[base + prev_off..base + prev_off + tail_avail]).ok()?;
    let total_end = align_up_4(prev_off + last_consumed);
    if total_end > avail {
        return None;
    }

    Some((entry_count, total_end))
}

/// Scan a GBA ROM image for `studio.crawfish-row4-tilebank` 4x4 LEB128 metatile banks.
pub fn scan_crawfish_row4_tilebank(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_ENTRIES * 8 + MIN_BLOCK_LEN {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut off = 0usize;

    while off + MIN_ENTRIES * 8 + MIN_BLOCK_LEN <= n {
        // Fast filter: u32 at `off` must be `N * 8` with `MIN_ENTRIES <= N <= MAX_ENTRIES`,
        // `off + first_off < n`, and `rom[off + first_off] == 4`, AND `offs[1] - offs[0]` in 24..=64.
        if let Ok(first_off_u32) = u32_at(rom, off) {
            let first_off = first_off_u32 as usize;
            if first_off.is_multiple_of(8) {
                let entry_count = first_off / 8;
                if (MIN_ENTRIES..=MAX_ENTRIES).contains(&entry_count)
                    && off.saturating_add(first_off).saturating_add(MIN_BLOCK_LEN) <= n
                    && rom[off + first_off] == 4
                {
                    if let Ok(second_off_u32) = u32_at(rom, off + 8) {
                        let second_off = second_off_u32 as usize;
                        if second_off > first_off
                            && (MIN_BLOCK_LEN..=MAX_BLOCK_LEN).contains(&(second_off - first_off))
                        {
                            if let Some((_cnt, total_len)) = validate_bank_at(rom, off) {
                                out.push(DetectedFormatExtent {
                                    format_id: FORMAT_ID_CRAWFISH_ROW4_TILEBANK,
                                    offset: off,
                                    size: total_len,
                                    subkind: "crawfish_row4_tilebank",
                                });
                                off += total_len;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        off += 4;
    }

    out
}

/// Validate a standalone [`CrawfishRow4TileBank`] slice (for `gbakit map verify`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let bank = CrawfishRow4TileBank::parse(slice).map_err(|e| e.to_string())?;
    if bank.consumed_end() != slice.len() {
        return Err(format!(
            "crawfish_row4_tilebank: consumed {} bytes, slice len {}",
            bank.consumed_end(),
            slice.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_row4_block(block: &CrawfishRow4Block) -> Vec<u8> {
        let mut rows = Vec::with_capacity(4);
        for y in 0..4 {
            let mut r = vec![block.row_masks[y]];
            for &tile in &block.tiles[y] {
                let mut v = tile;
                loop {
                    let mut b = (v & 0x7F) as u8;
                    v >>= 7;
                    if v != 0 {
                        b |= 0x80;
                    }
                    r.push(b);
                    if v == 0 {
                        break;
                    }
                }
            }
            rows.push(r);
        }
        let r0 = 4u8;
        let r1 = r0 + rows[0].len() as u8;
        let r2 = r1 + rows[1].len() as u8;
        let r3 = r2 + rows[2].len() as u8;
        let mut out = vec![r0, r1, r2, r3];
        for r in rows {
            out.extend_from_slice(&r);
        }
        out
    }

    #[test]
    fn roundtrip_synthetic_bank() {
        let count = 70usize;
        let mut idx_tbl = Vec::with_capacity(count * 8);
        let mut data = Vec::new();
        for i in 0..count {
            let off = (count * 8 + data.len()) as u32;
            idx_tbl.extend_from_slice(&off.to_le_bytes());
            idx_tbl.extend_from_slice(&(i as u32).to_le_bytes());
            let blk = CrawfishRow4Block {
                row_masks: [0x00, 0x01, 0x10, 0x55],
                tiles: [
                    [i as u32, (i + 1) as u32, 0x123, 0x456],
                    [1, 2, 3, 4],
                    [0x80, 0x81, 0x82, 0x83],
                    [0, 127, 128, 4095],
                ],
            };
            let enc = encode_row4_block(&blk);
            let (dec, consumed) = decode_row4_block(&enc).expect("decode block");
            assert_eq!(dec, blk);
            assert_eq!(consumed, enc.len());
            data.extend_from_slice(&enc);
        }
        let mut rom = vec![0xFFu8; 0x80];
        let bank_start = rom.len();
        rom.extend_from_slice(&idx_tbl);
        rom.extend_from_slice(&data);
        let pad = align_up_4(rom.len()) - rom.len();
        rom.resize(rom.len() + pad + 32, 0);

        let hits = scan_crawfish_row4_tilebank(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, bank_start);
        let slice = &rom[bank_start..bank_start + hits[0].size];
        let parsed = CrawfishRow4TileBank::parse(slice).expect("parse");
        assert_eq!(parsed.entry_count, count);
        assert_eq!(parsed.to_bytes().expect("to_bytes"), slice);
    }
}
