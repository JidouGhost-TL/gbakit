//! Griptonite Games meta-first pointer-paired sprite pack parser, symmetric writer,
//! and 0%-FP ROM scanner (`studio.griptonite-sprite-metafirst`).
//!
//! Clean-room reverse-engineered from retail Griptonite Games GBA ROMs including
//! *The Lord of the Rings: The Two Towers* (`ALPE`, ARM v1 LZ-RLE decompressor @ `0x0800B278`),
//! *The Lord of the Rings: The Return of the King* (`BRTE`), *Harry Potter* (`BHTE`),
//! *Star Wars* (`BIAE`), *007* (`B46E`), and 10+ sibling Griptonite titles.
//!
//! ## Binary Layout (little-endian)
//! Referenced by an adjacent 4-byte-aligned ROM pointer pair `(meta_ptr, data_ptr)` with
//! `0x0802_0000 <= meta_ptr < data_ptr < 0x0800_0000 + rom_len` and `data_ptr - meta_ptr <= 0x2_0000`:
//! - **Metadata & OAM Descriptor Block** (`meta_off .. data_off`):
//!   - `+0x00`: `u8 max_w`, `+0x01`: `u8 max_h` (non-zero multiples of 8)
//!   - `+0x02..+0x06`: `u16 unk_02`, `u16 unk_04`
//!   - `+0x06`: `u16 num_frames` (`1..=256`)
//!   - `+0x08`: `u16 vram_bytes`
//!   - `+0x0A`: `u16 version_flags` (`0x0000`, `0x0100`, `0x0200`, or `0x0300`)
//!   - `+0x0C`: `u16 frame_offsets[num_frames]` relative to `meta_off + 0x0C` (`frame_offsets[0] == num_frames * 2`)
//!   - Followed by `num_frames` variable-length frame descriptors (`+0x00`: `flags_and_oam`,
//!     `+0x02`: `width`, `+0x03`: `height`, `+0x04`: `u16 data_offset`).
//! - **Frame Pixel Data Bank** (`data_off .. pack_end`):
//!   Two verified studio generations:
//!   - **V2 Indexed**: Per-frame `data_offset` indexes into `data_off`; each frame is decoded via
//!     Griptonite v2 LZ-RLE (`flags & 0x40`), GBA BIOS RLE `0x30` (`flags & 0x20`), or raw 4bpp
//!     (`(flags & 0x60) == 0`), matching exact unpacked `(width * height) / 2` bytes.
//!   - **V1 Sequential (`ALPE`)**: Contiguous 4-byte-aligned streams starting at `data_off`, each
//!     decoded via Griptonite v1 LZ-RLE (`decode_griptonite_lzrle_v1`) or GBA BIOS RLE `0x30`
//!     (`decode_rle`), each producing a non-zero multiple of 32 bytes (4bpp GBA tiles).

#![forbid(unsafe_code)]

use std::collections::HashSet;

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_griptonite_lzrle_v1, decode_rle};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST};
use crate::ROM_BUS_BASE;

/// Minimum ROM bus address for Griptonite meta-first sprite packs.
const MIN_META_VA: u32 = ROM_BUS_BASE + 0x0002_0000;
/// Maximum byte span of the metadata header block (`128 KiB`).
const MAX_META_BLOCK_SPAN: usize = 0x0002_0000;
/// Maximum frame count per sprite pack.
pub const MAX_FRAMES: usize = 256;
/// Maximum unpacked tile bytes per single frame (`64 KiB`).
const MAX_FRAME_UNPACKED: usize = 64 * 1024;

/// Generation variant of a meta-first Griptonite sprite pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GriptoniteMetaFirstVariant {
    /// V2 indexed offsets with Griptonite v2 LZ-RLE / BIOS RLE / raw frames.
    V2Indexed,
    /// V1 sequential 4-byte-aligned streams with Griptonite v1 LZ-RLE / BIOS RLE frames.
    V1Sequential,
}

