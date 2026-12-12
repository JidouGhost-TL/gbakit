//! Griptonite Games pointer-paired LZ-RLE / BIOS-RLE / raw multi-frame sprite pack
//! parser, decompressor, symmetric writer, and ROM scanner (`studio.griptonite-sprite-lzrle`).
//!
//! ## Binary Layout (little-endian)
//! Referenced by an adjacent 4-byte-aligned ROM pointer pair `(data_ptr, meta_ptr)` with
//! `0x0802_0000 <= data_ptr < meta_ptr < 0x0800_0000 + rom_len` and `meta_ptr - data_ptr <= 0x8_0000`:
//! - **Frame Pixel Data Bank** (`data_off .. meta_off`):
//!   Contiguous per-frame payloads packed in order starting at `data_off = data_ptr - 0x0800_0000`,
//!   terminating cleanly at `ALIGN4(max_frame_end) == meta_off`.
//! - **Sprite Metadata & OAM Descriptor Block** (`meta_off .. meta_end`):
//!   - `+0x00`: `u8 max_w`, `+0x01`: `u8 max_h`
//!   - `+0x02..+0x06`: `u16 unk_02`, `u16 unk_04`
//!   - `+0x06`: `u16 num_frames` (`1..=256`)
//!   - `+0x08`: `u16 vram_bytes`
//!   - `+0x0A`: `u16 version_flags` (`0x0000` -> 10B frame header; `0x0100` -> 14B frame header)
//!   - `+0x0C`: `u16 frame_offsets[num_frames]` relative to `meta_off + 0x0C`
//!   - Followed by `num_frames` variable-length frame descriptors:
//!     - `+0x00`: `flags_and_oam` (`0x40` = Griptonite LZ-RLE, `0x20` = GBA BIOS RLE, `0x00` = raw;
//!       bits `0..=4` = `n_oam`)
//!     - `+0x01`: `unk_01`
//!     - `+0x02`: `width` (non-zero multiple of 8)
//!     - `+0x03`: `height` (non-zero multiple of 8)
//!     - `+0x04`: `u16 data_offset` (relative to `data_off`)
//!     - `frame_hdr_size - 6` extra header bytes + `n_oam * 4` OAM bytes.
//!
//! ## Compression Codec (Griptonite LZ-RLE)
//! Self-terminating byte-oriented stream with a 10-bit sliding window (`1..=1023` bytes):
//! - `0x00`: End of stream.
//! - `0x01..=0x3F`: Literal run of `b0` bytes.
//! - `0x40..=0x7F`: Short RLE fill of `(b0 & 0x3F) + 3` copies of the next byte.
//! - `0x80..=0xFF`: 2-byte token `(b0, b1)` with `lf = b1 & 0x1F` and
//!   `arg10 = ((b0 & 0x7F) << 3) | (b1 >> 5)`:
//!   - `lf == 0`: Long RLE fill of `arg10 + 0x42` copies of the next byte.
//!   - `lf > 0`: LZ77 back-reference of `lf + 2` bytes from distance `arg10` (`1..=1023`).

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_SPRITE_LZRLE};

/// GBA Wait State 0 ROM bus base address.
const ROM_BASE: u32 = 0x0800_0000;
/// Minimum ROM bus address for sprite data banks.
const MIN_DATA_VA: u32 = 0x0802_0000;
/// Maximum byte span between `data_ptr` and `meta_ptr` (`512 KiB`).
const MAX_DATA_BANK_SPAN: u32 = 0x0008_0000;
/// Maximum frame count per sprite pack.
pub const MAX_FRAMES: usize = 256;

/// Compression codec used by a single frame inside a Griptonite sprite pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GriptoniteSpriteCodec {
    /// Custom self-terminating byte-stream LZ77 + RLE (`flags & 0x40`).
    LzRle,
    /// Standard GBA BIOS RLE (`SWI 0x15`, `0x30` header; `flags & 0x20`).
    BiosRle,
    /// Uncompressed 4bpp tile data (`(flags & 0x60) == 0`).
    Raw,
}

