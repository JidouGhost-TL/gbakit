//! MTO Racing / GT Advance wrapped BIOS-LZ77 packs (`studio.mto-lzpack`).
//!
//! Wraps standard GBA BIOS SWI `0x11`/`0x12` LZ77 (`0x10`) streams with MTO framing headers
//! across three 4-byte-aligned engine variants:
//!
//! - **Variant A** (*GT Advance 1*): `(u32 0, u32 0x20, u32 comp_size, lz77_stream)` where
//!   `align4(actual_lz_len) == comp_size`, `16 <= comp_size <= 0x40000`, `64 <= uncomp <= 0x100000`.
//!   Zero-FP guard: `>= 3` verified blocks in the ROM.
//! - **Variant B** (*GT Advance 3*): `(u16 1, u16 block_id < 0x1000, u32 comp_size, lz77_stream)`
//!   where `align4(actual_lz_len) == comp_size`. Zero-FP guard: contiguous chain of `>= 2` blocks.
//! - **Variant C** (*GT Advance 2 / Advance Rally*): `(u32 1, u32 seq_id, lz77_stream)` with
//!   `seq_id = 0, 1, 2, ...`. Zero-FP guard: contiguous chain of `>= 3` sequential blocks
//!   starting at `seq_id == 0`.
//!
//! ## BIOS Truncation Note
//! GBA BIOS SWI `0x11`/`0x12` stops copying inside a back-reference as soon as
//! `out_len == uncomp_size`. [`bios_lz77_decode_tolerant`] mirrors this exact hardware behavior.

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MTO_LZPACK};

/// Minimum padded compressed size for Variant A and B blocks.
pub const MIN_COMP_SIZE: usize = 16;
/// Maximum padded compressed size for Variant A and B blocks (`256 KiB`).
pub const MAX_COMP_SIZE: usize = 0x0004_0000;
/// Minimum uncompressed size accepted by BIOS LZ77 validation.
pub const MIN_UNCOMP_SIZE: usize = 32;
/// Minimum uncompressed size for Variant A blocks.
pub const MIN_VARIANT_A_UNCOMP_SIZE: usize = 64;
/// Maximum uncompressed size (`1 MiB`).
pub const MAX_UNCOMP_SIZE: usize = 0x0010_0000;
/// Maximum Variant B `block_id` (exclusive).
pub const MAX_VARIANT_B_ID: u16 = 0x1000;

/// MTO LZPack framing variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MtoLzPackVariant {
    /// Variant A: 12-byte header `(u32 0, u32 0x20, u32 comp_size)`.
    VariantA,
    /// Variant B: 8-byte header `(u16 1, u16 block_id, u32 comp_size)`.
    VariantB {
        /// Per-block identifier (`< 0x1000`).
        block_id: u16,
    },
    /// Variant C: 8-byte header `(u32 1, u32 seq_id)`.
    VariantC {
        /// Strictly sequential block index (`0, 1, 2, ...`).
        seq_id: u32,
    },
}

/// Decode or validate a GBA BIOS SWI `0x11`/`0x12` LZ77 (`0x10`) stream at `data[off..]`.
///
/// Mirrors GBA BIOS behavior by stopping inside a back-reference copy as soon as
/// `out_len == uncomp_size`. Returns `(compressed_len, uncomp_size, Option<decoded_bytes>)`.
#[must_use]
pub fn bios_lz77_decode_tolerant(
    data: &[u8],
    off: usize,
    decode_bytes: bool,
) -> Option<(usize, usize, Option<Vec<u8>>)> {
    let n = data.len();
    if off.checked_add(5).is_none_or(|e| e > n) {
        return None;
    }
    let hdr = u32_at(data, off).ok()?;
    if (hdr & 0xFF) != 0x10 {
        return None;
    }
    let uncomp = (hdr >> 8) as usize;
    if !(MIN_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&uncomp) {
        return None;
    }

    let mut pos = off + 4;
    let mut out = if decode_bytes {
        Vec::with_capacity(uncomp)
    } else {
        Vec::new()
    };
    let mut out_len = 0usize;

    while out_len < uncomp {
        if pos >= n {
            return None;
        }
        let flags = data[pos];
        pos += 1;

        for bit in (0..8).rev() {
            if out_len >= uncomp {
                break;
            }
            if (flags & (1 << bit)) != 0 {
                if pos + 1 >= n {
                    return None;
                }
                let b1 = data[pos];
                let b2 = data[pos + 1];
                pos += 2;
                let length = ((b1 >> 4) as usize) + 3;
                let disp = ((((b1 & 0x0F) as usize) << 8) | (b2 as usize)) + 1;
                if disp > out_len {
                    return None;
                }
                if decode_bytes {
                    for _ in 0..length {
                        if out_len >= uncomp {
                            break;
                        }
                        let b = out[out_len - disp];
                        out.push(b);
                        out_len += 1;
                    }
                } else {
                    out_len = out_len.saturating_add(length).min(uncomp);
                }
            } else {
                if pos >= n {
                    return None;
                }
                if decode_bytes {
                    out.push(data[pos]);
                }
                pos += 1;
                out_len += 1;
            }
        }
    }

    Some((pos - off, uncomp, if decode_bytes { Some(out) } else { None }))
}

