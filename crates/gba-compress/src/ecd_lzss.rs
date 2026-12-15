//! AI / Hudson / Banpresto / Rocket Company `"ECD\x01"` / `"ECD\x00"` 10-bit ring-buffer LZSS
//! compression codec (`compress.ecd-lzss`).
//!
//! Shared across 100+ GBA titles from AI, Hudson Soft, Banpresto, and Rocket Company
//! (e.g. *Super Robot Taisen A/R/D/J*, *Bakuten Shoot Beyblade 2002*, *Mario Party Advance*,
//! *Blender Bros.*, *Gachasute! Dino Device*).
//!
//! ## Stream Layout (Big-Endian Header)
//! - `+0x00..+0x04`: Magic `b"ECD\x01"` (LZSS10 compressed) or `b"ECD\x00"` (uncompressed raw)
//! - `+0x04..+0x08`: `raw_prefix_len` (`u32 BE`, typically `8` or `0`; copied verbatim from `+0x10`)
//! - `+0x08..+0x0C`: `comp_len` (`u32 BE`, total payload bytes after the 16-byte header, including `raw_prefix_len`)
//! - `+0x0C..+0x10`: `decomp_len` (`u32 BE`, total output bytes, including `raw_prefix_len`)
//! - `+0x10..+0x10 + raw_prefix_len`: verbatim raw prefix bytes (not inserted into the LZSS ring)
//! - `+0x10 + raw_prefix_len..+0x10 + comp_len`:
//!   - For `ECD\x00`: verbatim uncompressed bytes (`comp_len == decomp_len`).
//!   - For `ECD\x01`: 10-bit ring-buffer LZSS (`ring[1024]` zero-initialized, initial cursor `r = 0x3BE`):
//!     - LSB-first 8-bit flag byte:
//!       - Flag bit `1`: 1 literal byte -> output and `ring[r]`, `r = (r + 1) & 0x3FF`
//!       - Flag bit `0`: 2-byte match `(b0, b1)`:
//!         - `pos = b0 | ((b1 & 0xC0) << 2)` (`0..=1023`)
//!         - `len = (b1 & 0x3F) + 3` (`3..=66`)
//!         - Copy `len` bytes from `ring[(pos + k) & 0x3FF]` -> output and `ring[r]`, `r = (r + 1) & 0x3FF`

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// 4-byte magic for compressed `ECD\x01` streams.
pub const MAGIC_ECD_LZSS: [u8; 4] = *b"ECD\x01";

/// 4-byte magic for uncompressed `ECD\x00` streams.
pub const MAGIC_ECD_RAW: [u8; 4] = *b"ECD\x00";

/// Fixed 16-byte `ECD` stream header length.
pub const ECD_LZSS_HEADER_LEN: usize = 16;

/// Maximum decoded output size accepted (512 KiB).
pub const ECD_LZSS_MAX_OUTPUT: usize = 512 * 1024;

/// Ring buffer size (`1024` bytes).
pub const ECD_LZSS_RING_SIZE: usize = 1024;

/// Ring buffer mask (`0x3FF`).
pub const ECD_LZSS_RING_MASK: usize = ECD_LZSS_RING_SIZE - 1;

/// Initial ring buffer write position (`1024 - 66 = 0x3BE`).
pub const ECD_LZSS_RING_INIT: usize = 0x3BE;

/// Maximum match length (`66` bytes).
pub const ECD_LZSS_MAX_MATCH: usize = 66;

/// `ECD` compression mode encoded in byte 3 of the magic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcdMode {
    /// `ECD\x00`: uncompressed payload.
    Raw,
    /// `ECD\x01`: 10-bit ring-buffer LZSS payload.
    Lzss,
}

/// Parsed 16-byte `ECD` stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcdLzssHeader {
    /// Mode (`ECD\x00` raw vs `ECD\x01` LZSS).
    pub mode: EcdMode,
    /// Uncompressed prefix length copied verbatim before LZSS decoding.
    pub raw_prefix_len: u32,
    /// Total payload length in bytes after the 16-byte header (including `raw_prefix_len`).
    pub comp_len: u32,
    /// Total decompressed output length in bytes (including `raw_prefix_len`).
    pub decomp_len: u32,
}

