//! Natsume `"Le"` (`0x4C 0x65`) 2-bit-flag LZ77 asset parser, symmetric writer, and ROM scanner
//! (`compress.natsume-le`).
//!
//! Each stream starts on a 4-byte boundary with a 6-byte header (`b"Le"`, `u24 LE decomp_size`,
//! `flags == 0`) followed by LSB-first 2-bit-flag LZ77 tokens. To guarantee 0% false positives
//! across unrelated ROMs, the ROM scanner requires strict clean termination (exact `decomp_size`,
//! zero overshoot, zero unused trailing flag bits, `>= 1` back-reference, `consumed < decomp_size`,
//! `decomp_size >= 32`) and at least 2 verified streams in the ROM.

use std::collections::{BTreeMap, BTreeSet};

use formatkit_core::{u32_at, Error, Result};
use gba_compress::{
    decode_natsume_le_raw_with_stats, decode_natsume_le_with_stats, encode_natsume_le,
    NatsumeLeStats, MAGIC_NATSUME_LE, NATSUME_LE_HEADER_LEN, NATSUME_LE_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_NATSUME_LE, FORMAT_ID_NATSUME_SPRITE_BANK};

const MIN_DECODED_BYTES: usize = 32;
const MIN_ROM_HITS: usize = 2;
const MIN_RAW_DECODED_BYTES: usize = 64;
const MIN_RAW_CONSUMED_BYTES: usize = 24;
const MIN_RAW_BACKREFS: usize = 4;
const MIN_SPRITE_BANK_ENTRIES: usize = 4;

/// ARM instruction `add r3, r3, #5` (`0xE2833005`), unique to Natsume's `"Le"` long-match
/// displacement computation (`disp = (w & 0x0FFF) + 5`).
const ARM_ADD_R3_R3_5: [u8; 4] = [0x05, 0x30, 0x83, 0xE2];

/// Returns `true` if `rom` contains Natsume's ARM IWRAM headerless `"Le"` decompressor:
/// `mov rX, #0xFF0; add rX, rX, #0x0F` (for any register `rX` in `r4..=r11`) followed within
/// `320` bytes by `add r3, r3, #5`.
#[must_use]
pub fn has_natsume_le_raw_arm_decompressor(rom: &[u8]) -> bool {
    if rom.len() < 320 {
        return false;
    }
    for reg in 4u8..=11u8 {
        let pat = [
            0xFF,
            (reg << 4) | 0x0E,
            0xA0,
            0xE3,
            0x0F,
            reg << 4,
            0x80 | reg,
            0xE2,
        ];
        let mut pos = 0usize;
        while pos + pat.len() <= rom.len() {
            let Some(rel) = rom[pos..].windows(pat.len()).position(|w| w == pat) else {
                break;
            };
            let hit = pos + rel;
            let end = (hit + 320).min(rom.len());
            if rom[hit..end]
                .windows(ARM_ADD_R3_R3_5.len())
                .any(|w| w == ARM_ADD_R3_R3_5)
            {
                return true;
            }
            pos = hit + 4;
        }
    }
    false
}

fn looks_like_arm_or_thumb_prologue(slice: &[u8]) -> bool {
    if slice.len() >= 2 && slice[1] == 0xB5 {
        return true;
    }
    if slice.len() >= 4 && slice[2] == 0x2D && slice[3] == 0xE9 {
        return true;
    }
    false
}

