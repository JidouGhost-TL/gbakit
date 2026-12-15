//! Culture Brain standalone & bank-chained MSB-flag LZ77 ROM scanner (`compress.culture-brain-lz`).
//!
//! Strictly engine-gated on the 28-byte Thumb Culture Brain LZ77 decompressor signature
//! (`has_culture_brain_engine_sig`), which matches all 31 retail Culture Brain (`comm-012`)
//! GBA ROMs with `0%` false positives across all other corpus ROMs.
//!
//! Complements `studio.culture-brain-lz-pack` (which detects 8-byte `(rel_offset, size)`
//! directory packs) by recovering standalone and contiguous 4-byte-aligned banks of Culture
//! Brain LZ77 streams stored without a pack directory header.

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_culture_brain_lz_with_stats, encode_culture_brain_lz, CultureBrainLzStats,
    CULTURE_BRAIN_LZ_HEADER_LEN, CULTURE_BRAIN_LZ_MAX_OUTPUT,
};

use super::culture_brain_tile_bank::has_culture_brain_engine_sig;
use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_CULTURE_BRAIN_LZ};

/// Minimum uncompressed byte length for a scanned Culture Brain LZ77 stream.
const MIN_DECODED_BYTES: usize = 32;
/// Maximum uncompressed byte length for a scanned Culture Brain LZ77 stream (`256 KiB`).
const MAX_SCAN_DECODED_BYTES: usize = 256 * 1024;
/// Minimum compressed byte length (including 4-byte header).
const MIN_COMP_BYTES: usize = 8;
/// Minimum backreference tokens for a stream in a contiguous run.
const MIN_RUN_MATCHES: usize = 3;
/// Minimum contiguous 4-byte-aligned streams to admit a bank run.
const MIN_CONTIGUOUS_RUN: usize = 4;
/// Minimum compressed size & matches for an isolated standalone stream.
const MIN_SOLO_COMP_BYTES: usize = 256;
const MIN_SOLO_DECODED_BYTES: usize = 512;
const MIN_SOLO_MATCHES: usize = 8;
/// Skip early boot/code region before scanning.
const MIN_SCAN_OFFSET: usize = 0x8000;

/// Parsed Culture Brain standalone LZ77 compressed stream (`compress.culture-brain-lz`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CultureBrainLzAsset {
    /// Verbatim encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: CultureBrainLzStats,
    /// Exact consumed byte length (including 4-byte header).
    pub consumed_end: usize,
}

impl CultureBrainLzAsset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) =
            decode_culture_brain_lz_with_stats(&self.raw, CULTURE_BRAIN_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`CultureBrainLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_culture_brain_lz(data)?;
        parse(&raw)
    }

    /// Serialize this stream back into its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Culture Brain LZ77 stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<CultureBrainLzAsset> {
    let (outcome, stats) =
        decode_culture_brain_lz_with_stats(slice, CULTURE_BRAIN_LZ_MAX_OUTPUT)?;
    if stats.decoded_len < MIN_DECODED_BYTES
        || stats.consumed < MIN_COMP_BYTES
        || stats.consumed >= stats.decoded_len
        || stats.matches() < MIN_RUN_MATCHES
    {
        return Err(Error::InvalidField {
            what: "Culture Brain LZ structural validation",
            value: stats.decoded_len as u64,
        });
    }
    Ok(CultureBrainLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Fast pre-check + full decompression probe at `rom[pos..]`.
fn probe_stream(rom: &[u8], pos: usize) -> Option<CultureBrainLzStats> {
    if pos + CULTURE_BRAIN_LZ_HEADER_LEN + 4 > rom.len() {
        return None;
    }
    // Fast header prefilter: 32 <= uncomp <= 256 KiB (byte 3 == 0, byte 2 <= 4).
    if rom[pos + 3] != 0 || rom[pos + 2] > 4 {
        return None;
    }
    let uncomp = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]) as usize;
    if !(MIN_DECODED_BYTES..=MAX_SCAN_DECODED_BYTES).contains(&uncomp) {
        return None;
    }
    let (_, stats) = decode_culture_brain_lz_with_stats(&rom[pos..], MAX_SCAN_DECODED_BYTES).ok()?;
    if stats.consumed < MIN_COMP_BYTES
        || stats.consumed >= stats.decoded_len
        || stats.matches() < MIN_RUN_MATCHES
    {
        return None;
    }
    Some(stats)
}

/// Scan a Culture Brain GBA ROM for verified standalone and bank-chained LZ77 streams
/// (`compress.culture-brain-lz`).
#[must_use]
pub fn scan_culture_brain_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_SCAN_OFFSET + 16 || !has_culture_brain_engine_sig(rom) {
        return Vec::new();
    }

    let mut found = Vec::new();
    let mut pos = MIN_SCAN_OFFSET;
    let limit = rom.len().saturating_sub(16);

    while pos < limit {
        if let Some(first) = probe_stream(rom, pos) {
            let mut run = vec![(pos, first)];
            let mut cur = pos + align_up_4(first.consumed);
            while cur < limit {
                if let Some(next) = probe_stream(rom, cur) {
                    let step = align_up_4(next.consumed);
                    run.push((cur, next));
                    cur += step;
                } else {
                    break;
                }
            }

            let admit = run.len() >= MIN_CONTIGUOUS_RUN
                || (run.len() == 1
                    && first.consumed >= MIN_SOLO_COMP_BYTES
                    && first.decoded_len >= MIN_SOLO_DECODED_BYTES
                    && first.matches() >= MIN_SOLO_MATCHES
                    && first.consumed * 100 <= first.decoded_len * 85);

            if admit {
                for (off, st) in run {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_CULTURE_BRAIN_LZ,
                        subkind: "culture_brain_lz",
                        offset: off,
                        size: st.consumed,
                    });
                }
                pos = cur;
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
    use crate::formats::culture_brain_tile_bank::CULTURE_BRAIN_LZ_THUMB_SIG;

    #[test]
    fn roundtrip_and_gated_bank_scan() {
        let mut rom = vec![0u8; MIN_SCAN_OFFSET + 64];
        // Plant Culture Brain Thumb LZ77 signature so engine gate passes.
        rom[0x2CA4..0x2CA4 + CULTURE_BRAIN_LZ_THUMB_SIG.len()]
            .copy_from_slice(&CULTURE_BRAIN_LZ_THUMB_SIG);

        let mut expected = Vec::new();
        for idx in 0..5u8 {
            let mut raw = Vec::new();
            for j in 0..16u8 {
                raw.extend_from_slice(&[idx, j, 0x00, 0x00, 0xAA, 0xBB, 0xAA, 0xBB]);
            }
            let asset = CultureBrainLzAsset::from_uncompressed(&raw).expect("encode");
            assert_eq!(asset.decode().expect("decode"), raw);
            let bytes = asset.to_bytes().expect("to_bytes");
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_culture_brain_lz(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
            assert_eq!(hit.format_id, FORMAT_ID_CULTURE_BRAIN_LZ);
        }

        // Without engine signature, scanner must return empty (0% FP).
        rom[0x2CA4..0x2CA4 + CULTURE_BRAIN_LZ_THUMB_SIG.len()].fill(0);
        assert!(scan_culture_brain_lz(&rom).is_empty());
    }
}
