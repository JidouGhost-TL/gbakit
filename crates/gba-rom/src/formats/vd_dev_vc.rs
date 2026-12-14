//! Velez & Dubail (VD-Dev) `"VC"` escape-coded / Elias-gamma LZ77+RLE compression
//! parser, decoder, reference encoder, symmetric writer, and 0%-FP ROM scanner
//! (`compress.vd-dev-vc`).
//!
//! ## Ghidra Verification
//! Verified directly from retail VD-Dev GBA decompilations and Thumb disassembly:
//! - *V-Rally 3* (`AVRE-r0-5818fa74fdcacf39`): `FUN_08004054` (magic check `'V'`, `'C'`,
//!   even-size check) -> `FUN_080040d8` (ARM veneer -> Thumb decompressor @ `0x080040e4`).
//! - *Driv3r* (`B3RE-r0-86dbaa89aaaad0ae`): `FUN_08244ab4` -> `FUN_08254348`.
//! - *Asterix & Obelix XXL* (`BLXP-r0-4720f372880d5f69`): `FUN_08000a78` -> `FUN_08458f3c`.
//! - Also verified on *Stuntman* (`AUXE`), *2 in 1 - V-Rally 3 + Stuntman* (`BCSP`), and
//!   *2 in 1 - Asterix & Obelix - Bash Them All! + Asterix & Obelix XXL* (`B2AP`).
//!
//! ## Binary Layout (little-endian header, MSB-first bitstream)
//! - `+0x00..+0x02`: magic `b"VC"` (`0x56, 0x43`)
//! - `+0x02..+0x06`: `uncompressed_size: u32 LE` (even, `> 0`)
//! - `+0x06`: `escape_bits: u8` (`0..=9`):
//!   - `0`: raw uncompressed stream (`uncompressed_size` bytes starting at `+0x07`)
//!   - `1..=8`: escape-prefix LZ77+RLE with initial `escape_code = src[7]` (`< 1 << escape_bits`),
//!     MSB-first bitstream starting at `+0x08`
//!   - `9`: 1-bit flag LZ77+RLE (`0` = 8-bit literal, `1` = match/RLE), MSB-first bitstream
//!     starting at `+0x07`

use formatkit_core::{u32_at, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_VD_DEV_VC};

/// 2-byte ASCII magic for Velez & Dubail `"VC"` compressed streams.
pub const VC_MAGIC: &[u8; 2] = b"VC";
/// Minimum header size in bytes (`"VC"` + `u32` size + `u8` mode).
pub const MIN_HEADER_LEN: usize = 7;
/// Maximum uncompressed size accepted (`4 MiB`).
pub const MAX_OUTPUT_SIZE: usize = 4 * 1024 * 1024;
/// Minimum uncompressed size accepted by the ROM scanner.
pub const MIN_SCAN_OUTPUT_SIZE: usize = 64;
/// Minimum compressed byte length accepted by the ROM scanner.
pub const MIN_SCAN_COMPRESSED_SIZE: usize = 24;
/// Minimum non-literal operations (LZ77 matches or RLE fills) required by the ROM scanner.
pub const MIN_SCAN_NON_LITERAL_OPS: usize = 2;
/// Minimum number of valid compressed `"VC"` streams required in a ROM (`0%` FP guard).
pub const MIN_SCAN_STREAMS: usize = 3;

/// Parsed Velez & Dubail `"VC"` compressed stream (`compress.vd-dev-vc`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdDevVcStream {
    /// Raw encoded stream bytes (`0..consumed_end`) preserved verbatim for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Declared and verified uncompressed byte length.
    pub uncompressed_size: usize,
    /// Codec mode (`0` = raw, `1..=8` = escape-prefix bits, `9` = 1-bit flag).
    pub escape_bits: u8,
    /// Initial escape prefix code (only used when `1..=8`).
    pub initial_escape: Option<u8>,
    /// Number of non-literal operations (LZ77 backreferences + RLE fills) decoded.
    pub non_literal_ops: usize,
    /// Exact consumed byte length in the source slice.
    pub consumed_end: usize,
}

impl VdDevVcStream {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into raw uncompressed bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (_, _, _, decoded) = decode_inner(&self.raw, MAX_OUTPUT_SIZE, true)?;
        Ok(decoded.unwrap_or_default())
    }

    /// Compress raw even-length bytes into a [`VdDevVcStream`] using mode 9 (1-bit flag LZ77+RLE).
    pub fn from_uncompressed(data: &[u8]) -> Result<Self> {
        let encoded = encode(data)?;
        parse(&encoded)
    }

    /// Serialize this stream back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

