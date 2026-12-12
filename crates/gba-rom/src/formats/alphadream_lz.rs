//! AlphaDream custom LZ77 + RLE + zero-interleave compression parser, decoder,
//! encoder, symmetric writer, and two-stage 0%-FP ROM scanner
//! (`compress.alphadream-lz`).
//!
//! Binary layout:
//! 1. **Variable-length uncompressed size header (1..=4 bytes):**
//!    - `b0 = src[0]`, `extra = b0 >> 6` (`0..=3` additional little-endian bytes).
//!    - `size_minus_1 = (b0 & 0x3F) + sum(src[1 + i] << (6 + 8 * i) for i in 0..extra)`.
//!    - `uncompressed_size = size_minus_1 + 1`.
//! 2. **Token stream loop** starting at `1 + extra`:
//!    - `cmd < 0x80`: read `b2`.
//!      - `cmd == 0x7F && b2 == 0xFF`: end-of-stream sentinel.
//!      - Otherwise: 2-byte LZ77 backreference with signed offset
//!        `disp = (((cmd & 0x03) << 8) | b2) - 0x400` (`-1024..=-1`) and
//!        `length = (cmd >> 2) + 2` (`2..=33`).
//!    - `cmd >= 0x80`: `count = (cmd & 0x1F) + 1` (`1..=32`), dispatched on `cmd & 0x60`:
//!      - `0x00` (`0x80..=0x9F`): literal run of `count` bytes.
//!      - `0x20` (`0xA0..=0xBF`): zero-interleaved literal run (`count` pairs of `0x00, byte`).
//!      - `0x40` (`0xC0..=0xDF`): RLE byte repeat (`val` repeated `count + 1` times).
//!      - `0x60` (`0xE0..=0xFF`): RLE zero repeat (`0x00` repeated `count` times;
//!        if `cmd == 0xFF`, read `ext` and emit `ext + 0x20` zeros).

use formatkit_core::{Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_ALPHADREAM_LZ};

/// Minimum uncompressed byte length accepted by the ROM scanner.
pub const MIN_SCAN_OUTPUT: usize = 16;
/// Maximum uncompressed byte length accepted by the decoder and scanner (`512 KiB`).
pub const MAX_OUTPUT: usize = 512 * 1024;
/// Minimum compressed byte length accepted by the ROM scanner.
pub const MIN_SCAN_COMPRESSED: usize = 16;
/// Minimum non-literal token count accepted by the ROM scanner.
pub const MIN_SCAN_NON_LITERAL_OPS: usize = 2;
/// Minimum sentinel-anchored probe hits required when ARM signatures are absent.
const MIN_PROBE_HITS: usize = 5;

/// ARM IWRAM decompressor signature (`teq r2, #0x7f; teqeq r3, #0xff`).
pub const ALPHADREAM_ARM_SIG: [u8; 8] = [0x7F, 0x00, 0x32, 0xE3, 0xFF, 0x00, 0x33, 0x03];

/// ARM uncompressed-size reader prologue signature.
pub const ALPHADREAM_HDR_SIG: [u8; 12] = [
    0x0A, 0x20, 0xD0, 0xE6, 0x22, 0x23, 0xA0, 0xE1, 0x02, 0x00, 0x80, 0xE0,
];

/// Parsed `compress.alphadream-lz` compressed stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlphaDreamLzStream {
    /// Raw encoded stream bytes (verbatim for exact byte-identical repacking).
    pub raw: Vec<u8>,
    /// Declared and verified uncompressed output size in bytes.
    pub uncompressed_size: usize,
    /// Number of non-literal tokens (LZ backreferences, RLE repeats, zero-interleave runs).
    pub non_literal_ops: usize,
    /// Exact consumed byte length (including the terminating `0x7F 0xFF` sentinel).
    pub consumed_end: usize,
}

impl AlphaDreamLzStream {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw uncompressed bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (_, _, _, decoded) = decode_inner(&self.raw, 1, MAX_OUTPUT, true, false)?;
        Ok(decoded.unwrap_or_default())
    }

    /// Compress raw bytes into an [`AlphaDreamLzStream`] using the reference encoder.
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let encoded = encode(data)?;
        parse(&encoded)
    }

    /// Serialize this stream back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Core AlphaDream LZ decoder.
