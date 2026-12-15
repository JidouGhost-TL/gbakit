//! THQ / Metro3D Double-Byte RLE (`compress.metro3d-rle`) and Okumura LZSS delta-frame codec.
//!
//! Used by *Britney's Dance Beat* (`ABYE`, `36` dancer animation clips, `4.143 MiB`):
//! - **Keyframe (`decode_metro3d_rle`)**: double-byte RLE where any pair of identical consecutive
//!   bytes `[b, b]` is followed by a count byte `cnt`:
//!   - `cnt == 1` terminates the stream (`EOF`).
//!   - `cnt == 0` emits 1 copy of `b`.
//!   - `cnt >= 2` emits `cnt` copies of `b`.
//!   - Any byte `b` whose successor differs from `b` is emitted once as a literal.
//! - **Delta frames (`decode_metro3d_lzss`)**: 4-byte little-endian `u32` decompressed size
//!   followed by classic Haruhiko Okumura 4096-byte zero-initialized ring-buffer LZSS (`r = 0xFEE`,
//!   LSB-first flag byte where `1` = literal byte and `0` = 2-byte back-reference
//!   `idx = b1 | ((b2 & 0xF0) << 4)`, `len = (b2 & 0x0F) + 3`).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

/// Maximum decompressed size for Metro3D double-byte RLE (`256 KiB`).
pub const METRO3D_RLE_MAX_OUTPUT: usize = 256 * 1024;

/// Maximum decompressed size for Metro3D Okumura LZSS (`256 KiB`).
pub const METRO3D_LZSS_MAX_OUTPUT: usize = 256 * 1024;

/// Okumura LZSS ring buffer size (`4096`).
const RING_SIZE: usize = 4096;

/// Okumura LZSS ring buffer index mask (`0x0FFF`).
const RING_MASK: usize = RING_SIZE - 1;

/// Okumura LZSS initial ring cursor (`0x0FEE`).
const RING_INIT: usize = 0x0FEE;

/// Decode a Metro3D double-byte RLE stream (`[b, b, 0x01]` EOF).
///
/// Returns `(decoded_bytes, consumed_bytes)`.
pub fn decode_metro3d_rle(input: &[u8]) -> Result<(Vec<u8>, usize)> {
    if input.len() < 3 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 3,
            available: input.len(),
        });
    }

    let mut out = Vec::new();
    let mut pos = 0usize;

    while pos < input.len() {
        let b = input[pos];
        pos += 1;
        if pos >= input.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: pos + 1,
                available: input.len(),
            });
        }
        if input[pos] == b {
            pos += 1;
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            let cnt = input[pos];
            pos += 1;
            if cnt == 1 {
                return Ok((out, pos));
            }
            let emit = if cnt == 0 { 1usize } else { cnt as usize };
            if out.len() + emit > METRO3D_RLE_MAX_OUTPUT {
                return Err(Error::InvalidField {
                    what: "metro3d_rle_output_limit",
                    value: (out.len() + emit) as u64,
                });
            }
            out.resize(out.len() + emit, b);
        } else {
            if out.len() + 1 > METRO3D_RLE_MAX_OUTPUT {
                return Err(Error::InvalidField {
                    what: "metro3d_rle_output_limit",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(b);
        }
    }

    Err(Error::InvalidField {
        what: "metro3d_rle_missing_eof",
        value: pos as u64,
    })
}

/// Encode raw bytes into a Metro3D double-byte RLE stream with `[eof, eof, 0x01]` terminator.
pub fn encode_metro3d_rle(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + 3);
    let mut i = 0usize;
    while i < input.len() {
        let b = input[i];
        let mut run = 1usize;
        while i + run < input.len() && input[i + run] == b && run < 255 {
            run += 1;
        }
        if run >= 2 {
            out.push(b);
            out.push(b);
            out.push(run as u8);
            i += run;
        } else {
            out.push(b);
            i += 1;
        }
    }
    // Choose an EOF marker byte distinct from the last emitted literal (if any) so that the
    // decoder cannot pair the last literal with the first byte of the EOF marker.
    let eof_byte = match input.last().copied() {
        Some(0xFF) => 0xFE,
        _ => 0xFF,
    };
    out.push(eof_byte);
    out.push(eof_byte);
    out.push(0x01);
    out
}

/// Decode a Metro3D Okumura LZSS stream (`u32` LE decompressed size + 4096B zero-filled ring).
///
/// Returns `(decoded_bytes, consumed_bytes)`.
pub fn decode_metro3d_lzss(input: &[u8]) -> Result<(Vec<u8>, usize)> {
    if input.len() < 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4,
            available: input.len(),
        });
    }
    let dst_len = u32::from_le_bytes([input[0], input[1], input[2], input[3]]) as usize;
    if dst_len == 0 || dst_len > METRO3D_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "metro3d_lzss_dst_len",
            value: dst_len as u64,
        });
    }

    let mut pos = 4usize;
    let mut ring = [0u8; RING_SIZE];
    let mut r = RING_INIT;
    let mut out = Vec::with_capacity(dst_len.min(65536));
    let mut flags: u32 = 0;

    while out.len() < dst_len {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            flags = u32::from(input[pos]) | 0xFF00;
            pos += 1;
        }
        if (flags & 1) != 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 1,
                    available: input.len(),
                });
            }
            let b = input[pos];
            pos += 1;
            out.push(b);
            ring[r] = b;
            r = (r + 1) & RING_MASK;
        } else {
            if pos + 1 >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: pos + 2,
                    available: input.len(),
                });
            }
            let b1 = input[pos] as usize;
            let b2 = input[pos + 1] as usize;
            pos += 2;
            let idx = b1 | ((b2 & 0xF0) << 4);
            let len = (b2 & 0x0F) + 3;
            for k in 0..len {
                if out.len() >= dst_len {
                    break;
                }
                let b = ring[(idx + k) & RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & RING_MASK;
            }
        }
    }

    Ok((out, pos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_rle_runs_and_literals() {
        let mut data = vec![0x00u8; 300];
        data.extend_from_slice(&[0x12, 0x34, 0x56, 0x77, 0x77, 0x77, 0xFF]);
        let enc = encode_metro3d_rle(&data);
        let (dec, consumed) = decode_metro3d_rle(&enc).expect("decode");
        assert_eq!(consumed, enc.len());
        assert_eq!(dec, data);
    }

    #[test]
    fn roundtrip_rle_empty() {
        let enc = encode_metro3d_rle(&[]);
        assert_eq!(enc, vec![0xFF, 0xFF, 0x01]);
        let (dec, consumed) = decode_metro3d_rle(&enc).expect("decode empty");
        assert_eq!(consumed, 3);
        assert!(dec.is_empty());
    }

    #[test]
    fn decode_lzss_literals_and_match() {
        // Decompress "ABCABCABC" (9 bytes): 3 literals 'A','B','C' then match at 0xFEE len 6.
        // Flags: bits 0,1,2 = 1 (literals), bit 3 = 0 (match) -> 0b0000_0111 = 0x07.
        // Match: idx = 0xFEE -> b1 = 0xEE, b2 = 0xF0 | (6 - 3) = 0xF3.
        let stream = [
            9, 0, 0, 0, // dst_len = 9
            0x07, b'A', b'B', b'C', 0xEE, 0xF3,
        ];
        let (dec, consumed) = decode_metro3d_lzss(&stream).expect("decode lzss");
        assert_eq!(consumed, stream.len());
        assert_eq!(dec, b"ABCABCABC");
    }
}
