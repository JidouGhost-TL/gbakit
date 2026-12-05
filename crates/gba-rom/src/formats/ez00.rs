//! `"EZ00"` LZ77 + 3-tree canonical Huffman asset parser, symmetric writer, and ROM scanner
//! (`compress.ez00`).
//!
//! Each stream starts on a 4-byte boundary with a 16-byte header (`b"EZ00"`,
//! `u32 uncompressed_size`, `u32 bitstream_size`, `u32 num_blocks` in `1..=255`),
//! followed by the LSB-first 16-bit halfword control bitstream (Stream 1) and
//! sequential raw literal bytes (Stream 2).

use formatkit_core::Result;
use gba_compress::{
    decode_ez00_with_stats, encode_ez00, Ez00Stats, EZ00_HEADER_LEN, EZ00_MAX_BLOCKS,
    EZ00_MAX_OUTPUT, MAGIC_EZ00,
};

use super::{DetectedFormatExtent, FORMAT_ID_EZ00};

/// Parsed `"EZ00"` compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ez00Asset {
    /// Raw encoded `"EZ00"` stream bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics and header metadata.
    pub stats: Ez00Stats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl Ez00Asset {
    /// Exact consumed byte length of this `"EZ00"` stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this `"EZ00"` stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_ez00_with_stats(&self.raw, EZ00_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a new [`Ez00Asset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_ez00(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate an `"EZ00"` stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<Ez00Asset> {
    let (outcome, stats) = decode_ez00_with_stats(slice, EZ00_MAX_OUTPUT)?;
    Ok(Ez00Asset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 4-byte-aligned `"EZ00"` compressed streams.
pub fn scan_ez00(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + EZ00_HEADER_LEN {
        return found;
    }

    let mut off = 0x100usize;
    while off + EZ00_HEADER_LEN <= rom.len() {
        if rom[off..off + 4] == MAGIC_EZ00 {
            let num_blocks =
                u32::from_le_bytes([rom[off + 12], rom[off + 13], rom[off + 14], rom[off + 15]]);
            if (1..=EZ00_MAX_BLOCKS).contains(&num_blocks) {
                if let Ok((_, stats)) = decode_ez00_with_stats(&rom[off..], EZ00_MAX_OUTPUT) {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_EZ00,
                        subkind: "ez00",
                        offset: off,
                        size: stats.consumed,
                    });
                    let next = (off + stats.consumed + 3) & !3;
                    off = next.max(off + 4);
                    continue;
                }
            }
        }
        off += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_ez00() {
        let mut rom = vec![0u8; 0x200];
        let mut expected = Vec::new();
        for idx in 0..3u8 {
            let mut raw = Vec::new();
            for j in 0..32u8 {
                raw.extend_from_slice(&[idx, j, 0xCC, 0xCC, 0xCC, 0x55, 0x10, 0x20]);
            }
            let asset = Ez00Asset::from_uncompressed(&raw).unwrap();
            assert_eq!(asset.decode().unwrap(), raw);
            let bytes = asset.to_bytes().unwrap();
            let off = rom.len();
            expected.push((off, bytes.len()));
            rom.extend_from_slice(&bytes);
            while (rom.len() & 3) != 0 {
                rom.push(0);
            }
        }

        let hits = scan_ez00(&rom);
        assert_eq!(hits.len(), expected.len());
        for (hit, &(off, len)) in hits.iter().zip(&expected) {
            assert_eq!(hit.format_id, FORMAT_ID_EZ00);
            assert_eq!(hit.offset, off);
            assert_eq!(hit.size, len);
        }
    }

    #[test]
    fn rejects_corrupt_ez00_header() {
        let mut rom = vec![0u8; 0x200];
        rom[0x100..0x104].copy_from_slice(b"EZ00");
        rom[0x104..0x108].copy_from_slice(&64u32.to_le_bytes());
        rom[0x108..0x10C].copy_from_slice(&16u32.to_le_bytes());
        rom[0x10C..0x110].copy_from_slice(&1u32.to_le_bytes());
        assert!(scan_ez00(&rom).is_empty());
    }
}