///
/// Returns `(compressed_size, uncompressed_size, non_literal_ops, decoded_bytes)`.
fn decode_inner(
    buf: &[u8],
    min_out: usize,
    max_out: usize,
    emit_bytes: bool,
    limit_input: bool,
) -> Result<(usize, usize, usize, Option<Vec<u8>>)> {
    let n = buf.len();
    if n < 3 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 3,
            available: n,
        });
    }

    let b0 = buf[0];
    let extra = usize::from(b0 >> 6);
    if 1 + extra >= n {
        return Err(Error::Truncated {
            offset: 0,
            needed: 2 + extra,
            available: n,
        });
    }

    let mut sz = usize::from(b0 & 0x3F);
    let mut p = 1usize;
    let mut sh = 6u32;
    for _ in 0..extra {
        sz |= usize::from(buf[p]) << sh;
        p += 1;
        sh += 8;
    }
    let out_size = sz.checked_add(1).ok_or(Error::InvalidField {
        what: "alphadream-lz uncompressed size overflow",
        value: sz as u64,
    })?;
    if out_size < min_out || out_size > max_out {
        return Err(Error::InvalidField {
            what: "alphadream-lz uncompressed size",
            value: out_size as u64,
        });
    }

    let mut out = if emit_bytes {
        Vec::with_capacity(out_size)
    } else {
        Vec::new()
    };
    let mut out_len = 0usize;
    let mut non_lit = 0usize;
    let max_in = if limit_input {
        n.min(out_size.saturating_add(64))
    } else {
        n
    };

    while p < max_in {
        let cmd = buf[p];
        p += 1;

        if cmd < 0x80 {
            if p >= max_in {
                return Err(Error::Truncated {
                    offset: p,
                    needed: 1,
                    available: 0,
                });
            }
            let b2 = buf[p];
            p += 1;

            if cmd == 0x7F && b2 == 0xFF {
                if out_len == out_size {
                    return Ok((p, out_size, non_lit, emit_bytes.then_some(out)));
                }
                return Err(Error::InvalidField {
                    what: "alphadream-lz output length mismatch at EOF",
                    value: out_len as u64,
                });
            }

            let raw_disp = ((usize::from(cmd & 0x03)) << 8) | usize::from(b2);
            let back_dist = 0x400usize - raw_disp; // 1..=1024
            let length = usize::from(cmd >> 2) + 2; // 2..=33

            if back_dist > out_len || out_len + length > out_size {
                return Err(Error::InvalidField {
                    what: "alphadream-lz backreference bounds",
                    value: ((back_dist as u64) << 16) | (length as u64),
                });
            }
            if emit_bytes {
                for _ in 0..length {
                    let src_idx = out.len() - back_dist;
                    let byte = out[src_idx];
                    out.push(byte);
                }
            }
            out_len += length;
            non_lit += 1;
        } else {
            let mut cnt = usize::from(cmd & 0x1F) + 1;
            match cmd & 0x60 {
                0x00 => {
                    // Literal run: copy `cnt` bytes.
                    if p + cnt > max_in || out_len + cnt > out_size {
                        return Err(Error::Truncated {
                            offset: p,
                            needed: cnt,
                            available: max_in.saturating_sub(p),
                        });
                    }
                    if emit_bytes {
                        out.extend_from_slice(&buf[p..p + cnt]);
                    }
                    p += cnt;
                    out_len += cnt;
                }
                0x20 => {
                    // Zero-interleaved literal run: `cnt` pairs of (0x00, literal).
                    if p + cnt > max_in || out_len + 2 * cnt > out_size {
                        return Err(Error::Truncated {
                            offset: p,
                            needed: cnt,
                            available: max_in.saturating_sub(p),
                        });
                    }
                    if emit_bytes {
                        for &b in &buf[p..p + cnt] {
                            out.push(0);
                            out.push(b);
                        }
                    }
                    p += cnt;
                    out_len += 2 * cnt;
                    non_lit += 1;
                }
                0x40 => {
                    // RLE byte repeat: repeat `val` `cnt + 1` times.
                    if p >= max_in || out_len + cnt + 1 > out_size {
                        return Err(Error::Truncated {
                            offset: p,
                            needed: 1,
                            available: max_in.saturating_sub(p),
                        });
                    }
                    let val = buf[p];
                    p += 1;
                    if emit_bytes {
                        out.resize(out.len() + cnt + 1, val);
                    }
                    out_len += cnt + 1;
                    non_lit += 1;
                }
                _ => {
                    // 0x60: RLE zero repeat.
                    if cmd == 0xFF {
                        if p >= max_in {
                            return Err(Error::Truncated {
                                offset: p,
                                needed: 1,
                                available: 0,
                            });
                        }
                        cnt = usize::from(buf[p]) + 0x20;
                        p += 1;
                    }
                    if out_len + cnt > out_size {
                        return Err(Error::InvalidField {
                            what: "alphadream-lz zero-run overflow",
                            value: (out_len + cnt) as u64,
                        });
                    }
                    if emit_bytes {
                        out.resize(out.len() + cnt, 0);
                    }
                    out_len += cnt;
                    non_lit += 1;
                }
            }
        }
    }

    Err(Error::Truncated {
        offset: p,
        needed: 2,
        available: 0,
    })
}