struct BitReader<'a> {
    buf: &'a [u8],
    pos: usize,
    bit_pos: u8,
}

impl<'a> BitReader<'a> {
    const fn new(buf: &'a [u8], start: usize) -> Self {
        Self {
            buf,
            pos: start,
            bit_pos: 0,
        }
    }

    #[inline]
    fn read_bits(&mut self, mut count: u8) -> Result<u32> {
        let mut val: u32 = 0;
        while count > 0 {
            if self.pos >= self.buf.len() {
                return Err(Error::Truncated {
                    offset: self.pos,
                    needed: self.pos + 1,
                    available: self.buf.len(),
                });
            }
            let avail = 8 - self.bit_pos;
            let take = count.min(avail);
            let shift = avail - take;
            let mask = (1u16 << take) - 1;
            let bits = ((self.buf[self.pos] >> shift) as u16 & mask) as u32;
            val = (val << take) | bits;
            self.bit_pos += take;
            if self.bit_pos == 8 {
                self.bit_pos = 0;
                self.pos += 1;
            }
            count -= take;
        }
        Ok(val)
    }

    #[inline]
    fn read_gamma(&mut self) -> Result<usize> {
        let mut k: u8 = 0;
        while self.read_bits(1)? == 1 {
            k += 1;
            if k > 24 {
                return Err(Error::InvalidField {
                    what: "VD-Dev VC Elias-gamma prefix overflow",
                    value: k as u64,
                });
            }
        }
        if k == 0 {
            return Ok(1);
        }
        let tail = self.read_bits(k)? as usize;
        Ok((1usize << k) | tail)
    }

    #[inline]
    const fn consumed_bytes(&self) -> usize {
        if self.bit_pos > 0 {
            self.pos + 1
        } else {
            self.pos
        }
    }
}