/// Metadata for one frame inside a Griptonite sprite pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GriptoniteSpriteFrame {
    /// Zero-based frame index.
    pub index: usize,
    /// Codec used to encode this frame's 4bpp tile payload.
    pub codec: GriptoniteSpriteCodec,
    /// Raw `flags_and_oam` byte (`+0x00`).
    pub flags: u8,
    /// Number of 4-byte OAM sub-sprite entries (`flags & 0x1F`).
    pub n_oam: u8,
    /// Frame width in pixels (non-zero multiple of 8).
    pub width: u8,
    /// Frame height in pixels (non-zero multiple of 8).
    pub height: u8,
    /// Byte offset of the encoded frame payload relative to the sprite pack start (`data_off`).
    pub data_offset: usize,
    /// Exact encoded byte length of this frame's payload.
    pub encoded_size: usize,
    /// Exact unpacked 4bpp tile byte length (`(width * height) / 2`).
    pub unpacked_size: usize,
    /// Byte offset of this frame's descriptor relative to the sprite pack start.
    pub desc_offset: usize,
}

/// Parsed Griptonite pointer-paired sprite pack (`studio.griptonite-sprite-lzrle`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteSpritePack {
    /// Byte offset of the metadata header relative to the sprite pack start (`meta_off - data_off`).
    pub meta_offset: usize,
    /// Per-frame descriptor header byte size (`10`, `12`, `14`, or `16`).
    pub frame_hdr_size: usize,
    /// Count of `LzRle`-compressed frames.
    pub lzrle_frames: usize,
    /// Count of `BiosRle`-compressed frames.
    pub rle_frames: usize,
    /// Count of uncompressed raw frames.
    pub raw_frames: usize,
    /// Verified frame descriptors in index order.
    pub frames: Vec<GriptoniteSpriteFrame>,
    /// Exact raw bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Exact consumed byte length of this sprite pack.
    pub consumed_end: usize,
}

impl GriptoniteSpritePack {
    /// Exact consumed byte length of this sprite pack.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode a single frame's 4bpp tile bytes.
    pub fn decode_frame(&self, index: usize) -> Result<Vec<u8>> {
        let fr = self.frames.get(index).ok_or(Error::InvalidField {
            what: "griptonite_sprite_frame_index",
            value: index as u64,
        })?;
        let end = fr
            .data_offset
            .checked_add(fr.encoded_size)
            .filter(|&e| e <= self.raw.len())
            .ok_or(Error::InvalidField {
                what: "griptonite_sprite_frame_bounds",
                value: fr.data_offset as u64,
            })?;
        match fr.codec {
            GriptoniteSpriteCodec::LzRle => {
                let (tiles, _) = decode_griptonite_lzrle(
                    &self.raw,
                    fr.data_offset,
                    fr.unpacked_size.saturating_add(64),
                )
                .filter(|(d, _)| d.len() == fr.unpacked_size)
                .ok_or(Error::InvalidField {
                    what: "griptonite_sprite_lzrle_decode",
                    value: fr.data_offset as u64,
                })?;
                Ok(tiles)
            }
            GriptoniteSpriteCodec::BiosRle => {
                let (tiles, _) =
                    decode_bios_rle_exact(&self.raw, fr.data_offset, fr.unpacked_size).ok_or(
                        Error::InvalidField {
                            what: "griptonite_sprite_bios_rle_decode",
                            value: fr.data_offset as u64,
                        },
                    )?;
                Ok(tiles)
            }
            GriptoniteSpriteCodec::Raw => Ok(self.raw[fr.data_offset..end].to_vec()),
        }
    }

    /// Decode all frames of this sprite pack into raw 4bpp tile buffers.
    pub fn decode_all_frames(&self) -> Result<Vec<Vec<u8>>> {
        (0..self.frames.len())
            .map(|i| self.decode_frame(i))
            .collect()
    }

    /// Serialize this sprite pack back to its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.raw.len() != self.consumed_end {
            return Err(Error::InvalidField {
                what: "griptonite_sprite_raw_len",
                value: self.raw.len() as u64,
            });
        }
        Ok(self.raw.clone())
    }
}