/// One parsed `studio.mto-lzpack` wrapped BIOS-LZ77 block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MtoLzPackBlock {
    /// Framing variant (A, B, or C) and header metadata.
    pub variant: MtoLzPackVariant,
    /// Exact compressed BIOS-LZ77 stream length in bytes (before alignment padding).
    pub comp_size: usize,
    /// 4-byte-aligned compressed payload size in bytes.
    pub padded_comp_size: usize,
    /// Uncompressed payload size declared in the `0x10` BIOS-LZ77 header.
    pub uncomp_size: usize,
    /// Raw BIOS-LZ77 stream bytes (`len() == comp_size`).
    pub lz77_stream: Vec<u8>,
    /// Trailing 4-byte alignment padding bytes (`0..=3` bytes).
    pub trailing_pad: Vec<u8>,
    /// Exact consumed byte length (`header_len + padded_comp_size`).
    pub consumed_end: usize,
}

impl MtoLzPackBlock {
    /// Exact consumed byte length of this block.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress the wrapped BIOS-LZ77 stream.
    pub fn decode(&self) -> Result<Vec<u8>> {
        bios_lz77_decode_tolerant(&self.lz77_stream, 0, true)
            .and_then(|(_, _, bytes)| bytes)
            .ok_or(Error::InvalidField {
                what: "mto_lzpack_decode_failed",
                value: self.uncomp_size as u64,
            })
    }

    /// Serialize this block back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.lz77_stream.len() != self.comp_size
            || self.lz77_stream.len() + self.trailing_pad.len() != self.padded_comp_size
        {
            return Err(Error::InvalidField {
                what: "mto_lzpack_size_mismatch",
                value: self.lz77_stream.len() as u64,
            });
        }

        let mut out = Vec::with_capacity(self.consumed_end);
        match self.variant {
            MtoLzPackVariant::VariantA => {
                out.extend_from_slice(&0u32.to_le_bytes());
                out.extend_from_slice(&0x20u32.to_le_bytes());
                out.extend_from_slice(&(self.padded_comp_size as u32).to_le_bytes());
            }
            MtoLzPackVariant::VariantB { block_id } => {
                out.extend_from_slice(&1u16.to_le_bytes());
                out.extend_from_slice(&block_id.to_le_bytes());
                out.extend_from_slice(&(self.padded_comp_size as u32).to_le_bytes());
            }
            MtoLzPackVariant::VariantC { seq_id } => {
                out.extend_from_slice(&1u32.to_le_bytes());
                out.extend_from_slice(&seq_id.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.lz77_stream);
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parse a single `studio.mto-lzpack` block (Variant A, B, or C) starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<MtoLzPackBlock> {
    if slice.len() < 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 16,
            available: slice.len(),
        });
    }

    let w0 = u32_at(slice, 0)?;
    let w1 = u32_at(slice, 4)?;