/// Core VD-Dev `"VC"` decoder.
///
/// Returns `(consumed_bytes, uncompressed_size, non_literal_ops, optional_decoded_bytes)`.
fn decode_inner(
    buf: &[u8],
    max_output: usize,
    keep_output: bool,
) -> Result<(usize, usize, usize, Option<Vec<u8>>)> {
    if buf.len() < MIN_HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_HEADER_LEN,
            available: buf.len(),
        });
    }
    if &buf[0..2] != VC_MAGIC {
        return Err(Error::InvalidField {
            what: "VD-Dev VC magic mismatch",
            value: u16::from_le_bytes([buf[0], buf[1]]) as u64,
        });
    }

    let out_len = u32_at(buf, 2)? as usize;
    if out_len == 0 || (out_len & 1) != 0 || out_len > max_output {
        return Err(Error::InvalidField {
            what: "VD-Dev VC uncompressed size must be positive, even, and <= 4 MiB",
            value: out_len as u64,
        });
    }

    let esc_bits = buf[6];
    if esc_bits > 9 {
        return Err(Error::InvalidField {
            what: "VD-Dev VC escape_bits out of range (0..=9)",
            value: esc_bits as u64,
        });
    }

    if esc_bits == 0 {
        let end = MIN_HEADER_LEN
            .checked_add(out_len)
            .ok_or(Error::InvalidField {
                what: "VD-Dev VC raw length overflow",
                value: out_len as u64,
            })?;
        if end > buf.len() {
            return Err(Error::Truncated {
                offset: MIN_HEADER_LEN,
                needed: end,
                available: buf.len(),
            });
        }
        let out = if keep_output {
            Some(buf[MIN_HEADER_LEN..end].to_vec())
        } else {
            None
        };
        return Ok((end, out_len, 0, out));
    }

    let mut pos = MIN_HEADER_LEN;
    let mut esc_code: u32 = 0;
    if (1..=8).contains(&esc_bits) {
        if pos >= buf.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: pos + 1,
                available: buf.len(),
            });
        }
        esc_code = buf[pos] as u32;
        if esc_code >= (1u32 << esc_bits) {
            return Err(Error::InvalidField {
                what: "VD-Dev VC initial escape code exceeds escape_bits range",
                value: esc_code as u64,
            });
        }
        pos += 1;
    }

    let mut reader = BitReader::new(buf, pos);
    // We always need the output buffer to serve LZ77 backreferences.
    let mut out = Vec::with_capacity(out_len.min(256 * 1024));
    let mut non_literal_ops: usize = 0;

    if esc_bits == 9 {
        while out.len() < out_len {
            if reader.read_bits(1)? == 0 {
                out.push(reader.read_bits(8)? as u8);
            } else {
                let mlen = reader.read_gamma()? + 1;
                if mlen == 2 {
                    if reader.read_bits(1)? == 0 {
                        let dist = reader.read_bits(8)? as usize + 2;
                        copy_match(&mut out, dist, 2, out_len)?;
                        non_literal_ops += 1;
                    } else {
                        let rlen = reader.read_gamma()? + 1;
                        let b = reader.read_bits(8)? as u8;
                        emit_rle(&mut out, b, rlen, out_len)?;
                        non_literal_ops += 1;
                    }
                } else {
                    let hi = reader.read_gamma()? - 1;
                    let lo = reader.read_bits(8)? as usize;
                    let dist = (hi << 8).checked_add(lo + 2).ok_or(Error::InvalidField {
                        what: "VD-Dev VC match distance overflow",
                        value: hi as u64,
                    })?;
                    copy_match(&mut out, dist, mlen, out_len)?;
                    non_literal_ops += 1;
                }
            }
        }
    } else {
        let tail_bits = 8 - esc_bits;
        while out.len() < out_len {
            let pfx = reader.read_bits(esc_bits)?;
            if pfx != esc_code {
                let tail = if tail_bits > 0 {
                    reader.read_bits(tail_bits)?
                } else {
                    0
                };
                out.push(((pfx << tail_bits) | tail) as u8);
            } else {
                let mlen = reader.read_gamma()? + 1;
                if mlen == 2 {
                    if reader.read_bits(1)? == 0 {
                        let dist = reader.read_bits(8)? as usize + 2;
                        copy_match(&mut out, dist, 2, out_len)?;
                        non_literal_ops += 1;
                    } else if reader.read_bits(1)? == 1 {
                        let rlen = reader.read_gamma()? + 1;
                        let b = reader.read_bits(8)? as u8;
                        emit_rle(&mut out, b, rlen, out_len)?;
                        non_literal_ops += 1;
                    } else {
                        let new_esc = reader.read_bits(esc_bits)?;
                        let old_esc = esc_code;
                        esc_code = new_esc;
                        let tail = if tail_bits > 0 {
                            reader.read_bits(tail_bits)?
                        } else {
                            0
                        };
                        out.push(((old_esc << tail_bits) | tail) as u8);
                    }
                } else {
                    let hi = reader.read_gamma()? - 1;
                    let lo = reader.read_bits(8)? as usize;
                    let dist = (hi << 8).checked_add(lo + 2).ok_or(Error::InvalidField {
                        what: "VD-Dev VC match distance overflow",
                        value: hi as u64,
                    })?;
                    copy_match(&mut out, dist, mlen, out_len)?;
                    non_literal_ops += 1;
                }
            }
        }
    }

    let consumed = reader.consumed_bytes();
    Ok((
        consumed,
        out_len,
        non_literal_ops,
        if keep_output { Some(out) } else { None },
    ))
}

#[inline]
fn copy_match(out: &mut Vec<u8>, dist: usize, len: usize, limit: usize) -> Result<()> {
    if dist < 2 || dist > out.len() {
        return Err(Error::InvalidField {
            what: "VD-Dev VC backreference distance out of bounds",
            value: dist as u64,
        });
    }
    if out.len().saturating_add(len) > limit {
        return Err(Error::InvalidField {
            what: "VD-Dev VC match overruns declared output length",
            value: len as u64,
        });
    }
    for _ in 0..len {
        let b = out[out.len() - dist];
        out.push(b);
    }
    Ok(())
}

#[inline]
fn emit_rle(out: &mut Vec<u8>, byte: u8, len: usize, limit: usize) -> Result<()> {
    if out.len().saturating_add(len) > limit {
        return Err(Error::InvalidField {
            what: "VD-Dev VC RLE run overruns declared output length",
            value: len as u64,
        });
    }
    out.resize(out.len() + len, byte);
    Ok(())
}

/// Parse and strictly validate a VD-Dev `"VC"` stream at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VdDevVcStream> {
    let (consumed_end, uncompressed_size, non_literal_ops, _) =
        decode_inner(slice, MAX_OUTPUT_SIZE, false)?;
    let escape_bits = slice[6];
    let initial_escape = if (1..=8).contains(&escape_bits) {
        Some(slice[7])
    } else {
        None
    };
    Ok(VdDevVcStream {
        raw: slice[..consumed_end].to_vec(),
        uncompressed_size,
        escape_bits,
        initial_escape,
        non_literal_ops,
        consumed_end,
    })
}

