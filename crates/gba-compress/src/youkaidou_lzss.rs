//! Starfish / Youkaidou BE-u32 MSB-Bitstream Okumura LZSS Codec (`compress.youkaidou-lzss`).
//!
//! Verified via clean-room disassembly of *Youkaidou* (`AFUJ`, `FUN_08006138`), where a 970-entry
//! ROM pointer table at `0x76D88C` indexes `970` contiguous compressed streams (`~2.08 MiB`
//! compressed -> `~5.06 MiB` uncompressed).
//!
//! ## Stream Format
//! - Header: 4-byte **big-endian** `u32` uncompressed byte length.
//! - Ring buffer: `4096` bytes (`0x1000`), zero-initialized, initial write cursor `r = 0xFEE`.
//! - Bitstream: **MSB-first** (`bit 7` down to `bit 0` of each byte):
//!   - `0`: read 8 bits (MSB-first) -> emit 1 literal byte, write to `ring[r]`, `r = (r + 1) & 0xFFF`.
//!   - `1`: read 12 bits (MSB-first) ring position `pos`, read 4 bits (MSB-first) `len_raw`;
//!     copy `len = len_raw + 3` (`3..=18`) bytes from `ring[(pos + j) & 0xFFF]`, writing each
//!     copied byte to both output and `ring[r]`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, MsbBitCursor, MsbBitWriter, Result};

/// Maximum uncompressed output accepted by [`decode_youkaidou_lzss`] (`512 KiB`).
pub const YOUKAIDOU_LZSS_MAX_OUTPUT: usize = 512 * 1024;

const RING_SIZE: usize = 4096;
const RING_MASK: usize = RING_SIZE - 1;
const RING_INIT_POS: usize = 0xFEE;

/// Decode a Starfish / Youkaidou BE-u32 MSB-bitstream LZSS stream from `input`.
pub fn decode_youkaidou_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < 5 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 5,
            available: input.len(),
        });
    }
    let uncomp_len = u32::from_be_bytes([input[0], input[1], input[2], input[3]]) as usize;
    let limit = max_output.min(YOUKAIDOU_LZSS_MAX_OUTPUT);
    if uncomp_len == 0 || uncomp_len > limit {
        return Err(Error::InvalidField {
            what: "youkaidou_lzss_uncomp_len",
            value: uncomp_len as u64,
        });
    }

    let mut br = MsbBitCursor::new(&input[4..]);

    let mut ring = [0u8; RING_SIZE];
    let mut r = RING_INIT_POS;
    let mut out = Vec::with_capacity(uncomp_len);

    while out.len() < uncomp_len {
        let flag = br.read_checked(1)?;
        if flag == 0 {
            let b = br.read_checked(8)? as u8;
            out.push(b);
            ring[r] = b;
            r = (r + 1) & RING_MASK;
        } else {
            let mpos = br.read_checked(12)? as usize;
            let mlen = br.read_checked(4)? as usize + 3;
            for j in 0..mlen {
                let b = ring[(mpos + j) & RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & RING_MASK;
            }
        }
    }

    if out.len() != uncomp_len {
        out.truncate(uncomp_len);
    }

    Ok(DecodeOutcome {
        bytes: out,
        consumed: 4 + br.byte_extent(),
    })
}

/// Encode `raw` into a Starfish / Youkaidou BE-u32 MSB-bitstream LZSS stream.
pub fn encode_youkaidou_lzss(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() > YOUKAIDOU_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "youkaidou_lzss_encode_len",
            value: raw.len() as u64,
        });
    }

    let mut bw = MsbBitWriter::with_capacity(raw.len() + 16);
    bw.write_bits(raw.len() as u32, 32)?;

    let mut ring = [0u8; RING_SIZE];
    let mut r = RING_INIT_POS;
    let mut i = 0usize;

    while i < raw.len() {
        let max_len = (raw.len() - i).min(18);
        let mut best_len = 0usize;
        let mut best_pos = 0usize;

        if max_len >= 3 {
            // Search ring buffer (up to 512 recent positions + zero-init region for fast encoding).
            for back in 1..=512usize.min(RING_SIZE - 1) {
                let p = r.wrapping_sub(back) & RING_MASK;
                let mut l = 0usize;
                while l < max_len && ring[(p + l) & RING_MASK] == raw[i + l] {
                    // Avoid self-overwrite mismatch if p + l hits r + l? Ring copies sequentially.
                    if ((p + l) & RING_MASK) == ((r + l) & RING_MASK) {
                        break;
                    }
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_pos = p;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }

        if best_len >= 3 {
            bw.write_bit(true);
            bw.write_bits(best_pos as u32, 12)?;
            bw.write_bits((best_len - 3) as u32, 4)?;
            for j in 0..best_len {
                let b = ring[(best_pos + j) & RING_MASK];
                ring[r] = b;
                r = (r + 1) & RING_MASK;
            }
            i += best_len;
        } else {
            let b = raw[i];
            bw.write_bit(false);
            bw.write_bits(u32::from(b), 8)?;
            ring[r] = b;
            r = (r + 1) & RING_MASK;
            i += 1;
        }
    }

    Ok(bw.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_youkaidou_lzss() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&[0u8; 64]);
        for i in 0..512usize {
            raw.push(((i * 7) ^ (i >> 2)) as u8);
        }
        raw.extend_from_slice(&[0xAB, 0xCD, 0xEF, 0x12].repeat(30));

        let enc = encode_youkaidou_lzss(&raw).unwrap();
        let dec = decode_youkaidou_lzss(&enc, YOUKAIDOU_LZSS_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, raw);
        assert_eq!(dec.consumed, enc.len());
    }
}