/// Encode uncompressed bytes into a valid `compress.alphadream-lz` stream.
pub fn encode(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() > MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "alphadream-lz encode input length",
            value: raw.len() as u64,
        });
    }

    let sz = raw.len() - 1;
    let mut out = Vec::with_capacity(raw.len() + 8);
    if sz < 0x40 {
        out.push(sz as u8);
    } else if sz < 0x4000 {
        out.push((1 << 6) | (sz & 0x3F) as u8);
        out.push(((sz >> 6) & 0xFF) as u8);
    } else if sz < 0x40_0000 {
        out.push((2 << 6) | (sz & 0x3F) as u8);
        out.push(((sz >> 6) & 0xFF) as u8);
        out.push(((sz >> 14) & 0xFF) as u8);
    } else {
        out.push((3 << 6) | (sz & 0x3F) as u8);
        out.push(((sz >> 6) & 0xFF) as u8);
        out.push(((sz >> 14) & 0xFF) as u8);
        out.push(((sz >> 22) & 0xFF) as u8);
    }

    let n = raw.len();
    let mut i = 0usize;
    while i < n {
        if raw[i] == 0 {
            let mut j = i;
            while j < n && raw[j] == 0 && j - i < 287 {
                j += 1;
            }
            let run = j - i;
            if run <= 31 {
                out.push(0xE0 | (run - 1) as u8);
            } else {
                out.push(0xFF);
                out.push((run - 0x20) as u8);
            }
            i = j;
        } else {
            // Check for byte repeat run >= 3 (worth encoding as 2-byte RLE token).
            let val = raw[i];
            let mut r = i + 1;
            while r < n && raw[r] == val && r - i < 33 {
                r += 1;
            }
            if r - i >= 3 {
                let run = r - i; // 3..=33 -> count = run - 2 (1..=31) -> cmd = 0xC0 | (run - 2)
                out.push(0xC0 | (run - 2) as u8);
                out.push(val);
                i = r;
            } else {
                let mut j = i;
                while j < n && raw[j] != 0 && j - i < 32 {
                    // Stop literal run if a >= 3 byte repeat starts ahead.
                    if j > i && j + 2 < n && raw[j] == raw[j + 1] && raw[j] == raw[j + 2] {
                        break;
                    }
                    j += 1;
                }
                let run = j - i;
                out.push(0x80 | (run - 1) as u8);
                out.extend_from_slice(&raw[i..j]);
                i = j;
            }
        }
    }

    out.extend_from_slice(&[0x7F, 0xFF]);
    Ok(out)
}

/// Parse and strictly validate an AlphaDream LZ stream starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<AlphaDreamLzStream> {
    let (consumed, uncompressed_size, non_literal_ops, _) =
        decode_inner(slice, 1, MAX_OUTPUT, false, false)?;
    Ok(AlphaDreamLzStream {
        raw: slice[..consumed].to_vec(),
        uncompressed_size,
        non_literal_ops,
        consumed_end: consumed,
    })
}

