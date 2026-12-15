//! Visual Impact `0x12345678`-prefixed headerless RNC Method 2 (`compress.visual-impact-rnc2`) codec.
//!
//! Clean-room reverse-engineered from *Harry Potter and the Order of the Phoenix* (`BJXE`,
//! Visual Impact / EA), where an IWRAM-relocated ARM VRAM-safe RNC2 decompressor (`FUN_080001c4`,
//! loaded by `FUN_0800d314` up to the `0x12345678` sentinel) decompresses headerless RNC Method 2
//! bitstreams prefixed in ROM by the 4-byte little-endian magic `0x12345678` (`78 56 34 12`).
//!
//! ## Wire Format
//! - `+0x00..+0x04`: 4-byte LE magic `0x12345678` (`[0x78, 0x56, 0x34, 0x12]`)
//! - `+0x04..`: headerless RNC Method 2 bitstream (interleaved MSB-first 8-bit bitbuffer with
//!   2 discarded initial bits, literal bytes, Huffman-coded match lengths `2..=263` and
//!   distances `1..=4096`, 4-bit literal runs of `(n + 3) * 4` bytes, terminated cleanly by
//!   the `1111 + 0x00 + 0` end-of-stream marker).

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

use crate::rnc2::{encode_rnc2, RNC2_HEADER_LEN};

/// 4-byte little-endian prefix magic (`0x12345678`) preceding Visual Impact headerless RNC2 streams.
pub const MAGIC_VISUAL_IMPACT_RNC2: [u8; 4] = [0x78, 0x56, 0x34, 0x12];

/// Fixed prefix length (`4` bytes).
pub const VISUAL_IMPACT_RNC2_HEADER_LEN: usize = 4;

/// Maximum accepted uncompressed payload size (`2 MiB`).
pub const VISUAL_IMPACT_RNC2_MAX_OUTPUT: usize = 0x0020_0000;

struct ViRnc2BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    r5: u16,
}

impl<'a> ViRnc2BitReader<'a> {
    fn new(src: &'a [u8]) -> Result<Self> {
        if src.is_empty() {
            return Err(Error::Truncated {
                offset: 0,
                needed: 1,
                available: 0,
            });
        }
        // Matches `ldrb r5, [r0], #1; adcs r5, r5, r5; adds r5, r5, r5` (skips top 2 bits).
        let b0 = u16::from(src[0]);
        let r5 = ((b0 << 1) | 1) << 1;
        Ok(Self { src, pos: 1, r5 })
    }

    #[inline]
    fn next_bit(&mut self) -> Result<u8> {
        self.r5 = (self.r5 & 0xFF) << 1;
        let mut bit = ((self.r5 >> 8) & 1) as u8;
        if (self.r5 & 0xFF) == 0 {
            if self.pos >= self.src.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: 1,
                    available: 0,
                });
            }
            let nb = u16::from(self.src[self.pos]);
            self.pos += 1;
            self.r5 = (nb << 1) | u16::from(bit);
            bit = ((self.r5 >> 8) & 1) as u8;
        }
        Ok(bit)
    }

    #[inline]
    fn read_byte(&mut self) -> Result<u8> {
        if self.pos >= self.src.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: 1,
                available: 0,
            });
        }
        let b = self.src[self.pos];
        self.pos += 1;
        Ok(b)
    }

    #[inline]
    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or(Error::InvalidField {
            what: "visual_impact_rnc2_lit_run_len",
            value: len as u64,
        })?;
        if end > self.src.len() {
            return Err(Error::Truncated {
                offset: self.pos,
                needed: len,
                available: self.src.len().saturating_sub(self.pos),
            });
        }
        let slice = &self.src[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}

