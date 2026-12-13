//! Culture Brain 8-byte-stride `(rel_offset, byte_size)` sub-archive and custom
//! MSB-flag LZ77 codec parser, decoder, encoder, symmetric writer, and engine-gated
//! 0%-FP ROM scanner (`studio.culture-brain-lz-pack`).
//!
//! ## Ghidra Verification
//! Verified from retail Culture Brain (`mk=BA`) decompilations:
//! - **LZ77 Decompressor** (`AHBJ::FUN_08002ca4`, `BZWJ::FUN_08003ac8`, identical 256/256
//!   Thumb bytes across all 31 retail Culture Brain ROMs):
//!   - `+0x00`: `u32_le uncompressed_size`
//!   - `+0x04..`: MSB-first flag bytes (`mask = 0x80`, shifted right each token):
//!     - `flag == 0`: literal byte (`*dst++ = *src++`)
//!     - `flag == 1`, `b0 < 0x80`: 1-byte short backreference, `length = 2`, `dist = b0 + 1` (`1..=128`)
//!     - `flag == 1`, `b0 >= 0x80`: 2-byte long backreference,
//!       `length = ((b0 & 0x7F) >> 4) + 1` (`1..=8`),
//!       `dist = (((b0 & 0x0F) << 8) | b1) + 1` (`1..=4096`)
//! - **Sub-Archive Table** (`AHBJ::FUN_0800e844`, `BZWJ::FUN_08018a90`):
//!   - `N` contiguous 8-byte records `(u32 rel_offset, u32 byte_size)` starting at `base`,
//!     where `rel_offset[0] == N * 8` and each subsequent entry immediately follows
//!     `rel_offset[k-1] + byte_size[k-1]` (exact or 4-byte aligned).

use formatkit_core::{u32_at, Error, Result};

use super::culture_brain_tile_bank::has_culture_brain_engine_sig;
use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CULTURE_BRAIN_LZ_PACK};

/// Minimum directory entry count in a Culture Brain LZ pack.
pub const MIN_PACK_ENTRIES: usize = 2;
/// Maximum directory entry count in a Culture Brain LZ pack.
pub const MAX_PACK_ENTRIES: usize = 4_096;
/// Maximum uncompressed output length for a single Culture Brain LZ77 stream (`512 KiB`).
pub const MAX_LZ_OUTPUT: usize = 512 * 1024;
/// Maximum single entry size in a pack (`4 MiB`).
pub const MAX_ENTRY_SIZE: usize = 4 * 1024 * 1024;

/// Decoded metadata for a single Culture Brain LZ77 stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CbLzDecoded {
    /// Decompressed output bytes.
    pub output: Vec<u8>,
    /// Exact consumed byte length from the input slice.
    pub consumed: usize,
    /// Number of backreference tokens executed.
    pub backref_ops: usize,
}

/// Decompress a Culture Brain custom LZ77 stream starting at byte `0` of `data`.
pub fn decode_cb_lz(data: &[u8]) -> Result<CbLzDecoded> {
    if data.len() < 5 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 5,
            available: data.len(),
        });
    }
    let uncomp = u32_at(data, 0)? as usize;
    if uncomp == 0 || uncomp > MAX_LZ_OUTPUT {
        return Err(Error::InvalidField {
            what: "cb_lz_uncompressed_size",
            value: uncomp as u64,
        });
    }

    let mut pos = 4usize;
    let mut mask = 0x80u8;
    let mut flags = data[pos];
    pos += 1;

    let mut out = Vec::with_capacity(uncomp.min(65_536));
    let mut backref_ops = 0usize;

    while out.len() < uncomp {
        if pos >= data.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        if (flags & mask) == 0 {
            out.push(data[pos]);
            pos += 1;
            if out.len() >= uncomp {
                break;
            }
        } else {
            let b0 = data[pos];
            pos += 1;
            backref_ops += 1;
            if (b0 & 0x80) == 0 {
                let dist = usize::from(b0) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "cb_lz_short_backref_dist",
                        value: dist as u64,
                    });
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                    if out.len() >= uncomp {
                        break;
                    }
                }
                if out.len() >= uncomp {
                    break;
                }
            } else {
                if pos >= data.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let b1 = data[pos];
                pos += 1;
                let length = usize::from((b0 & 0x7F) >> 4) + 1;
                let dist = ((usize::from(b0 & 0x0F) << 8) | usize::from(b1)) + 1;
                if dist > out.len() {
                    return Err(Error::InvalidField {
                        what: "cb_lz_long_backref_dist",
                        value: dist as u64,
                    });
                }
                for _ in 0..length {
                    let b = out[out.len() - dist];
                    out.push(b);
                    if out.len() >= uncomp {
                        break;
                    }
                }
                if out.len() >= uncomp {
                    break;
                }
            }
        }

        mask >>= 1;
        if mask == 0 {
            mask = 0x80;
            if pos >= data.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            flags = data[pos];
            pos += 1;
        }
    }

    Ok(CbLzDecoded {
        output: out,
        consumed: pos,
        backref_ops,
    })
}

