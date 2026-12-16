//! Namco 13-bit MSB-first packed dictionary bitstream codec (`compress.namco-dict13`).
//!
//! Verified on *Kotoba no Puzzle - Mojipittan Advance* (`A8MJ`, Namco), where the `2.200 MiB`
//! dictionary pool (`0x1CEBA0..0x402018`, indexed by `244,873` monotonic `0x08xxxxxx` ROM
//! pointers at `0x402020..0x51E314`) stores every word/definition string as a tight 13-bit
//! MSB-first glyph-index stream terminated by `0x1FFF` (`13` consecutive `1`-bits) and
//! zero-padded (`0..=7` zero bits) to the next byte boundary.
//!
//! ## Stream Layout (Single Entry)
//! - Sequence of 13-bit MSB-first unsigned glyph codes `c` (`0x0000..=0x1FFE`).
//! - Terminating 13-bit end-of-stream sentinel `0x1FFF`.
//! - `0..=7` zero padding bits to align to a byte boundary (`consumed = ((n_codes + 1) * 13).div_ceil(8)`).
//!
//! Decoded byte representation (for `gbakit compress` CLI round-trips): little-endian `u16`
//! code units (`2 * n_codes` bytes, each `u16 <= 0x1FFE`).

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Bit width of each packed symbol in a Namco 13-bit dictionary entry.
pub const NAMCO_DICT13_BITS: usize = 13;

/// End-of-stream 13-bit sentinel (`0b1_1111_1111_1111`).
pub const NAMCO_DICT13_EOS: u16 = 0x1FFF;

/// Default maximum decoded output byte length for a single entry (`64 KiB`).
pub const NAMCO_DICT13_MAX_OUTPUT: usize = 64 * 1024;

/// Decode statistics for a single Namco 13-bit packed dictionary entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamcoDict13Stats {
    /// Number of decoded 13-bit glyph codes (excluding the `0x1FFF` EOS sentinel).
    pub code_count: usize,
    /// Exact compressed byte length consumed (including EOS and `0..=7` zero pad bits).
    pub consumed: usize,
    /// Number of trailing zero pad bits (`0..=7`).
    pub pad_bits: usize,
}

/// Decode a single Namco 13-bit MSB-first packed entry into `u16` glyph codes.
pub fn decode_namco_dict13_codes(
    input: &[u8],
    max_codes: usize,
) -> Result<(Vec<u16>, NamcoDict13Stats)> {
    if input.len() < 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2,
            available: input.len(),
        });
    }

    let total_bits = input.len() * 8;
    let mut bit_pos = 0usize;
    let mut codes = Vec::new();

    loop {
        if bit_pos + NAMCO_DICT13_BITS > total_bits {
            return Err(Error::Truncated {
                offset: bit_pos / 8,
                needed: 2,
                available: input.len().saturating_sub(bit_pos / 8),
            });
        }
        let mut val: u16 = 0;
        for _ in 0..NAMCO_DICT13_BITS {
            let byte = input[bit_pos >> 3];
            let bit = (byte >> (7 - (bit_pos & 7))) & 1;
            val = (val << 1) | u16::from(bit);
            bit_pos += 1;
        }
        if val == NAMCO_DICT13_EOS {
            let consumed = bit_pos.div_ceil(8);
            let pad_bits = consumed * 8 - bit_pos;
            // Verify all trailing pad bits in the final byte are strictly 0.
            if pad_bits > 0 {
                let mask = (1u8 << pad_bits) - 1;
                if (input[consumed - 1] & mask) != 0 {
                    return Err(Error::Malformed(
                        "namco_dict13_pad: non-zero padding bits after 0x1FFF sentinel".into(),
                    ));
                }
            }
            return Ok((
                codes,
                NamcoDict13Stats {
                    code_count: bit_pos / NAMCO_DICT13_BITS - 1,
                    consumed,
                    pad_bits,
                },
            ));
        }
        if codes.len() >= max_codes {
            return Err(Error::ResourceLimit {
                resource: "namco_dict13_max_codes",
                requested: (codes.len() + 1) as u64,
                limit: max_codes as u64,
            });
        }
        codes.push(val);
    }
}