/// Decode an AlphaDream LZ stream starting at `slice[0]` directly into uncompressed bytes.
pub fn decode(slice: &[u8]) -> Result<Vec<u8>> {
    let (_, _, _, decoded) = decode_inner(slice, 1, MAX_OUTPUT, true, false)?;
    Ok(decoded.unwrap_or_default())
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Scan a GBA ROM image for verified 0%-FP `compress.alphadream-lz` streams.
///
/// Stage 1 requires either the ARM IWRAM decompressor signature or at least 5
/// verified streams anchored immediately after `0x7F 0xFF` EOF sentinels.
/// Stage 2 performs a full 4-byte aligned sweep across the ROM.
pub fn scan_alphadream_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < MIN_SCAN_COMPRESSED {
        return Vec::new();
    }

    let has_sig = contains_subslice(rom, &ALPHADREAM_ARM_SIG)
        || contains_subslice(rom, &ALPHADREAM_HDR_SIG);

    if !has_sig {
        let mut probe_hits = 0usize;
        let mut pos = 0usize;
        while pos + 6 < n {
            let Some(rel) = rom[pos..].windows(2).position(|w| w == [0x7F, 0xFF]) else {
                break;
            };
            let idx = pos + rel;
            if idx + 6 >= n {
                break;
            }
            let cand = align_up_4(idx + 2);
            if cand < n {
                if let Ok((comp_len, uncomp_len, non_lit, _)) =
                    decode_inner(&rom[cand..], MIN_SCAN_OUTPUT, MAX_OUTPUT, false, true)
                {
                    if comp_len >= MIN_SCAN_COMPRESSED && non_lit >= 3 && comp_len < uncomp_len {
                        probe_hits += 1;
                        if probe_hits >= MIN_PROBE_HITS {
                            break;
                        }
                    }
                }
            }
            pos = idx + 2;
        }
        if probe_hits < MIN_PROBE_HITS {
            return Vec::new();
        }
    }

    let mut found = Vec::new();
    let mut pos = 0usize;
    while pos + 8 < n {
        if let Ok((comp_len, uncomp_len, non_lit, _)) =
            decode_inner(&rom[pos..], MIN_SCAN_OUTPUT, MAX_OUTPUT, false, true)
        {
            if comp_len >= MIN_SCAN_COMPRESSED
                && non_lit >= MIN_SCAN_NON_LITERAL_OPS
                && comp_len < uncomp_len
            {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_ALPHADREAM_LZ,
                    subkind: "stream",
                    offset: pos,
                    size: comp_len,
                });
                pos = align_up_4(pos + comp_len);
                continue;
            }
        }
        pos += 4;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_all_five_token_opcodes() {
        // Construct a synthetic stream exercising:
        // - 1-byte header: output size = 40 (sz = 39 = 0x27)
        // - Literal run (0x80 | 3 = 0x83): 4 bytes [0x11, 0x22, 0x33, 0x44] -> len=4
        // - Zero-interleaved literal (0xA0 | 1 = 0xA1): 2 bytes [0xAA, 0xBB] -> [0, AA, 0, BB], len=8
        // - RLE byte repeat (0xC0 | 2 = 0xC2): val=0x55 repeated 4 times -> len=12
        // - RLE zero short (0xE0 | 3 = 0xE3): 4 zeros -> len=16
        // - LZ77 backreference: disp=-16 (raw = 0x400 - 16 = 0x3F0 -> cmd_lo=3, b2=0xF0),
        //   length=4 (cmd_hi = (4-2)<<2 = 0x08 -> cmd = 0x0B) -> copies [0x11, 0x22, 0x33, 0x44], len=20
        // - RLE zero extended (0xFF, 0x00): 32 zeros -> Wait: let's make output size = 52 (sz = 51 = 0x33)
        let stream: Vec<u8> = vec![
            51, // 1-byte header: uncompressed_size = 52
            0x83, 0x11, 0x22, 0x33, 0x44, // 4 literals (out=4)
            0xA1, 0xAA, 0xBB, // zero-interleaved -> 00 AA 00 BB (out=8)
            0xC2, 0x55, // RLE 0x55 * 4 (out=12)
            0xE3, // RLE 0x00 * 4 (out=16)
            0x0B, 0xF0, // LZ77 disp=-16, len=4 -> 11 22 33 44 (out=20)
            0xFF, 0x00, // RLE 0x00 * 32 (out=52)
            0x7F, 0xFF, // EOF sentinel
        ];

        let parsed = parse(&stream).expect("parse synthetic stream");
        assert_eq!(parsed.uncompressed_size, 52);
        assert_eq!(parsed.non_literal_ops, 5);
        assert_eq!(parsed.consumed_end(), stream.len());
        assert_eq!(parsed.to_bytes().unwrap(), stream);

        let decoded = parsed.decode().expect("decode synthetic stream");
        let mut expected = vec![0x11, 0x22, 0x33, 0x44, 0x00, 0xAA, 0x00, 0xBB];
        expected.extend_from_slice(&[0x55; 4]);
        expected.extend_from_slice(&[0x00; 4]);
        expected.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]);
        expected.extend_from_slice(&[0x00; 32]);
        assert_eq!(decoded, expected);

        // Re-encode and decode back to identical payload
        let reenc = AlphaDreamLzStream::from_uncompressed(&decoded).unwrap();
        assert_eq!(reenc.decode().unwrap(), expected);
    }

    #[test]
    fn supports_overlapping_lz77_backreference() {
        // Output: [0xAB, 0xCD, 0xAB, 0xCD, 0xAB, 0xCD] (6 bytes, sz = 5)
        // disp = -2 -> raw = 0x400 - 2 = 0x3FE -> cmd_lo = 3, b2 = 0xFE
        // length = 4 -> cmd_hi = (4 - 2) << 2 = 0x08 -> cmd = 0x0B
        let stream = vec![5, 0x81, 0xAB, 0xCD, 0x0B, 0xFE, 0x7F, 0xFF];
        let decoded = decode(&stream).unwrap();
        assert_eq!(decoded, vec![0xAB, 0xCD, 0xAB, 0xCD, 0xAB, 0xCD]);
    }

    #[test]
    fn roundtrips_multi_byte_varint_headers() {
        for &size in &[1usize, 64, 65, 16_384, 16_385, 70_000] {
            let mut raw = vec![0u8; size];
            for (i, b) in raw.iter_mut().enumerate().step_by(37) {
                *b = ((i * 7) & 0xFF) as u8 | 1;
            }
            let encoded = encode(&raw).unwrap();
            let parsed = parse(&encoded).unwrap();
            assert_eq!(parsed.uncompressed_size, size);
            assert_eq!(parsed.decode().unwrap(), raw);
            assert_eq!(parsed.to_bytes().unwrap(), encoded);
        }
    }

    #[test]
    fn rejects_malformed_streams() {
        // Empty / too short
        assert!(parse(&[]).is_err());
        assert!(parse(&[0x00, 0x7F]).is_err());
        // Premature EOF (declares 10 bytes, emits 2)
        assert!(parse(&[9, 0x81, 0xAA, 0xBB, 0x7F, 0xFF]).is_err());
        // Out-of-bounds backreference (disp = -10 at out_len = 2)
        let bad_disp = 0x400usize - 10;
        let bad_cmd = ((bad_disp >> 8) as u8) | (2 << 2);
        let bad_b2 = (bad_disp & 0xFF) as u8;
        assert!(parse(&[15, 0x81, 0xAA, 0xBB, bad_cmd, bad_b2, 0x7F, 0xFF]).is_err());
        // Missing EOF sentinel
        assert!(parse(&[3, 0x83, 1, 2, 3, 4]).is_err());
    }

    #[test]
    fn scanner_gates_on_arm_signature_and_rejects_negative_rom() {
        // Build a compressible stream >= 16 bytes with >= 2 non-literal ops
        let mut payload = Vec::new();
        for i in 0..8u8 {
            payload.extend_from_slice(&[i + 1, i + 2, i + 3]);
            payload.extend_from_slice(&[0u8; 40]);
        }
        let encoded = encode(&payload).unwrap();
        assert!(encoded.len() >= MIN_SCAN_COMPRESSED);
        assert!(encoded.len() < payload.len());

        // Without ARM sig and with only 1 stream, scanner must return empty (0% FP gate)
        let mut neg_rom = vec![0xFFu8; 0x400];
        neg_rom[0x200..0x200 + encoded.len()].copy_from_slice(&encoded);
        assert!(scan_alphadream_lz(&neg_rom).is_empty());

        // With ARM sig present, scanner detects the stream cleanly
        let mut pos_rom = neg_rom.clone();
        pos_rom[0x100..0x100 + ALPHADREAM_ARM_SIG.len()].copy_from_slice(&ALPHADREAM_ARM_SIG);
        let hits = scan_alphadream_lz(&pos_rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_ALPHADREAM_LZ);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, encoded.len());
    }
}