/// Compress raw bytes into a Culture Brain custom LZ77 stream.
#[must_use]
pub fn encode_cb_lz(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + raw.len());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    if raw.is_empty() {
        return out;
    }

    let mut pos = 0usize;
    while pos < raw.len() {
        let flag_pos = out.len();
        out.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8 {
            if pos >= raw.len() {
                break;
            }
            let mask = 0x80u8 >> bit;
            let win_start = pos.saturating_sub(4096);
            let max_len = (raw.len() - pos).min(8);

            let mut best_len = 0usize;
            let mut best_dist = 0usize;

            if max_len >= 2 {
                // Search backwards for the best match (preferring shorter distance on ties).
                let mut cand = pos;
                while cand > win_start {
                    cand -= 1;
                    let dist = pos - cand;
                    let mut mlen = 0usize;
                    while mlen < max_len && raw[cand + mlen] == raw[pos + mlen] {
                        mlen += 1;
                    }
                    // Short 1-byte backref is profitable at len == 2 && dist <= 128;
                    // long 2-byte backref is profitable at len >= 3.
                    let profitable = (mlen == 2 && dist <= 128) || mlen >= 3;
                    if profitable && mlen > best_len {
                        best_len = mlen;
                        best_dist = dist;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len == 2 && best_dist <= 128 {
                flags |= mask;
                out.push((best_dist - 1) as u8);
                pos += 2;
            } else if best_len >= 3 {
                flags |= mask;
                let d = best_dist - 1;
                let b0 = 0x80 | (((best_len - 1) as u8) << 4) | ((d >> 8) as u8 & 0x0F);
                let b1 = (d & 0xFF) as u8;
                out.push(b0);
                out.push(b1);
                pos += best_len;
            } else {
                out.push(raw[pos]);
                pos += 1;
            }
        }
        out[flag_pos] = flags;
    }

    out
}

/// One entry in a [`CultureBrainLzPack`] archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CultureBrainLzPackEntry {
    /// Byte offset relative to the start of the archive.
    pub rel_offset: u32,
    /// Recorded byte length from the directory entry.
    pub byte_size: u32,
    /// Raw on-disk payload bytes (LZ77-compressed or raw).
    pub payload: Vec<u8>,
    /// Preserved alignment padding bytes (`0..=3`) before the next entry.
    pub trailing_pad: Vec<u8>,
}

/// Parsed Culture Brain contiguous `(rel_offset, byte_size)` sub-archive
/// (`studio.culture-brain-lz-pack`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CultureBrainLzPack {
    /// All archive entries in directory order.
    pub entries: Vec<CultureBrainLzPackEntry>,
    /// Number of entries in the initial probe that verified as valid Culture Brain LZ77 streams.
    pub verified_lz_entries: usize,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
}