/// Decode a Griptonite self-terminating byte-stream LZ-RLE payload starting at `start_pos`.
///
/// Returns `Some((decoded_bytes, end_pos))` on a clean `0x00`-terminated stream, or `None`
/// if truncated, invalid back-reference, or exceeding `max_out`.
#[must_use]
pub fn decode_griptonite_lzrle(
    buf: &[u8],
    start_pos: usize,
    max_out: usize,
) -> Option<(Vec<u8>, usize)> {
    let n = buf.len();
    let mut pos = start_pos;
    let mut out = Vec::new();

    while pos < n {
        let b0 = buf[pos];
        pos += 1;
        if b0 == 0 {
            return Some((out, pos));
        }
        if (b0 & 0x80) == 0 {
            if (b0 & 0x40) != 0 {
                if pos >= n {
                    return None;
                }
                let count = usize::from(b0 & 0x3F) + 3;
                if out.len().saturating_add(count) > max_out {
                    return None;
                }
                let val = buf[pos];
                pos += 1;
                out.resize(out.len() + count, val);
            } else {
                let count = usize::from(b0);
                if pos.checked_add(count).is_none_or(|e| e > n) {
                    return None;
                }
                if out.len().saturating_add(count) > max_out {
                    return None;
                }
                out.extend_from_slice(&buf[pos..pos + count]);
                pos += count;
            }
        } else {
            if pos >= n {
                return None;
            }
            let b1 = buf[pos];
            pos += 1;
            let lf = b1 & 0x1F;
            let arg10 = (usize::from(b0 & 0x7F) << 3) | usize::from(b1 >> 5);
            if lf == 0 {
                if pos >= n {
                    return None;
                }
                let count = arg10 + 0x42;
                if out.len().saturating_add(count) > max_out {
                    return None;
                }
                let val = buf[pos];
                pos += 1;
                out.resize(out.len() + count, val);
            } else {
                let length = usize::from(lf) + 2;
                let dist = arg10;
                if dist == 0 || dist > out.len() {
                    return None;
                }
                if out.len().saturating_add(length) > max_out {
                    return None;
                }
                for _ in 0..length {
                    let byte = out[out.len() - dist];
                    out.push(byte);
                }
            }
        }
    }
    None
}

/// Encode raw bytes into a valid Griptonite self-terminating LZ-RLE stream.
#[must_use]
pub fn encode_griptonite_lzrle(raw: &[u8]) -> Vec<u8> {
    let n = raw.len();
    let mut out = Vec::with_capacity(n + 1);
    let mut i = 0usize;
    let mut lit_start = 0usize;

    let flush_literals = |out: &mut Vec<u8>, src: &[u8], start: usize, end: usize| {
        let mut p = start;
        while p < end {
            let chunk = (end - p).min(0x3F);
            out.push(chunk as u8);
            out.extend_from_slice(&src[p..p + chunk]);
            p += chunk;
        }
    };

    while i < n {
        // Check RLE run length
        let val = raw[i];
        let mut rle_len = 1usize;
        while i + rle_len < n && raw[i + rle_len] == val && rle_len < 1089 {
            rle_len += 1;
        }

        // Check LZ77 match (dist 1..=1023, len 3..=33)
        let mut best_lz_len = 0usize;
        let mut best_lz_dist = 0usize;
        if i > 0 {
            let max_dist = i.min(1023);
            let max_len = (n - i).min(33);
            if max_len >= 3 {
                for dist in 1..=max_dist {
                    let mut mlen = 0usize;
                    while mlen < max_len && raw[i - dist + mlen] == raw[i + mlen] {
                        mlen += 1;
                    }
                    if mlen > best_lz_len {
                        best_lz_len = mlen;
                        best_lz_dist = dist;
                        if best_lz_len == max_len {
                            break;
                        }
                    }
                }
            }
        }

        if rle_len >= 3 && rle_len >= best_lz_len {
            flush_literals(&mut out, raw, lit_start, i);
            if rle_len <= 66 {
                out.push(0x40 | ((rle_len - 3) as u8));
                out.push(val);
            } else {
                let arg10 = rle_len - 0x42;
                let b0 = 0x80 | ((arg10 >> 3) as u8);
                let b1 = ((arg10 & 7) << 5) as u8;
                out.push(b0);
                out.push(b1);
                out.push(val);
            }
            i += rle_len;
            lit_start = i;
        } else if best_lz_len >= 3 {
            flush_literals(&mut out, raw, lit_start, i);
            let lf = (best_lz_len - 2) as u8;
            let b0 = 0x80 | ((best_lz_dist >> 3) as u8);
            let b1 = (((best_lz_dist & 7) << 5) as u8) | (lf & 0x1F);
            out.push(b0);
            out.push(b1);
            i += best_lz_len;
            lit_start = i;
        } else {
            i += 1;
        }
    }

    flush_literals(&mut out, raw, lit_start, n);
    out.push(0x00);
    out
}