/// Decode-time statistics for an `ECD` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcdLzssStats {
    /// Parsed header.
    pub header: EcdLzssHeader,
    /// Number of literal bytes emitted during LZSS decoding.
    pub literals: usize,
    /// Number of back-reference copy operations executed.
    pub matches: usize,
    /// Total consumed input bytes (`16 + comp_len`).
    pub consumed: usize,
    /// Total decoded output bytes (`decomp_len`).
    pub decoded_len: usize,
}

/// Parse a 16-byte `ECD\x00` / `ECD\x01` header starting at `input[0]`.
pub fn parse_ecd_lzss_header(input: &[u8]) -> Result<EcdLzssHeader> {
    if input.len() < ECD_LZSS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: ECD_LZSS_HEADER_LEN,
            available: input.len(),
        });
    }
    let mode = if input[0..4] == MAGIC_ECD_LZSS {
        EcdMode::Lzss
    } else if input[0..4] == MAGIC_ECD_RAW {
        EcdMode::Raw
    } else {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(MAGIC_ECD_LZSS),
            found: u32::from_be_bytes([input[0], input[1], input[2], input[3]]),
        });
    };
    let raw_prefix_len = u32::from_be_bytes([input[4], input[5], input[6], input[7]]);
    let comp_len = u32::from_be_bytes([input[8], input[9], input[10], input[11]]);
    let decomp_len = u32::from_be_bytes([input[12], input[13], input[14], input[15]]);

    if decomp_len == 0 || (decomp_len as usize) > ECD_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "ECD decomp_len",
            value: u64::from(decomp_len),
        });
    }
    if comp_len == 0 || (comp_len as usize) > ECD_LZSS_MAX_OUTPUT + (ECD_LZSS_MAX_OUTPUT / 4) {
        return Err(Error::InvalidField {
            what: "ECD comp_len",
            value: u64::from(comp_len),
        });
    }
    if raw_prefix_len > comp_len || raw_prefix_len > decomp_len {
        return Err(Error::InvalidField {
            what: "ECD raw_prefix_len",
            value: u64::from(raw_prefix_len),
        });
    }
    if mode == EcdMode::Raw && comp_len != decomp_len {
        return Err(Error::InvalidField {
            what: "ECD raw comp_len != decomp_len",
            value: u64::from(comp_len),
        });
    }

    Ok(EcdLzssHeader {
        mode,
        raw_prefix_len,
        comp_len,
        decomp_len,
    })
}

/// Fast prefix check for a plausible `ECD\x00` or `ECD\x01` header.
#[must_use]
pub fn detect_ecd_lzss(input: &[u8]) -> bool {
    parse_ecd_lzss_header(input).is_ok()
}

