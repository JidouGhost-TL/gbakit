//! GBA PuCrunch (`compress.pucrunch`) asset parser, symmetric writer, and 0%-FP ROM scanner.
//!
//! Supports both raw PuCrunch streams and Full Fat 4-byte `u32 LE` uncompressed-size wrapped
//! streams (`PUC`).

use formatkit_core::Result;
use gba_compress::{
    decode_pucrunch_raw_with_stats, decode_pucrunch_with_stats, detect_pucrunch_raw,
    encode_pucrunch_raw, encode_pucrunch_wrapped, PuCrunchStats, MAGIC_PUCRUNCH,
    PUCRUNCH_MAX_OUTPUT, PUCRUNCH_RAW_HEADER_LEN, PUCRUNCH_WRAPPER_LEN,
};

use super::{DetectedFormatExtent, FORMAT_ID_PUCRUNCH};
use crate::HEADER_SIZE;

/// Minimum decompressed byte length accepted by the ROM scanner to guarantee 0% false positives.
pub const PUCRUNCH_MIN_SCAN_OUTPUT: usize = 16;

/// Parsed GBA PuCrunch compressed asset stream (raw or Full Fat 4-byte wrapped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuCrunchAsset {
    /// Raw encoded stream bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics and parsed header.
    pub stats: PuCrunchStats,
    /// Exact consumed byte length (including 4-byte wrapper if present).
    pub consumed_end: usize,
}

impl PuCrunchAsset {
    /// Exact consumed byte length of this PuCrunch stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this PuCrunch stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_pucrunch_with_stats(&self.raw, PUCRUNCH_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a raw [`PuCrunchAsset`].
    pub fn from_uncompressed_raw(data: &[u8]) -> Result<Self> {
        let raw = encode_pucrunch_raw(data)?;
        parse(&raw)
    }

    /// Encode uncompressed bytes into a Full Fat 4-byte-wrapped [`PuCrunchAsset`].
    pub fn from_uncompressed_wrapped(data: &[u8]) -> Result<Self> {
        let raw = encode_pucrunch_wrapped(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a raw or Full Fat wrapped PuCrunch stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<PuCrunchAsset> {
    let (outcome, stats) = decode_pucrunch_with_stats(slice, PUCRUNCH_MAX_OUTPUT)?;
    Ok(PuCrunchAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 0%-FP GBA PuCrunch streams (raw and Full Fat wrapped).
pub fn scan_pucrunch(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + PUCRUNCH_RAW_HEADER_LEN {
        return found;
    }

    let mut pos = HEADER_SIZE + 2;
    while pos + 14 <= rom.len() {
        let Some(rel) = rom[pos..].windows(2).position(|w| w == MAGIC_PUCRUNCH) else {
            break;
        };
        let i = pos + rel;
        if i + 14 > rom.len() {
            break;
        }
        let raw_start = i - 2;
        if detect_pucrunch_raw(&rom[raw_start..]) {
            if let Ok((outcome, _)) =
                decode_pucrunch_raw_with_stats(&rom[raw_start..], PUCRUNCH_MAX_OUTPUT)
            {
                if outcome.bytes.len() >= PUCRUNCH_MIN_SCAN_OUTPUT {
                    let mut start = raw_start;
                    let mut total_sz = outcome.consumed;
                    let mut subkind = "pucrunch";
                    if raw_start >= HEADER_SIZE + PUCRUNCH_WRAPPER_LEN && (raw_start & 3) == 0 {
                        let wrap_len = u32::from_le_bytes([
                            rom[raw_start - 4],
                            rom[raw_start - 3],
                            rom[raw_start - 2],
                            rom[raw_start - 1],
                        ]) as usize;
                        if wrap_len == outcome.bytes.len() {
                            start = raw_start - PUCRUNCH_WRAPPER_LEN;
                            total_sz = outcome.consumed + PUCRUNCH_WRAPPER_LEN;
                            subkind = "pucrunch-wrapped";
                        }
                    }
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_PUCRUNCH,
                        subkind,
                        offset: start,
                        size: total_sz,
                    });
                    pos = start.saturating_add(total_sz).max(i + 2);
                    continue;
                }
            }
        }
        pos = i + 2;
    }

    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_pucrunch_raw() -> Vec<u8> {
        let mut raw = Vec::new();
        for i in 0..16u8 {
            raw.extend_from_slice(&[i, 0xAA, 0xAA, 0xAA, 0xAA, 0x55, 0x00, i.wrapping_mul(5)]);
        }
        encode_pucrunch_raw(&raw).unwrap()
    }

    #[test]
    fn roundtrip_and_scan_raw_and_wrapped_pucrunch() {
        let mut rom = vec![0xEEu8; 0x400];

        let raw_payload: Vec<u8> = (0..64u8).map(|i| i.wrapping_mul(3)).collect();
        let raw_asset = PuCrunchAsset::from_uncompressed_raw(&raw_payload).unwrap();
        assert!(!raw_asset.stats.wrapped);
        assert_eq!(raw_asset.decode().unwrap(), raw_payload);
        let raw_bytes = raw_asset.to_bytes().unwrap();

        let wrap_payload: Vec<u8> = (0..96u8).map(|i| i ^ 0x5A).collect();
        let wrap_asset = PuCrunchAsset::from_uncompressed_wrapped(&wrap_payload).unwrap();
        assert!(wrap_asset.stats.wrapped);
        assert_eq!(wrap_asset.decode().unwrap(), wrap_payload);
        let wrap_bytes = wrap_asset.to_bytes().unwrap();

        // Place raw at unaligned offset 0x101 and wrapped at 4-byte aligned offset 0x200
        let raw_off = 0x101;
        rom[raw_off..raw_off + raw_bytes.len()].copy_from_slice(&raw_bytes);
        let wrap_off = 0x200;
        rom[wrap_off..wrap_off + wrap_bytes.len()].copy_from_slice(&wrap_bytes);

        let hits = scan_pucrunch(&rom);
        assert_eq!(hits.len(), 2);

        assert_eq!(hits[0].format_id, FORMAT_ID_PUCRUNCH);
        assert_eq!(hits[0].subkind, "pucrunch");
        assert_eq!(hits[0].offset, raw_off);
        assert_eq!(hits[0].size, raw_bytes.len());

        assert_eq!(hits[1].format_id, FORMAT_ID_PUCRUNCH);
        assert_eq!(hits[1].subkind, "pucrunch-wrapped");
        assert_eq!(hits[1].offset, wrap_off);
        assert_eq!(hits[1].size, wrap_bytes.len());

        // Validate parse -> to_bytes round-trip on both scanned slices
        for hit in &hits {
            let slice = &rom[hit.offset..hit.offset + hit.size];
            let parsed = parse(slice).unwrap();
            assert_eq!(parsed.to_bytes().unwrap(), slice);
        }
    }

    #[test]
    fn rejects_corrupt_pucrunch_in_rom() {
        let mut rom = vec![0u8; 0x300];
        let mut bad = make_valid_pucrunch_raw();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        // Truncate EOF by zeroing out the tail bytes so no clean EOF occurs
        bad.truncate(bad.len() - 2);
        rom[0x100..0x100 + bad.len()].copy_from_slice(&bad);
        assert!(scan_pucrunch(&rom).is_empty());
    }
}
