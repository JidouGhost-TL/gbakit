//! Amusement Vision `CHAR` / `CHAC` / `CHAS` Character Compression Codec (`compress.av-chas`).
//!
//! Verified via clean-room disassembly of *Shining Force: Resurrection of the Dark Dragon*
//! (`AF5E`, `FUN_08064328` container loader, `FUN_0800af0c` `CHAC` RLE decoder, and
//! `FUN_0800af68` `CHAS` Okumura LZSS decoder; `388/388` retail `CHAS` chunks verified).
//!
//! ## Chunk Header Format
//! - `CHAR` (uncompressed, 8-byte header):
//!   - `[0..4]`: `b"CHAR"`
//!   - `[4..8]`: `u32` LE `chunk_size` (= raw payload length)
//!   - `[8..8+chunk_size]`: raw tile data
//! - `CHAC` (byte RLE, 16-byte header):
//!   - `[0..4]`: `b"CHAC"`
//!   - `[4..8]`: `u32` LE `chunk_size` (`>= 8 + comp_len`)
//!   - `[8..12]`: `u32` LE `uncomp_len`
//!   - `[12..16]`: `u32` LE `comp_len`
//!   - `[16..16+comp_len]`: RLE tokens (`b & 0x80 == 0` -> repeat `b` copies of next byte;
//!     `b & 0x80 != 0` -> copy `b & 0x7F` literal bytes).
//! - `CHAS` (Okumura 4096-byte ring-buffer LZSS, 16-byte header):
//!   - `[0..4]`: `b"CHAS"`
//!   - `[4..8]`: `u32` LE `chunk_size` (`>= 8 + comp_len`)
//!   - `[8..12]`: `u32` LE `uncomp_len`
//!   - `[12..16]`: `u32` LE `comp_len`
//!   - `[16..16+comp_len]`: Okumura LZSS (`ring_size = 4096`, `ring_init = 0xFEE`, `0x00`-filled
//!     ring, 8-bit LSB-first flags, `1` = literal byte, `0` = 2-byte match
//!     `pos = lo | ((hi & 0xF0) << 4)`, `len = (hi & 0x0F) + 3`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u32_at, Error, Result};

/// 4-byte magic for uncompressed character data (`"CHAR"`).
pub const MAGIC_AV_CHAR: &[u8; 4] = b"CHAR";
/// 4-byte magic for RLE-compressed character data (`"CHAC"`).
pub const MAGIC_AV_CHAC: &[u8; 4] = b"CHAC";
/// 4-byte magic for Okumura LZSS-compressed character data (`"CHAS"`).
pub const MAGIC_AV_CHAS: &[u8; 4] = b"CHAS";

/// Header length for `CHAR` (8 bytes).
pub const AV_CHAR_HEADER_LEN: usize = 8;
/// Header length for `CHAC` / `CHAS` (16 bytes).
pub const AV_CHAS_HEADER_LEN: usize = 16;

/// Maximum uncompressed output accepted (512 KiB).
pub const AV_CHAS_MAX_OUTPUT: usize = 512 * 1024;

/// Okumura LZSS ring-buffer size (`4096` bytes).
pub const AV_CHAS_RING_SIZE: usize = 4096;
/// Okumura LZSS ring-buffer mask (`0xFFF`).
pub const AV_CHAS_RING_MASK: usize = 0x0FFF;
/// Okumura LZSS initial ring-buffer write index (`0xFEE`).
pub const AV_CHAS_RING_INIT: usize = 0x0FEE;

/// Compression mode of an Amusement Vision `CHA*` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvChasMode {
    /// Uncompressed raw tile bytes (`CHAR`).
    Raw,
    /// Byte RLE (`CHAC`, `FUN_0800af0c`).
    Rle,
    /// Okumura 4096-byte ring-buffer LZSS (`CHAS`, `FUN_0800af68`).
    Lzss,
}

/// Parsed Amusement Vision `CHA*` chunk header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvChasHeader {
    /// Compression mode (`CHAR`, `CHAC`, or `CHAS`).
    pub mode: AvChasMode,
    /// Payload size after the 8-byte `(tag, size)` chunk header.
    pub chunk_size: usize,
    /// Expected uncompressed byte count.
    pub uncomp_len: usize,
    /// Compressed stream length (equal to `uncomp_len` for `CHAR`).
    pub comp_len: usize,
}

