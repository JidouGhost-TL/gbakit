//! Artoon `0x753x` GBA compression codec (`compress.artoon-pack`).
//!
//! Ghidra-verified on *Pinobee & Phoebee* (`AP6J`: `FUN_08000f0c` magic mask `0x7530` & jump table
//! at `0x0804e598`; Mode 4 `0x7534` `FUN_08000dc4` + `FUN_08000220`/`FUN_080002cc`; Mode 3
//! `0x7533` `FUN_08000c62` + `FUN_08000df8` + `FUN_08000e74`) and *Pinobee - Wings of Adventure*
//! (`APBE`).
//!
//! ## Stream Layout
//! - `+0x00..+0x02`: `u16 LE` magic (`0x7533` = Mode 3 split-plane RLE/ramp, `0x7534` = Mode 4
//!   Kosinski-variant LSB-first LZSS).
//! - `+0x02..+0x04`: `u16 LE` `data_offset` (`>= 8`; for Mode 4 typically `8`; for Mode 3 the
//!   flag-bitstream occupies `8..data_offset` and the literal/parameter byte stream starts at
//!   `data_offset`).
//! - `+0x04..+0x08`: `u32 LE` `header_uncompressed_size` (`0` for Mode 4, where the 24-bit
//!   big-endian uncompressed size is stored at `data_offset..data_offset+3`; exact even byte
//!   length for Mode 3).
//!
//! ### Mode 4 (`0x7534`) — Kosinski-Variant LSB-First LZSS
//! - `data_offset..data_offset+3`: 24-bit big-endian `uncompressed_size`.
//! - Bitstream: 8-bit LSB-first flag bytes pulled on demand (`bits_left` starts at 1, reloads 8
//!   bits on 0):
//!   - Bit `1`: literal byte.
//!   - Bit `0`, bit `0`: short match — 2 bits `b0, b1` -> `len = (b0 * 2 + b1) + 2` (`2..=5`),
//!     1 byte `d` -> `dist = 256 - d` (`1..=256`).
//!   - Bit `0`, bit `1`: long match — `u16 LE` `w`:
//!     - `w == 0x0000`: EOF sentinel.
//!     - `dist = 8192 - (w >> 3)` (`1..=8192`).
//!     - If `(w & 7) != 0`: `len = (w & 7) + 2` (`3..=9`).
//!     - Else: read 1 byte `ext`, `len = ext + 1` (`1..=256`).
//!
//! ### Mode 3 (`0x7533`) — Split-Plane 16-Bit Bitflag RLE / Linear Ramp
//! - Decodes `uncompressed_size / 2` low bytes (plane 0) then `uncompressed_size / 2` high bytes
//!   (plane 1) of a 16-bit halfword buffer:
//!   - Bit `0`: literal byte `v`.
//!   - Bit `1`, bit `0`: RLE run — read `v`, `count`, emit `count + 1` copies of `v`.
//!   - Bit `1`, bit `1`: linear ramp — read `start`, `end` (`start != end`), step by `+1` if
//!     `start < end` else `-1` inclusively from `start` to `end`.

#![forbid(unsafe_code)]

use formatkit_codec::DecodeOutcome;
use formatkit_core::{u16_at, u32_at, Error, Result};

/// Minimum 8-byte Artoon `0x753x` container header length.
pub const ARTOON_PACK_HEADER_LEN: usize = 8;

/// Default maximum uncompressed output size accepted (2 MiB).
pub const ARTOON_PACK_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Magic word for Mode 3 (split-plane 16-bit bitflag RLE / linear ramp).
pub const MAGIC_ARTOON_MODE3: u16 = 0x7533;

/// Magic word for Mode 4 (Kosinski-variant LSB-first LZSS).
pub const MAGIC_ARTOON_MODE4: u16 = 0x7534;

/// Supported Artoon `0x753x` compression modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtoonPackMode {
    /// `0x7533`: Split-plane 16-bit bitflag literal / RLE / linear-ramp codec.
    Mode3SplitRle,
    /// `0x7534`: Kosinski-variant LSB-first LZSS with 24-bit BE size & `0x0000` EOF sentinel.
    Mode4Lzss,
}

impl ArtoonPackMode {
    /// Canonical short label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mode3SplitRle => "artoon-mode3",
            Self::Mode4Lzss => "artoon-mode4-lz",
        }
    }
}

/// Parsed Artoon `0x753x` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtoonPackHeader {
    /// Compression mode (`0x7533` or `0x7534`).
    pub mode: ArtoonPackMode,
    /// Byte offset from stream start to the payload / byte stream (`>= 8`).
    pub data_offset: usize,
    /// Expected uncompressed output length in bytes.
    pub uncompressed_size: usize,
}