/// Parsed Griptonite meta-first sprite pack (`studio.griptonite-sprite-metafirst`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GriptoniteMetaFirstPack {
    /// Detected pack generation variant.
    pub variant: GriptoniteMetaFirstVariant,
    /// Byte offset of the frame data bank relative to pack start (`data_off - meta_off`).
    pub data_offset: usize,
    /// Number of frames in the pack.
    pub num_frames: usize,
    /// Header `version_flags` field (`+0x0A`).
    pub version_flags: u16,
    /// Count of compressed frames (LZ-RLE or BIOS RLE) verified by full decompression.
    pub compressed_frames: usize,
    /// Raw pack bytes (`[meta_off .. pack_end)`) for byte-identical serialization.
    pub raw: Vec<u8>,
}

impl GriptoniteMetaFirstPack {
    /// Exact consumed byte length of this sprite pack.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize back to exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Decode a Griptonite v2 self-terminating LZ-RLE stream (`0x00` = EOS, `0x40..=0x7F` = fill +3,
/// `0x80..=0xFF` = long fill +0x42 or LZ77 +2), returning `(decoded_len, end_offset)`.
fn decode_lzrle_v2_len(buf: &[u8], start: usize, max_out: usize) -> Option<(usize, usize)> {
    let mut pos = start;
    let mut out_len = 0usize;
    let n = buf.len();
    while pos < n {
        let b0 = buf[pos];
        pos += 1;
        if b0 == 0 {
            return Some((out_len, pos));
        }
        if b0 < 0x40 {
            let cnt = usize::from(b0);
            if pos + cnt > n || out_len + cnt > max_out {
                return None;
            }
            pos += cnt;
            out_len += cnt;
        } else if b0 < 0x80 {
            if pos >= n {
                return None;
            }
            pos += 1;
            let cnt = usize::from(b0 & 0x3F) + 3;
            if out_len + cnt > max_out {
                return None;
            }
            out_len += cnt;
        } else {
            if pos >= n {
                return None;
            }
            let b1 = buf[pos];
            pos += 1;
            let lf = usize::from(b1 & 0x1F);
            let arg10 = (usize::from(b0 & 0x7F) << 3) | usize::from(b1 >> 5);
            if lf == 0 {
                if pos >= n {
                    return None;
                }
                pos += 1;
                let cnt = arg10 + 0x42;
                if out_len + cnt > max_out {
                    return None;
                }
                out_len += cnt;
            } else {
                if arg10 == 0 || arg10 > out_len {
                    return None;
                }
                let cnt = lf + 2;
                if out_len + cnt > max_out {
                    return None;
                }
                out_len += cnt;
            }
        }
    }
    None
}

struct ValidatedMetaFirst {
    variant: GriptoniteMetaFirstVariant,
    pack_end: usize,
    num_frames: usize,
    version_flags: u16,
    compressed_frames: usize,
}

fn validate_meta_first_at(
    buf: &[u8],
    meta_off: usize,
    data_off: usize,
) -> Option<ValidatedMetaFirst> {
    let n = buf.len();
    if meta_off >= data_off || data_off >= n {
        return None;
    }
    let meta_sz = data_off - meta_off;
    if !(16..=MAX_META_BLOCK_SPAN).contains(&meta_sz) {
        return None;
    }

    let max_w = buf[meta_off];
    let max_h = buf[meta_off + 1];
    if max_w == 0 || max_h == 0 || (max_w & 7) != 0 || (max_h & 7) != 0 {
        return None;
    }
    let nf = u16_at(buf, meta_off + 6).ok()? as usize;
    if !(1..=MAX_FRAMES).contains(&nf) {
        return None;
    }
    let vf = u16_at(buf, meta_off + 10).ok()?;
    if !matches!(vf, 0x0000 | 0x0100 | 0x0200 | 0x0300) {
        return None;
    }
    let tbl_end = meta_off.checked_add(12)?.checked_add(nf * 2)?;
    if tbl_end >= data_off {
        return None;
    }
    if u16_at(buf, meta_off + 12).ok()? as usize != nf * 2 {
        return None;
    }

    // Validate frame descriptor table monotonicity and basic frame dimensions
    let mut prev_foff = 0usize;
    for i in 0..nf {
        let foff = u16_at(buf, meta_off + 12 + i * 2).ok()? as usize;
        if i > 0 && foff <= prev_foff {
            return None;
        }
        let fstart = meta_off.checked_add(12)?.checked_add(foff)?;
        if fstart.checked_add(6)? > data_off {
            return None;
        }
        let fw = buf[fstart + 2];
        let fh = buf[fstart + 3];
        if fw == 0 || fh == 0 || (fw & 7) != 0 || (fh & 7) != 0 {
            return None;
        }
        prev_foff = foff;
    }

    // 1. Try V2 Indexed (Griptonite LZ-RLE v2 / BIOS RLE 0x30 / raw 4bpp)
    {
        let mut ok_v2 = true;
        let mut max_end = 0usize;
        let mut comp_cnt = 0usize;
        for i in 0..nf {
            let foff = u16_at(buf, meta_off + 12 + i * 2).ok()? as usize;
            let fstart = meta_off + 12 + foff;
            let flags = buf[fstart];
            let fw = usize::from(buf[fstart + 2]);
            let fh = usize::from(buf[fstart + 3]);
            let doff = u16_at(buf, fstart + 4).ok()? as usize;
            let exp = (fw * fh) / 2;
            let abs_d = match data_off.checked_add(doff) {
                Some(v) if v < n => v,
                _ => {
                    ok_v2 = false;
                    break;
                }
            };
            let codec = flags & 0x60;
            let fend = if codec == 0x40 {
                match decode_lzrle_v2_len(buf, abs_d, exp.saturating_add(16)) {
                    Some((out_len, end_pos)) if out_len == exp => {
                        comp_cnt += 1;
                        end_pos - data_off
                    }
                    _ => {
                        ok_v2 = false;
                        break;
                    }
                }
            } else if codec == 0x20 {
                if buf[abs_d] != 0x30 {
                    ok_v2 = false;
                    break;
                }
                match decode_rle(&buf[abs_d..], exp.saturating_add(16)) {
                    Ok(dec) if dec.bytes.len() == exp => {
                        comp_cnt += 1;
                        doff + dec.consumed
                    }
                    _ => {
                        ok_v2 = false;
                        break;
                    }
                }
            } else if codec == 0x00 {
                let end = doff.saturating_add(exp);
                if data_off.saturating_add(end) > n {
                    ok_v2 = false;
                    break;
                }
                end
            } else {
                ok_v2 = false;
                break;
            };
            if fend > max_end {
                max_end = fend;
            }
        }
        if ok_v2 && max_end > 0 && comp_cnt >= 1 {
            let pack_end = data_off.checked_add(align_up_4(max_end))?;
            if pack_end <= n {
                return Some(ValidatedMetaFirst {
                    variant: GriptoniteMetaFirstVariant::V2Indexed,
                    pack_end,
                    num_frames: nf,
                    version_flags: vf,
                    compressed_frames: comp_cnt,
                });
            }
        }
    }

    // 2. Try V1 Sequential (ALPE: Griptonite v1 LZ-RLE + BIOS RLE 0x30)
    {
        let mut pos = data_off;
        let mut ok_v1 = true;
        let mut comp_cnt = 0usize;
        for _ in 0..nf {
            if pos >= n {
                ok_v1 = false;
                break;
            }
            // Check BIOS RLE 0x30 first if tag byte == 0x30 and declared size is plausible tile multiple
            let mut decoded_bios = false;
            if buf[pos] == 0x30 && pos + 4 <= n {
                if let Ok(dec) = decode_rle(&buf[pos..], MAX_FRAME_UNPACKED) {
                    if !dec.bytes.is_empty() && (dec.bytes.len() & 31) == 0 && dec.consumed >= 6 {
                        pos = align_up_4(pos + dec.consumed);
                        comp_cnt += 1;
                        decoded_bios = true;
                    }
                }
            }
            if !decoded_bios {
                match decode_griptonite_lzrle_v1(&buf[pos..], MAX_FRAME_UNPACKED) {
                    Ok(dec) if !dec.bytes.is_empty() && (dec.bytes.len() & 31) == 0 => {
                        pos = align_up_4(pos + dec.consumed);
                        comp_cnt += 1;
                    }
                    _ => {
                        ok_v1 = false;
                        break;
                    }
                }
            }
        }
        if ok_v1 && comp_cnt >= 1 && pos > data_off && pos <= n {
            return Some(ValidatedMetaFirst {
                variant: GriptoniteMetaFirstVariant::V1Sequential,
                pack_end: pos,
                num_frames: nf,
                version_flags: vf,
                compressed_frames: comp_cnt,
            });
        }
    }

    None
}

/// Parse a self-contained `studio.griptonite-sprite-metafirst` slice (`meta_off .. pack_end`).
pub fn parse(slice: &[u8]) -> Result<GriptoniteMetaFirstPack> {
    if slice.len() < 24 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 24,
            available: slice.len(),
        });
    }
    let nf = u16_at(slice, 6)? as usize;
    if !(1..=MAX_FRAMES).contains(&nf) {
        return Err(Error::InvalidField {
            what: "griptonite_metafirst_num_frames",
            value: nf as u64,
        });
    }
    let tbl_end = 12usize.saturating_add(nf * 2);
    if tbl_end >= slice.len() {
        return Err(Error::InvalidField {
            what: "griptonite_metafirst_table_end",
            value: tbl_end as u64,
        });
    }
    let last_foff = u16_at(slice, 12 + (nf - 1) * 2)? as usize;
    let last_fstart = 12usize.saturating_add(last_foff);
    if last_fstart + 6 >= slice.len() {
        return Err(Error::InvalidField {
            what: "griptonite_metafirst_last_frame",
            value: last_fstart as u64,
        });
    }
    let last_n_oam = usize::from(slice[last_fstart] & 0x1F);

    // Try exact descriptor-size candidates first, then bounded scan up to MAX_META_BLOCK_SPAN
    let mut candidates = Vec::with_capacity(8);
    for oam_sz in [12usize, 4usize] {
        for hdr_sz in [22usize, 14, 10, 12, 16, 18] {
            let cand = align_up_4(last_fstart + hdr_sz + last_n_oam * oam_sz);
            if cand < slice.len() && cand <= MAX_META_BLOCK_SPAN && !candidates.contains(&cand) {
                candidates.push(cand);
            }
        }
    }
    for data_off in candidates {
        if let Some(v) = validate_meta_first_at(slice, 0, data_off) {
            if v.pack_end == slice.len() {
                return Ok(GriptoniteMetaFirstPack {
                    variant: v.variant,
                    data_offset: data_off,
                    num_frames: v.num_frames,
                    version_flags: v.version_flags,
                    compressed_frames: v.compressed_frames,
                    raw: slice.to_vec(),
                });
            }
        }
    }

    // Fallback bounded 4-byte scan for packs with extra metadata tables between descriptors and data
    let scan_lo = align_up_4(last_fstart + 6);
    let scan_hi = slice.len().min(MAX_META_BLOCK_SPAN);
    let mut data_off = scan_lo;
    while data_off < scan_hi {
        if let Some(v) = validate_meta_first_at(slice, 0, data_off) {
            if v.pack_end == slice.len() {
                return Ok(GriptoniteMetaFirstPack {
                    variant: v.variant,
                    data_offset: data_off,
                    num_frames: v.num_frames,
                    version_flags: v.version_flags,
                    compressed_frames: v.compressed_frames,
                    raw: slice.to_vec(),
                });
            }
        }
        data_off += 4;
    }

    Err(Error::InvalidField {
        what: "griptonite_sprite_metafirst",
        value: slice.len() as u64,
    })
}

