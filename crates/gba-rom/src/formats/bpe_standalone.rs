//! Standalone Philip Gage Byte-Pair Encoding (`compress.bpe`) ROM scanner.
//!
//! Complements `bpe_archives.rs` (`studio.marvelous-bpe-data`, `studio.namco-kw-bpe`,
//! `studio.namco-pf-bpe`) by recovering standalone 4-byte-aligned BPE streams stored
//! outside container archives in Namco (`IncludesHeader`, e.g. *Klonoa Heroes* `AK7J`)
//! and Marvelous (`PayloadOnly`, e.g. *Licca-chan no Oshare Nikki* `BRNJ`, *Kisekae
//! Angel* `AAJJ`) ROMs.
//!
//! Every candidate is verified via full BPE decompression (`decode_bpe_namco` /
//! `decode_bpe_marvelous`), requiring exact payload consumption and exact output length
//! matching the 8-byte `<u32 size, u32 uncomp_size>` header.

#![forbid(unsafe_code)]

use formatkit_core::u32_at;
use gba_compress::{
    decode_bpe_marvelous, decode_bpe_namco, BPE_HEADER_LEN, BPE_MAX_COMP, BPE_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_BPE};
use crate::HEADER_SIZE;

/// Minimum total stream size (including 8-byte header) accepted during ROM scanning.
const MIN_SCAN_TOTAL_SIZE: usize = 24;
/// Minimum declared uncompressed size accepted during ROM scanning.
const MIN_SCAN_UNCOMP_SIZE: usize = 32;
/// Minimum number of verified standalone BPE streams required in a ROM to suppress
/// any isolated coincidence.
const MIN_ROM_STREAMS: usize = 2;

/// Zero-allocation structural prefilter for a Philip Gage BPE payload (`slice` = bytes after
/// the 8-byte `<size, uncomp_size>` header). Walks all block headers (pair tables + `u16 BE`
/// block sizes) and returns `true` only if the blocks tile `slice` to the exact final byte.
#[inline]
fn has_plausible_bpe_payload(payload: &[u8]) -> bool {
    let mut pos = 0usize;
    let end = payload.len();
    if end < 4 {
        return false;
    }
    while pos < end {
        let mut c = 0usize;
        while c < 256 {
            if pos >= end {
                return false;
            }
            let mut count = payload[pos] as usize;
            pos += 1;
            if count > 127 {
                c += count - 127;
                count = 0;
            }
            if c >= 256 {
                break;
            }
            for _ in 0..=count {
                if pos >= end {
                    return false;
                }
                let left = payload[pos] as usize;
                pos += 1;
                if c != left {
                    if pos >= end {
                        return false;
                    }
                    pos += 1;
                }
                c += 1;
                if c >= 256 {
                    break;
                }
            }
        }
        if pos + 2 > end {
            return false;
        }
        let block_size = u16::from_be_bytes([payload[pos], payload[pos + 1]]) as usize;
        pos += 2;
        if block_size == 0 || pos + block_size > end {
            return false;
        }
        pos += block_size;
    }
    pos == end
}

