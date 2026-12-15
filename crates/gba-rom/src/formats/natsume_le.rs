//! Natsume `"Le"` (`0x4C 0x65`) 2-bit-flag LZ77 asset parser, symmetric writer, and ROM scanner
//! (`compress.natsume-le`).
//!
//! Each stream starts on a 4-byte boundary with a 6-byte header (`b"Le"`, `u24 LE decomp_size`,
//! `flags == 0`) followed by LSB-first 2-bit-flag LZ77 tokens. To guarantee 0% false positives
//! across unrelated ROMs, the ROM scanner requires strict clean termination (exact `decomp_size`,
//! zero overshoot, zero unused trailing flag bits, `>= 1` back-reference, `consumed < decomp_size`,
//! `decomp_size >= 32`) and at least 2 verified streams in the ROM.

use formatkit_core::{Error, Result};
use gba_compress::{
    decode_natsume_le_with_stats, encode_natsume_le, NatsumeLeStats, MAGIC_NATSUME_LE,
    NATSUME_LE_HEADER_LEN, NATSUME_LE_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_NATSUME_LE};

const MIN_DECODED_BYTES: usize = 32;
const MIN_ROM_HITS: usize = 2;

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

/// Scan a GBA ROM image for verified Natsume `"Le"` compressed streams (both 4-byte-aligned
/// and byte-packed streams inside sprite/tile banks).
pub fn scan_natsume_le(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + NATSUME_LE_HEADER_LEN {
        return found;
    }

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