/// Scan a GBA ROM image for `studio.griptonite-sprite-metafirst` pointer-paired sprite packs.
pub fn scan_griptonite_sprite_metafirst(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let n = rom.len();
    if n < 64 {
        return Vec::new();
    }
    let end_addr = u64::from(ROM_BASE_U32) + (n as u64);
    let word_count = n / 4;
    let mut seen_meta: HashSet<u32> = HashSet::new();
    let mut found: Vec<(usize, usize, GriptoniteMetaFirstVariant, usize)> = Vec::new();

    for idx in 0..word_count.saturating_sub(1) {
        let Ok(p0) = u32_at(rom, idx * 4) else {
            continue;
        };
        if p0 < MIN_META_VA || u64::from(p0) >= end_addr || (p0 & 3) != 0 {
            continue;
        }
        let Ok(p1) = u32_at(rom, (idx + 1) * 4) else {
            continue;
        };
        if p1 <= p0 || u64::from(p1) >= end_addr || (p1 & 3) != 0 {
            continue;
        }
        if (p1 - p0) as usize > MAX_META_BLOCK_SPAN {
            continue;
        }
        if seen_meta.contains(&p0) {
            continue;
        }

        let meta_off = (p0 - ROM_BUS_BASE) as usize;
        let data_off = (p1 - ROM_BUS_BASE) as usize;
        if let Some(v) = validate_meta_first_at(rom, meta_off, data_off) {
            if parse(&rom[meta_off..v.pack_end]).is_ok() {
                seen_meta.insert(p0);
                found.push((meta_off, v.pack_end - meta_off, v.variant, v.num_frames));
            }
        }
    }

    found.sort_by_key(|&(off, _, _, _)| off);
    let mut out = Vec::with_capacity(found.len());
    let mut last_end = 0usize;
    for (off, size, variant, nf) in found {
        if off < last_end {
            continue;
        }
        last_end = off + size;
        let subkind = match variant {
            GriptoniteMetaFirstVariant::V1Sequential => "griptonite_metafirst_v1",
            GriptoniteMetaFirstVariant::V2Indexed => "griptonite_metafirst_v2",
        };
        let _ = nf;
        out.push(DetectedFormatExtent {
            format_id: FORMAT_ID_GRIPTONITE_SPRITE_METAFIRST,
            offset: off,
            size,
            subkind,
        });
    }
    out
}