    // Variant A: (u32 0, u32 0x20, u32 comp_size, BIOS_LZ77)
    if w0 == 0 && w1 == 0x20 {
        if slice.len() < 20 {
            return Err(Error::Truncated {
                offset: 0,
                needed: 20,
                available: slice.len(),
            });
        }
        let comp_sz = u32_at(slice, 8)? as usize;
        if !(MIN_COMP_SIZE..=MAX_COMP_SIZE).contains(&comp_sz) || (comp_sz & 3) != 0 {
            return Err(Error::InvalidField {
                what: "mto_lzpack_a_comp_size",
                value: comp_sz as u64,
            });
        }
        let total = 12usize.checked_add(comp_sz).ok_or(Error::InvalidField {
            what: "mto_lzpack_a_size_overflow",
            value: comp_sz as u64,
        })?;
        if total > slice.len() {
            return Err(Error::Truncated {
                offset: 12,
                needed: comp_sz,
                available: slice.len().saturating_sub(12),
            });
        }
        let (actual_len, uncomp_size, _) =
            bios_lz77_decode_tolerant(slice, 12, false).ok_or(Error::InvalidField {
                what: "mto_lzpack_a_lz77",
                value: 12,
            })?;
        if uncomp_size < MIN_VARIANT_A_UNCOMP_SIZE || align_up_4(actual_len) != comp_sz {
            return Err(Error::InvalidField {
                what: "mto_lzpack_a_len_mismatch",
                value: actual_len as u64,
            });
        }
        return Ok(MtoLzPackBlock {
            variant: MtoLzPackVariant::VariantA,
            comp_size: actual_len,
            padded_comp_size: comp_sz,
            uncomp_size,
            lz77_stream: slice[12..12 + actual_len].to_vec(),
            trailing_pad: slice[12 + actual_len..total].to_vec(),
            consumed_end: total,
        });
    }

    // Variant B or C: both start with u16 0x0001 at +0x00 and BIOS-LZ77 at +0x08.
    let h0 = u16_at(slice, 0)?;
    let hid = u16_at(slice, 2)?;
    if h0 != 1 {
        return Err(Error::InvalidField {
            what: "mto_lzpack_header_flags",
            value: u64::from(h0),
        });
    }

    let (actual_len, uncomp_size, _) =
        bios_lz77_decode_tolerant(slice, 8, false).ok_or(Error::InvalidField {
            what: "mto_lzpack_lz77",
            value: 8,
        })?;
    let padded = align_up_4(actual_len);
    let total = 8usize.checked_add(padded).ok_or(Error::InvalidField {
        what: "mto_lzpack_size_overflow",
        value: padded as u64,
    })?;
    if total > slice.len() {
        return Err(Error::Truncated {
            offset: 8,
            needed: padded,
            available: slice.len().saturating_sub(8),
        });
    }

    // Check Variant B first: hid < 0x1000, comp_size == align4(actual_len) in [16..=0x40000].
    let field2 = w1 as usize;
    if hid < MAX_VARIANT_B_ID
        && (MIN_COMP_SIZE..=MAX_COMP_SIZE).contains(&field2)
        && (field2 & 3) == 0
        && field2 == padded
    {
        return Ok(MtoLzPackBlock {
            variant: MtoLzPackVariant::VariantB { block_id: hid },
            comp_size: actual_len,
            padded_comp_size: padded,
            uncomp_size,
            lz77_stream: slice[8..8 + actual_len].to_vec(),
            trailing_pad: slice[8 + actual_len..total].to_vec(),
            consumed_end: total,
        });
    }

    // Variant C: u32 flags == 1 (hid == 0), u32 seq_id = w1, actual_len >= 16.
    if w0 == 1 && actual_len >= MIN_COMP_SIZE {
        return Ok(MtoLzPackBlock {
            variant: MtoLzPackVariant::VariantC { seq_id: w1 },
            comp_size: actual_len,
            padded_comp_size: padded,
            uncomp_size,
            lz77_stream: slice[8..8 + actual_len].to_vec(),
            trailing_pad: slice[8 + actual_len..total].to_vec(),
            consumed_end: total,
        });
    }

    Err(Error::InvalidField {
        what: "mto_lzpack_variant_mismatch",
        value: u64::from(w1),
    })
}