/// Decode a standard GBA BIOS RLE (`SWI 0x15`, header byte `0x30`) stream whose declared
/// uncompressed length equals `expected`.
#[must_use]
pub fn decode_bios_rle_exact(
    buf: &[u8],
    start_pos: usize,
    expected: usize,
) -> Option<(Vec<u8>, usize)> {
    let n = buf.len();
    if start_pos.checked_add(4).is_none_or(|e| e > n) {
        return None;
    }
    let hdr = u32_at(buf, start_pos).ok()?;
    if (hdr & 0xFF) != 0x30 {
        return None;
    }
    let sz = (hdr >> 8) as usize;
    if sz != expected {
        return None;
    }
    let mut pos = start_pos + 4;
    let mut out = Vec::with_capacity(sz);
    while out.len() < sz && pos < n {
        let flag = buf[pos];
        pos += 1;
        if (flag & 0x80) != 0 {
            let run = usize::from(flag & 0x7F) + 3;
            if pos >= n || out.len().saturating_add(run) > sz {
                return None;
            }
            let val = buf[pos];
            pos += 1;
            out.resize(out.len() + run, val);
        } else {
            let run = usize::from(flag & 0x7F) + 1;
            if pos.checked_add(run).is_none_or(|e| e > n) || out.len().saturating_add(run) > sz {
                return None;
            }
            out.extend_from_slice(&buf[pos..pos + run]);
            pos += run;
        }
    }
    if out.len() != sz {
        return None;
    }
    Some((out, pos))
}

/// Internal verified sprite summary returned by [`validate_sprite_at`].
struct VerifiedSprite {
    meta_end: usize,
    frame_hdr_size: usize,
    lzrle_frames: usize,
    rle_frames: usize,
    raw_frames: usize,
    frames: Vec<GriptoniteSpriteFrame>,
}