/// Decode a raw headerless RNC Method 2 bitstream (without the 4-byte `0x12345678` prefix).
pub fn decode_visual_impact_rnc2_raw(
    input: &[u8],
    max_output: usize,
) -> Result<DecodeOutcome> {
    let limit = max_output.min(VISUAL_IMPACT_RNC2_MAX_OUTPUT);
    let mut reader = ViRnc2BitReader::new(input)?;
    let mut out = Vec::with_capacity(input.len().min(64 * 1024));

    loop {
        if reader.next_bit()? == 0 {
            if out.len() >= limit {
                return Err(Error::Malformed(format!(
                    "visual_impact_rnc2 output exceeds limit {limit}"
                )));
            }
            out.push(reader.read_byte()?);
            continue;
        }

        let length: usize;
        if reader.next_bit()? == 1 {
            // 11...
            if reader.next_bit()? == 0 {
                // 110: length 2, 8-bit distance
                let dist = usize::from(reader.read_byte()?) + 1;
                if dist > out.len() {
                    return Err(Error::Malformed(format!(
                        "visual_impact_rnc2 invalid backreference dist={dist} out={}",
                        out.len()
                    )));
                }
                if out.len().saturating_add(2) > limit {
                    return Err(Error::Malformed(format!(
                        "visual_impact_rnc2 output exceeds limit {limit}"
                    )));
                }
                for _ in 0..2 {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
                continue;
            }
            // 111...
            if reader.next_bit()? == 0 {
                length = 3;
            } else {
                let nb = reader.read_byte()?;
                if nb == 0 {
                    // Chunk boundary (`1`) or end-of-stream (`0`).
                    if reader.next_bit()? == 0 {
                        return Ok(DecodeOutcome {
                            bytes: out,
                            consumed: reader.pos,
                        });
                    }
                    continue;
                }
                length = usize::from(nb) + 8;
            }
        } else {
            // 10...
            let x = usize::from(reader.next_bit()?);
            let y = reader.next_bit()?;
            if y == 0 {
                length = x + 4;
            } else {
                let z = usize::from(reader.next_bit()?);
                let l = (x + 3) * 2 + z;
                if l == 9 {
                    // 4-bit literal run of `(n + 3) * 4` raw bytes.
                    let mut n = 0usize;
                    for _ in 0..4 {
                        n = (n << 1) | usize::from(reader.next_bit()?);
                    }
                    let lit_len = (n + 3) * 4;
                    if out.len().saturating_add(lit_len) > limit {
                        return Err(Error::Malformed(format!(
                            "visual_impact_rnc2 output exceeds limit {limit}"
                        )));
                    }
                    out.extend_from_slice(reader.read_bytes(lit_len)?);
                    continue;
                }
                length = l;
            }
        }

        // Decode Huffman-coded high nibble of back-reference distance (`0..=15`).
        let mut dhi: usize = 0;
        if reader.next_bit()? == 1 {
            dhi = usize::from(reader.next_bit()?);
            if reader.next_bit()? == 0 {
                if dhi == 0 {
                    dhi = 2 + usize::from(reader.next_bit()?);
                }
            } else {
                dhi = ((dhi << 1) | usize::from(reader.next_bit()?)) | 4;
                if reader.next_bit()? == 0 {
                    dhi = (dhi << 1) | usize::from(reader.next_bit()?);
                }
            }
        }
        let dlo = usize::from(reader.read_byte()?);
        let dist = ((dhi << 8) | dlo) + 1;
        if dist > out.len() {
            return Err(Error::Malformed(format!(
                "visual_impact_rnc2 invalid backreference dist={dist} out={}",
                out.len()
            )));
        }
        if out.len().saturating_add(length) > limit {
            return Err(Error::Malformed(format!(
                "visual_impact_rnc2 output exceeds limit {limit}"
            )));
        }
        for _ in 0..length {
            let b = out[out.len() - dist];
            out.push(b);
        }
    }
}

/// Decode a Visual Impact `0x12345678`-prefixed headerless RNC Method 2 stream.
pub fn decode_visual_impact_rnc2(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    if input.len() < VISUAL_IMPACT_RNC2_HEADER_LEN + 1 {
        return Err(Error::Truncated {
            offset: 0,
            needed: VISUAL_IMPACT_RNC2_HEADER_LEN + 1,
            available: input.len(),
        });
    }
    if input[..4] != MAGIC_VISUAL_IMPACT_RNC2 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_le_bytes(MAGIC_VISUAL_IMPACT_RNC2),
            found: u32::from_le_bytes([input[0], input[1], input[2], input[3]]),
        });
    }
    let outcome = decode_visual_impact_rnc2_raw(&input[4..], max_output)?;
    Ok(DecodeOutcome {
        bytes: outcome.bytes,
        consumed: 4 + outcome.consumed,
    })
}

/// Encode raw bytes into a `0x12345678`-prefixed Visual Impact headerless RNC Method 2 stream.
pub fn encode_visual_impact_rnc2(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > VISUAL_IMPACT_RNC2_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "visual_impact_rnc2_input_size",
            value: data.len() as u64,
        });
    }
    let full_rnc2 = encode_rnc2(data)?;
    let body = &full_rnc2[RNC2_HEADER_LEN..];
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&MAGIC_VISUAL_IMPACT_RNC2);
    out.extend_from_slice(body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_synthetic_patterns() {
        let mut payload = Vec::new();
        for i in 0..16u8 {
            payload.extend_from_slice(&[i, i.wrapping_mul(3), 0xAA, 0x55]);
        }
        payload.extend_from_slice(&[0x42u8; 200]);
        for i in 0..256u16 {
            payload.push((i & 0xFF) as u8);
            payload.push(((i * 7) & 0xFF) as u8);
        }
        let encoded = encode_visual_impact_rnc2(&payload).expect("encode");
        assert_eq!(&encoded[..4], &MAGIC_VISUAL_IMPACT_RNC2);
        let decoded =
            decode_visual_impact_rnc2(&encoded, VISUAL_IMPACT_RNC2_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.bytes, payload);
        assert_eq!(decoded.consumed, encoded.len());
    }

    #[test]
    fn rejects_bad_magic() {
        let bad = [0x00, 0x11, 0x22, 0x33, 0x00, 0x00];
        assert!(decode_visual_impact_rnc2(&bad, 1024).is_err());
    }
}
