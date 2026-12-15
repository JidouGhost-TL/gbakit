//! Silicon Dreams / EA PackBits byte-RLE sprite codec (`silicon-dreams-rle`).
//!
//! Verified against retail *LEGO Soccer Mania (USA, Europe)* (`ALSE`, `19,635` streams,
//! `4.03 MiB`), where 99.8% of streams decompress to exact GBA OAM 4bpp sprite sizes
//! (`128, 256, 512, 1024, 2048, 4096` bytes).
//!
//! ## Stream Format
//! - Byte `0`: `mode: u8` (`0x01` or `0x02`; retail sprites use `0x02`).
//! - Byte `1..`: PackBits-style byte-RLE tokens:
//!   - `0x80` — end-of-stream terminator
//!   - `0x81..=0xFF` — repeat next byte `(ctrl & 0x7F)` times (`1..=127`)
//!   - `0x01..=0x7F` — copy next `ctrl` literal bytes (`1..=127`)
//!   - `0x00` — invalid
//! - Trailing alignment padding: `0..3` bytes of `0xCD` up to the next 4-byte boundary.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Default maximum decompressed output size (`256 KiB`).
pub const SILICON_DREAMS_RLE_MAX_OUTPUT: usize = 256 * 1024;

/// End-of-stream terminator control byte (`0x80`).
pub const SILICON_DREAMS_RLE_EOF: u8 = 0x80;

/// Alignment padding byte (`0xCD`) used by the Silicon Dreams linker/packer to pad to 4-byte
/// boundaries after the `0x80` terminator.
pub const SILICON_DREAMS_RLE_PAD: u8 = 0xCD;

/// Decode a Silicon Dreams PackBits byte-RLE stream (`0x01`/`0x02` header + RLE + `0x80` +
/// optional `0xCD` 4-byte alignment padding).
///
/// When `require_cd_align_pad` is `true`, any bytes between the `0x80` terminator and the next
/// 4-byte boundary MUST be `0xCD` (as emitted by the retail Silicon Dreams sprite packer).
pub fn decode_silicon_dreams_rle_opts(
    input: &[u8],
    max_output: usize,
    require_cd_align_pad: bool,
) -> Result<DecodeOutcome> {
    if input.len() < 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2,
            available: input.len(),
        });
    }
    let mode = input[0];
    if mode != 1 && mode != 2 {
        return Err(Error::InvalidField {
            what: "silicon_dreams_rle_mode",
            value: mode as u64,
        });
    }

    let mut out = Vec::new();
    let mut pos = 1usize;

    while pos < input.len() {
        let ctrl = input[pos];
        pos += 1;
        if ctrl == SILICON_DREAMS_RLE_EOF {
            let pad_end = (pos + 3) & !3;
            let consumed = if pad_end <= input.len()
                && input[pos..pad_end]
                    .iter()
                    .all(|&b| b == SILICON_DREAMS_RLE_PAD)
            {
                pad_end
            } else if require_cd_align_pad {
                return Err(Error::InvalidField {
                    what: "silicon_dreams_rle_pad",
                    value: pos as u64,
                });
            } else {
                pos
            };
            return Ok(DecodeOutcome {
                bytes: out,
                consumed,
            });
        } else if (ctrl & 0x80) != 0 {
            let count = (ctrl & 0x7F) as usize;
            if pos >= input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let val = input[pos];
            pos += 1;
            if out.len() + count > max_output {
                return Err(Error::ResourceLimit {
                    resource: "silicon_dreams_rle_output",
                    requested: (out.len() + count) as u64,
                    limit: max_output as u64,
                });
            }
            out.resize(out.len() + count, val);
        } else if ctrl > 0 {
            let count = ctrl as usize;
            if pos + count > input.len() {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: count,
                    available: input.len() - pos,
                });
            }
            if out.len() + count > max_output {
                return Err(Error::ResourceLimit {
                    resource: "silicon_dreams_rle_output",
                    requested: (out.len() + count) as u64,
                    limit: max_output as u64,
                });
            }
            out.extend_from_slice(&input[pos..pos + count]);
            pos += count;
        } else {
            return Err(Error::InvalidField {
                what: "silicon_dreams_rle_zero_ctrl",
                value: 0,
            });
        }
    }

    Err(Error::Truncated {
        offset: input.len(),
        needed: 1,
        available: 0,
    })
}

/// Decode a Silicon Dreams PackBits byte-RLE stream (strict `0xCD` 4-byte alignment padding).
pub fn decode_silicon_dreams_rle(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_silicon_dreams_rle_opts(input, max_output, true)
}

/// Encode raw bytes into a Silicon Dreams PackBits byte-RLE stream (`0x02` mode header,
/// `0x80` terminator, and `0xCD` padding to a 4-byte boundary).
pub fn encode_silicon_dreams_rle(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 8);
    out.push(2u8);

    let mut i = 0usize;
    while i < raw.len() {
        // Measure identical-byte run starting at `i` (capped at 127).
        let b = raw[i];
        let mut run = 1usize;
        while i + run < raw.len() && run < 127 && raw[i + run] == b {
            run += 1;
        }
        if run >= 3 {
            out.push(0x80 | (run as u8));
            out.push(b);
            i += run;
            continue;
        }

        // Accumulate a literal run until a >=3-byte repeat run or 127 bytes.
        let lit_start = i;
        while i < raw.len() && (i - lit_start) < 127 {
            let cur = raw[i];
            if i + 2 < raw.len() && raw[i + 1] == cur && raw[i + 2] == cur {
                break;
            }
            i += 1;
        }
        let lit_len = i - lit_start;
        out.push(lit_len as u8);
        out.extend_from_slice(&raw[lit_start..i]);
    }

    out.push(SILICON_DREAMS_RLE_EOF);
    while !out.len().is_multiple_of(4) {
        out.push(SILICON_DREAMS_RLE_PAD);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_sprite_and_arbitrary_data() {
        let mut raw = vec![0u8; 1024];
        for (i, b) in raw.iter_mut().enumerate() {
            if (200..400).contains(&i) {
                *b = 0x66;
            } else if (400..430).contains(&i) {
                *b = (i as u8).wrapping_mul(13);
            }
        }
        let enc = encode_silicon_dreams_rle(&raw);
        assert!(enc.len().is_multiple_of(4));
        assert!(enc.len() < raw.len());
        let dec = decode_silicon_dreams_rle(&enc, SILICON_DREAMS_RLE_MAX_OUTPUT).expect("decode");
        assert_eq!(dec.consumed, enc.len());
        assert_eq!(dec.bytes, raw);
    }

    #[test]
    fn roundtrip_empty_and_short() {
        for raw in [&b""[..], &b"A"[..], &b"AB"[..], &b"AAA"[..], &b"ABCD"[..]] {
            let enc = encode_silicon_dreams_rle(raw);
            let dec = decode_silicon_dreams_rle(&enc, 1024).expect("decode");
            assert_eq!(dec.consumed, enc.len());
            assert_eq!(dec.bytes, raw);
        }
    }

    #[test]
    fn rejects_zero_control_and_bad_pad() {
        assert!(decode_silicon_dreams_rle(&[2, 0x00, 0x80, 0xCD], 1024).is_err());
        assert!(decode_silicon_dreams_rle(&[2, 0x81, 0x44, 0x80], 1024).is_ok());
        assert!(decode_silicon_dreams_rle(&[2, 0x80, 0x00, 0x00], 1024).is_err());
    }
}