/// Parsed Natsume `"Le"` compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NatsumeLeAsset {
    /// Raw encoded `"Le"` stream bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: NatsumeLeStats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl NatsumeLeAsset {
    /// Exact consumed byte length of this `"Le"` stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this `"Le"` stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_natsume_le_with_stats(&self.raw, NATSUME_LE_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`NatsumeLeAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_natsume_le(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and validate a Natsume `"Le"` stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<NatsumeLeAsset> {
    let (outcome, stats) = decode_natsume_le_with_stats(slice, NATSUME_LE_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES
        || (stats.long_matches + stats.short_matches) == 0
        || stats.consumed >= stats.decoded_len
    {
        return Err(Error::InvalidField {
            what: "Natsume Le structural validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(NatsumeLeAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Validate a Natsume `"Le"` slice (framed `"Le"`, 4-byte `[type, u24]` headered, or 2-byte `u16`
/// headered).
pub fn validate_slice(slice: &[u8]) -> Result<()> {
    if slice.starts_with(&MAGIC_NATSUME_LE) {
        let asset = parse(slice)?;
        let repacked = asset.to_bytes()?;
        if repacked != slice[..asset.consumed_end()] {
            return Err(Error::InvalidField {
                what: "Natsume Le roundtrip mismatch",
                value: asset.consumed_end() as u64,
            });
        }
        return Ok(());
    }
    if slice.len() >= 4 + MIN_RAW_CONSUMED_BYTES {
        let hdr4 = u32_at(slice, 0)?;
        let type_byte = (hdr4 & 0xFF) as u8;
        let sz4 = (hdr4 >> 8) as usize;
        if matches!(type_byte, 0x00 | 0x01 | 0x10 | 0x11 | 0x20 | 0x40 | 0x80)
            && (MIN_RAW_DECODED_BYTES..=65536).contains(&sz4)
            && (sz4 & 3) == 0
        {
            if let Ok((_, stats)) = decode_natsume_le_raw_with_stats(&slice[4..], sz4) {
                if 4 + stats.consumed == slice.len()
                    && (stats.long_matches + stats.short_matches) >= MIN_RAW_BACKREFS
                {
                    return Ok(());
                }
            }
        }
    }
    if slice.len() >= 2 + MIN_RAW_CONSUMED_BYTES {
        let sz2 = usize::from(u16::from_le_bytes([slice[0], slice[1]]));
        if (MIN_RAW_DECODED_BYTES..=65535).contains(&sz2) && (sz2 & 31) == 0 {
            if let Ok((_, stats)) = decode_natsume_le_raw_with_stats(&slice[2..], sz2) {
                if 2 + stats.consumed == slice.len()
                    && (stats.long_matches + stats.short_matches) >= MIN_RAW_BACKREFS
                {
                    return Ok(());
                }
            }
        }
    }
    Err(Error::InvalidField {
        what: "Natsume Le slice validation",
        value: slice.len() as u64,
    })
}

/// Validate a Natsume sprite bank extent (`studio.natsume-sprite-bank`): either a `(u24_offset,
/// u8_tile_count)` index table or a compressed tile data span whose leading entry decodes cleanly
/// via headerless Natsume `"Le"`.
pub fn validate_sprite_bank_slice(slice: &[u8]) -> Result<()> {
    if slice.len() >= MIN_SPRITE_BANK_ENTRIES * 4 && (slice.len() & 3) == 0 {
        let w0 = u32_at(slice, 0)?;
        let o0 = (w0 & 0x00FF_FFFF) as usize;
        let c0 = (w0 >> 24) as usize;
        if o0 == 0 && (1..=128).contains(&c0) {
            let mut prev = 0usize;
            let mut monotonic = true;
            for i in 1..(slice.len() / 4) {
                let w = u32_at(slice, i * 4)?;
                let o = (w & 0x00FF_FFFF) as usize;
                let c = (w >> 24) as usize;
                if o <= prev || !(1..=128).contains(&c) {
                    monotonic = false;
                    break;
                }
                prev = o;
            }
            if monotonic {
                return Ok(());
            }
        }
    }
    // Otherwise validate as compressed tile data span: entry[0] must decode cleanly to c*32 bytes.
    for c in 1..=128usize {
        if decode_natsume_le_raw_with_stats(slice, c * 32).is_ok() {
            return Ok(());
        }
    }
    Err(Error::InvalidField {
        what: "Natsume sprite bank slice validation",
        value: slice.len() as u64,
    })
}

/// Scan a GBA ROM image for verified Natsume `(u24_offset, u8_tile_count)` headerless `"Le"`
/// sprite banks (`studio.natsume-sprite-bank`), strictly gated on the Natsume ARM IWRAM
/// headerless `"Le"` decompressor fingerprint.
pub fn scan_natsume_sprite_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < 0x1000 || !has_natsume_le_raw_arm_decompressor(rom) {
        return out;
    }

    let rom_len = rom.len();
    let max_bus = 0x0800_0000u32.saturating_add(rom_len as u32);

    // Locate candidate (tbl_ptr, data_ptr) pairs in ROM.
    let mut banks: BTreeMap<usize, usize> = BTreeMap::new();
    for off in (0..rom_len.saturating_sub(8)).step_by(4) {
        let p0 = u32_at(rom, off).unwrap_or(0);
        let p1 = u32_at(rom, off + 4).unwrap_or(0);
        if p0 < 0x0800_0100 || p0 >= max_bus || p1 < 0x0800_0100 || p1 >= max_bus {
            continue;
        }
        let t_off = (p0 - 0x0800_0000) as usize;
        let d_off = (p1 - 0x0800_0000) as usize;
        if (t_off & 3) != 0 || t_off + 16 > rom_len || d_off + 16 > rom_len {
            continue;
        }
        let w0 = u32_at(rom, t_off).unwrap_or(0);
        let w1 = u32_at(rom, t_off + 4).unwrap_or(0);
        let w2 = u32_at(rom, t_off + 8).unwrap_or(0);
        let o0 = (w0 & 0x00FF_FFFF) as usize;
        let c0 = (w0 >> 24) as usize;
        let o1 = (w1 & 0x00FF_FFFF) as usize;
        let c1 = (w1 >> 24) as usize;
        let o2 = (w2 & 0x00FF_FFFF) as usize;
        let c2 = (w2 >> 24) as usize;
        if o0 == 0
            && (1..=128).contains(&c0)
            && (1..=128).contains(&c1)
            && (1..=128).contains(&c2)
            && o1 >= 4
            && o1 < o2
            && o2 < 0x0020_0000
            && o1 <= c0 * 36
            && (o2 - o1) <= c1 * 36
        {
            banks.entry(t_off).or_insert(d_off);
        }
    }

    if banks.is_empty() {
        return out;
    }

    // Verify every entry of each candidate bank by real headerless Natsume "Le" decompression.
    let mut table_ranges: Vec<(usize, usize)> = Vec::new();
    let mut data_ranges: Vec<(usize, usize)> = Vec::new();
    for (t_off, d_off) in banks {
        let mut count = 0usize;
        let mut prev_off = 0usize;
        let mut last_end = d_off;

        while t_off + (count + 1) * 4 <= rom_len {
            let w = u32_at(rom, t_off + count * 4).unwrap_or(0);
            let o = (w & 0x00FF_FFFF) as usize;
            let c = (w >> 24) as usize;
            if count == 0 {
                if o != 0 || !(1..=128).contains(&c) {
                    break;
                }
            } else if o <= prev_off || !(1..=128).contains(&c) || d_off + o >= rom_len {
                break;
            }
            let decomp_size = c * 32;
            let slice_end = (d_off + o + c * 40 + 64).min(rom_len);
            let Ok((dec, _)) =
                decode_natsume_le_raw_with_stats(&rom[d_off + o..slice_end], decomp_size)
            else {
                break;
            };
            prev_off = o;
            last_end = d_off + o + dec.consumed;
            count += 1;
        }

        if count >= MIN_SPRITE_BANK_ENTRIES && last_end > d_off {
            table_ranges.push((t_off, t_off + count * 4));
            data_ranges.push((d_off, last_end));
        }
    }

    // Emit non-overlapping index tables (never merge adjacent tables so each stays monotonic),
    // and merge overlapping compressed tile data spans.
    table_ranges.sort_unstable();
    let mut table_claimed = 0usize;
    for (s, e) in table_ranges {
        if s < table_claimed || e <= s {
            continue;
        }
        table_claimed = e;
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_NATSUME_SPRITE_BANK,
            subkind: "natsume_sprite_table",
            offset: s,
            size: e - s,
        });
    }

    data_ranges.sort_unstable();
    let mut merged_data: Vec<(usize, usize)> = Vec::new();
    for (s, e) in data_ranges {
        if let Some(last) = merged_data.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged_data.push((s, e));
    }
    for (s, e) in merged_data {
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_NATSUME_SPRITE_BANK,
            subkind: "natsume_sprite_bank",
            offset: s,
            size: e - s,
        });
    }

    out.sort_by_key(|e| (e.offset, e.size));
    out
}