impl CultureBrainLzPack {
    /// Parse a Culture Brain `(rel_offset, byte_size)` sub-archive starting at byte `0` of `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 32 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 32,
                available: data.len(),
            });
        }
        let o0 = u32_at(data, 0)? as usize;
        let s0 = u32_at(data, 4)? as usize;
        if !(MIN_PACK_ENTRIES * 8..=MAX_PACK_ENTRIES * 8).contains(&o0) || (o0 & 7) != 0 {
            return Err(Error::InvalidField {
                what: "cb_lz_pack_first_offset",
                value: o0 as u64,
            });
        }
        if s0 == 0 || s0 > MAX_ENTRY_SIZE || o0 + s0 > data.len() {
            return Err(Error::InvalidField {
                what: "cb_lz_pack_first_size",
                value: s0 as u64,
            });
        }

        let count = o0 / 8;
        let mut records = Vec::with_capacity(count);
        let mut cur = o0;
        for k in 0..count {
            let off = u32_at(data, k * 8)? as usize;
            let sz = u32_at(data, k * 8 + 4)? as usize;
            if off != cur && off != align_up_4(cur) {
                return Err(Error::InvalidField {
                    what: "cb_lz_pack_non_contiguous_offset",
                    value: off as u64,
                });
            }
            if sz > MAX_ENTRY_SIZE {
                return Err(Error::InvalidField {
                    what: "cb_lz_pack_entry_size",
                    value: sz as u64,
                });
            }
            let end = off.checked_add(sz).ok_or(Error::InvalidField {
                what: "cb_lz_pack_offset_overflow",
                value: off as u64,
            })?;
            if end > data.len() {
                return Err(Error::Truncated {
                    offset: off,
                    needed: sz,
                    available: data.len().saturating_sub(off),
                });
            }
            records.push((off, sz));
            cur = end;
        }

        if cur <= o0 + 16 {
            return Err(Error::InvalidField {
                what: "cb_lz_pack_too_small",
                value: cur as u64,
            });
        }

        let mut verified_lz_entries = 0usize;
        let mut entries = Vec::with_capacity(count);
        for (idx, &(off, sz)) in records.iter().enumerate() {
            if idx < 8 {
                if let Ok(dec) = decode_cb_lz(&data[off..off + sz]) {
                    if dec.consumed <= sz && dec.backref_ops >= 1 {
                        verified_lz_entries += 1;
                    }
                }
            }
            let payload_end = off + sz;
            let pad_end = records
                .get(idx + 1)
                .map_or(payload_end, |&(next_off, _)| next_off);
            entries.push(CultureBrainLzPackEntry {
                rel_offset: off as u32,
                byte_size: sz as u32,
                payload: data[off..payload_end].to_vec(),
                trailing_pad: data[payload_end..pad_end].to_vec(),
            });
        }

        Ok(Self {
            entries,
            verified_lz_entries,
            consumed_end: cur,
        })
    }

    /// Serialize this archive back to its exact little-endian binary representation.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let dir_bytes = self.entries.len() * 8;
        let mut out = Vec::with_capacity(self.consumed_end.max(dir_bytes));
        let mut cur = dir_bytes;
        for entry in &self.entries {
            out.extend_from_slice(&(cur as u32).to_le_bytes());
            out.extend_from_slice(&(entry.payload.len() as u32).to_le_bytes());
            cur += entry.payload.len() + entry.trailing_pad.len();
        }
        for entry in &self.entries {
            out.extend_from_slice(&entry.payload);
            out.extend_from_slice(&entry.trailing_pad);
        }
        out
    }
}

