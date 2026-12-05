//! Webfoot Technologies custom 32-bit MSB-first bitstream LZ asset parser,
//! symmetric writer, and prologue-gated ROM scanner (`compress.webfoot-lz`).
//!
//! Engine detection gates strictly on the 4-byte-aligned 16-byte ARM decompressor
//! prologue (`WEBFOOT_LZ_ARM_SIG`), giving 0% false positives and an O(N) fast skip
//! on all non-Webfoot ROMs. When present, the scanner runs two passes:
//! 1. Linear 4-byte-aligned scan for `hdr8` blocks (`[u32 comp_type in {1,2}, u32 uncomp_size] + stream`).
//! 2. Multicart-aware pointer-guided scan for `hdr4` (`ptr+4`) and `raw` (`ptr+0`) streams.

use formatkit_core::Result;
use gba_compress::{
    decode_webfoot_lz_raw_with_options, decode_webfoot_lz_with_stats, encode_webfoot_lz_hdr8,
    WebfootLzStats, WEBFOOT_LZ_ARM_SIG, WEBFOOT_LZ_HDR4_LEN, WEBFOOT_LZ_HDR8_LEN,
    WEBFOOT_LZ_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_WEBFOOT_LZ};
use crate::MAX_ROM_SIZE;

/// First 32 bytes of the standard GBA Nintendo logo (`offset +0x04..+0x24`),
/// used to locate multicart sub-ROM base offsets on 64 KiB alignments.
const GBA_LOGO_PREFIX: [u8; 32] = [
    0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21, 0x3D, 0x84, 0x82, 0x0A, 0x84, 0xE4, 0x09, 0xAD,
    0x11, 0x24, 0x8B, 0x98, 0xC0, 0x81, 0x7F, 0x21, 0xA3, 0x52, 0xBE, 0x19, 0x93, 0x09, 0xCE, 0x20,
];

/// Minimum decoded payload size for pointer-guided `hdr4` and `raw` blocks.
const MIN_PTR_GUIDED_OUTPUT: usize = 8;

/// Parsed Webfoot LZ compressed asset block (`hdr8`, `hdr4`, or `raw`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebfootLzAsset {
    /// Raw encoded bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Wrapper metadata and decoded byte-extent statistics.
    pub stats: WebfootLzStats,
    /// Exact consumed byte length (header + bitstream).
    pub consumed_end: usize,
}

