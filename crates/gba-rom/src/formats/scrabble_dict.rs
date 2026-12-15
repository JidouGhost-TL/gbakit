//! Ubisoft / Hasbro Scrabble Multi-Tier Prefix-Compressed Bitstream Word Dictionary
//! parser, validator, and 0%-FP ROM scanner (`studio.scrabble-dict`).
//!
//! ## Ghidra Verification
//! Verified clean-room from retail GBA decompilation of *Scrabble* (`AQBP-r0-96afec83b40f8fc4`):
//! - `FUN_08015688`: maps 5-bit letter indices `(b & 0x1F)` via the 8-byte letter table at
//!   `dict_hdr + 0x04` (ASCII char(s) at `+6`, `+7`).
//! - `FUN_08015a34` & `FUN_08015e58`: looks up 2-letter word bitmasks at
//!   `dict_hdr + 0x124 + tier * 0x10A0 + c0 * 4` and 32×32 forward `u32` bitstream bucket offsets
//!   at `dict_hdr + 0x1A4 + tier * 0x10A0 + c0 * 0x80 + c1 * 4`.
//! - `FUN_080158e0` & `FUN_080159ec`: 32-bit MSB-first bitstream prefix-compressed word decoder:
//!   - State 0: read 6-bit tokens (`b & 0x1F` = letter id, `b & 0x20` = end of word), then state 1.
//!   - State 1: read 5-bit command: `0x1F` = end of bucket; otherwise strip `cmd & 0x0F` trailing
//!     letters (clamped at 0 if `< 2`) and transition to state 2 if `cmd & 0x10 != 0` else state 0.
//!   - State 2: read 3-bit index into the tier's 8×4-byte common-suffix table (`tbase + idx * 4`,
//!     `[len, b0, b1, b2]`), append suffix, then state 1.
//!
//! ## Binary Layout (little-endian)
//! - `+0x00`: `total_tiles: u16` (`90..=130`), `n_letters: u16` (`24..=31`).
//! - `+0x04..+0x104`: 32 × 8-byte tile/letter descriptors (`entry[0]` = null, `entry[1]` = blank
//!   tile with count/space `' '`, `entry[2..2+n_letters]` = alphabet letters).
//! - `+0x104`: `n_tiers` (`1..=11`) contiguous `0x10A0`-byte difficulty tier tables:
//!   - `+0x000..+0x020`: 8 × 4-byte suffix entries (`[len <= 3, c0, c1, c2]`).
//!   - `+0x020..+0x0A0`: 32 × `u32` 2-letter word bitmasks.
//!   - `+0x0A0..+0x10A0`: 32 × 32 `u32` forward byte offsets relative to `dict_hdr` (`0` = empty).
//! - Followed immediately by the 4-byte-aligned 32-bit MSB-first word bitstream buckets.
//!   Decoding the highest-offset bucket terminates cleanly at the exact end of the dictionary.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_SCRABBLE_DICT};
use crate::HEADER_SIZE;

/// Fixed header + 32-entry letter table size (`4 + 32 * 8 = 0x104` bytes).
pub const DICT_HEADER_SIZE: usize = 0x104;

/// Size of one difficulty tier table (`0x10A0` bytes).
pub const TIER_TABLE_SIZE: usize = 0x10A0;

/// Offset of the 32×32 bucket offset matrix inside each tier table (`0xA0` bytes).
pub const TIER_BUCKETS_OFFSET: usize = 0xA0;

/// Maximum number of difficulty tiers (`11`, clamped in `FUN_08015640`).
pub const MAX_TIERS: usize = 11;

/// Maximum dictionary byte span (`1 MiB`).
pub const MAX_DICT_BYTES: usize = 1024 * 1024;

/// Signature bytes at `+0x04..+0x10` (null entry 0 + blank tile entry 1 with ASCII space `0x20`).
const BLANK_TILE_SIG: [u8; 12] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x20, 0x00];