/// Validate a standalone [`GriptoniteMetaFirstPack`] slice (for `gbakit map verify`).
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    parse(slice).map(|_| ()).map_err(|e| e.to_string())
}

const ROM_BASE_U32: u32 = ROM_BUS_BASE;

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_griptonite_lzrle_v1;

    #[test]
    fn roundtrip_synthetic_v1_metafirst_pack() {
        let tile_frame = vec![0x12u8; 64]; // 2 tiles (64 B)
        let enc = encode_griptonite_lzrle_v1(&tile_frame).expect("encode");
        let enc_aligned = align_up_4(enc.len());

        // Build metadata block: 12B hdr + 2B foff + 22B desc + 12B OAM = 48B
        let mut pack = Vec::new();
        pack.extend_from_slice(&[16, 16]); // max_w, max_h
        pack.extend_from_slice(&[0, 0, 0, 0]);
        pack.extend_from_slice(&1u16.to_le_bytes()); // nf = 1
        pack.extend_from_slice(&0x0040u16.to_le_bytes()); // vram
        pack.extend_from_slice(&0x0200u16.to_le_bytes()); // vf = 0x0200
        pack.extend_from_slice(&2u16.to_le_bytes()); // foffs[0] = 2
        // Frame 0 desc (22B + 1*12B = 34B)
        pack.extend_from_slice(&[0x41, 0x00, 16, 16, 0x00, 0x00]);
        pack.resize(pack.len() + 16 + 12, 0);
        assert_eq!(pack.len(), 48);
        pack.extend_from_slice(&enc);
        pack.resize(48 + enc_aligned, 0);

        let parsed = parse(&pack).expect("parse");
        assert_eq!(parsed.variant, GriptoniteMetaFirstVariant::V1Sequential);
        assert_eq!(parsed.num_frames, 1);
        assert_eq!(parsed.consumed_end(), pack.len());
        assert_eq!(parsed.to_bytes().expect("to_bytes"), pack);
    }
}
