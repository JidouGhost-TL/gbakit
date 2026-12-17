//! Griptonite Games v1 self-terminating LZ-RLE compression codec (`compress.griptonite-lzrle-v1`).
//!
//! Clean-room reverse-engineered from retail Griptonite Games GBA ARM decompressor
//! (*The Lord of the Rings: The Two Towers* `ALPE` @ `0x0800B278`).
//!
//! ## Binary Format
//! Self-terminating byte-oriented token stream (no 4-byte size prefix):
//! - `0x00`: End of stream.
//! - `0x01..=0x3F`: Literal run of `b0` raw bytes (`1..=63`).
//! - `0x40..=0x7F`: RLE fill of `b0 & 0x3F` copies (`0..=63`) of the next byte.
//! - `0x80..=0xFF`: 2-byte LZ77 back-reference `(b0, b1)` with:
//!   - `count = b1 & 0x1F` (`0..=31`)
//!   - `dist = ((b0 & 0x7F) << 3) | (b1 >> 5)` (`1..=1023`, overlapping copies permitted).
//!
//! Unlike the later Griptonite v2 (`0x70`-headed `compress.griptonite-lzrle`) codec,
//! v1 uses exact un-biased counts (`b0 & 0x3F` rather than `+ 3`, and `b1 & 0x1F`
//! rather than `+ 2` with no long-RLE special case).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use crate::DecodeOutcome;

/// Maximum uncompressed size supported by `decode_griptonite_lzrle_v1` by default (512 KiB).
pub const GRIPTONITE_LZRLE_V1_MAX_OUTPUT: usize = 512 * 1024;

/// Decode a Griptonite v1 self-terminating LZ-RLE stream, tracking exact consumed bytes.
pub fn decode_griptonite_lzrle_v1(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let mut out = Vec::new();
    let mut pos = 0usize;

    while pos < input.len() {
        let b0 = input[pos];
        pos += 1;

        if b0 == 0 {
            return Ok(DecodeOutcome {
                bytes: out,
                consumed: pos,
            });
        }

        if (b0 & 0x80) != 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b1 = input[pos];
            pos += 1;
            let count = usize::from(b1 & 0x1F);
            let dist = (usize::from(b0 & 0x7F) << 3) | usize::from(b1 >> 5);
            if count > 0 {
                if dist == 0 || dist > out.len() {
                    return Err(Error::Malformed(format!(
                        "griptonite-lzrle-v1: invalid back-reference dist={dist} at out_len={}",
                        out.len()
                    )));
                }
                if out.len().saturating_add(count) > max_output {
                    return Err(Error::Malformed(format!(
                        "griptonite-lzrle-v1: output exceeds max_output {max_output}"
                    )));
                }
                for _ in 0..count {
                    let byte = out[out.len() - dist];
                    out.push(byte);
                }
            }
        } else if (b0 & 0x40) != 0 {
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let val = input[pos];
            pos += 1;
            let count = usize::from(b0 & 0x3F);
            if out.len().saturating_add(count) > max_output {
                return Err(Error::Malformed(format!(
                    "griptonite-lzrle-v1: RLE fill exceeds max_output {max_output}"
                )));
            }
            out.resize(out.len() + count, val);
        } else {
            let count = usize::from(b0);
            if pos.saturating_add(count) > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: input.len().saturating_sub(pos),
                });
            }
            if out.len().saturating_add(count) > max_output {
                return Err(Error::Malformed(format!(
                    "griptonite-lzrle-v1: literal run exceeds max_output {max_output}"
                )));
            }
            out.extend_from_slice(&input[pos..pos + count]);
            pos += count;
        }
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 1,
        available: 0,
    })
}

/// Encode raw bytes into a valid Griptonite v1 self-terminating LZ-RLE stream.
pub fn encode_griptonite_lzrle_v1(raw: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len() + 16);
    let mut i = 0usize;
    let mut lit_start = 0usize;

    let flush_literals = |out: &mut Vec<u8>, src: &[u8], start: usize, end: usize| {
        let mut p = start;
        while p < end {
            let chunk = (end - p).min(63);
            out.push(chunk as u8);
            out.extend_from_slice(&src[p..p + chunk]);
            p += chunk;
        }
    };

    while i < raw.len() {
        // Check RLE run (3..=63 identical bytes)
        let mut rle_len = 1usize;
        while i + rle_len < raw.len() && rle_len < 63 && raw[i + rle_len] == raw[i] {
            rle_len += 1;
        }

        // Check LZ77 match (3..=31 bytes within distance 1..=1023)
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(1023);
        let max_match = (raw.len() - i).min(31);
        if max_match >= 3 {
            for dist in 1..=max_dist {
                if raw[i - dist] != raw[i] {
                    continue;
                }
                let mut mlen = 1usize;
                while mlen < max_match && raw[i - dist + mlen] == raw[i + mlen] {
                    mlen += 1;
                }
                if mlen > best_len {
                    best_len = mlen;
                    best_dist = dist;
                    if best_len == 31 {
                        break;
                    }
                }
            }
        }

        if rle_len >= 3 && rle_len >= best_len {
            flush_literals(&mut out, raw, lit_start, i);
            out.push(0x40 | (rle_len as u8));
            out.push(raw[i]);
            i += rle_len;
            lit_start = i;
        } else if best_len >= 3 {
            flush_literals(&mut out, raw, lit_start, i);
            let b0 = 0x80 | ((best_dist >> 3) as u8);
            let b1 = (((best_dist & 7) << 5) as u8) | (best_len as u8);
            out.push(b0);
            out.push(b1);
            i += best_len;
            lit_start = i;
        } else {
            i += 1;
            if i - lit_start == 63 {
                flush_literals(&mut out, raw, lit_start, i);
                lit_start = i;
            }
        }
    }

    flush_literals(&mut out, raw, lit_start, raw.len());
    out.push(0x00);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty_and_mixed() {
        for sample in [
            Vec::new(),
            vec![0x00; 128],
            (0..200u8).collect::<Vec<u8>>(),
            b"ABCDABCDABCD0000000000000000XYZXYZXYZXYZ!".to_vec(),
        ] {
            let enc = encode_griptonite_lzrle_v1(&sample).expect("encode");
            let dec = decode_griptonite_lzrle_v1(&enc, GRIPTONITE_LZRLE_V1_MAX_OUTPUT)
                .expect("decode");
            assert_eq!(dec.bytes, sample);
            assert_eq!(dec.consumed, enc.len());
        }
    }

    #[test]
    fn rejects_invalid_backref_and_truncated() {
        // Backref at start of empty output
        assert!(decode_griptonite_lzrle_v1(&[0x80, 0x25, 0x00], 1024).is_err());
        // Missing 0x00 terminator
        assert!(decode_griptonite_lzrle_v1(&[0x01, 0xAA], 1024).is_err());
    }
}