/// Decode statistics for an Artoon `0x753x` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtoonPackStats {
    /// Parsed header.
    pub header: ArtoonPackHeader,
    /// Exact compressed bytes consumed from stream start.
    pub consumed: usize,
    /// Decompressed output byte length.
    pub output_len: usize,
}

/// Parse an Artoon `0x7533` / `0x7534` header at `input[0]`.
pub fn parse_artoon_pack_header(input: &[u8]) -> Result<ArtoonPackHeader> {
    if input.len() < ARTOON_PACK_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: ARTOON_PACK_HEADER_LEN,
            available: input.len(),
        });
    }
    let magic = u16_at(input, 0)?;
    let data_offset = usize::from(u16_at(input, 2)?);
    let hdr_uncomp = u32_at(input, 4)? as usize;

    if data_offset < ARTOON_PACK_HEADER_LEN || data_offset > input.len() {
        return Err(Error::Malformed(
            "artoon_pack_data_offset: data_offset out of range".into(),
        ));
    }

    match magic {
        MAGIC_ARTOON_MODE3 => {
            if hdr_uncomp == 0 || (hdr_uncomp & 1) != 0 || hdr_uncomp > ARTOON_PACK_MAX_OUTPUT {
                return Err(Error::Malformed(
                    "artoon_mode3_size: invalid uncompressed size".into(),
                ));
            }
            if data_offset == ARTOON_PACK_HEADER_LEN {
                return Err(Error::Malformed(
                    "artoon_mode3_flags: empty flag bitstream".into(),
                ));
            }
            Ok(ArtoonPackHeader {
                mode: ArtoonPackMode::Mode3SplitRle,
                data_offset,
                uncompressed_size: hdr_uncomp,
            })
        }
        MAGIC_ARTOON_MODE4 => {
            if hdr_uncomp != 0 {
                return Err(Error::Malformed(
                    "artoon_mode4_hdr_size: expected 0 in header u32[1]".into(),
                ));
            }
            if data_offset + 3 > input.len() {
                return Err(Error::Truncated {
                    offset: data_offset,
                    needed: 3,
                    available: input.len().saturating_sub(data_offset),
                });
            }
            let uncomp = (usize::from(input[data_offset]) << 16)
                | (usize::from(input[data_offset + 1]) << 8)
                | usize::from(input[data_offset + 2]);
            if uncomp == 0 || uncomp > ARTOON_PACK_MAX_OUTPUT {
                return Err(Error::Malformed(
                    "artoon_mode4_size: invalid 24-bit BE uncompressed size".into(),
                ));
            }
            Ok(ArtoonPackHeader {
                mode: ArtoonPackMode::Mode4Lzss,
                data_offset,
                uncompressed_size: uncomp,
            })
        }
        _ => Err(Error::Malformed(format!(
            "artoon_pack_magic: expected 0x7533 or 0x7534, got 0x{magic:04X}"
        ))),
    }
}

/// Fast header check for an Artoon `0x7533` / `0x7534` stream.
#[must_use]
pub fn detect_artoon_pack(input: &[u8]) -> bool {
    parse_artoon_pack_header(input).is_ok()
}