/// Scan a GBA ROM image for verified 0%-FP `studio.mto-lzpack` blocks (Variants A, B, and C).
pub fn scan_mto_lzpack(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 20 {
        return Vec::new();
    }

    let mut blocks_a: Vec<DetectedFormatExtent> = Vec::new();
    let mut blocks_b: Vec<DetectedFormatExtent> = Vec::new();
    let mut blocks_c: Vec<DetectedFormatExtent> = Vec::new();

    // --- Variant A: (u32 0, u32 0x20, u32 comp_size, BIOS_LZ77) ---
    let mut idx = 0usize;
    while idx + 20 <= n {
        if u32_at(rom, idx).unwrap_or(1) == 0 && u32_at(rom, idx + 4).unwrap_or(0) == 0x20 {
            let comp_sz = u32_at(rom, idx + 8).unwrap_or(0) as usize;
            let lz_hdr = u32_at(rom, idx + 12).unwrap_or(0);
            if (MIN_COMP_SIZE..=MAX_COMP_SIZE).contains(&comp_sz)
                && (comp_sz & 3) == 0
                && (lz_hdr & 0xFF) == 0x10
            {
                let uncomp = (lz_hdr >> 8) as usize;
                if (MIN_VARIANT_A_UNCOMP_SIZE..=MAX_UNCOMP_SIZE).contains(&uncomp)
                    && idx + 12 + comp_sz <= n
                {
                    if let Some((actual_len, _, _)) = bios_lz77_decode_tolerant(rom, idx + 12, false)
                    {
                        if align_up_4(actual_len) == comp_sz {
                            let sz = 12 + comp_sz;
                            blocks_a.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_MTO_LZPACK,
                                subkind: "mto_lzpack_a",
                                offset: idx,
                                size: sz,
                            });
                            idx += sz;
                            continue;
                        }
                    }
                }
            }
        }
        idx += 4;
    }
    if blocks_a.len() < 3 {
        blocks_a.clear();
    }

    // --- Variant B: contiguous chains of >= 2 (u16 1, u16 id, u32 comp_size, BIOS_LZ77) ---
    let mut visited_b: HashSet<usize> = HashSet::new();
    let mut idx = 0usize;
    while idx + 16 <= n {
        if !visited_b.contains(&idx) && u16_at(rom, idx).unwrap_or(0) == 1 {
            let hid = u16_at(rom, idx + 2).unwrap_or(u16::MAX);
            let comp_sz = u32_at(rom, idx + 4).unwrap_or(0) as usize;
            let lz_hdr = u32_at(rom, idx + 8).unwrap_or(0);
            if hid < MAX_VARIANT_B_ID
                && (MIN_COMP_SIZE..=MAX_COMP_SIZE).contains(&comp_sz)
                && (comp_sz & 3) == 0
                && (lz_hdr & 0xFF) == 0x10
                && idx + 8 + comp_sz <= n
            {
                if let Some((actual_len, _, _)) = bios_lz77_decode_tolerant(rom, idx + 8, false) {
                    if align_up_4(actual_len) == comp_sz {
                        let mut chain = vec![DetectedFormatExtent {
                            format_id: FORMAT_ID_MTO_LZPACK,
                            subkind: "mto_lzpack_b",
                            offset: idx,
                            size: 8 + comp_sz,
                        }];
                        visited_b.insert(idx);
                        let mut cur = idx + 8 + comp_sz;
                        while cur + 16 <= n {
                            let nh0 = u16_at(rom, cur).unwrap_or(0);
                            let nhid = u16_at(rom, cur + 2).unwrap_or(u16::MAX);
                            let ncsz = u32_at(rom, cur + 4).unwrap_or(0) as usize;
                            let nlzh = u32_at(rom, cur + 8).unwrap_or(0);
                            if nh0 != 1
                                || nhid >= MAX_VARIANT_B_ID
                                || !(MIN_COMP_SIZE..=MAX_COMP_SIZE).contains(&ncsz)
                                || (ncsz & 3) != 0
                                || (nlzh & 0xFF) != 0x10
                                || cur + 8 + ncsz > n
                            {
                                break;
                            }
                            let Some((nlen, _, _)) = bios_lz77_decode_tolerant(rom, cur + 8, false)
                            else {
                                break;
                            };
                            if align_up_4(nlen) != ncsz {
                                break;
                            }
                            chain.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_MTO_LZPACK,
                                subkind: "mto_lzpack_b",
                                offset: cur,
                                size: 8 + ncsz,
                            });
                            visited_b.insert(cur);
                            cur += 8 + ncsz;
                        }
                        if chain.len() >= 2 {
                            blocks_b.extend(chain);
                            idx = cur;
                            continue;
                        }
                    }
                }
            }
        }
        idx += 4;
    }

    // --- Variant C: contiguous sequential chains of >= 3 (u32 1, u32 seq_id, BIOS_LZ77) ---
    let mut visited_c: HashSet<usize> = HashSet::new();
    let mut idx = 0usize;
    while idx + 16 <= n {
        if !visited_c.contains(&idx)
            && u32_at(rom, idx).unwrap_or(0) == 1
            && u32_at(rom, idx + 4).unwrap_or(1) == 0
        {
            let lz_hdr = u32_at(rom, idx + 8).unwrap_or(0);
            if (lz_hdr & 0xFF) == 0x10 {
                if let Some((actual_len, _, _)) = bios_lz77_decode_tolerant(rom, idx + 8, false) {
                    if actual_len >= MIN_COMP_SIZE {
                        let psz = align_up_4(actual_len);
                        if idx + 8 + psz <= n {
                            let mut chain = vec![DetectedFormatExtent {
                                format_id: FORMAT_ID_MTO_LZPACK,
                                subkind: "mto_lzpack_c",
                                offset: idx,
                                size: 8 + psz,
                            }];
                            visited_c.insert(idx);
                            let mut cur = idx + 8 + psz;
                            let mut exp_id = 1u32;
                            while cur + 16 <= n {
                                let w0 = u32_at(rom, cur).unwrap_or(0);
                                let wid = u32_at(rom, cur + 4).unwrap_or(u32::MAX);
                                let nlzh = u32_at(rom, cur + 8).unwrap_or(0);
                                if w0 != 1 || wid != exp_id || (nlzh & 0xFF) != 0x10 {
                                    break;
                                }
                                let Some((nlen, _, _)) =
                                    bios_lz77_decode_tolerant(rom, cur + 8, false)
                                else {
                                    break;
                                };
                                if nlen < MIN_COMP_SIZE {
                                    break;
                                }
                                let npsz = align_up_4(nlen);
                                if cur + 8 + npsz > n {
                                    break;
                                }
                                chain.push(DetectedFormatExtent {
                                    format_id: FORMAT_ID_MTO_LZPACK,
                                    subkind: "mto_lzpack_c",
                                    offset: cur,
                                    size: 8 + npsz,
                                });
                                visited_c.insert(cur);
                                cur += 8 + npsz;
                                exp_id = exp_id.saturating_add(1);
                            }
                            if chain.len() >= 3 {
                                blocks_c.extend(chain);
                                idx = cur;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        idx += 4;
    }

    let mut all = Vec::with_capacity(blocks_a.len() + blocks_b.len() + blocks_c.len());
    all.extend(blocks_a);
    all.extend(blocks_b);
    all.extend(blocks_c);

    // Sort and deduplicate any accidental overlap.
    all.sort_by(|a, b| a.offset.cmp(&b.offset).then_with(|| b.size.cmp(&a.size)));
    let mut dedup: Vec<DetectedFormatExtent> = Vec::with_capacity(all.len());
    for hit in all {
        if let Some(prev) = dedup.last() {
            if hit.offset < prev.offset + prev.size {
                continue;
            }
        }
        dedup.push(hit);
    }
    dedup
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a valid BIOS-LZ77 (0x10) stream for `raw` using literal-only blocks (plus optional match).
    fn encode_bios_lz77_literals(raw: &[u8]) -> Vec<u8> {
        let hdr = 0x10u32 | ((raw.len() as u32) << 8);
        let mut out = Vec::with_capacity(4 + raw.len() + raw.len() / 8 + 4);
        out.extend_from_slice(&hdr.to_le_bytes());
        for chunk in raw.chunks(8) {
            out.push(0x00); // all 8 bits = 0 (literals)
            out.extend_from_slice(chunk);
        }
        out
    }

    fn pad4(mut v: Vec<u8>) -> Vec<u8> {
        while (v.len() & 3) != 0 {
            v.push(0x00);
        }
        v
    }

    fn make_variant_a(raw: &[u8]) -> Vec<u8> {
        let lz = pad4(encode_bios_lz77_literals(raw));
        let mut out = Vec::new();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0x20u32.to_le_bytes());
        out.extend_from_slice(&(lz.len() as u32).to_le_bytes());
        out.extend_from_slice(&lz);
        out
    }

    fn make_variant_b(block_id: u16, raw: &[u8]) -> Vec<u8> {
        let lz = pad4(encode_bios_lz77_literals(raw));
        let mut out = Vec::new();
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&block_id.to_le_bytes());
        out.extend_from_slice(&(lz.len() as u32).to_le_bytes());
        out.extend_from_slice(&lz);
        out
    }

    fn make_variant_c(seq_id: u32, raw: &[u8]) -> Vec<u8> {
        let lz = pad4(encode_bios_lz77_literals(raw));
        let mut out = Vec::new();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&seq_id.to_le_bytes());
        out.extend_from_slice(&lz);
        out
    }

    #[test]
    fn bios_lz77_handles_mid_match_truncation() {
        // Construct a 33-byte payload: 1 literal 0x5A, then 2 back-references of length 18 (1+18+18=37 > 33).
        let uncomp = 33usize;
        let hdr = 0x10u32 | ((uncomp as u32) << 8);
        let mut stream = Vec::new();
        stream.extend_from_slice(&hdr.to_le_bytes());
        // flags: bit7=0 (literal), bit6=1 (match), bit5=1 (match) -> 0b0110_0000 = 0x60
        stream.push(0x60);
        stream.push(0x5A);
        // match length=18 -> (18-3)=15=0xF, disp=1 -> (1-1)=0 => [0xF0, 0x00]
        stream.extend_from_slice(&[0xF0, 0x00]);
        stream.extend_from_slice(&[0xF0, 0x00]);

        let (clen, ulen, dec) = bios_lz77_decode_tolerant(&stream, 0, true).unwrap();
        assert_eq!(clen, stream.len());
        assert_eq!(ulen, uncomp);
        assert_eq!(dec.unwrap(), vec![0x5Au8; uncomp]);
    }

    #[test]
    fn variant_a_parse_roundtrip_and_min_count_guard() {
        let raw = vec![0x33u8; 80];
        let blk = make_variant_a(&raw);
        let parsed = parse(&blk).unwrap();
        assert_eq!(parsed.variant, MtoLzPackVariant::VariantA);
        assert_eq!(parsed.consumed_end(), blk.len());
        assert_eq!(parsed.decode().unwrap(), raw);
        assert_eq!(parsed.to_bytes().unwrap(), blk);

        // Only 2 Variant A blocks -> rejected by >= 3 guard
        let mut rom2 = vec![0xFFu8; 0x800];
        rom2[0x100..0x100 + blk.len()].copy_from_slice(&blk);
        rom2[0x300..0x300 + blk.len()].copy_from_slice(&blk);
        assert!(scan_mto_lzpack(&rom2).is_empty());

        // 3 Variant A blocks -> accepted
        let mut rom3 = rom2;
        rom3[0x500..0x500 + blk.len()].copy_from_slice(&blk);
        let hits = scan_mto_lzpack(&rom3);
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().all(|h| h.subkind == "mto_lzpack_a"));
    }

    #[test]
    fn variant_b_parse_roundtrip_and_chain_guard() {
        let r0 = vec![0x11u8; 48];
        let r1 = vec![0x22u8; 64];
        let b0 = make_variant_b(7, &r0);
        let b1 = make_variant_b(8, &r1);

        let p0 = parse(&b0).unwrap();
        assert_eq!(p0.variant, MtoLzPackVariant::VariantB { block_id: 7 });
        assert_eq!(p0.decode().unwrap(), r0);
        assert_eq!(p0.to_bytes().unwrap(), b0);

        // Single Variant B block -> rejected
        let mut rom1 = vec![0xEEu8; 0x400];
        rom1[0x80..0x80 + b0.len()].copy_from_slice(&b0);
        assert!(scan_mto_lzpack(&rom1).is_empty());

        // Contiguous chain of 2 -> accepted
        let mut rom2 = vec![0xEEu8; 0x400];
        rom2[0x80..0x80 + b0.len()].copy_from_slice(&b0);
        rom2[0x80 + b0.len()..0x80 + b0.len() + b1.len()].copy_from_slice(&b1);
        let hits = scan_mto_lzpack(&rom2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x80);
        assert_eq!(hits[1].offset, 0x80 + b0.len());
    }

    #[test]
    fn variant_c_parse_roundtrip_and_sequential_guard() {
        let r0 = vec![0xAAu8; 40];
        let r1 = vec![0xBBu8; 44];
        let r2 = vec![0xCCu8; 52];
        let c0 = make_variant_c(0, &r0);
        let c1 = make_variant_c(1, &r1);
        let c2 = make_variant_c(2, &r2);

        let p0 = parse(&c0).unwrap();
        assert_eq!(p0.variant, MtoLzPackVariant::VariantC { seq_id: 0 });
        assert_eq!(p0.decode().unwrap(), r0);
        assert_eq!(p0.to_bytes().unwrap(), c0);

        // Only 2 blocks -> rejected
        let mut rom = vec![0xDDu8; 0x600];
        let mut cur = 0x100usize;
        rom[cur..cur + c0.len()].copy_from_slice(&c0);
        cur += c0.len();
        rom[cur..cur + c1.len()].copy_from_slice(&c1);
        cur += c1.len();
        assert!(scan_mto_lzpack(&rom).is_empty());

        // 3 sequential blocks (0, 1, 2) -> accepted
        rom[cur..cur + c2.len()].copy_from_slice(&c2);
        let hits = scan_mto_lzpack(&rom);
        assert_eq!(hits.len(), 3);
        assert!(hits.iter().all(|h| h.subkind == "mto_lzpack_c"));
    }
}
