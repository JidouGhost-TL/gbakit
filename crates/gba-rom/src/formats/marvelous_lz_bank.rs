//! Marvelous Entertainment multi-chunk GBA BIOS LZ77 graphics bank parser,
//! decoder, byte-identical writer, and ROM scanner (`studio.marvelous-lz-bank`).
//!
//! Verified on *Galaxy Angel - Moridakusan Tenshi no Full-Course* (`AGZJ`, 560 containers,
//! `8.923 MiB` total, `+2.766 MiB` net-new) and *Sister Princess - RePure* (`A4PJ`,
//! 281 containers, `4.766 MiB` total, `+1.626 MiB` net-new).
//!
//! ## Binary Layout (little-endian)
//! - `+0x00`: `u32 count` (`1..=64` chunks)
//! - `+0x04`: `u32 chunk_size` (power-of-two uncompressed chunk size in
//!   `{0x400, 0x800, 0x1000, 0x2000, 0x4000, 0x8000}`)
//! - `+0x08`: `u32 offsets[count]` (relative to container start; `offsets[0] == 8 + 4 * count`;
//!   strictly increasing)
//! - At each `offsets[i]`: a valid GBA BIOS LZ77 (`0x10`) compressed stream.
//!   All chunks `0..count-1` decompress to exactly `chunk_size` bytes; the final chunk
//!   decompresses to `1..=chunk_size` bytes.

#![forbid(unsafe_code)]

use formatkit_core::{u32_at, Error, Result};
use gba_compress::decode_lz77;

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_MARVELOUS_LZ_BANK};
use crate::HEADER_SIZE;

/// Minimum chunk count in a Marvelous LZ bank.
pub const MIN_CHUNKS: usize = 1;

/// Maximum chunk count in a Marvelous LZ bank.
pub const MAX_CHUNKS: usize = 64;

/// Maximum single-chunk uncompressed size (`32 KiB`).
pub const MAX_CHUNK_SIZE: usize = 0x8000;

/// Minimum verified containers per ROM to accept `count == 1` entries.
const MIN_ROM_CONSENSUS: usize = 2;

#[inline]
const fn is_valid_chunk_size(csz: u32) -> bool {
    matches!(csz, 0x400 | 0x800 | 0x1000 | 0x2000 | 0x4000 | 0x8000)
}

/// Parsed Marvelous Entertainment multi-chunk BIOS LZ77 bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarvelousLzBank {
    /// Nominal uncompressed byte size per chunk (`0x400..=0x8000`).
    pub chunk_size: u32,
    /// Relative byte offsets of each BIOS LZ77 chunk (`offsets[0] == 8 + 4 * count`).
    pub chunk_offsets: Vec<u32>,
    /// Compressed byte length of each BIOS LZ77 chunk.
    pub chunk_comp_lens: Vec<usize>,
    /// Uncompressed byte length of each BIOS LZ77 chunk.
    pub chunk_uncomp_lens: Vec<usize>,
    /// Exact raw container bytes (`len == consumed_end`).
    pub raw: Vec<u8>,
    /// Exact consumed byte length in the source buffer.
    pub consumed_end: usize,
}

impl MarvelousLzBank {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Number of BIOS LZ77 chunks in this bank.
    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.chunk_offsets.len()
    }

    /// Decompress and concatenate all chunks into a single uncompressed payload.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let total: usize = self.chunk_uncomp_lens.iter().sum();
        let mut out = Vec::with_capacity(total);
        for (&rel, &clen) in self.chunk_offsets.iter().zip(&self.chunk_comp_lens) {
            let start = rel as usize;
            let end = start + clen;
            let dec = decode_lz77(&self.raw[start..end], self.chunk_size as usize)?;
            out.extend_from_slice(&dec.bytes);
        }
        Ok(out)
    }

    /// Return the exact original container bytes.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.raw.clone()
    }
}