/// Parse an Amusement Vision `CHAR`, `CHAC`, or `CHAS` chunk header.
pub fn parse_av_chas_header(input: &[u8]) -> Result<AvChasHeader> {
    if input.len() < AV_CHAR_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: AV_CHAR_HEADER_LEN,
            available: input.len(),
        });
    }
    let tag = &input[0..4];
    let chunk_size = u32_at(input, 4)? as usize;

    if tag == MAGIC_AV_CHAR {
        if chunk_size == 0 || chunk_size > AV_CHAS_MAX_OUTPUT {
            return Err(Error::InvalidField {
                what: "av_char_chunk_size",
                value: chunk_size as u64,
            });
        }
        return Ok(AvChasHeader {
            mode: AvChasMode::Raw,
            chunk_size,
            uncomp_len: chunk_size,
            comp_len: chunk_size,
        });
    }

    let mode = if tag == MAGIC_AV_CHAS {
        AvChasMode::Lzss
    } else if tag == MAGIC_AV_CHAC {
        AvChasMode::Rle
    } else {
        return Err(Error::InvalidField {
            what: "av_chas_magic",
            value: u32_at(input, 0).unwrap_or(0) as u64,
        });
    };

    if input.len() < AV_CHAS_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: AV_CHAS_HEADER_LEN,
            available: input.len(),
        });
    }
    let uncomp_len = u32_at(input, 8)? as usize;
    let comp_len = u32_at(input, 12)? as usize;

    if uncomp_len == 0 || uncomp_len > AV_CHAS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "av_chas_uncomp_len",
            value: uncomp_len as u64,
        });
    }
    if comp_len == 0 || chunk_size < 8 || comp_len > chunk_size - 8 {
        return Err(Error::InvalidField {
            what: "av_chas_comp_len",
            value: comp_len as u64,
        });
    }

    Ok(AvChasHeader {
        mode,
        chunk_size,
        uncomp_len,
        comp_len,
    })
}

/// Decode a raw `CHAC` byte-RLE stream (`FUN_0800af0c`).
pub fn decode_av_chac_raw(comp: &[u8], uncomp_len: usize, max_output: usize) -> Result<Vec<u8>> {
    let limit = max_output.min(AV_CHAS_MAX_OUTPUT);
    if uncomp_len > limit {
        return Err(Error::ResourceLimit {
            resource: "av_chac_output",
            limit: limit as u64,
            requested: uncomp_len as u64,
        });
    }
    let mut out = Vec::with_capacity(uncomp_len);
    let mut i = 0usize;
    while i < comp.len() {
        let ctrl = comp[i];
        i += 1;
        if (ctrl & 0x80) == 0 {
            let count = ctrl as usize;
            if i >= comp.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: 1,
                    available: 0,
                });
            }
            let val = comp[i];
            i += 1;
            if out.len() + count > uncomp_len {
                return Err(Error::InvalidField {
                    what: "av_chac_rle_overflow",
                    value: (out.len() + count) as u64,
                });
            }
            out.resize(out.len() + count, val);
        } else {
            let count = (ctrl & 0x7F) as usize;
            if i + count > comp.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: count,
                    available: comp.len() - i,
                });
            }
            if out.len() + count > uncomp_len {
                return Err(Error::InvalidField {
                    what: "av_chac_lit_overflow",
                    value: (out.len() + count) as u64,
                });
            }
            out.extend_from_slice(&comp[i..i + count]);
            i += count;
        }
    }
    if out.len() != uncomp_len {
        return Err(Error::InvalidField {
            what: "av_chac_decoded_len",
            value: out.len() as u64,
        });
    }
    Ok(out)
}