/// Decompress an `ECD\x00` or `ECD\x01` stream starting at `input[0]`, returning decoded bytes and stats.
pub fn decode_ecd_lzss_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, EcdLzssStats)> {
    let header = parse_ecd_lzss_header(input)?;
    let raw_len = header.raw_prefix_len as usize;
    let comp_len = header.comp_len as usize;
    let decomp_len = header.decomp_len as usize;
    let cap = max_output.min(ECD_LZSS_MAX_OUTPUT);
    if decomp_len > cap {
        return Err(Error::InvalidField {
            what: "ECD decomp_len exceeds max_output",
            value: decomp_len as u64,
        });
    }
    let total_needed = ECD_LZSS_HEADER_LEN
        .checked_add(comp_len)
        .ok_or(Error::InvalidField {
            what: "ECD total stream length",
            value: comp_len as u64,
        })?;
    if input.len() < total_needed {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_needed,
            available: input.len(),
        });
    }

    if header.mode == EcdMode::Raw {
        let out = input[ECD_LZSS_HEADER_LEN..total_needed].to_vec();
        let stats = EcdLzssStats {
            header,
            literals: out.len(),
            matches: 0,
            consumed: total_needed,
            decoded_len: out.len(),
        };
        return Ok((
            DecodeOutcome {
                bytes: out,
                consumed: total_needed,
            },
            stats,
        ));
    }

    let mut out = Vec::with_capacity(decomp_len);
    out.extend_from_slice(&input[ECD_LZSS_HEADER_LEN..ECD_LZSS_HEADER_LEN + raw_len]);

    let src = &input[ECD_LZSS_HEADER_LEN + raw_len..total_needed];
    let mut ring = [0u8; ECD_LZSS_RING_SIZE];
    let mut r = ECD_LZSS_RING_INIT;
    let mut si = 0usize;
    let mut flags = 0u16;
    let mut literals = 0usize;
    let mut matches = 0usize;

    while out.len() < decomp_len {
        flags >>= 1;
        if (flags & 0x0100) == 0 {
            if si >= src.len() {
                return Err(Error::Truncated {
                    offset: ECD_LZSS_HEADER_LEN + raw_len + si,
                    needed: 1,
                    available: 0,
                });
            }
            flags = u16::from(src[si]) | 0xFF00;
            si += 1;
        }
        if (flags & 1) != 0 {
            if si >= src.len() {
                return Err(Error::Truncated {
                    offset: ECD_LZSS_HEADER_LEN + raw_len + si,
                    needed: 1,
                    available: 0,
                });
            }
            let b = src[si];
            si += 1;
            out.push(b);
            ring[r] = b;
            r = (r + 1) & ECD_LZSS_RING_MASK;
            literals += 1;
        } else {
            if si + 2 > src.len() {
                return Err(Error::Truncated {
                    offset: ECD_LZSS_HEADER_LEN + raw_len + si,
                    needed: 2,
                    available: src.len() - si,
                });
            }
            let b0 = src[si];
            let b1 = src[si + 1];
            si += 2;
            let pos = usize::from(b0) | ((usize::from(b1) & 0xC0) << 2);
            let len = usize::from(b1 & 0x3F) + 3;
            if out.len() + len > decomp_len {
                return Err(Error::InvalidField {
                    what: "ECD match overshoot",
                    value: (out.len() + len) as u64,
                });
            }
            for k in 0..len {
                let b = ring[(pos + k) & ECD_LZSS_RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & ECD_LZSS_RING_MASK;
            }
            matches += 1;
        }
    }

    // Retail streams may pad `comp_len` up to a 4-byte boundary with 0..=3 trailing zero bytes.
    let trailing = &src[si..];
    if trailing.len() > 3 || trailing.iter().any(|&b| b != 0) {
        return Err(Error::InvalidField {
            what: "ECD trailing bytes",
            value: trailing.len() as u64,
        });
    }

    let stats = EcdLzssStats {
        header,
        literals,
        matches,
        consumed: total_needed,
        decoded_len: out.len(),
    };
    Ok((
        DecodeOutcome {
            bytes: out,
            consumed: total_needed,
        },
        stats,
    ))
}