/// Scan a GBA ROM image for verified Natsume `"Le"` compressed streams:
/// 1. Framed `"Le"` streams (both 4-byte-aligned and byte-packed).
/// 2. ARM-fingerprint-gated pointer-anchored 4-byte `[type, u24]` and 2-byte `u16` headered
///    Natsume `"Le"` streams (used across Natsume's Power Rangers & Gundam engines).
pub fn scan_natsume_le(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + NATSUME_LE_HEADER_LEN {
        return found;
    }

    // Pass 1: Framed `"Le"` magic streams.
    let mut framed_ranges: Vec<(usize, usize)> = Vec::new();
    let mut off = 0x100usize;
    while off + NATSUME_LE_HEADER_LEN <= rom.len() {
        let Some(rel) = rom[off..]
            .windows(2)
            .position(|w| w == MAGIC_NATSUME_LE)
        else {
            break;
        };
        off += rel;
        if off + NATSUME_LE_HEADER_LEN > rom.len() {
            break;
        }
        if rom[off + 5] == 0 {
            if let Ok((_, stats)) =
                decode_natsume_le_with_stats(&rom[off..], NATSUME_LE_MAX_OUTPUT)
            {
                if stats.decoded_len >= MIN_DECODED_BYTES
                    && stats.consumed < stats.decoded_len
                    && (stats.long_matches + stats.short_matches) >= 1
                {
                    framed_ranges.push((off, off + stats.consumed));
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_NATSUME_LE,
                        subkind: "natsume_le",
                        offset: off,
                        size: stats.consumed,
                    });
                    off = (off + stats.consumed).max(off + 2);
                    continue;
                }
            }
        }
        off += 2;
    }

    if found.len() < MIN_ROM_HITS {
        found.clear();
        framed_ranges.clear();
    }

    // Pass 2: ARM-fingerprint-gated pointer-anchored 4-byte and 2-byte headered raw "Le" streams.
    if !has_natsume_le_raw_arm_decompressor(rom) {
        return found;
    }

    let rom_len = rom.len();
    let max_bus = 0x0800_0000u32.saturating_add(rom_len as u32);
    let mut targets: BTreeSet<usize> = BTreeSet::new();
    for chunk in rom.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(*chunk);
        if word >= 0x0800_1000 && word < max_bus {
            let t = (word - 0x0800_0000) as usize;
            if t + 28 <= rom_len {
                targets.insert(t);
            }
        }
    }

    let mut raw_hits: Vec<DetectedFormatExtent> = Vec::new();
    let mut claimed_end = 0usize;
    let mut framed_idx = 0usize;
    for t in targets {
        if t < claimed_end {
            continue;
        }
        while framed_idx < framed_ranges.len() && framed_ranges[framed_idx].1 <= t {
            framed_idx += 1;
        }
        if framed_idx < framed_ranges.len() && framed_ranges[framed_idx].0 <= t {
            continue;
        }
        let slice = &rom[t..];
        if slice.starts_with(&MAGIC_NATSUME_LE) || looks_like_arm_or_thumb_prologue(slice) {
            continue;
        }

        // Try 4-byte header: [type, u24 LE decomp_size] (BPWE FUN_080006c0).
        let hdr4 = u32_at(rom, t).unwrap_or(0);
        let type_byte = (hdr4 & 0xFF) as u8;
        let sz4 = (hdr4 >> 8) as usize;
        if matches!(type_byte, 0x00 | 0x01 | 0x10 | 0x11 | 0x20 | 0x40 | 0x80)
            && (MIN_RAW_DECODED_BYTES..=65536).contains(&sz4)
            && (sz4 & 3) == 0
            && t + 4 < rom_len
        {
            let cap_end = (t + 4 + sz4).min(rom_len);
            if let Ok((_, stats)) = decode_natsume_le_raw_with_stats(&rom[t + 4..cap_end], sz4) {
                let total = 4 + stats.consumed;
                let end = t + total;
                let overlaps_framed =
                    framed_idx < framed_ranges.len() && framed_ranges[framed_idx].0 < end;
                if !overlaps_framed
                    && stats.consumed >= MIN_RAW_CONSUMED_BYTES
                    && stats.consumed < sz4
                    && (stats.long_matches + stats.short_matches) >= MIN_RAW_BACKREFS
                {
                    raw_hits.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_NATSUME_LE,
                        subkind: "natsume_le_hdr4",
                        offset: t,
                        size: total,
                    });
                    claimed_end = end;
                    continue;
                }
            }
        }

        // Try 2-byte header: u16 LE decomp_size (BPWE FUN_080006a4).
        let sz2 = usize::from(u16::from_le_bytes([rom[t], rom[t + 1]]));
        if (MIN_RAW_DECODED_BYTES..=65535).contains(&sz2) && (sz2 & 31) == 0 && t + 2 < rom_len {
            let cap_end = (t + 2 + sz2).min(rom_len);
            if let Ok((_, stats)) = decode_natsume_le_raw_with_stats(&rom[t + 2..cap_end], sz2) {
                let total = 2 + stats.consumed;
                let end = t + total;
                let overlaps_framed =
                    framed_idx < framed_ranges.len() && framed_ranges[framed_idx].0 < end;
                if !overlaps_framed
                    && stats.consumed >= MIN_RAW_CONSUMED_BYTES
                    && stats.consumed < sz2
                    && (stats.long_matches + stats.short_matches) >= MIN_RAW_BACKREFS
                {
                    raw_hits.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_NATSUME_LE,
                        subkind: "natsume_le_hdr2",
                        offset: t,
                        size: total,
                    });
                    claimed_end = end;
                }
            }
        }
    }

    if raw_hits.len() >= 4 {
        found.extend(raw_hits);
        found.sort_by_key(|e| (e.offset, e.size));
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_natsume_le() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..3u8 {
            let mut raw = Vec::new();
            for j in 0..24u8 {
                raw.extend_from_slice(&[idx, j, 0xAA, 0xAA, 0xAA, 0x55, 0x10, 0x20]);
            }
            let asset = NatsumeLeAsset::from_uncompressed(&raw).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_natsume_le(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.format_id, FORMAT_ID_NATSUME_LE);
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
        }
    }

    #[test]
    fn rejects_invalid_and_single_hit_noise() {
        assert!(parse(&[]).is_err());
        assert!(parse(b"Le\x04\x00\x00\x00\xAA\x01\x02\x03\x04").is_err());
        let mut rom = vec![0u8; 0x200];
        let raw = vec![0x42u8; 128];
        let enc = encode_natsume_le(&raw).unwrap();
        rom.extend_from_slice(&enc);
        // Single hit in ROM is suppressed by MIN_ROM_HITS
        assert!(scan_natsume_le(&rom).is_empty());
    }
}