/// Decode a single Namco 13-bit packed entry into little-endian `u16` bytes (`DecodeOutcome`).
pub fn decode_namco_dict13(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let max_codes = max_output / 2;
    let (codes, stats) = decode_namco_dict13_codes(input, max_codes)?;
    let mut bytes = Vec::with_capacity(codes.len() * 2);
    for c in codes {
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    Ok(DecodeOutcome {
        bytes,
        consumed: stats.consumed,
    })
}

/// Encode a slice of 13-bit glyph codes (`0x0000..=0x1FFE`) into a Namco 13-bit packed entry.
pub fn encode_namco_dict13_codes(codes: &[u16]) -> Result<Vec<u8>> {
    let total_bits = (codes.len() + 1) * NAMCO_DICT13_BITS;
    let mut out = vec![0u8; total_bits.div_ceil(8)];
    let mut bit_pos = 0usize;

    let mut push_13 = |v: u16| {
        for shift in (0..NAMCO_DICT13_BITS).rev() {
            if ((v >> shift) & 1) != 0 {
                out[bit_pos >> 3] |= 1u8 << (7 - (bit_pos & 7));
            }
            bit_pos += 1;
        }
    };

    for &c in codes {
        if c >= NAMCO_DICT13_EOS {
            return Err(Error::Malformed(format!(
                "namco_dict13_encode: code 0x{c:04X} exceeds 13-bit payload range 0x0000..=0x1FFE"
            )));
        }
        push_13(c);
    }
    push_13(NAMCO_DICT13_EOS);
    Ok(out)
}

/// Encode a little-endian `u16` byte buffer (`len % 2 == 0`, each `u16 <= 0x1FFE`) into a
/// Namco 13-bit packed entry.
pub fn encode_namco_dict13(data: &[u8]) -> Result<Vec<u8>> {
    if (data.len() & 1) != 0 {
        return Err(Error::Malformed(
            "namco_dict13_encode: input byte length must be even (little-endian u16 codes)".into(),
        ));
    }
    let mut codes = Vec::with_capacity(data.len() / 2);
    for &chunk in data.as_chunks::<2>().0 {
        codes.push(u16::from_le_bytes(chunk));
    }
    encode_namco_dict13_codes(&codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_namco_dict13_empty_and_sample() {
        // Retail A8MJ entry [4]: empty string = 0x1FFF + 3 zero bits = [0xFF, 0xF8]
        let empty = encode_namco_dict13_codes(&[]).expect("encode empty");
        assert_eq!(empty, vec![0xFF, 0xF8]);
        let (codes, stats) = decode_namco_dict13_codes(&empty, 64).expect("decode empty");
        assert!(codes.is_empty());
        assert_eq!(stats.consumed, 2);
        assert_eq!(stats.pad_bits, 3);

        // Retail A8MJ entry [0]: 08 d8 46 ff fe -> [0x011B, 0x008D] + 0x1FFF? Wait: test exact bytes
        let retail0 = [0x08u8, 0xD8, 0x46, 0xFF, 0xFE];
        let (c0, s0) = decode_namco_dict13_codes(&retail0, 64).expect("decode retail0");
        assert_eq!(s0.consumed, 5);
        assert_eq!(s0.code_count, 2);
        let reencoded = encode_namco_dict13_codes(&c0).expect("reencode");
        assert_eq!(reencoded, retail0);

        // Byte-level CLI roundtrip
        let mut raw = Vec::new();
        for c in [0u16, 1, 0x123, 0x1FFE, 0x0555] {
            raw.extend_from_slice(&c.to_le_bytes());
        }
        let enc = encode_namco_dict13(&raw).expect("encode bytes");
        let dec = decode_namco_dict13(&enc, NAMCO_DICT13_MAX_OUTPUT).expect("decode bytes");
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, raw);
    }

    #[test]
    fn rejects_nonzero_pad_bits() {
        // 0x1FFF followed by 0b001 instead of 0b000
        let bad = [0xFFu8, 0xF9];
        assert!(decode_namco_dict13_codes(&bad, 64).is_err());
    }
}