/// Validate a Griptonite sprite pack located at `(data_off, meta_off)` within `buf`.
fn validate_sprite_at(buf: &[u8], data_off: usize, meta_off: usize) -> Option<VerifiedSprite> {
    let n = buf.len();
    if data_off >= meta_off || meta_off.checked_add(16).is_none_or(|e| e > n) {
        return None;
    }
    let nf = u16_at(buf, meta_off + 6).ok()? as usize;
    if !(1..=MAX_FRAMES).contains(&nf)
        || meta_off
            .checked_add(0x0C)
            .and_then(|v| v.checked_add(nf * 2))
            .is_none_or(|e| e > n)
    {
        return None;
    }

    let foff0 = u16_at(buf, meta_off + 0x0C).ok()? as usize;
    if foff0 < nf * 2 || foff0 > nf * 2 + 8 {
        return None;
    }
    let pb0 = meta_off + 0x0C + foff0;
    if pb0.checked_add(6).is_none_or(|e| e > n) {
        return None;
    }
    let b0 = buf[pb0];
    let fw = buf[pb0 + 2];
    let fh = buf[pb0 + 3];
    let doff0 = u16_at(buf, pb0 + 4).ok()?;
    if fw == 0 || fh == 0 || (fw & 7) != 0 || (fh & 7) != 0 || doff0 != 0 || (b0 & 0x80) != 0 {
        return None;
    }

    let mut lz_cnt = 0usize;
    let mut rle_cnt = 0usize;
    let mut raw_cnt = 0usize;
    let mut max_data_end = data_off;
    let mut hdr_size: Option<usize> = None;
    let mut frames = Vec::with_capacity(nf);

    for i in 0..nf {
        let foff = u16_at(buf, meta_off + 0x0C + i * 2).ok()? as usize;
        let pb = meta_off.checked_add(0x0C)?.checked_add(foff)?;
        if pb.checked_add(10).is_none_or(|e| e > n) {
            return None;
        }
        let fb0 = buf[pb];
        let ffw = buf[pb + 2];
        let ffh = buf[pb + 3];
        let fdoff = u16_at(buf, pb + 4).ok()? as usize;
        if ffw == 0 || ffh == 0 || (ffw & 7) != 0 || (ffh & 7) != 0 || (fb0 & 0x80) != 0 {
            return None;
        }
        if i == 0 && nf >= 2 {
            let foff1 = u16_at(buf, meta_off + 0x0E).ok()? as usize;
            if foff1 > foff {
                let oam_bytes = usize::from(fb0 & 0x1F) * 4;
                if let Some(hs) = (foff1 - foff).checked_sub(oam_bytes) {
                    if matches!(hs, 10 | 12 | 14 | 16) {
                        hdr_size = Some(hs);
                    }
                }
            }
        }
        let exp = (usize::from(ffw) * usize::from(ffh)) / 2;
        let fstart = data_off.checked_add(fdoff)?;
        if fstart >= meta_off {
            return None;
        }

        let (codec, fend) = if (fb0 & 0x40) != 0 {
            let (dec, fend) = decode_griptonite_lzrle(buf, fstart, exp.saturating_add(64))?;
            if dec.len() != exp {
                return None;
            }
            lz_cnt += 1;
            (GriptoniteSpriteCodec::LzRle, fend)
        } else if (fb0 & 0x20) != 0 {
            let (_, fend) = decode_bios_rle_exact(buf, fstart, exp)?;
            rle_cnt += 1;
            (GriptoniteSpriteCodec::BiosRle, fend)
        } else {
            let fend = fstart.checked_add(exp)?;
            if fend > meta_off {
                return None;
            }
            raw_cnt += 1;
            (GriptoniteSpriteCodec::Raw, fend)
        };

        if fend > max_data_end {
            max_data_end = fend;
        }
        frames.push(GriptoniteSpriteFrame {
            index: i,
            codec,
            flags: fb0,
            n_oam: fb0 & 0x1F,
            width: ffw,
            height: ffh,
            data_offset: fstart - data_off,
            encoded_size: fend - fstart,
            unpacked_size: exp,
            desc_offset: pb - data_off,
        });
    }

    if align_up_4(max_data_end) != meta_off {
        return None;
    }

    let last_foff = u16_at(buf, meta_off + 0x0C + (nf - 1) * 2).ok()? as usize;
    let last_pb = meta_off.checked_add(0x0C)?.checked_add(last_foff)?;
    if last_pb >= n {
        return None;
    }
    let last_n_oam = usize::from(buf[last_pb] & 0x1F);
    let meta_u10 = u16_at(buf, meta_off + 10).ok()?;
    let hs = hdr_size.unwrap_or(if meta_u10 == 0x0100 { 14 } else { 10 });
    let meta_end = n.min(align_up_4(
        last_pb.checked_add(hs)?.checked_add(last_n_oam * 4)?,
    ));
    if meta_end <= data_off {
        return None;
    }

    Some(VerifiedSprite {
        meta_end,
        frame_hdr_size: hs,
        lzrle_frames: lz_cnt,
        rle_frames: rle_cnt,
        raw_frames: raw_cnt,
        frames,
    })
}

/// Parse a Griptonite sprite pack given an exact relative metadata offset within `slice`.
pub fn parse_with_meta_offset(slice: &[u8], meta_rel: usize) -> Result<GriptoniteSpritePack> {
    let Some(v) = validate_sprite_at(slice, 0, meta_rel) else {
        return Err(Error::InvalidField {
            what: "griptonite_sprite_meta_offset",
            value: meta_rel as u64,
        });
    };
    Ok(GriptoniteSpritePack {
        meta_offset: meta_rel,
        frame_hdr_size: v.frame_hdr_size,
        lzrle_frames: v.lzrle_frames,
        rle_frames: v.rle_frames,
        raw_frames: v.raw_frames,
        frames: v.frames,
        raw: slice[..v.meta_end].to_vec(),
        consumed_end: v.meta_end,
    })
}