/// Decompress a VD-Dev `"VC"` stream starting at `slice[0]`.
pub fn decode(slice: &[u8]) -> Result<Vec<u8>> {
    let (_, _, _, out) = decode_inner(slice, MAX_OUTPUT_SIZE, true)?;
    Ok(out.unwrap_or_default())
}

struct BitWriter {
    out: Vec<u8>,
    cur: u8,
    used: u8,
}

impl BitWriter {
    fn new(prefix: &[u8]) -> Self {
        Self {
            out: prefix.to_vec(),
            cur: 0,
            used: 0,
        }
    }

    fn write_bits(&mut self, val: u32, mut count: u8) {
        while count > 0 {
            let space = 8 - self.used;
            let take = count.min(space);
            let shift = count - take;
            let mask = (1u32 << take) - 1;
            let bits = ((val >> shift) & mask) as u8;
            self.cur = if take == 8 {
                bits
            } else {
                (self.cur << take) | bits
            };
            self.used += take;
            if self.used == 8 {
                self.out.push(self.cur);
                self.cur = 0;
                self.used = 0;
            }
            count -= take;
        }
    }

    fn write_gamma(&mut self, v: usize) {
        debug_assert!(v >= 1);
        let k = (usize::BITS - 1 - v.leading_zeros()) as u8;
        for _ in 0..k {
            self.write_bits(1, 1);
        }
        self.write_bits(0, 1);
        if k > 0 {
            self.write_bits((v as u32) & ((1u32 << k) - 1), k);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.used > 0 {
            self.cur <<= 8 - self.used;
            self.out.push(self.cur);
        }
        self.out
    }
}

/// Compress even-length raw bytes into a valid VD-Dev `"VC"` stream using mode `9`
/// (1-bit flag LZ77 + RLE).
pub fn encode(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || (data.len() & 1) != 0 || data.len() > MAX_OUTPUT_SIZE {
        return Err(Error::InvalidField {
            what: "VD-Dev VC input must be positive, even-length, and <= 4 MiB",
            value: data.len() as u64,
        });
    }

    let mut hdr = [0u8; 7];
    hdr[0..2].copy_from_slice(VC_MAGIC);
    hdr[2..6].copy_from_slice(&(data.len() as u32).to_le_bytes());
    hdr[6] = 9;

    let mut bw = BitWriter::new(&hdr);
    let mut i = 0;
    while i < data.len() {
        // Check RLE run first (length >= 3).
        let b = data[i];
        let mut rlen = 1usize;
        while i + rlen < data.len() && data[i + rlen] == b && rlen < 4096 {
            rlen += 1;
        }
        if rlen >= 3 {
            bw.write_bits(1, 1); // match/RLE
            bw.write_gamma(1); // mlen = 2 -> sub-dispatch
            bw.write_bits(1, 1); // RLE
            bw.write_gamma(rlen - 1);
            bw.write_bits(b as u32, 8);
            i += rlen;
            continue;
        }

        // Check LZ77 match in recent window (dist >= 2).
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let max_dist = i.min(4096);
        let max_len = (data.len() - i).min(256);
        if max_len >= 3 && max_dist >= 2 {
            for dist in 2..=max_dist {
                let mut l = 0usize;
                while l < max_len && data[i - dist + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = dist;
                    if best_len == max_len {
                        break;
                    }
                }
            }
        }
        if best_len >= 3 {
            bw.write_bits(1, 1);
            bw.write_gamma(best_len - 1);
            let adj = best_dist - 2;
            bw.write_gamma((adj >> 8) + 1);
            bw.write_bits((adj & 0xFF) as u32, 8);
            i += best_len;
        } else {
            bw.write_bits(0, 1);
            bw.write_bits(b as u32, 8);
            i += 1;
        }
    }

    Ok(bw.finish())
}

/// Scan a GBA ROM for verified Velez & Dubail `"VC"` compressed streams (`0%` FP).
///
/// Requires at least [`MIN_SCAN_STREAMS`] valid compressed streams in the ROM before emitting
/// any extents, preventing accidental 2-byte `"VC"` collisions on non-VD-Dev ROMs.
#[must_use]
pub fn scan_rom(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < MIN_HEADER_LEN + MIN_SCAN_COMPRESSED_SIZE {
        return Vec::new();
    }

    let mut candidates: Vec<(usize, usize, u8)> = Vec::new();
    let mut compressed_count: usize = 0;
    let mut pos = 0usize;

    while pos + MIN_HEADER_LEN <= rom.len() {
        // Fast byte scan for b"VC"
        let Some(rel) = rom[pos..].windows(2).position(|w| w == VC_MAGIC) else {
            break;
        };
        let off = pos + rel;
        if off + MIN_HEADER_LEN > rom.len() {
            break;
        }

        let esc_bits = rom[off + 6];
        if esc_bits <= 9 {
            let out_len = u32::from_le_bytes([
                rom[off + 2],
                rom[off + 3],
                rom[off + 4],
                rom[off + 5],
            ]) as usize;
            if (MIN_SCAN_OUTPUT_SIZE..=MAX_OUTPUT_SIZE).contains(&out_len) && (out_len & 1) == 0 {
                if let Ok((comp_sz, dec_sz, non_lit, _)) =
                    decode_inner(&rom[off..], MAX_OUTPUT_SIZE, false)
                {
                    let valid_comp = esc_bits >= 1
                        && comp_sz >= MIN_SCAN_COMPRESSED_SIZE
                        && comp_sz < dec_sz
                        && non_lit >= MIN_SCAN_NON_LITERAL_OPS;
                    let valid_raw = esc_bits == 0 && dec_sz >= 256;
                    if valid_comp || valid_raw {
                        if valid_comp {
                            compressed_count += 1;
                        }
                        candidates.push((off, comp_sz, esc_bits));
                        pos = off + comp_sz;
                        continue;
                    }
                }
            }
        }
        pos = off + 1;
    }

    if compressed_count < MIN_SCAN_STREAMS {
        return Vec::new();
    }

    candidates
        .into_iter()
        .map(|(offset, size, esc_bits)| DetectedFormatExtent {
            format_id: FORMAT_ID_VD_DEV_VC,
            subkind: if esc_bits == 0 {
                "vc_raw"
            } else if esc_bits == 9 {
                "vc_flag_lz"
            } else {
                "vc_escape_lz"
            },
            offset,
            size,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_mode9_lz_and_rle() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&[0x55u8; 64]);
        for i in 0..128u8 {
            payload.push(i.wrapping_mul(3));
        }
        // Repeat the previous 64 bytes to trigger LZ77 backreference
        let tail = payload[64..128].to_vec();
        payload.extend_from_slice(&tail);
        assert_eq!(payload.len() % 2, 0);

        let stream = VdDevVcStream::from_uncompressed(&payload).expect("encode VC");
        assert_eq!(stream.uncompressed_size, payload.len());
        assert_eq!(stream.escape_bits, 9);
        assert!(stream.non_literal_ops >= 2);
        assert!(stream.consumed_end() < payload.len());

        let decoded = stream.decode().expect("decode VC");
        assert_eq!(decoded, payload);
        assert_eq!(stream.to_bytes().expect("to_bytes"), stream.raw);
    }

    #[test]
    fn roundtrip_mode0_raw() {
        let payload: Vec<u8> = (0..64u8).collect();
        let mut raw = vec![b'V', b'C'];
        raw.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        raw.push(0);
        raw.extend_from_slice(&payload);

        let parsed = parse(&raw).expect("parse mode 0");
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.decode().expect("decode mode 0"), payload);
    }