/// Decode a raw `CHAS` Okumura 4096-byte ring-buffer LZSS stream (`FUN_0800af68`).
pub fn decode_av_chas_raw(comp: &[u8], uncomp_len: usize, max_output: usize) -> Result<Vec<u8>> {
    let limit = max_output.min(AV_CHAS_MAX_OUTPUT);
    if uncomp_len > limit {
        return Err(Error::ResourceLimit {
            resource: "av_chas_output",
            limit: limit as u64,
            requested: uncomp_len as u64,
        });
    }

    let mut ring = [0u8; AV_CHAS_RING_SIZE];
    let mut r = AV_CHAS_RING_INIT;
    let mut out = Vec::with_capacity(uncomp_len);
    let mut i = 0usize;
    let mut flags = 0u32;

    while i < comp.len() {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            flags = (comp[i] as u32) | 0xFF00;
            i += 1;
            if i >= comp.len() {
                break;
            }
        }
        if (flags & 1) != 0 {
            let b = comp[i];
            i += 1;
            if out.len() >= uncomp_len {
                return Err(Error::InvalidField {
                    what: "av_chas_lit_overflow",
                    value: out.len() as u64,
                });
            }
            out.push(b);
            ring[r] = b;
            r = (r + 1) & AV_CHAS_RING_MASK;
        } else {
            if i + 2 > comp.len() {
                return Err(Error::Truncated {
                    offset: i,
                    needed: 2,
                    available: comp.len() - i,
                });
            }
            let lo = comp[i] as usize;
            let hi = comp[i + 1] as usize;
            i += 2;
            let pos = lo | ((hi & 0xF0) << 4);
            let len = (hi & 0x0F) + 3;
            if out.len() + len > uncomp_len {
                return Err(Error::InvalidField {
                    what: "av_chas_match_overflow",
                    value: (out.len() + len) as u64,
                });
            }
            for k in 0..len {
                let b = ring[(pos + k) & AV_CHAS_RING_MASK];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & AV_CHAS_RING_MASK;
            }
        }
    }

    if out.len() != uncomp_len {
        return Err(Error::InvalidField {
            what: "av_chas_decoded_len",
            value: out.len() as u64,
        });
    }
    Ok(out)
}

/// Decode a complete Amusement Vision `CHAR`, `CHAC`, or `CHAS` chunk.
pub fn decode_av_chas(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_av_chas_header(input)?;
    let total = AV_CHAR_HEADER_LEN
        .checked_add(hdr.chunk_size)
        .ok_or(Error::InvalidField {
            what: "av_chas_chunk_size_overflow",
            value: hdr.chunk_size as u64,
        })?;
    if total > input.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total,
            available: input.len(),
        });
    }
    let bytes = match hdr.mode {
        AvChasMode::Raw => {
            let limit = max_output.min(AV_CHAS_MAX_OUTPUT);
            if hdr.uncomp_len > limit {
                return Err(Error::ResourceLimit {
                    resource: "av_char_output",
                    limit: limit as u64,
                    requested: hdr.uncomp_len as u64,
                });
            }
            input[AV_CHAR_HEADER_LEN..AV_CHAR_HEADER_LEN + hdr.uncomp_len].to_vec()
        }
        AvChasMode::Rle => decode_av_chac_raw(
            &input[AV_CHAS_HEADER_LEN..AV_CHAS_HEADER_LEN + hdr.comp_len],
            hdr.uncomp_len,
            max_output,
        )?,
        AvChasMode::Lzss => decode_av_chas_raw(
            &input[AV_CHAS_HEADER_LEN..AV_CHAS_HEADER_LEN + hdr.comp_len],
            hdr.uncomp_len,
            max_output,
        )?,
    };

    Ok(DecodeOutcome {
        bytes,
        consumed: total,
    })
}