/// Parse a self-contained `studio.griptonite-sprite-lzrle` slice (`data_off .. meta_end`).
///
/// Locates the 4-byte-aligned metadata header inside `slice` by scanning backwards from the end
/// and verifying every frame's exact decompression and boundary alignment.
pub fn parse(slice: &[u8]) -> Result<GriptoniteSpritePack> {
    if slice.len() < 20 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 20,
            available: slice.len(),
        });
    }
    let mut meta_rel = (slice.len().saturating_sub(16)) & !3;
    while meta_rel >= 4 {
        if let Some(v) = validate_sprite_at(slice, 0, meta_rel) {
            if v.meta_end == slice.len() {
                return Ok(GriptoniteSpritePack {
                    meta_offset: meta_rel,
                    frame_hdr_size: v.frame_hdr_size,
                    lzrle_frames: v.lzrle_frames,
                    rle_frames: v.rle_frames,
                    raw_frames: v.raw_frames,
                    frames: v.frames,
                    raw: slice[..v.meta_end].to_vec(),
                    consumed_end: v.meta_end,
                });
            }
        }
        meta_rel = meta_rel.saturating_sub(4);
    }
    Err(Error::InvalidField {
        what: "griptonite_sprite_lzrle_slice",
        value: slice.len() as u64,
    })
}

