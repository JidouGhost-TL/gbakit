//! Mobius Entertainment 12-bit LSB-first Self-Terminating LZSS (`compress.mobius-lz12`)
//! parser, symmetric writer, and 0%-FP ROM scanner.
//!
//! Clean-room verified from *A Sound of Thunder* (`A3QE`, Thumb decompressor `FUN_0802963a`).

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Result};
use gba_compress::{
    decode_mobius_lz12_with_stats, encode_mobius_lz12, MobiusLz12Stats, MOBIUS_LZ12_MAX_OUTPUT,
    MOBIUS_LZ12_THUMB_SIG,
};

use super::{DetectedFormatExtent, FORMAT_ID_MOBIUS_LZ12};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

/// Minimum compressed length (`256` bytes) accepted by the ROM scanner.
pub const MOBIUS_LZ12_MIN_SCAN_COMP: usize = 256;

/// Minimum decompressed length (`512` bytes) accepted by the ROM scanner.
pub const MOBIUS_LZ12_MIN_SCAN_OUTPUT: usize = 512;

/// Parsed Mobius-LZ12 compressed asset stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusLz12Asset {
    /// Raw compressed bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Decode-time statistics.
    pub stats: MobiusLz12Stats,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl MobiusLz12Asset {
    /// Exact consumed byte length of this compressed stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_mobius_lz12_with_stats(&self.raw, MOBIUS_LZ12_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode uncompressed bytes into a [`MobiusLz12Asset`].
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let raw = encode_mobius_lz12(data)?;
        parse(&raw)
    }

    /// Serialize this asset back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly verify a Mobius-LZ12 stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<MobiusLz12Asset> {
    let (outcome, stats) = decode_mobius_lz12_with_stats(slice, MOBIUS_LZ12_MAX_OUTPUT)?;
    Ok(MobiusLz12Asset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM for verified 0%-FP Mobius-LZ12 compressed streams.
///
/// Gated by the exact 20-byte Thumb inner-loop signature [`MOBIUS_LZ12_THUMB_SIG`]
/// so non-matching ROMs return immediately with `0` false positives.
pub fn scan_mobius_lz12(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MOBIUS_LZ12_MIN_SCAN_COMP {
        return found;
    }
    if !rom
        .windows(MOBIUS_LZ12_THUMB_SIG.len())
        .any(|w| w == MOBIUS_LZ12_THUMB_SIG)
    {
        return found;
    }

    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let max_bus = rom_end_bus - 16;
    let min_bus = ROM_BUS_BASE + HEADER_SIZE as u32;
    let mut targets = Vec::new();
    let mut off = HEADER_SIZE;
    while off + 4 <= rom.len() {
        if let Ok(v) = u32_at(rom, off) {
            if v >= min_bus && v <= max_bus && (v & 3) == 0 {
                targets.push((v - ROM_BUS_BASE) as usize);
            }
        }
        off += 4;
    }
    targets.sort_unstable();
    targets.dedup();

    let mut used = vec![false; rom.len()];
    let mut queue = Vec::new();

    for t in targets {
        if used[t] || (rom[t] & 1) != 0 {
            continue;
        }
        if let Ok((outcome, stats)) = decode_mobius_lz12_with_stats(&rom[t..], 512 * 1024) {
            if outcome.bytes.len() >= MOBIUS_LZ12_MIN_SCAN_OUTPUT
                && outcome.consumed >= MOBIUS_LZ12_MIN_SCAN_COMP
                && outcome.consumed * 10 <= outcome.bytes.len() * 9
                && stats.matches >= 16
            {
                let end = t + outcome.consumed;
                if end <= rom.len() && !used[t..end].iter().any(|&u| u) {
                    used[t..end].fill(true);
                    found.push(DetectedFormatExtent {
                        offset: t,
                        size: outcome.consumed,
                        format_id: FORMAT_ID_MOBIUS_LZ12,
                        subkind: "mobius_lz12",
                    });
                    queue.push((t, outcome.consumed));
                }
            }
        }
    }

    // Chain contiguous/zero-padded streams immediately following verified streams.
    while let Some((t, cs)) = queue.pop() {
        let base = t + cs;
        for pad in 0..=3usize {
            let nxt = base + pad;
            if nxt + 16 > rom.len() || used[nxt] {
                continue;
            }
            if rom[base..nxt].iter().any(|&b| b != 0) {
                break;
            }
            if (rom[nxt] & 1) != 0 {
                continue;
            }
            if let Ok((outcome, stats)) = decode_mobius_lz12_with_stats(&rom[nxt..], 512 * 1024) {
                if outcome.bytes.len() >= MOBIUS_LZ12_MIN_SCAN_OUTPUT
                    && outcome.consumed >= MOBIUS_LZ12_MIN_SCAN_COMP
                    && outcome.consumed * 10 <= outcome.bytes.len() * 9
                    && stats.matches >= 16
                {
                    let end = nxt + outcome.consumed;
                    if end <= rom.len() && !used[nxt..end].iter().any(|&u| u) {
                        used[nxt..end].fill(true);
                        found.push(DetectedFormatExtent {
                            offset: nxt,
                            size: outcome.consumed,
                            format_id: FORMAT_ID_MOBIUS_LZ12,
                            subkind: "mobius_lz12",
                        });
                        queue.push((nxt, outcome.consumed));
                        break;
                    }
                }
            }
        }
    }

    found.sort_unstable_by_key(|e| e.offset);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_gated_scan() {
        let mut payload = Vec::new();
        for i in 0..1024usize {
            payload.push(((i / 4) & 0xFF) as u8);
        }
        let asset = MobiusLz12Asset::from_uncompressed(&payload).expect("encode");
        assert_eq!(asset.decode().expect("decode"), payload);
        assert_eq!(asset.to_bytes().expect("to_bytes"), asset.raw);

        let mut rom = vec![0u8; 0x1000];
        let ptr = (ROM_BUS_BASE + 0x400).to_le_bytes();
        rom[0x200..0x204].copy_from_slice(&ptr);
        rom[0x400..0x400 + asset.raw.len()].copy_from_slice(&asset.raw);

        // Without Thumb sig: 0 detections.
        assert!(scan_mobius_lz12(&rom).is_empty());

        // With Thumb sig: exact detection.
        rom[0x100..0x100 + MOBIUS_LZ12_THUMB_SIG.len()].copy_from_slice(&MOBIUS_LZ12_THUMB_SIG);
        let hits = scan_mobius_lz12(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, asset.raw.len());
    }
}