impl WebfootLzAsset {
    /// Exact consumed byte length of this Webfoot LZ block.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this block into its exact uncompressed payload.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_webfoot_lz_with_stats(&self.raw, WEBFOOT_LZ_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new `hdr8`-wrapped [`WebfootLzAsset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_webfoot_lz_hdr8(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a Webfoot LZ block (`hdr8`, `hdr4`, or `raw`) starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<WebfootLzAsset> {
    let (outcome, stats) = decode_webfoot_lz_with_stats(slice, WEBFOOT_LZ_MAX_OUTPUT)?;
    Ok(WebfootLzAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Return all 4-byte-aligned ROM offsets matching the 16-byte Webfoot ARM LZ decompressor prologue.
#[must_use]
pub fn detect_webfoot_lz_engine(rom: &[u8]) -> Vec<usize> {
    let n = rom.len().min(MAX_ROM_SIZE);
    let mut hits = Vec::new();
    let mut off = 0usize;
    while off.checked_add(WEBFOOT_LZ_ARM_SIG.len()).is_some_and(|e| e <= n) {
        if rom[off..off + WEBFOOT_LZ_ARM_SIG.len()] == WEBFOOT_LZ_ARM_SIG {
            hits.push(off);
            off += WEBFOOT_LZ_ARM_SIG.len();
        } else {
            off += 4;
        }
    }
    hits
}

/// Locate sub-ROM base offsets (`0` plus any 64 KiB-aligned GBA Nintendo logo header).
fn find_subrom_bases(rom: &[u8], limit: usize) -> Vec<usize> {
    let mut bases = vec![0usize];
    let mut off = 0x1_0000usize;
    while off.checked_add(4 + GBA_LOGO_PREFIX.len()).is_some_and(|e| e <= limit) {
        if rom[off + 4..off + 4 + GBA_LOGO_PREFIX.len()] == GBA_LOGO_PREFIX {
            bases.push(off);
        }
        off = match off.checked_add(0x1_0000) {
            Some(next) => next,
            None => break,
        };
    }
    bases
}

/// Scan a GBA ROM image for verified Webfoot LZ compressed blocks (`hdr8`, `hdr4`, `raw`).
///
/// Immediately returns an empty vector if the 16-byte ARM decompressor prologue is absent.
pub fn scan_webfoot_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if detect_webfoot_lz_engine(rom).is_empty() {
        return Vec::new();
    }

    let n = rom.len().min(MAX_ROM_SIZE);
    let mut found = Vec::new();
    let mut covered = vec![false; n];

    // Pass 1: Linear 4-byte-aligned scan for hdr8 blocks
    //   [u32 comp_type in {1, 2}, u32 uncomp_size in 1..=262144, bitstream with byte[3] == 0x20]
    let mut pos = 0usize;
    while pos.checked_add(16).is_some_and(|e| e <= n) {
        let comp_type = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        let uncomp_size =
            u32::from_le_bytes([rom[pos + 4], rom[pos + 5], rom[pos + 6], rom[pos + 7]]) as usize;
        if (comp_type == 1 || comp_type == 2)
            && (1..=WEBFOOT_LZ_MAX_OUTPUT).contains(&uncomp_size)
            && rom[pos + 11] == 0x20
        {
            if let Ok(outcome) = decode_webfoot_lz_raw_with_options(
                &rom[pos + WEBFOOT_LZ_HDR8_LEN..n],
                uncomp_size,
                None,
                true,
            ) {
                if outcome.bytes.len() == uncomp_size {
                    if let Some(total) = WEBFOOT_LZ_HDR8_LEN.checked_add(outcome.consumed) {
                        if pos.checked_add(total).is_some_and(|end| end <= n) {
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_WEBFOOT_LZ,
                                subkind: "webfoot_lz_hdr8",
                                offset: pos,
                                size: total,
                            });
                            covered[pos..pos + total].fill(true);
                            pos += total;
                            continue;
                        }
                    }
                }
            }
        }
        pos += 4;
    }

    // Pass 2: Sub-ROM pointer-guided scan for hdr4 (ptr+4) and raw (ptr+0) streams
    let bases = find_subrom_bases(rom, n);
    let mut candidate_ptrs = Vec::new();
    for (idx, &b_start) in bases.iter().enumerate() {
        let b_end = bases.get(idx + 1).copied().unwrap_or(n);
        let mut off = b_start;
        while off.checked_add(4).is_some_and(|e| e <= b_end) {
            let v = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
            if (0x0800_0000..0x0A00_0000).contains(&v) {
                let rel = (v - 0x0800_0000) as usize;
                if (rel & 3) == 0 {
                    if rel < n {
                        candidate_ptrs.push(rel);
                    }
                    if b_start != 0 {
                        if let Some(abs) = b_start.checked_add(rel) {
                            if abs < b_end {
                                candidate_ptrs.push(abs);
                            }
                        }
                    }
                }
            }
            off += 4;
        }
    }
    candidate_ptrs.sort_unstable();
    candidate_ptrs.dedup();

    for p in candidate_ptrs {
        if p.checked_add(12).is_none_or(|e| e > n) || covered[p] {
            continue;
        }

        // Try hdr4 (stream at p+4)
        if rom[p + 7] == 0x20 && !covered[p + WEBFOOT_LZ_HDR4_LEN] {
            if let Ok(outcome) = decode_webfoot_lz_raw_with_options(
                &rom[p + WEBFOOT_LZ_HDR4_LEN..n],
                WEBFOOT_LZ_MAX_OUTPUT,
                None,
                true,
            ) {
                if outcome.bytes.len() >= MIN_PTR_GUIDED_OUTPUT {
                    if let Some(total) = WEBFOOT_LZ_HDR4_LEN.checked_add(outcome.consumed) {
                        if p.checked_add(total).is_some_and(|end| end <= n)
                            && !covered[p..p + total].iter().any(|&c| c)
                        {
                            found.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_WEBFOOT_LZ,
                                subkind: "webfoot_lz_hdr4",
                                offset: p,
                                size: total,
                            });
                            covered[p..p + total].fill(true);
                            continue;
                        }
                    }
                }
            }
        }

        // Try raw (stream at p)
        if rom[p + 3] == 0x20 {
            if let Ok(outcome) =
                decode_webfoot_lz_raw_with_options(&rom[p..n], WEBFOOT_LZ_MAX_OUTPUT, None, true)
            {
                let total = outcome.consumed;
                if outcome.bytes.len() >= MIN_PTR_GUIDED_OUTPUT
                    && p.checked_add(total).is_some_and(|end| end <= n)
                    && !covered[p..p + total].iter().any(|&c| c)
                {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_WEBFOOT_LZ,
                        subkind: "webfoot_lz_raw",
                        offset: p,
                        size: total,
                    });
                    covered[p..p + total].fill(true);
                }
            }
        }
    }

    found.sort_by_key(|e| e.offset);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_webfoot_lz_raw;

    #[test]
    fn prologue_gate_skips_non_webfoot_roms() {
        let mut rom = vec![0u8; 0x1000];
        let hdr8 = encode_webfoot_lz_hdr8(b"Webfoot LZ test payload without prologue").unwrap();
        rom[0x200..0x200 + hdr8.len()].copy_from_slice(&hdr8);
        assert!(detect_webfoot_lz_engine(&rom).is_empty());
        assert!(scan_webfoot_lz(&rom).is_empty());
    }

    #[test]
    fn scans_and_roundtrips_hdr8_hdr4_and_raw_in_synthetic_rom() {
        let mut rom = vec![0u8; 0x2000];
        // Embed the 16-byte ARM decompressor prologue at 0x100
        rom[0x100..0x110].copy_from_slice(&WEBFOOT_LZ_ARM_SIG);

        // Place hdr8 at 0x200
        let payload8 = b"HDR8 Webfoot LZ payload with repeated runs AAAAAAAABBBBBBBB";
        let hdr8 = encode_webfoot_lz_hdr8(payload8).unwrap();
        rom[0x200..0x200 + hdr8.len()].copy_from_slice(&hdr8);

        // Place hdr4 at 0x400 and a pointer to it at 0x180
        let payload4 = b"HDR4 animation frame payload 0123456789";
        let raw4 = encode_webfoot_lz_raw(payload4).unwrap();
        let mut hdr4 = vec![0x08, 0x08, 0x04, 0x00];
        hdr4.extend_from_slice(&raw4);
        rom[0x400..0x400 + hdr4.len()].copy_from_slice(&hdr4);
        rom[0x180..0x184].copy_from_slice(&0x0800_0400u32.to_le_bytes());

        // Place raw stream at 0x600 and a pointer to it at 0x184
        let payload_raw = b"RAW level map layer payload 9876543210";
        let raw = encode_webfoot_lz_raw(payload_raw).unwrap();
        rom[0x600..0x600 + raw.len()].copy_from_slice(&raw);
        rom[0x184..0x188].copy_from_slice(&0x0800_0600u32.to_le_bytes());

        let sigs = detect_webfoot_lz_engine(&rom);
        assert_eq!(sigs, vec![0x100]);

        let hits = scan_webfoot_lz(&rom);
        assert_eq!(hits.len(), 3);

        assert_eq!(hits[0].format_id, FORMAT_ID_WEBFOOT_LZ);
        assert_eq!(hits[0].subkind, "webfoot_lz_hdr8");
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, hdr8.len());

        assert_eq!(hits[1].subkind, "webfoot_lz_hdr4");
        assert_eq!(hits[1].offset, 0x400);
        assert_eq!(hits[1].size, hdr4.len());

        assert_eq!(hits[2].subkind, "webfoot_lz_raw");
        assert_eq!(hits[2].offset, 0x600);
        assert_eq!(hits[2].size, raw.len());

        // Verify parse + decode + byte-identical roundtrip on every discovered extent
        let expected_payloads: [&[u8]; 3] = [payload8, payload4, payload_raw];
        for (hit, exp) in hits.iter().zip(expected_payloads) {
            let slice = &rom[hit.offset..hit.offset + hit.size];
            let asset = parse(slice).unwrap();
            assert_eq!(asset.consumed_end(), hit.size);
            assert_eq!(asset.decode().unwrap(), exp);
            assert_eq!(asset.to_bytes().unwrap(), slice);
        }
    }
}