/// Scan a GBA ROM image for standalone 4-byte-aligned Philip Gage BPE streams (`compress.bpe`).
///
/// Checks both Namco (`IncludesHeader`: `size` includes the 8-byte header) and Marvelous
/// (`PayloadOnly`: `size` excludes the 8-byte header) conventions, requiring strict full
/// decompression and exact byte consumption.
pub fn scan_bpe_standalone(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_SCAN_TOTAL_SIZE {
        return found;
    }

    let mut pos = (HEADER_SIZE + 3) & !3;
    while pos + BPE_HEADER_LEN + 4 <= rom.len() {
        let Ok(raw_size) = u32_at(rom, pos) else {
            break;
        };
        let Ok(uncomp_size) = u32_at(rom, pos + 4) else {
            break;
        };
        let raw_usize = raw_size as usize;
        let uncomp_usize = uncomp_size as usize;

        if (MIN_SCAN_UNCOMP_SIZE..=BPE_MAX_OUTPUT).contains(&uncomp_usize) {
            // 1. Namco convention: `raw_size` includes the 8-byte header.
            if (MIN_SCAN_TOTAL_SIZE..=BPE_MAX_COMP).contains(&raw_usize)
                && uncomp_usize > raw_usize - BPE_HEADER_LEN
                && pos.saturating_add(raw_usize) <= rom.len()
                && has_plausible_bpe_payload(&rom[pos + BPE_HEADER_LEN..pos + raw_usize])
            {
                if let Ok(outcome) =
                    decode_bpe_namco(&rom[pos..pos + raw_usize], BPE_MAX_OUTPUT)
                {
                    if outcome.consumed == raw_usize && outcome.bytes.len() == uncomp_usize {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_BPE,
                            subkind: "bpe_namco",
                            offset: pos,
                            size: raw_usize,
                        });
                        pos = (pos + raw_usize + 3) & !3;
                        continue;
                    }
                }
            }

            // 2. Marvelous convention: `raw_size` excludes the 8-byte header.
            let total_marv = raw_usize.saturating_add(BPE_HEADER_LEN);
            if (MIN_SCAN_TOTAL_SIZE..=BPE_MAX_COMP).contains(&total_marv)
                && uncomp_usize > raw_usize
                && pos.saturating_add(total_marv) <= rom.len()
                && has_plausible_bpe_payload(&rom[pos + BPE_HEADER_LEN..pos + total_marv])
            {
                if let Ok(outcome) =
                    decode_bpe_marvelous(&rom[pos..pos + total_marv], BPE_MAX_OUTPUT)
                {
                    if outcome.consumed == total_marv && outcome.bytes.len() == uncomp_usize {
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_BPE,
                            subkind: "bpe_marvelous",
                            offset: pos,
                            size: total_marv,
                        });
                        pos = (pos + total_marv + 3) & !3;
                        continue;
                    }
                }
            }
        }

        pos += 4;
    }

    if found.len() < MIN_ROM_STREAMS {
        found.clear();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::{encode_bpe, BpeSizeMode};

    #[test]
    fn scans_standalone_namco_and_marvelous_bpe_streams() {
        // Build a valid Philip Gage BPE block with 1 pair replacement (0x80 -> 'A', 'B').
        let make_bpe_stream = |mode: BpeSizeMode| -> Vec<u8> {
            // Skip 128 literals (c: 0 -> 128), then 1 entry at c = 128 -> ('A', 'B'),
            // then skip 126 literals (c: 129 -> 255), then 1 literal entry at c = 255.
            let mut payload = vec![255u8, b'A', b'B', 127 + 126, 255u8];
            let block = vec![0x80u8; 32]; // expands to 64 bytes of "ABAB..."
            payload.extend_from_slice(&(block.len() as u16).to_be_bytes());
            payload.extend_from_slice(&block);

            let raw_size = match mode {
                BpeSizeMode::IncludesHeader => (payload.len() + BPE_HEADER_LEN) as u32,
                BpeSizeMode::PayloadOnly => payload.len() as u32,
            };
            let mut stream = Vec::new();
            stream.extend_from_slice(&raw_size.to_le_bytes());
            stream.extend_from_slice(&64u32.to_le_bytes());
            stream.extend_from_slice(&payload);
            stream
        };

        let s1 = make_bpe_stream(BpeSizeMode::IncludesHeader);
        let s2 = make_bpe_stream(BpeSizeMode::PayloadOnly);
        let mut rom = vec![0u8; 0x400];
        rom[0x100..0x100 + s1.len()].copy_from_slice(&s1);
        rom[0x200..0x200 + s2.len()].copy_from_slice(&s2);

        let hits = scan_bpe_standalone(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x100);
        assert_eq!(hits[0].size, s1.len());
        assert_eq!(hits[0].subkind, "bpe_namco");
        assert_eq!(hits[1].offset, 0x200);
        assert_eq!(hits[1].size, s2.len());
        assert_eq!(hits[1].subkind, "bpe_marvelous");

        // Ensure stored-only encode_bpe (uncomp < total) is ignored when isolated.
        let stored = encode_bpe(&[0x42; 64], BpeSizeMode::IncludesHeader).expect("encode");
        let mut rom2 = vec![0u8; 0x300];
        rom2[0x100..0x100 + stored.len()].copy_from_slice(&stored);
        assert!(scan_bpe_standalone(&rom2).is_empty());
    }
}