/// Parse and verify a `studio.marvelous-lz-bank` container at `data[0..]`.
pub fn parse(data: &[u8]) -> Result<MarvelousLzBank> {
    if data.len() < 16 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 16,
            available: data.len(),
        });
    }
    let count = u32_at(data, 0)? as usize;
    let chunk_size = u32_at(data, 4)?;
    if !(MIN_CHUNKS..=MAX_CHUNKS).contains(&count) {
        return Err(Error::InvalidField {
            what: "marvelous_lz_bank.count",
            value: count as u64,
        });
    }
    if !is_valid_chunk_size(chunk_size) {
        return Err(Error::InvalidField {
            what: "marvelous_lz_bank.chunk_size",
            value: u64::from(chunk_size),
        });
    }
    let hdr_len = 8 + 4 * count;
    if data.len() < hdr_len + 4 {
        return Err(Error::Truncated {
            offset: 8,
            needed: 4 * count + 4,
            available: data.len().saturating_sub(8),
        });
    }

    let mut chunk_offsets = Vec::with_capacity(count);
    for i in 0..count {
        let rel = u32_at(data, 8 + i * 4)?;
        if i == 0 {
            if rel as usize != hdr_len {
                return Err(Error::InvalidField {
                    what: "marvelous_lz_bank.offset0",
                    value: u64::from(rel),
                });
            }
        } else if rel <= chunk_offsets[i - 1] {
            return Err(Error::InvalidField {
                what: "marvelous_lz_bank.non_monotonic_offset",
                value: u64::from(rel),
            });
        }
        if (rel as usize) + 4 > data.len() {
            return Err(Error::Truncated {
                offset: rel as usize,
                needed: 4,
                available: data.len().saturating_sub(rel as usize),
            });
        }
        chunk_offsets.push(rel);
    }

    let csz = chunk_size as usize;
    let mut chunk_comp_lens = Vec::with_capacity(count);
    let mut chunk_uncomp_lens = Vec::with_capacity(count);
    let mut last_raw_end = hdr_len;

    for i in 0..count {
        let start = chunk_offsets[i] as usize;
        if data[start] != 0x10 {
            return Err(Error::InvalidField {
                what: "marvelous_lz_bank.chunk_lz77_tag",
                value: u64::from(data[start]),
            });
        }
        let max_slice_end = if i + 1 < count {
            chunk_offsets[i + 1] as usize
        } else {
            data.len()
        };
        let dec = decode_lz77(&data[start..max_slice_end], csz)?;
        if i + 1 < count {
            if dec.bytes.len() != csz {
                return Err(Error::InvalidField {
                    what: "marvelous_lz_bank.chunk_decoded_len",
                    value: dec.bytes.len() as u64,
                });
            }
        } else if dec.bytes.is_empty() || dec.bytes.len() > csz {
            return Err(Error::InvalidField {
                what: "marvelous_lz_bank.last_chunk_decoded_len",
                value: dec.bytes.len() as u64,
            });
        }
        let end = start + dec.consumed;
        if end > max_slice_end {
            return Err(Error::InvalidField {
                what: "marvelous_lz_bank.chunk_overlap",
                value: end as u64,
            });
        }
        chunk_comp_lens.push(dec.consumed);
        chunk_uncomp_lens.push(dec.bytes.len());
        last_raw_end = end;
    }

    // Consume trailing 4-byte alignment padding if all pad bytes are 0x00 or 0xFF.
    let aligned_end = align_up_4(last_raw_end);
    let consumed_end = if aligned_end <= data.len()
        && data[last_raw_end..aligned_end]
            .iter()
            .all(|&b| b == 0x00 || b == 0xFF)
    {
        aligned_end
    } else {
        last_raw_end
    };

    Ok(MarvelousLzBank {
        chunk_size,
        chunk_offsets,
        chunk_comp_lens,
        chunk_uncomp_lens,
        raw: data[..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified Marvelous multi-chunk BIOS LZ77 banks.
pub fn scan_marvelous_lz_banks(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < HEADER_SIZE + 32 {
        return Vec::new();
    }

    let mut hits: Vec<(DetectedFormatExtent, usize)> = Vec::new();
    let mut off = HEADER_SIZE;
    while off + 16 <= n {
        let chunk_size = u32_at(rom, off + 4).unwrap_or(0);
        if is_valid_chunk_size(chunk_size) {
            let count = u32_at(rom, off).unwrap_or(0) as usize;
            if (MIN_CHUNKS..=MAX_CHUNKS).contains(&count) {
                let hdr_len = 8 + 4 * count;
                if off + hdr_len + 4 <= n {
                    let o0 = u32_at(rom, off + 8).unwrap_or(0) as usize;
                    if o0 == hdr_len && rom[off + o0] == 0x10 {
                        if let Ok(bank) = parse(&rom[off..]) {
                            let sz = bank.consumed_end();
                            hits.push((
                                DetectedFormatExtent {
                                    offset: off,
                                    size: sz,
                                    format_id: FORMAT_ID_MARVELOUS_LZ_BANK,
                                    subkind: "marvelous_lz77_bank",
                                },
                                count,
                            ));
                            off = align_up_4(off + sz);
                            continue;
                        }
                    }
                }
            }
        }
        off += 4;
    }

    if hits.len() < MIN_ROM_CONSENSUS {
        // Keep only multi-chunk verified banks when fewer than 2 containers appear in a ROM.
        hits.retain(|&(_, count)| count >= 2);
    }
    hits.into_iter().map(|(e, _)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_lz77;

    #[test]
    fn roundtrip_and_scan_synthetic_marvelous_lz_bank() {
        let p0: Vec<u8> = (0..0x1000).map(|i| ((i / 16) & 0xFF) as u8).collect();
        let p1: Vec<u8> = (0..0x0800).map(|i| (((i / 8) ^ 0x55) & 0xFF) as u8).collect();
        let c0 = encode_lz77(&p0).unwrap();
        let c1 = encode_lz77(&p1).unwrap();

        let hdr_len = 8 + 2 * 4; // 16
        let off0 = hdr_len;
        let off1 = align_up_4(off0 + c0.len());
        let total = align_up_4(off1 + c1.len());

        let mut buf = vec![0u8; total];
        buf[0..4].copy_from_slice(&2u32.to_le_bytes());
        buf[4..8].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[8..12].copy_from_slice(&(off0 as u32).to_le_bytes());
        buf[12..16].copy_from_slice(&(off1 as u32).to_le_bytes());
        buf[off0..off0 + c0.len()].copy_from_slice(&c0);
        buf[off1..off1 + c1.len()].copy_from_slice(&c1);

        let bank = parse(&buf).unwrap();
        assert_eq!(bank.chunk_count(), 2);
        assert_eq!(bank.consumed_end(), total);
        assert_eq!(bank.to_bytes(), buf);
        let dec = bank.decode().unwrap();
        assert_eq!(dec.len(), p0.len() + p1.len());
        assert_eq!(&dec[..p0.len()], p0.as_slice());
        assert_eq!(&dec[p0.len()..], p1.as_slice());

        let mut rom = vec![0u8; 0x4000];
        rom[0x1000..0x1000 + buf.len()].copy_from_slice(&buf);
        let hits = scan_marvelous_lz_banks(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x1000);
        assert_eq!(hits[0].size, total);
    }
}