    #[test]
    fn rejects_invalid_magic_and_odd_size() {
        assert!(parse(b"XX\x40\x00\x00\x00\x09\x00").is_err());
        assert!(parse(b"VC\x41\x00\x00\x00\x00\x00").is_err());
        assert!(parse(b"VC\x40\x00\x00\x00\x0a\x00").is_err());
    }

    #[test]
    fn scanner_detects_multi_stream_rom_and_rejects_noise() {
        let mut rom = vec![0xFFu8; 0x400];
        let mut offs = Vec::new();
        for k in 0..4u8 {
            let mut plain = vec![k.wrapping_add(1); 48];
            for j in 0..64u8 {
                plain.push(j.wrapping_mul(7).wrapping_add(k));
            }
            let tail = plain[48..112].to_vec();
            plain.extend_from_slice(&tail);
            let enc = encode(&plain).expect("encode");
            let off = rom.len();
            offs.push((off, enc.len()));
            rom.extend_from_slice(&enc);
            rom.extend_from_slice(&[0u8; 8]);
        }

        let hits = scan_rom(&rom);
        assert_eq!(hits.len(), 4);
        for (h, (exp_off, exp_len)) in hits.iter().zip(offs.iter()) {
            assert_eq!(h.format_id, FORMAT_ID_VD_DEV_VC);
            assert_eq!(h.offset, *exp_off);
            assert_eq!(h.size, *exp_len);
        }

        // Single stream or noise must not trigger (MIN_SCAN_STREAMS = 3).
        let noise = vec![0xAAu8; 4096];
        assert!(scan_rom(&noise).is_empty());
    }
}