/// Scan a GBA ROM image for `studio.griptonite-sprite-lzrle` pointer-paired sprite packs.
pub fn scan_griptonite_sprite_lzrle(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 64 {
        return Vec::new();
    }
    let end_addr = u64::from(ROM_BASE) + (n as u64);
    let word_count = n / 4;
    let mut seen_data: HashSet<u32> = HashSet::new();
    let mut sprites: Vec<(usize, usize, usize)> = Vec::new(); // (data_off, size, lzrle_frames)

    for idx in 0..word_count.saturating_sub(1) {
        let Ok(p0) = u32_at(rom, idx * 4) else {
            continue;
        };
        if p0 < MIN_DATA_VA || u64::from(p0) >= end_addr || (p0 & 3) != 0 {
            continue;
        }
        let Ok(p1) = u32_at(rom, (idx + 1) * 4) else {
            continue;
        };
        if p1 <= p0 || u64::from(p1) >= end_addr || (p1 & 3) != 0 {
            continue;
        }
        if p1 - p0 > MAX_DATA_BANK_SPAN {
            continue;
        }
        if seen_data.contains(&p0) {
            continue;
        }

        let data_off = (p0 - ROM_BASE) as usize;
        let meta_off = (p1 - ROM_BASE) as usize;
        if let Some(v) = validate_sprite_at(rom, data_off, meta_off) {
            seen_data.insert(p0);
            sprites.push((data_off, v.meta_end - data_off, v.lzrle_frames));
        }
    }

    // ROM-level 0%-FP gate: require at least 1 LZ-RLE sprite OR >= 2 verified sprite packs.
    let lz_sprites = sprites.iter().filter(|&&(_, _, lz)| lz > 0).count();
    if lz_sprites == 0 && sprites.len() < 2 {
        return Vec::new();
    }

    sprites
        .into_iter()
        .map(|(offset, size, _)| DetectedFormatExtent {
            format_id: FORMAT_ID_GRIPTONITE_SPRITE_LZRLE,
            subkind: "griptonite_sprite_lzrle",
            offset,
            size,
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a synthetic BIOS RLE stream (`0x30` header) for testing.
    fn encode_bios_rle_test(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let hdr = 0x30u32 | ((raw.len() as u32) << 8);
        out.extend_from_slice(&hdr.to_le_bytes());
        let mut i = 0;
        while i < raw.len() {
            let chunk = (raw.len() - i).min(128);
            out.push((chunk - 1) as u8);
            out.extend_from_slice(&raw[i..i + chunk]);
            i += chunk;
        }
        out
    }

    /// Build a synthetic 3-frame Griptonite sprite pack (LZ-RLE + BIOS-RLE + raw) and return
    /// `(blob, meta_rel_offset, expected_decoded_frames)`.
    pub(crate) fn make_valid_sprite_pack(version_flags: u16) -> (Vec<u8>, usize, Vec<Vec<u8>>) {
        // Frame 0: 16x16 (128 bytes 4bpp), LZ-RLE
        let mut f0_raw = vec![0x33u8; 80];
        f0_raw.extend_from_slice(&[0x12, 0x34, 0x56, 0x78, 0x12, 0x34, 0x56, 0x78]);
        f0_raw.resize(128, 0xAB);
        let f0_enc = encode_griptonite_lzrle(&f0_raw);

        // Frame 1: 8x8 (32 bytes 4bpp), BIOS RLE
        let f1_raw: Vec<u8> = (0..32u8).collect();
        let f1_enc = encode_bios_rle_test(&f1_raw);

        // Frame 2: 8x16 (64 bytes 4bpp), raw
        let f2_raw = vec![0x5Eu8; 64];

        let mut blob = Vec::new();
        let f0_off = 0usize;
        blob.extend_from_slice(&f0_enc);
        while (blob.len() & 3) != 0 {
            blob.push(0);
        }
        let f1_off = blob.len();
        blob.extend_from_slice(&f1_enc);
        while (blob.len() & 3) != 0 {
            blob.push(0);
        }
        let f2_off = blob.len();
        blob.extend_from_slice(&f2_raw);
        while (blob.len() & 3) != 0 {
            blob.push(0);
        }
        let meta_rel = blob.len();

        let hdr_size = if version_flags == 0x0100 { 14 } else { 10 };
        // Meta header (12 bytes)
        blob.push(16); // max_w
        blob.push(16); // max_h
        blob.extend_from_slice(&0u16.to_le_bytes()); // unk_02
        blob.extend_from_slice(&0u16.to_le_bytes()); // unk_04
        blob.extend_from_slice(&3u16.to_le_bytes()); // num_frames = 3
        blob.extend_from_slice(&128u16.to_le_bytes()); // vram_bytes
        blob.extend_from_slice(&version_flags.to_le_bytes()); // version_flags

        // frame_offsets[3] relative to meta_rel + 0x0C
        let oam_counts = [1usize, 2usize, 1usize];
        let mut cur_foff = 3 * 2;
        for &n_oam in &oam_counts {
            blob.extend_from_slice(&(cur_foff as u16).to_le_bytes());
            cur_foff += hdr_size + n_oam * 4;
        }

        // Frame descriptors
        let frame_specs = [
            (0x40u8 | 1, 16u8, 16u8, f0_off as u16, 1usize),
            (0x20u8 | 2, 8u8, 8u8, f1_off as u16, 2usize),
            (1u8, 8u8, 16u8, f2_off as u16, 1usize),
        ];
        for (flags, w, h, doff, n_oam) in frame_specs {
            blob.push(flags);
            blob.push(0);
            blob.push(w);
            blob.push(h);
            blob.extend_from_slice(&doff.to_le_bytes());
            blob.resize(blob.len() + (hdr_size - 6) + n_oam * 4, 0x00);
        }
        while (blob.len() & 3) != 0 {
            blob.push(0);
        }

        (blob, meta_rel, vec![f0_raw, f1_raw, f2_raw])
    }

    #[test]
    fn lzrle_codec_roundtrips_all_opcodes() {
        // Exercises: literal run, short RLE (3..66), long RLE (66..1089), LZ77 back-ref
        let mut raw = Vec::new();
        raw.extend_from_slice(b"HelloGBA!"); // literals
        raw.extend(std::iter::repeat_n(0x42u8, 15)); // short RLE
        raw.extend(std::iter::repeat_n(0x99u8, 100)); // long RLE (>66)
        raw.extend_from_slice(b"HelloGBA!HelloGBA!"); // LZ77 back-references
        let enc = encode_griptonite_lzrle(&raw);
        let (dec, end_pos) = decode_griptonite_lzrle(&enc, 0, raw.len() + 64).unwrap();
        assert_eq!(end_pos, enc.len());
        assert_eq!(dec, raw);
    }

    #[test]
    fn lzrle_rejects_invalid_streams() {
        // Unterminated stream
        assert!(decode_griptonite_lzrle(&[0x01, 0xAA], 0, 64).is_none());
        // Zero-distance back-reference (b0=0x80, b1=0x01 => arg10=0, lf=1)
        assert!(decode_griptonite_lzrle(&[0x80, 0x01, 0x00], 0, 64).is_none());
        // Back-reference beyond current output length
        assert!(decode_griptonite_lzrle(&[0x01, 0xAA, 0x81, 0x01, 0x00], 0, 64).is_none());
        // Exceeding max_out
        assert!(decode_griptonite_lzrle(&[0x45, 0xFF, 0x00], 0, 4).is_none());
    }

    #[test]
    fn scans_parses_and_decodes_10b_and_14b_sprite_packs() {
        for version_flags in [0x0000u16, 0x0100u16] {
            let (blob, meta_rel, expected_frames) = make_valid_sprite_pack(version_flags);
            let mut rom = vec![0xFFu8; 0x30000];
            let data_off = 0x24000usize;
            let meta_off = data_off + meta_rel;
            rom[data_off..data_off + blob.len()].copy_from_slice(&blob);

            // Place pointer pair (data_ptr, meta_ptr) at 0x1000
            let p0 = ROM_BASE + data_off as u32;
            let p1 = ROM_BASE + meta_off as u32;
            rom[0x1000..0x1004].copy_from_slice(&p0.to_le_bytes());
            rom[0x1004..0x1008].copy_from_slice(&p1.to_le_bytes());

            let hits = scan_griptonite_sprite_lzrle(&rom);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].format_id, FORMAT_ID_GRIPTONITE_SPRITE_LZRLE);
            assert_eq!(hits[0].offset, data_off);
            assert_eq!(hits[0].size, blob.len());

            let slice = &rom[hits[0].offset..hits[0].offset + hits[0].size];
            let parsed = parse(slice).unwrap();
            assert_eq!(parsed.meta_offset, meta_rel);
            assert_eq!(
                parsed.frame_hdr_size,
                if version_flags == 0x0100 { 14 } else { 10 }
            );
            assert_eq!(parsed.lzrle_frames, 1);
            assert_eq!(parsed.rle_frames, 1);
            assert_eq!(parsed.raw_frames, 1);
            assert_eq!(parsed.decode_all_frames().unwrap(), expected_frames);
            assert_eq!(parsed.to_bytes().unwrap(), blob);
        }
    }

    #[test]
    fn rom_level_gate_rejects_single_raw_only_sprite() {
        // A single sprite with 0 LZ-RLE frames must be rejected by the ROM-level 0%-FP gate.
        let mut rom = vec![0xFFu8; 0x30000];
        let data_off = 0x24000usize;
        let f0_raw = vec![0x11u8; 32]; // 8x8 4bpp
        let meta_off = data_off + 32;
        rom[data_off..meta_off].copy_from_slice(&f0_raw);

        let mut meta = Vec::new();
        meta.push(8);
        meta.push(8);
        meta.extend_from_slice(&0u16.to_le_bytes());
        meta.extend_from_slice(&0u16.to_le_bytes());
        meta.extend_from_slice(&1u16.to_le_bytes()); // nf = 1
        meta.extend_from_slice(&32u16.to_le_bytes());
        meta.extend_from_slice(&0u16.to_le_bytes());
        meta.extend_from_slice(&2u16.to_le_bytes()); // foff0 = 2
        // Frame 0 desc (raw, 8x8, doff=0, 10B hdr, 0 OAM)
        meta.extend_from_slice(&[0x00, 0x00, 8, 8, 0, 0, 0, 0, 0, 0]);
        rom[meta_off..meta_off + meta.len()].copy_from_slice(&meta);

        let p0 = ROM_BASE + data_off as u32;
        let p1 = ROM_BASE + meta_off as u32;
        rom[0x1000..0x1004].copy_from_slice(&p0.to_le_bytes());
        rom[0x1004..0x1008].copy_from_slice(&p1.to_le_bytes());

        assert!(scan_griptonite_sprite_lzrle(&rom).is_empty());
    }
}