/// Parsed metadata of a verified Ubisoft / Hasbro Scrabble dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrabbleDictInfo {
    /// Total tile count in the bag (e.g. `100` or `102`).
    pub total_tiles: u16,
    /// Number of alphabet letters (e.g. `26`, `28`, or `29`).
    pub n_letters: u16,
    /// Number of contiguous `0x10A0`-byte difficulty tier tables.
    pub n_tiers: usize,
    /// Total non-empty bitstream buckets across all tiers.
    pub n_buckets: usize,
    /// Exact total byte size of the dictionary (header + tier tables + all bitstream buckets).
    pub total_size: usize,
}

/// Decode one 32-bit MSB-first prefix-compressed Scrabble bitstream bucket (`FUN_080158e0` +
/// `FUN_080159ec`). Returns `(end_offset_in_slice, decoded_word_count)`.
pub fn decode_bucket(slice: &[u8], start: usize, sfx_off: usize) -> Result<(usize, usize)> {
    if start + 4 > slice.len() || sfx_off + 32 > slice.len() {
        return Err(Error::Truncated {
            offset: start,
            needed: 4,
            available: slice.len().saturating_sub(start),
        });
    }

    let mut pos = start;
    let mut cur = u32_at(slice, pos)?;
    pos += 4;
    let mut bits_left: i32 = 32;

    let read_bits = |n: i32, cur: &mut u32, pos: &mut usize, bits_left: &mut i32| -> Result<u32> {
        let mut v = (*cur >> (32 - n) as u32) & ((1u32 << n as u32) - 1);
        *bits_left -= n;
        if *bits_left <= 0 {
            if *pos + 4 > slice.len() {
                if *bits_left == 0 {
                    *cur = 0;
                    *bits_left = 32;
                    return Ok(v);
                }
                return Err(Error::Truncated {
                    offset: *pos,
                    needed: 4,
                    available: slice.len().saturating_sub(*pos),
                });
            }
            let nxt = u32_at(slice, *pos)?;
            *pos += 4;
            if *bits_left < 0 {
                let shift_r = (*bits_left + 32) as u32;
                let shift_l = (-*bits_left) as u32;
                v |= nxt >> shift_r;
                *cur = nxt.wrapping_shl(shift_l);
            } else {
                *cur = nxt;
            }
            *bits_left += 32;
        } else {
            *cur = cur.wrapping_shl(n as u32);
        }
        Ok(v)
    };

    let mut state: u8 = 0;
    let mut wlen: i32 = 2;
    let mut words: usize = 0;

    while words < 100_000 {
        match state {
            0 => {
                loop {
                    let b = read_bits(6, &mut cur, &mut pos, &mut bits_left)?;
                    wlen += 1;
                    if wlen > 32 {
                        return Err(Error::InvalidField {
                            what: "scrabble_dict_word_len",
                            value: wlen as u64,
                        });
                    }
                    if (b & 0x20) != 0 {
                        break;
                    }
                }
                state = 1;
                words += 1;
            }
            2 => {
                let idx = read_bits(3, &mut cur, &mut pos, &mut bits_left)? as usize;
                let slen = slice[sfx_off + idx * 4] as i32;
                if slen > 3 {
                    return Err(Error::InvalidField {
                        what: "scrabble_dict_suffix_len",
                        value: slen as u64,
                    });
                }
                wlen += slen;
                if wlen > 32 {
                    return Err(Error::InvalidField {
                        what: "scrabble_dict_suffix_word_len",
                        value: wlen as u64,
                    });
                }
                state = 1;
                words += 1;
            }
            1 => {
                let cmd = read_bits(5, &mut cur, &mut pos, &mut bits_left)?;
                if cmd == 0x1F {
                    return Ok((pos, words));
                }
                if wlen < 2 {
                    wlen = 0;
                }
                wlen -= (cmd & 0x0F) as i32;
                if wlen < 2 {
                    wlen = 0;
                }
                state = if (cmd & 0x10) != 0 { 2 } else { 0 };
            }
            _ => unreachable!(),
        }
    }

    Err(Error::ResourceLimit {
        resource: "scrabble_dict_bucket_words",
        requested: words as u64,
        limit: 100_000,
    })
}