/// Encode `data` into a valid Amusement Vision `CHAS` (Okumura LZSS) chunk.
pub fn encode_av_chas(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > AV_CHAS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "av_chas_encode_len",
            value: data.len() as u64,
        });
    }

    let mut ring = [0u8; AV_CHAS_RING_SIZE];
    let mut r = AV_CHAS_RING_INIT;
    let mut comp = Vec::with_capacity(data.len());
    let mut pos = 0usize;

    while pos < data.len() {
        let flag_idx = comp.len();
        comp.push(0);
        let mut flags = 0u8;

        for bit in 0..8 {
            if pos >= data.len() {
                break;
            }
            let max_len = (data.len() - pos).min(18);
            let mut best_len = 0usize;
            let mut best_pos = 0usize;

            if max_len >= 3 {
                let search = 256.min(AV_CHAS_RING_SIZE - 18);
                for back in 1..=search {
                    let cand = (r + AV_CHAS_RING_SIZE - back) & AV_CHAS_RING_MASK;
                    let mut len = 0usize;
                    while len < max_len && ring[(cand + len) & AV_CHAS_RING_MASK] == data[pos + len]
                    {
                        if ((cand + len) & AV_CHAS_RING_MASK) == ((r + len) & AV_CHAS_RING_MASK) {
                            break;
                        }
                        len += 1;
                    }
                    if len > best_len {
                        best_len = len;
                        best_pos = cand;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let lo = (best_pos & 0xFF) as u8;
                let hi = (((best_pos >> 4) & 0xF0) | ((best_len - 3) & 0x0F)) as u8;
                comp.push(lo);
                comp.push(hi);
                for k in 0..best_len {
                    let b = data[pos + k];
                    ring[r] = b;
                    r = (r + 1) & AV_CHAS_RING_MASK;
                }
                pos += best_len;
            } else {
                flags |= 1u8 << bit;
                let b = data[pos];
                comp.push(b);
                ring[r] = b;
                r = (r + 1) & AV_CHAS_RING_MASK;
                pos += 1;
            }
        }
        comp[flag_idx] = flags;
    }

    let comp_len = comp.len();
    let padded_comp = (comp_len + 3) & !3;
    let chunk_size = 8 + padded_comp;
    let mut out = Vec::with_capacity(AV_CHAS_HEADER_LEN + padded_comp);
    out.extend_from_slice(MAGIC_AV_CHAS);
    out.extend_from_slice(&(chunk_size as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(comp_len as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out.resize(AV_CHAS_HEADER_LEN + padded_comp, 0);
    Ok(out)
}

/// Encode `data` into a valid Amusement Vision `CHAC` (byte RLE) chunk.
pub fn encode_av_chac(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > AV_CHAS_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "av_chac_encode_len",
            value: data.len() as u64,
        });
    }
    let mut comp = Vec::with_capacity(data.len());
    let mut i = 0usize;
    while i < data.len() {
        let mut run = 1usize;
        while i + run < data.len() && run < 127 && data[i + run] == data[i] {
            run += 1;
        }
        if run >= 3 {
            comp.push(run as u8);
            comp.push(data[i]);
            i += run;
        } else {
            let lit_start = i;
            let mut lit_len = 0usize;
            while i < data.len() && lit_len < 127 {
                if i + 2 < data.len() && data[i] == data[i + 1] && data[i] == data[i + 2] {
                    break;
                }
                i += 1;
                lit_len += 1;
            }
            comp.push(0x80 | (lit_len as u8));
            comp.extend_from_slice(&data[lit_start..lit_start + lit_len]);
        }
    }
    let comp_len = comp.len();
    let padded_comp = (comp_len + 3) & !3;
    let chunk_size = 8 + padded_comp;
    let mut out = Vec::with_capacity(AV_CHAS_HEADER_LEN + padded_comp);
    out.extend_from_slice(MAGIC_AV_CHAC);
    out.extend_from_slice(&(chunk_size as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&(comp_len as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out.resize(AV_CHAS_HEADER_LEN + padded_comp, 0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_chas_and_chac() {
        let mut data = vec![0u8; 512];
        for (i, b) in data.iter_mut().enumerate() {
            *b = if i % 16 < 8 { 0x00 } else { (i as u8) & 0x3F };
        }
        let enc_s = encode_av_chas(&data).expect("encode_av_chas");
        let dec_s = decode_av_chas(&enc_s, AV_CHAS_MAX_OUTPUT).expect("decode_av_chas");
        assert_eq!(dec_s.bytes, data);
        assert_eq!(dec_s.consumed, enc_s.len());

        let enc_c = encode_av_chac(&data).expect("encode_av_chac");
        let dec_c = decode_av_chas(&enc_c, AV_CHAS_MAX_OUTPUT).expect("decode_av_chac");
        assert_eq!(dec_c.bytes, data);
        assert_eq!(dec_c.consumed, enc_c.len());
    }

    #[test]
    fn decodes_char_raw_chunk() {
        let mut raw = Vec::new();
        raw.extend_from_slice(MAGIC_AV_CHAR);
        raw.extend_from_slice(&16u32.to_le_bytes());
        raw.extend_from_slice(&[0x12u8; 16]);
        let dec = decode_av_chas(&raw, AV_CHAS_MAX_OUTPUT).expect("decode_char");
        assert_eq!(dec.bytes, vec![0x12u8; 16]);
        assert_eq!(dec.consumed, 24);
    }

    #[test]
    fn rejects_corrupt_and_truncated_chunks() {
        assert!(decode_av_chas(b"CHAS\x04\x00\x00\x00", AV_CHAS_MAX_OUTPUT).is_err());
        assert!(decode_av_chas(
            b"NOPE\x10\x00\x00\x00\x10\x00\x00\x00\x04\x00\x00\x00",
            AV_CHAS_MAX_OUTPUT
        )
        .is_err());
    }
}