/// Decompress an `ECD\x00` or `ECD\x01` stream starting at `input[0]`.
pub fn decode_ecd_lzss(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_ecd_lzss_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Compress `data` into a valid `ECD\x01` stream with `raw_prefix_len = 0`.
pub fn encode_ecd_lzss(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > ECD_LZSS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "ECD encode input length",
            value: data.len() as u64,
        });
    }

    let mut ring = [0u8; ECD_LZSS_RING_SIZE];
    let mut r = ECD_LZSS_RING_INIT;
    let mut payload = Vec::with_capacity(data.len() + data.len() / 8 + 8);
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = payload.len();
        payload.push(0);
        let mut flags = 0u8;

        for bit in 0..8u8 {
            if pos >= data.len() {
                break;
            }
            let max_len = ECD_LZSS_MAX_MATCH.min(data.len() - pos);
            let mut best_len = 0usize;
            let mut best_ring_pos = 0usize;

            if max_len >= 3 {
                // Search the 1024-byte ring buffer for the longest non-overlapping or overlapping match.
                for cand in 0..ECD_LZSS_RING_SIZE {
                    if ring[cand] != data[pos] {
                        continue;
                    }
                    // Simulate ring-copy match carefully (handles self-overlap accurately).
                    let mut mlen = 0usize;
                    while mlen < max_len {
                        let src_idx = (cand + mlen) & ECD_LZSS_RING_MASK;
                        let byte = if src_idx == ((r + mlen) & ECD_LZSS_RING_MASK) && mlen > 0 {
                            // Writing at r+mlen before reading it won't happen unless cand == r,
                            // which can't match anything new beyond ring[cand].
                            break;
                        } else {
                            // Check if an earlier step in this match overwrote src_idx.
                            let mut val = ring[src_idx];
                            for prev in 0..mlen {
                                if ((r + prev) & ECD_LZSS_RING_MASK) == src_idx {
                                    val = data[pos + prev];
                                }
                            }
                            val
                        };
                        if byte != data[pos + mlen] {
                            break;
                        }
                        mlen += 1;
                    }
                    if mlen > best_len {
                        best_len = mlen;
                        best_ring_pos = cand;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let b0 = (best_ring_pos & 0xFF) as u8;
                let b1 = (((best_ring_pos >> 2) & 0xC0) as u8) | (((best_len - 3) as u8) & 0x3F);
                payload.push(b0);
                payload.push(b1);
                for k in 0..best_len {
                    ring[r] = data[pos + k];
                    r = (r + 1) & ECD_LZSS_RING_MASK;
                }
                pos += best_len;
            } else {
                flags |= 1u8 << bit;
                let b = data[pos];
                payload.push(b);
                ring[r] = b;
                r = (r + 1) & ECD_LZSS_RING_MASK;
                pos += 1;
            }
        }
        payload[flag_idx] = flags;
    }

    let mut out = Vec::with_capacity(ECD_LZSS_HEADER_LEN + payload.len());
    out.extend_from_slice(&MAGIC_ECD_LZSS);
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ecd_lzss_and_raw() {
        let mut src = Vec::new();
        for i in 0..48u8 {
            src.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, i, 0x42, 0x42, 0x99]);
        }
        let encoded = encode_ecd_lzss(&src).unwrap();
        assert!(encoded.len() < src.len());
        assert!(detect_ecd_lzss(&encoded));

        let (dec, stats) = decode_ecd_lzss_with_stats(&encoded, ECD_LZSS_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, src);
        assert_eq!(dec.consumed, encoded.len());
        assert_eq!(stats.decoded_len, src.len());
        assert!(stats.matches >= 10);

        // Also test ECD\x00 raw mode
        let mut raw_stream = Vec::new();
        raw_stream.extend_from_slice(&MAGIC_ECD_RAW);
        raw_stream.extend_from_slice(&0u32.to_be_bytes());
        raw_stream.extend_from_slice(&(src.len() as u32).to_be_bytes());
        raw_stream.extend_from_slice(&(src.len() as u32).to_be_bytes());
        raw_stream.extend_from_slice(&src);
        let dec_raw = decode_ecd_lzss(&raw_stream, ECD_LZSS_MAX_OUTPUT).unwrap();
        assert_eq!(dec_raw.bytes, src);
    }

    #[test]
    fn accepts_4byte_padded_tail_and_rejects_garbage_tail() {
        let src = vec![0x77u8; 96];
        let mut encoded = encode_ecd_lzss(&src).unwrap();
        // Append 1 zero pad byte and bump comp_len
        let comp_len = u32::from_be_bytes([encoded[8], encoded[9], encoded[10], encoded[11]]);
        encoded[8..12].copy_from_slice(&(comp_len + 1).to_be_bytes());
        encoded.push(0x00);
        let dec = decode_ecd_lzss(&encoded, ECD_LZSS_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, src);

        // Non-zero trailing byte must fail
        *encoded.last_mut().unwrap() = 0xAA;
        assert!(decode_ecd_lzss(&encoded, ECD_LZSS_MAX_OUTPUT).is_err());
    }
}