/// Parse and structurally verify a Scrabble dictionary starting at `slice[0]`.
pub fn parse_scrabble_dict(slice: &[u8]) -> Result<ScrabbleDictInfo> {
    if slice.len() < DICT_HEADER_SIZE + TIER_TABLE_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: DICT_HEADER_SIZE + TIER_TABLE_SIZE,
            available: slice.len(),
        });
    }

    let total_tiles = u16_at(slice, 0)?;
    let n_letters = u16_at(slice, 2)?;
    if !(90..=130).contains(&total_tiles) || !(24..=31).contains(&n_letters) {
        return Err(Error::InvalidField {
            what: "scrabble_dict_header",
            value: u64::from(total_tiles),
        });
    }
    if slice[4..16] != BLANK_TILE_SIG {
        return Err(Error::InvalidField {
            what: "scrabble_dict_blank_sig",
            value: 0,
        });
    }

    // Verify first 10 alphabet entries contain lowercase ASCII letters.
    for i in 0..10usize {
        let ch = slice[0x10 + i * 8 + 6];
        if !ch.is_ascii_lowercase() {
            return Err(Error::InvalidField {
                what: "scrabble_dict_alphabet_char",
                value: u64::from(ch),
            });
        }
    }

    let mut n_tiers = 0usize;
    let mut n_buckets = 0usize;
    let mut max_rel = 0usize;
    let mut max_rel_sfx_off = 0usize;
    let mut sample_buckets: Vec<(usize, usize)> = Vec::new();

    for tier in 0..MAX_TIERS {
        let tbase = DICT_HEADER_SIZE + tier * TIER_TABLE_SIZE;
        if tbase + TIER_TABLE_SIZE > slice.len() {
            break;
        }
        // Check 8×4-byte suffix table lengths are all <= 3.
        let mut sfx_ok = true;
        for s in 0..8usize {
            if slice[tbase + s * 4] > 3 {
                sfx_ok = false;
                break;
            }
        }
        if !sfx_ok {
            break;
        }

        let mut tier_buckets = 0usize;
        let mut tier_max = 0usize;
        let mut tier_sample: Option<usize> = None;
        let mut bad = false;
        let bmat = tbase + TIER_BUCKETS_OFFSET;
        for i in 0..1024usize {
            let rel = u32_at(slice, bmat + i * 4)? as usize;
            if rel == 0 {
                continue;
            }
            if !(DICT_HEADER_SIZE..=MAX_DICT_BYTES).contains(&rel)
                || !rel.is_multiple_of(4)
                || rel + 4 > slice.len()
            {
                bad = true;
                break;
            }
            tier_buckets += 1;
            if tier_sample.is_none() {
                tier_sample = Some(rel);
            }
            if rel > tier_max {
                tier_max = rel;
            }
        }
        if bad || tier_buckets < 5 {
            break;
        }
        n_tiers += 1;
        n_buckets += tier_buckets;
        if let Some(srel) = tier_sample {
            sample_buckets.push((srel, tbase));
        }
        if tier_max > max_rel {
            max_rel = tier_max;
            max_rel_sfx_off = tbase;
        }
    }

    if n_tiers == 0 || max_rel < DICT_HEADER_SIZE + n_tiers * TIER_TABLE_SIZE {
        return Err(Error::InvalidField {
            what: "scrabble_dict_tiers",
            value: n_tiers as u64,
        });
    }

    // Verify sample buckets across tiers + decode the final bucket to obtain exact end offset.
    for &(rel, sfx_off) in sample_buckets.iter().take(4) {
        let (_end, words) = decode_bucket(slice, rel, sfx_off)?;
        if words == 0 {
            return Err(Error::InvalidField {
                what: "scrabble_dict_empty_bucket",
                value: rel as u64,
            });
        }
    }
    let (total_size, last_words) = decode_bucket(slice, max_rel, max_rel_sfx_off)?;
    if last_words == 0 || total_size > MAX_DICT_BYTES {
        return Err(Error::InvalidField {
            what: "scrabble_dict_final_bucket",
            value: total_size as u64,
        });
    }

    Ok(ScrabbleDictInfo {
        total_tiles,
        n_letters,
        n_tiers,
        n_buckets,
        total_size,
    })
}