/// Scan a GBA ROM for Culture Brain LZ sub-archives (`studio.culture-brain-lz-pack`).
///
/// Strictly gated on [`has_culture_brain_engine_sig`] and requires at least one verified
/// Culture Brain LZ77 stream among the first 8 entries (`0%` FP).
#[must_use]
pub fn scan_culture_brain_lz_packs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < 0x1040 || !has_culture_brain_engine_sig(rom) {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut pos = 0x1000usize;
    let limit = rom.len();

    while pos + 32 <= limit {
        let Ok(o0) = u32_at(rom, pos) else {
            break;
        };
        let o0_usize = o0 as usize;
        if (MIN_PACK_ENTRIES * 8..=MAX_PACK_ENTRIES * 8).contains(&o0_usize) && (o0_usize & 7) == 0
        {
            if let (Ok(s0), Ok(o1)) = (u32_at(rom, pos + 4), u32_at(rom, pos + 8)) {
                let s0_usize = s0 as usize;
                let o1_usize = o1 as usize;
                if (4..=MAX_ENTRY_SIZE).contains(&s0_usize)
                    && (o1_usize == o0_usize + s0_usize
                        || o1_usize == align_up_4(o0_usize + s0_usize))
                {
                    if let Ok(pack) = CultureBrainLzPack::parse(&rom[pos..]) {
                        if pack.verified_lz_entries >= 1 {
                            out.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_CULTURE_BRAIN_LZ_PACK,
                                subkind: "culture_brain_lz_pack",
                                offset: pos,
                                size: pack.consumed_end,
                            });
                            pos = align_up_4(pos + pack.consumed_end);
                            continue;
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::culture_brain_tile_bank::CULTURE_BRAIN_LZ_THUMB_SIG;

    #[test]
    fn cb_lz_roundtrip_short_and_long_backrefs() {
        let mut raw = Vec::new();
        // Mix of short repeats (dist <= 128, len == 2) and long repeats (len 3..=8, dist > 128).
        raw.extend_from_slice(b"ABCDABCDABCDABCD0123456789ABCDEF");
        for i in 0..200u8 {
            raw.push(i.wrapping_mul(7) ^ 0x5A);
        }
        raw.extend_from_slice(b"ABCDABCDABCDABCD0123456789ABCDEF");
        raw.extend_from_slice(&[0x42; 64]);

        let comp = encode_cb_lz(&raw);
        assert!(comp.len() < raw.len());
        let dec = decode_cb_lz(&comp).expect("decode Culture Brain LZ");
        assert_eq!(dec.output, raw);
        assert_eq!(dec.consumed, comp.len());
        assert!(dec.backref_ops >= 4);
    }

    #[test]
    fn parse_and_roundtrip_synthetic_lz_pack() {
        let e0 = encode_cb_lz(b"CultureBrainTest0000CultureBrainTest0000");
        let e1 = encode_cb_lz(b"AAAAAAAAAAAAAAAA12345678AAAAAAAAAAAAAAAA");
        let e2 = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

        let dir_len = 3 * 8;
        let o0 = dir_len;
        let o1 = align_up_4(o0 + e0.len());
        let o2 = align_up_4(o1 + e1.len());
        let total = o2 + e2.len();

        let mut buf = vec![0u8; total];
        buf[0..4].copy_from_slice(&(o0 as u32).to_le_bytes());
        buf[4..8].copy_from_slice(&(e0.len() as u32).to_le_bytes());
        buf[8..12].copy_from_slice(&(o1 as u32).to_le_bytes());
        buf[12..16].copy_from_slice(&(e1.len() as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&(o2 as u32).to_le_bytes());
        buf[20..24].copy_from_slice(&(e2.len() as u32).to_le_bytes());
        buf[o0..o0 + e0.len()].copy_from_slice(&e0);
        buf[o1..o1 + e1.len()].copy_from_slice(&e1);
        buf[o2..o2 + e2.len()].copy_from_slice(&e2);

        let parsed = CultureBrainLzPack::parse(&buf).expect("parse synthetic LZ pack");
        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(parsed.verified_lz_entries, 2);
        assert_eq!(parsed.consumed_end, buf.len());
        assert_eq!(parsed.to_bytes(), buf);

        // Scanner test with and without engine signature.
        let mut rom = vec![0u8; 0x8000];
        let off = 0x4000;
        rom[off..off + buf.len()].copy_from_slice(&buf);
        assert!(scan_culture_brain_lz_packs(&rom).is_empty());

        rom[0x2CA4..0x2CA4 + CULTURE_BRAIN_LZ_THUMB_SIG.len()]
            .copy_from_slice(&CULTURE_BRAIN_LZ_THUMB_SIG);
        let hits = scan_culture_brain_lz_packs(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, off);
        assert_eq!(hits[0].size, buf.len());
        assert_eq!(hits[0].subkind, "culture_brain_lz_pack");
    }
}
