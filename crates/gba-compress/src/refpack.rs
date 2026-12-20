//! EA RefPack / QFS (`compress.refpack`) byte-aligned LZ77 decompressor and symmetric encoder.
//!
//! Verified against retail Warthog / ELO Interactive GBA titles (*Pinky and the Brain: The Master
//! Plan* `APIP`, *Robot Wars: Extreme Destruction* `ARSP`, *Looney Tunes: Back in Action* `BLTE`).
//!
//! ## Format Specification
//! - **Header**:
//!   - Byte 0: `flags` (`0x10`, `0x11`, `0x90`, or `0x91`):
//!     - Bit 7 (`0x80`): 1 = 32-bit big-endian sizes, 0 = 24-bit big-endian sizes.
//!     - Bit 0 (`0x01`): 1 = compressed size precedes uncompressed size.
//!   - Byte 1: `0xFB` magic signature.
//!   - Optional `compressed_size` (3 or 4 bytes BE if `flags & 0x01 != 0`).
//!   - `uncompressed_size` (3 or 4 bytes BE).
//! - **Opcodes** (byte-aligned):
//!   - `0xxxxxxx` (`b0 < 0x80`, 2-byte command `b0, b1`):
//!     - `lit = b0 & 0x03`, `copy = ((b0 & 0x1C) >> 2) + 3`, `dist = ((b0 & 0x60) << 3) + b1 + 1`.
//!   - `10xxxxxx` (`0x80..=0xBF`, 3-byte command `b0, b1, b2`):
//!     - `lit = (b1 >> 6) & 0x03`, `copy = (b0 & 0x3F) + 4`, `dist = ((b1 & 0x3F) << 8) + b2 + 1`.
//!   - `110xxxxx` (`0xC0..=0xDF`, 4-byte command `b0, b1, b2, b3`):
//!     - `lit = b0 & 0x03`, `copy = ((b0 & 0x0C) << 6) + b3 + 5`,
//!       `dist = ((b0 & 0x10) << 12) + (b1 << 8) + b2 + 1`.
//!   - `111xxxxx` (`0xE0..=0xFB`, 1-byte literal-run command):
//!     - `lit = ((b0 & 0x1F) + 1) * 4` (`4..=112` literal bytes).
//!   - `111111xx` (`0xFC..=0xFF`, 1-byte stop command):
//!     - `lit = b0 & 0x03` (`0..=3` trailing literal bytes), then terminate stream.

#![forbid(unsafe_code)]

use formatkit_codec::refpack::{
    decode_refpack as fk_decode_refpack, encode_refpack_into, RefpackConfig, RefpackEncoderScratch,
};
use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Second header magic byte (`0xFB`) for EA RefPack / QFS streams.
pub const MAGIC_REFPACK_BYTE1: u8 = 0xFB;

/// Default maximum decompressed output size (4 MiB) for RefPack streams.
pub const REFPACK_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Parsed RefPack stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefPackHeader {
    /// Header flags byte (`0x10`, `0x11`, `0x90`, or `0x91`).
    pub flags: u8,
    /// Optional declared compressed size (present when `flags & 0x01 != 0`).
    pub compressed_size: Option<usize>,
    /// Declared uncompressed output size in bytes.
    pub uncompressed_size: usize,
    /// Byte length of the header before the opcode stream begins.
    pub header_len: usize,
}

#[inline]
fn is_valid_flags(flags: u8) -> bool {
    matches!(flags, 0x10 | 0x11 | 0x90 | 0x91)
}

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse a RefPack header at `input[0]`.
pub fn parse_refpack_header(input: &[u8]) -> Result<RefPackHeader> {
    if input.len() < 5 {
        return Err(trunc(0, 5, input.len()));
    }
    let flags = input[0];
    if !is_valid_flags(flags) || input[1] != MAGIC_REFPACK_BYTE1 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: 0x10FB,
            found: u16::from_be_bytes([input[0], input[1]]) as u32,
        });
    }
    let long_sz = (flags & 0x80) != 0;
    let has_comp = (flags & 0x01) != 0;
    let field_len = if long_sz { 4 } else { 3 };
    let header_len = 2 + field_len * if has_comp { 2 } else { 1 };
    if input.len() < header_len {
        return Err(trunc(0, header_len, input.len()));
    }

    let read_be = |off: usize| -> usize {
        if long_sz {
            u32::from_be_bytes([input[off], input[off + 1], input[off + 2], input[off + 3]])
                as usize
        } else {
            ((input[off] as usize) << 16)
                | ((input[off + 1] as usize) << 8)
                | (input[off + 2] as usize)
        }
    };

    let (compressed_size, uncompressed_size) = if has_comp {
        (Some(read_be(2)), read_be(2 + field_len))
    } else {
        (None, read_be(2))
    };

    Ok(RefPackHeader {
        flags,
        compressed_size,
        uncompressed_size,
        header_len,
    })
}