/// Validate a standalone `studio.scrabble-dict` slice.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let info = parse_scrabble_dict(slice).map_err(|e| e.to_string())?;
    if info.total_size != slice.len() {
        return Err(format!(
            "scrabble_dict parsed size {} != slice len {}",
            info.total_size,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Ubisoft / Hasbro Scrabble word dictionaries.
pub fn scan_scrabble_dicts(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < HEADER_SIZE + DICT_HEADER_SIZE + TIER_TABLE_SIZE {
        return out;
    }

    let mut off = (HEADER_SIZE + 3) & !3;
    while off + DICT_HEADER_SIZE + TIER_TABLE_SIZE <= rom.len() {
        if rom[off + 4..off + 16] == BLANK_TILE_SIG {
            if let Ok(info) = parse_scrabble_dict(&rom[off..]) {
                out.push(DetectedFormatExtent {
                    offset: off,
                    size: info.total_size,
                    format_id: FORMAT_ID_SCRABBLE_DICT,
                    subkind: "scrabble_word_dict",
                });
                off = (off + info.total_size + 3) & !3;
                continue;
            }
        }
        off += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_validates_synthetic_scrabble_dict() {
        let mut rom = vec![0u8; 0x200];
        let dict_off = rom.len();

        // Header: total_tiles=100, n_letters=26
        rom.extend_from_slice(&100u16.to_le_bytes());
        rom.extend_from_slice(&26u16.to_le_bytes());
        // +0x04..+0x10: BLANK_TILE_SIG
        rom.extend_from_slice(&BLANK_TILE_SIG);
        // +0x10..+0x104: 30.5 * 8 = 244 bytes (populate 26 letters 'a'..'z' at +6)
        let mut alpha = vec![0u8; DICT_HEADER_SIZE - 16];
        for i in 0..26usize {
            alpha[i * 8 + 6] = b'a' + (i as u8);
        }
        rom.extend_from_slice(&alpha);

        // 1 tier table (0x10A0 bytes)
        let bucket_rel = (DICT_HEADER_SIZE + TIER_TABLE_SIZE) as u32;
        let mut tier = vec![0u8; TIER_TABLE_SIZE];
        // Populate 5 bucket entries pointing to bucket_rel
        for i in 0..5usize {
            tier[TIER_BUCKETS_OFFSET + i * 4..TIER_BUCKETS_OFFSET + (i + 1) * 4]
                .copy_from_slice(&bucket_rel.to_le_bytes());
        }
        rom.extend_from_slice(&tier);

        // Encode 1 valid word in the bitstream:
        // State 0: 6-bit token (0x20 | 3) = 0x23 (end of word, letter 3)
        // State 1: 5-bit cmd 0x1F (end of bucket)
        // Bits MSB-first in 32-bit word: (0x23 << 26) | (0x1F << 21)
        let word: u32 = (0x23u32 << 26) | (0x1Fu32 << 21);
        rom.extend_from_slice(&word.to_le_bytes());
        let dict_len = rom.len() - dict_off;
        rom.resize(rom.len() + 64, 0xFF);

        let hits = scan_scrabble_dicts(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, dict_off);
        assert_eq!(hits[0].size, dict_len);
        assert!(validate(&rom[dict_off..dict_off + dict_len]).is_ok());
    }

    #[test]
    fn zero_fp_on_random_and_zeros() {
        let zeros = vec![0u8; 16384];
        assert!(scan_scrabble_dicts(&zeros).is_empty());
        let mut prng = vec![0u8; 16384];
        let mut x = 0x1357_9BDFu32;
        for b in &mut prng {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *b = (x & 0xFF) as u8;
        }
        assert!(scan_scrabble_dicts(&prng).is_empty());
    }
}