fn decode_mode4(input: &[u8], hdr: ArtoonPackHeader) -> Result<(Vec<u8>, usize)> {
    let mut p = hdr.data_offset + 3;
    let mut out = Vec::with_capacity(hdr.uncompressed_size);
    let mut bits_left: u8 = 1;
    let mut flags: u8 = 0;

    let next_bit = |p: &mut usize, bits_left: &mut u8, flags: &mut u8| -> Result<u8> {
        *bits_left -= 1;
        if *bits_left == 0 {
            if *p >= input.len() {
                return Err(Error::Truncated {
                    offset: *p,
                    needed: 1,
                    available: 0,
                });
            }
            *flags = input[*p];
            *p += 1;
            *bits_left = 8;
        }
        let b = *flags & 1;
        *flags >>= 1;
        Ok(b)
    };

    loop {
        if next_bit(&mut p, &mut bits_left, &mut flags)? == 1 {
            if p >= input.len() {
                return Err(Error::Truncated {
                    offset: p,
                    needed: 1,
                    available: 0,
                });
            }
            if out.len() >= hdr.uncompressed_size {
                return Err(Error::Malformed(
                    "artoon_mode4_overflow: literal exceeds uncompressed size".into(),
                ));
            }
            out.push(input[p]);
            p += 1;
            continue;
        }

        let (dist, len) = if next_bit(&mut p, &mut bits_left, &mut flags)? == 0 {
            let b0 = usize::from(next_bit(&mut p, &mut bits_left, &mut flags)?);
            let b1 = usize::from(next_bit(&mut p, &mut bits_left, &mut flags)?);
            let length = (b0 * 2 + b1) + 2;
            if p >= input.len() {
                return Err(Error::Truncated {
                    offset: p,
                    needed: 1,
                    available: 0,
                });
            }
            let dist = 256usize - usize::from(input[p]);
            p += 1;
            (dist, length)
        } else {
            if p + 2 > input.len() {
                return Err(Error::Truncated {
                    offset: p,
                    needed: 2,
                    available: input.len().saturating_sub(p),
                });
            }
            let w = u16::from_le_bytes([input[p], input[p + 1]]);
            p += 2;
            if w == 0 {
                break;
            }
            let dist = 8192usize - usize::from(w >> 3);
            let lo = usize::from(w & 7);
            let length = if lo != 0 {
                lo + 2
            } else {
                if p >= input.len() {
                    return Err(Error::Truncated {
                        offset: p,
                        needed: 1,
                        available: 0,
                    });
                }
                let ext = usize::from(input[p]);
                p += 1;
                ext + 1
            };
            (dist, length)
        };

        if dist == 0 || dist > out.len() {
            return Err(Error::Malformed(
                "artoon_mode4_dist: back-reference distance exceeds output".into(),
            ));
        }
        if out.len() + len > hdr.uncompressed_size {
            return Err(Error::Malformed(
                "artoon_mode4_overflow: match exceeds uncompressed size".into(),
            ));
        }
        for _ in 0..len {
            let b = out[out.len() - dist];
            out.push(b);
        }
    }

    if out.len() != hdr.uncompressed_size {
        return Err(Error::Malformed(format!(
            "artoon_mode4_len_mismatch: decoded {} bytes, expected {}",
            out.len(),
            hdr.uncompressed_size
        )));
    }

    Ok((out, p))
}

fn decode_mode3(input: &[u8], hdr: ArtoonPackHeader) -> Result<(Vec<u8>, usize)> {
    let half_count = hdr.uncompressed_size / 2;
    let flag_bytes = hdr.data_offset - ARTOON_PACK_HEADER_LEN;
    let max_bits = flag_bytes * 8;
    let mut bit_pos: usize = 0;
    let mut byte_pos: usize = 0;
    let mut out = vec![0u8; hdr.uncompressed_size];

    let next_bit = |bit_pos: &mut usize| -> Result<u8> {
        if *bit_pos >= max_bits {
            return Err(Error::Malformed(
                "artoon_mode3_bits_eof: flag bitstream exhausted".into(),
            ));
        }
        let b = (input[ARTOON_PACK_HEADER_LEN + (*bit_pos >> 3)] >> (*bit_pos & 7)) & 1;
        *bit_pos += 1;
        Ok(b)
    };

    let next_byte = |byte_pos: &mut usize| -> Result<u8> {
        let idx = hdr.data_offset + *byte_pos;
        if idx >= input.len() {
            return Err(Error::Truncated {
                offset: idx,
                needed: 1,
                available: 0,
            });
        }
        *byte_pos += 1;
        Ok(input[idx])
    };

    for plane in 0..2 {
        let mut i = 0usize;
        while i < half_count {
            if next_bit(&mut bit_pos)? == 0 {
                let v = next_byte(&mut byte_pos)?;
                out[i * 2 + plane] = v;
                i += 1;
            } else if next_bit(&mut bit_pos)? == 0 {
                let v = next_byte(&mut byte_pos)?;
                let cnt = usize::from(next_byte(&mut byte_pos)?);
                let run = cnt + 1;
                if i + run > half_count {
                    return Err(Error::Malformed(
                        "artoon_mode3_rle_overflow: run exceeds plane length".into(),
                    ));
                }
                for _ in 0..run {
                    out[i * 2 + plane] = v;
                    i += 1;
                }
            } else {
                let start = next_byte(&mut byte_pos)?;
                let end = next_byte(&mut byte_pos)?;
                if start == end {
                    return Err(Error::Malformed(
                        "artoon_mode3_ramp_degenerate: start == end".into(),
                    ));
                }
                let step: i16 = if start < end { 1 } else { -1 };
                let mut cur = i16::from(start);
                let target = i16::from(end);
                loop {
                    if i >= half_count {
                        return Err(Error::Malformed(
                            "artoon_mode3_ramp_overflow: ramp exceeds plane length".into(),
                        ));
                    }
                    out[i * 2 + plane] = cur as u8;
                    i += 1;
                    if cur == target {
                        break;
                    }
                    cur += step;
                }
            }
        }
    }

    let used_flag_bytes = bit_pos.div_ceil(8);
    if flag_bytes < used_flag_bytes || flag_bytes > used_flag_bytes + 8 {
        return Err(Error::Malformed(
            "artoon_mode3_flag_padding: unexpected unused bytes in flag section".into(),
        ));
    }
    if input[ARTOON_PACK_HEADER_LEN + used_flag_bytes..hdr.data_offset]
        .iter()
        .any(|&b| b != 0)
    {
        return Err(Error::Malformed(
            "artoon_mode3_flag_padding: non-zero byte in flag section tail".into(),
        ));
    }

    Ok((out, hdr.data_offset + byte_pos))
}