/// Fast header-only check for a candidate RefPack stream at `input[0]`.
#[must_use]
pub fn detect_refpack(input: &[u8]) -> bool {
    parse_refpack_header(input)
        .map(|h| h.uncompressed_size > 0 && h.uncompressed_size <= REFPACK_MAX_OUTPUT)
        .unwrap_or(false)
}

/// Decode an EA RefPack / QFS stream starting at `input[0]`.
pub fn decode_refpack(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_refpack_header(input)?;
    let limit = max_output.min(REFPACK_MAX_OUTPUT);
    if hdr.uncompressed_size > limit {
        return Err(Error::ResourceLimit {
            resource: "refpack_decoded_bytes",
            requested: hdr.uncompressed_size as u64,
            limit: limit as u64,
        });
    }

    let decoded = fk_decode_refpack(
        &input[hdr.header_len..],
        hdr.uncompressed_size,
        &RefpackConfig::new(limit),
    )?;
    let consumed = hdr.header_len + decoded.consumed;
    if let Some(decl_comp) = hdr.compressed_size {
        if decl_comp != consumed && decl_comp != decoded.consumed {
            return Err(Error::Malformed(format!(
                "refpack compressed size mismatch: consumed {consumed} != declared {decl_comp}"
            )));
        }
    }
    Ok(DecodeOutcome {
        bytes: decoded.bytes,
        consumed,
    })
}

/// Encode `data` into a canonical `0x10 0xFB` (or `0x90 0xFB` if `>= 16 MiB`) RefPack stream.
pub fn encode_refpack(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > REFPACK_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "refpack_encode_bytes",
            requested: data.len() as u64,
            limit: REFPACK_MAX_OUTPUT as u64,
        });
    }
    let mut out = Vec::with_capacity(data.len() + 16);
    if data.len() <= 0x00FF_FFFF {
        out.push(0x10);
        out.push(MAGIC_REFPACK_BYTE1);
        out.push(((data.len() >> 16) & 0xFF) as u8);
        out.push(((data.len() >> 8) & 0xFF) as u8);
        out.push((data.len() & 0xFF) as u8);
    } else {
        out.push(0x90);
        out.push(MAGIC_REFPACK_BYTE1);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }

    let mut scratch = RefpackEncoderScratch::new();
    encode_refpack_into(data, &mut scratch, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refpack_roundtrip_mixed_data() {
        let mut sample = Vec::new();
        for i in 0..32u8 {
            sample.extend_from_slice(b"REFPACK_TEST_BLOCK_0123456789_");
            sample.push(i);
            sample.push(i.wrapping_mul(7));
        }
        let encoded = encode_refpack(&sample).expect("encode");
        assert!(detect_refpack(&encoded));
        let decoded = decode_refpack(&encoded, REFPACK_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.consumed, encoded.len());
        assert_eq!(decoded.bytes, sample);
    }

    #[test]
    fn refpack_roundtrip_empty_and_small() {
        for len in [0usize, 1, 2, 3, 4, 5, 17, 113] {
            let sample: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let encoded = encode_refpack(&sample).expect("encode");
            let decoded = decode_refpack(&encoded, REFPACK_MAX_OUTPUT).expect("decode");
            assert_eq!(decoded.consumed, encoded.len());
            assert_eq!(decoded.bytes, sample);
        }
    }

    #[test]
    fn refpack_rejects_bad_magic_and_truncated() {
        assert!(decode_refpack(&[0x10, 0xFA, 0x00, 0x00, 0x10], 1024).is_err());
        assert!(decode_refpack(&[0x10, 0xFB, 0x00, 0x00, 0x10, 0xFC], 1024).is_err());
    }
}