/// Decode an Artoon `0x7533` / `0x7534` compressed stream and return decode statistics.
pub fn decode_artoon_pack_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, ArtoonPackStats)> {
    let hdr = parse_artoon_pack_header(input)?;
    if hdr.uncompressed_size > max_output {
        return Err(Error::ResourceLimit {
            resource: "artoon_pack_max_output",
            requested: hdr.uncompressed_size as u64,
            limit: max_output as u64,
        });
    }
    let (bytes, consumed) = match hdr.mode {
        ArtoonPackMode::Mode3SplitRle => decode_mode3(input, hdr)?,
        ArtoonPackMode::Mode4Lzss => decode_mode4(input, hdr)?,
    };
    let output_len = bytes.len();
    let stats = ArtoonPackStats {
        header: hdr,
        consumed,
        output_len,
    };
    Ok((DecodeOutcome { bytes, consumed }, stats))
}

/// Decode an Artoon `0x7533` / `0x7534` compressed stream.
pub fn decode_artoon_pack(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_artoon_pack_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Encode raw bytes as an Artoon Mode 4 (`0x7534`) Kosinski-variant LSB-first LZSS stream.
pub fn encode_artoon_pack(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > ARTOON_PACK_MAX_OUTPUT {
        return Err(Error::ResourceLimit {
            resource: "artoon_pack_encode_size",
            requested: data.len() as u64,
            limit: ARTOON_PACK_MAX_OUTPUT as u64,
        });
    }

    let mut out = Vec::with_capacity(data.len() + 16);
    out.extend_from_slice(&MAGIC_ARTOON_MODE4.to_le_bytes());
    out.extend_from_slice(&(ARTOON_PACK_HEADER_LEN as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    // 24-bit big-endian uncompressed size
    out.push(((data.len() >> 16) & 0xFF) as u8);
    out.push(((data.len() >> 8) & 0xFF) as u8);
    out.push((data.len() & 0xFF) as u8);

    let mut flag_idx = out.len();
    let mut flag_byte: u8 = 0;
    let mut flag_bits: u8 = 0;
    let mut has_flag = false;

    let push_bit = |bit: u8,
                    out: &mut Vec<u8>,
                    flag_idx: &mut usize,
                    flag_byte: &mut u8,
                    flag_bits: &mut u8,
                    has_flag: &mut bool| {
        if !*has_flag || *flag_bits == 8 {
            if *has_flag {
                out[*flag_idx] = *flag_byte;
            }
            *flag_idx = out.len();
            out.push(0);
            *flag_byte = 0;
            *flag_bits = 0;
            *has_flag = true;
        }
        if bit != 0 {
            *flag_byte |= 1u8 << *flag_bits;
        }
        *flag_bits += 1;
    };

    let mut pos = 0usize;
    while pos < data.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = pos.min(8192);
        let max_len = (data.len() - pos).min(256);

        if max_len >= 2 && max_dist > 0 {
            for dist in 1..=max_dist {
                if data[pos - dist] != data[pos] {
                    continue;
                }
                let mut l = 1usize;
                while l < max_len && data[pos - dist + l] == data[pos + l] {
                    l += 1;
                }
                let valid = (dist <= 256 && l >= 2) || l >= 3;
                if valid && l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if l == max_len {
                        break;
                    }
                }
            }
        }

        if (2..=5).contains(&best_len) && best_dist <= 256 {
            push_bit(0, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
            push_bit(0, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
            let enc_len = best_len - 2;
            push_bit(
                ((enc_len >> 1) & 1) as u8,
                &mut out,
                &mut flag_idx,
                &mut flag_byte,
                &mut flag_bits,
                &mut has_flag,
            );
            push_bit(
                (enc_len & 1) as u8,
                &mut out,
                &mut flag_idx,
                &mut flag_byte,
                &mut flag_bits,
                &mut has_flag,
            );
            out.push((256 - best_dist) as u8);
            pos += best_len;
        } else if best_len >= 3 {
            push_bit(0, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
            push_bit(1, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
            let dist_field = (8192 - best_dist) as u16;
            if best_len <= 9 {
                let w = (dist_field << 3) | ((best_len - 2) as u16);
                out.extend_from_slice(&w.to_le_bytes());
            } else {
                let w = dist_field << 3;
                out.extend_from_slice(&w.to_le_bytes());
                out.push((best_len - 1) as u8);
            }
            pos += best_len;
        } else {
            push_bit(1, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
            out.push(data[pos]);
            pos += 1;
        }
    }

    // EOF sentinel: bits `0, 1`, followed by `u16 LE 0x0000`
    push_bit(0, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
    push_bit(1, &mut out, &mut flag_idx, &mut flag_byte, &mut flag_bits, &mut has_flag);
    out.extend_from_slice(&0u16.to_le_bytes());
    if has_flag {
        out[flag_idx] = flag_byte;
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mode4_lzss() {
        let mut src = Vec::new();
        for i in 0..512u32 {
            src.push(((i * 7) & 0xFF) as u8);
        }
        src.extend(std::iter::repeat_n(0x42u8, 120));
        src.extend_from_slice(&[1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4]);

        let encoded = encode_artoon_pack(&src).expect("encode");
        assert!(detect_artoon_pack(&encoded));
        let (outcome, stats) =
            decode_artoon_pack_with_stats(&encoded, ARTOON_PACK_MAX_OUTPUT).expect("decode");
        assert_eq!(outcome.bytes, src);
        assert_eq!(outcome.consumed, encoded.len());
        assert_eq!(stats.header.mode, ArtoonPackMode::Mode4Lzss);
    }

    #[test]
    fn decode_mode3_split_plane_rle_and_ramp() {
        // Construct a 6-halfword (12-byte) Mode 3 stream:
        // Low plane:  [0x10, 0x20, 0x20, 0x20, 0x01, 0x02] -> lit 0x10 (0), RLE 0x20 x3 (1,0), ramp 1..=2 (1,1)
        // High plane: [0x05, 0x04, 0x03, 0x03, 0x03, 0x09] -> ramp 5..=3 (1,1), RLE 0x03 x2 (1,0), lit 0x09 (0)
        let bits: [u8; 10] = [0, 1, 0, 1, 1, 1, 1, 1, 0, 0];
        let mut flag_bytes = [0u8; 4]; // 4-byte aligned flag section
        for (i, &b) in bits.iter().enumerate() {
            if b != 0 {
                flag_bytes[i >> 3] |= 1u8 << (i & 7);
            }
        }
        let mut stream = Vec::new();
        stream.extend_from_slice(&MAGIC_ARTOON_MODE3.to_le_bytes());
        stream.extend_from_slice(&12u16.to_le_bytes()); // data_offset = 8 + 4
        stream.extend_from_slice(&12u32.to_le_bytes()); // uncompressed_size = 12
        stream.extend_from_slice(&flag_bytes);
        stream.extend_from_slice(&[
            0x10, // lit
            0x20, 0x02, // RLE count=2 -> 3 bytes
            0x01, 0x02, // ramp 1..=2
            0x05, 0x03, // ramp 5..=3
            0x03, 0x01, // RLE count=1 -> 2 bytes
            0x09, // lit
        ]);

        let (outcome, stats) =
            decode_artoon_pack_with_stats(&stream, ARTOON_PACK_MAX_OUTPUT).expect("decode mode3");
        assert_eq!(stats.header.mode, ArtoonPackMode::Mode3SplitRle);
        assert_eq!(outcome.consumed, stream.len());
        assert_eq!(
            outcome.bytes,
            vec![0x10, 0x05, 0x20, 0x04, 0x20, 0x03, 0x20, 0x03, 0x01, 0x03, 0x02, 0x09]
        );
    }

    #[test]
    fn rejects_invalid_magic_and_truncated_stream() {
        assert!(!detect_artoon_pack(&[0x00, 0x00, 0x08, 0x00, 0, 0, 0, 0]));
        let encoded = encode_artoon_pack(b"hello world hello world").expect("encode");
        assert!(decode_artoon_pack(&encoded[..encoded.len() - 2], ARTOON_PACK_MAX_OUTPUT).is_err());
    }
}
