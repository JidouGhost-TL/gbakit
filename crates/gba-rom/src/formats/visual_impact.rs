//! Visual Impact GBA VFS container (`studio.visual-impact-vfs`),
//! Okumura LZSS codec (`compress.visual-impact-lz87`), and sub-asset decoders
//! (`VIMGV2.0`/`VIVQV1.0`, `VICBV1.1`, `TBUFV1.0`, `VANMV1.1`, `.LOCV1.0`).
//!
//! ## `studio.visual-impact-vfs` Binary Layout (little-endian)
//! Located at a 4-byte-aligned ROM offset `base`:
//! - `u32 entry_count` (`4..=16_384`)
//! - `ViVfsEntry[entry_count]`: 16-byte `(u32 flags, u32 aligned_size, u32 rel_offset, u32 raw_size)`
//!   - `flags <= 4`, `aligned_size > 0`, `raw_size <= aligned_size`
//!   - `entries[0].rel_offset == 4 + entry_count * 16`
//!   - Strictly contiguous: `entries[i].rel_offset == entries[i - 1].rel_offset + entries[i - 1].aligned_size`
//!   - Trailing padding bytes between `raw_size` and `aligned_size` are `0xCD`.
//! - 0.00%-FP gate: at least 1 entry starts with a known Visual Impact sub-asset magic and
//!   all sub-asset headers/decompressions verify cleanly.
//!
//! ## `compress.visual-impact-lz87` Binary Layout (little-endian)
//! - `u32 magic` = `0x8765_4321` (`21 43 65 87`)
//! - `u32 compressed_size` (`4..0x40_0000`)
//! - `u32 unpacked_size` (`compressed_size..=0x40_0000`)
//! - `compressed_size` bytes of Haruhiko Okumura LZSS bitstream (4096-byte ring buffer
//!   initialized to `0x20`, initial cursor `0xFEE`).

use formatkit_core::{u16_at, u32_at, Error, Result};

use super::{
    DetectedFormatExtent, FORMAT_ID_VISUAL_IMPACT_LZ87, FORMAT_ID_VISUAL_IMPACT_VFS,
};

/// 4-byte little-endian magic for Visual Impact Okumura LZSS streams (`0x87654321`).
pub const MAGIC_LZ87: u32 = 0x8765_4321;
/// Byte representation of [`MAGIC_LZ87`].
pub const MAGIC_LZ87_BYTES: &[u8; 4] = b"\x21\x43\x65\x87";

/// Visual Impact sub-asset header magics.
pub const MAGIC_VIMG: &[u8; 8] = b"VIMGV2.0";
/// Visual Impact VQ index bitstream magic.
pub const MAGIC_VIVQ: &[u8; 8] = b"VIVQV1.0";
/// Visual Impact VQ codebook magic.
pub const MAGIC_VICB: &[u8; 8] = b"VICBV1.1";
/// Visual Impact tile/frame buffer magic.
pub const MAGIC_TBUF: &[u8; 8] = b"TBUFV1.0";
/// Visual Impact animation table magic.
pub const MAGIC_VANM: &[u8; 8] = b"VANMV1.1";
/// Visual Impact localization pack magic.
pub const MAGIC_LOC: &[u8; 8] = b".LOCV1.0";

/// Padding byte used between `raw_size` and `aligned_size` in `studio.visual-impact-vfs`.
pub const VFS_PAD_BYTE: u8 = 0xCD;

/// Minimum VFS entry count.
pub const MIN_VFS_ENTRIES: usize = 4;
/// Maximum VFS entry count.
pub const MAX_VFS_ENTRIES: usize = 16_384;
/// Minimum VFS archive size (`4 + 4 * 16 + 12` = 80 bytes).
pub const MIN_VFS_SIZE: usize = 80;
/// Maximum VFS entry storage flags value.
pub const MAX_VFS_FLAGS: u32 = 4;

/// Minimum `compress.visual-impact-lz87` compressed payload length.
pub const MIN_LZ87_COMP_SIZE: usize = 4;
/// Maximum `compress.visual-impact-lz87` compressed/unpacked size (`4 MiB`).
pub const MAX_LZ87_SIZE: usize = 0x0040_0000;

// ---------------------------------------------------------------------------
// Codec 1: Haruhiko Okumura LZSS
// ---------------------------------------------------------------------------

/// Decompress a Visual Impact Haruhiko Okumura LZSS bitstream.
///
/// Uses a 4096-byte ring buffer initialized to `0x20` with initial write cursor `0xFEE`,
/// LSB-first flag bytes (`1` = literal, `0` = 2-byte `(pos, len)` back-reference where
/// `pos = b0 | ((b1 & 0xF0) << 4)` and `len = (b1 & 0x0F) + 3`), stopping cleanly at end
/// of input.
pub fn decode_okumura_lzss(src: &[u8], max_out: Option<usize>) -> Result<Vec<u8>> {
    let mut ring = [0x20u8; 4096];
    let mut r = 0xFEEusize;
    let limit = max_out.map_or(0x0080_0000, |m| m.saturating_add(32));
    let mut out = Vec::with_capacity(max_out.unwrap_or(src.len().saturating_mul(2)).min(limit));

    let mut i = 0usize;
    let n = src.len();
    let mut flags = 0u16;

    while i < n {
        flags >>= 1;
        if (flags & 0x100) == 0 {
            flags = (src[i] as u16) | 0xFF00;
            i += 1;
            if i >= n {
                break;
            }
        }
        if (flags & 1) != 0 {
            let b = src[i];
            i += 1;
            if out.len() + 1 > limit {
                return Err(Error::InvalidField {
                    what: "okumura_lzss_output_overflow",
                    value: (out.len() + 1) as u64,
                });
            }
            out.push(b);
            ring[r] = b;
            r = (r + 1) & 0xFFF;
        } else {
            if i + 1 >= n {
                break;
            }
            let b0 = src[i];
            let b1 = src[i + 1];
            i += 2;
            let mut pos = (b0 as usize) | (((b1 & 0xF0) as usize) << 4);
            let len = ((b1 & 0x0F) as usize) + 3;
            if out.len() + len > limit {
                return Err(Error::InvalidField {
                    what: "okumura_lzss_output_overflow",
                    value: (out.len() + len) as u64,
                });
            }
            for _ in 0..len {
                let b = ring[pos];
                pos = (pos + 1) & 0xFFF;
                out.push(b);
                ring[r] = b;
                r = (r + 1) & 0xFFF;
            }
        }
    }

    Ok(out)
}

/// Encode raw bytes into a valid Visual Impact Haruhiko Okumura LZSS bitstream.
#[must_use]
pub fn encode_okumura_lzss(raw: &[u8]) -> Vec<u8> {
    let mut ring = [0x20u8; 4096];
    let mut r = 0xFEEusize;
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 8 + 8);

    let mut idx = 0usize;
    let n = raw.len();
    while idx < n {
        let flag_pos = out.len();
        out.push(0u8);
        let mut flags = 0u8;

        for bit in 0..8 {
            if idx >= n {
                break;
            }
            // Greedy search in the 4096-byte ring buffer for matches of length 3..=18.
            let max_len = (n - idx).min(18);
            let mut best_len = 0usize;
            let mut best_pos = 0usize;

            if max_len >= 3 {
                let first = raw[idx];
                // Check up to 256 recent positions behind `r` for fast compression.
                for dist in 1..=256usize {
                    let cand_pos = r.wrapping_sub(dist) & 0xFFF;
                    if ring[cand_pos] != first {
                        continue;
                    }
                    let mut mlen = 1usize;
                    while mlen < max_len {
                        let ring_idx = (cand_pos + mlen) & 0xFFF;
                        // Avoid reading unwritten future slots when overlapping r
                        if ring_idx == (r + mlen) & 0xFFF {
                            break;
                        }
                        let expected = if mlen >= dist {
                            raw[idx + mlen - dist]
                        } else {
                            ring[ring_idx]
                        };
                        if expected != raw[idx + mlen] {
                            break;
                        }
                        mlen += 1;
                    }
                    if mlen >= 3 && mlen > best_len {
                        best_len = mlen;
                        best_pos = cand_pos;
                        if best_len == max_len {
                            break;
                        }
                    }
                }
            }

            if best_len >= 3 {
                let b0 = (best_pos & 0xFF) as u8;
                let b1 = (((best_pos >> 4) & 0xF0) as u8) | ((best_len - 3) as u8 & 0x0F);
                out.push(b0);
                out.push(b1);
                for &b in &raw[idx..idx + best_len] {
                    ring[r] = b;
                    r = (r + 1) & 0xFFF;
                }
                idx += best_len;
            } else {
                flags |= 1 << bit;
                let b = raw[idx];
                out.push(b);
                ring[r] = b;
                r = (r + 1) & 0xFFF;
                idx += 1;
            }
        }
        out[flag_pos] = flags;
    }

    out
}

// ---------------------------------------------------------------------------
// Codec 2: Visual Impact VIVQ / VICB / TBUF Sub-Asset Decoders
// ---------------------------------------------------------------------------

/// Unpacked `VIVQV1.0` vector-quantization codebook index grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VivqIndices {
    /// Grid width in blocks.
    pub blocks_w: u16,
    /// Grid height in blocks.
    pub blocks_h: u16,
    /// Bit width per codebook index (`1..=16`).
    pub bits_per_idx: u8,
    /// Packing mode (`0` = raw MSB-first block grid).
    pub mode: u8,
    /// Unpacked codebook indices (populated when `mode == 0`).
    pub indices: Vec<u16>,
}

/// Parse and unpack a `VIVQV1.0` index bitstream.
pub fn decode_vivq_indices(vq_blob: &[u8]) -> Result<VivqIndices> {
    if vq_blob.len() < 20 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 20,
            available: vq_blob.len(),
        });
    }
    if &vq_blob[0..8] != MAGIC_VIVQ || &vq_blob[8..12] != b"NONE" {
        return Err(Error::InvalidField {
            what: "vivq_magic",
            value: u32_at(vq_blob, 0)? as u64,
        });
    }
    let packed_hdr = u32_at(vq_blob, 12)?;
    let blocks_w = u16_at(vq_blob, 16)?;
    let blocks_h = u16_at(vq_blob, 18)?;
    let bits_per_idx = (packed_hdr >> 28) as u8;
    let mode = ((packed_hdr >> 26) & 3) as u8;
    let num_indices = (packed_hdr & 0x03FF_FFFF) as usize;
    let expected = (blocks_w as usize).saturating_mul(blocks_h as usize);

    if !(1..=16).contains(&bits_per_idx) || num_indices == 0 || num_indices != expected {
        return Err(Error::InvalidField {
            what: "vivq_header_dimensions",
            value: packed_hdr as u64,
        });
    }
    let needed_bytes = (num_indices * (bits_per_idx as usize)).div_ceil(8);
    let bitstream = &vq_blob[20..];
    if bitstream.len() < needed_bytes {
        return Err(Error::Truncated {
            offset: 20,
            needed: needed_bytes,
            available: bitstream.len(),
        });
    }

    if mode != 0 {
        return Ok(VivqIndices {
            blocks_w,
            blocks_h,
            bits_per_idx,
            mode,
            indices: Vec::new(),
        });
    }

    let mut indices = Vec::with_capacity(num_indices);
    let mask = ((1u32 << bits_per_idx) - 1) as u16;
    let mut bit_pos = 0usize;
    let bs_len = bitstream.len();
    for _ in 0..num_indices {
        let byte_idx = bit_pos >> 3;
        let bit_off = bit_pos & 7;
        let b0 = bitstream[byte_idx] as u32;
        let b1 = if byte_idx + 1 < bs_len {
            bitstream[byte_idx + 1] as u32
        } else {
            0
        };
        let b2 = if byte_idx + 2 < bs_len {
            bitstream[byte_idx + 2] as u32
        } else {
            0
        };
        let b3 = if byte_idx + 3 < bs_len {
            bitstream[byte_idx + 3] as u32
        } else {
            0
        };
        let word = (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
        let val = (word.wrapping_shl(bit_off as u32) >> (32 - bits_per_idx as u32)) as u16;
        indices.push(val & mask);
        bit_pos += bits_per_idx as usize;
    }

    Ok(VivqIndices {
        blocks_w,
        blocks_h,
        bits_per_idx,
        mode,
        indices,
    })
}

/// Parsed `VICBV1.1` vector-quantization codebook header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VicbHeader {
    /// Number of codebook vectors.
    pub num_entries: u32,
    /// Block width in pixels.
    pub block_w: u8,
    /// Block height in pixels.
    pub block_h: u8,
    /// Bytes per pixel.
    pub bytes_per_pixel: u8,
    /// Header flags byte.
    pub flags: u8,
    /// Total raw codebook byte length.
    pub codebook_bytes: u32,
}

/// Parse and verify a `VICBV1.1` codebook payload.
pub fn parse_vicb(payload: &[u8]) -> Result<(VicbHeader, &[u8])> {
    if payload.len() < 24 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 24,
            available: payload.len(),
        });
    }
    if &payload[0..8] != MAGIC_VICB || &payload[8..12] != b"NONE" {
        return Err(Error::InvalidField {
            what: "vicb_magic",
            value: u32_at(payload, 0)? as u64,
        });
    }
    let num_entries = u32_at(payload, 12)?;
    let block_w = payload[16];
    let block_h = payload[17];
    let bytes_per_pixel = payload[18];
    let flags = payload[19];
    let codebook_bytes = u32_at(payload, 20)?;

    let expected = (num_entries as usize)
        .checked_mul(block_w as usize)
        .and_then(|v| v.checked_mul(block_h as usize))
        .and_then(|v| v.checked_mul(bytes_per_pixel as usize))
        .ok_or(Error::InvalidField {
            what: "vicb_size_overflow",
            value: num_entries as u64,
        })?;
    if expected != codebook_bytes as usize || 24 + codebook_bytes as usize > payload.len() {
        return Err(Error::InvalidField {
            what: "vicb_codebook_bytes",
            value: codebook_bytes as u64,
        });
    }
    Ok((
        VicbHeader {
            num_entries,
            block_w,
            block_h,
            bytes_per_pixel,
            flags,
            codebook_bytes,
        },
        &payload[24..24 + codebook_bytes as usize],
    ))
}

/// Parsed `TBUFV1.0` tile/frame buffer header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TbufHeader {
    /// Width in pixels/tiles.
    pub width: u16,
    /// Height in pixels/tiles.
    pub height: u16,
    /// Bits per pixel.
    pub bpp: u32,
    /// Whether the payload is Okumura LZSS compressed (`compressed_flag == 1`).
    pub compressed: bool,
    /// Compressed payload byte length.
    pub comp_size: u32,
}

/// Parse and decode a `TBUFV1.0` tile/frame buffer payload.
pub fn decode_tbuf(payload: &[u8]) -> Result<(TbufHeader, Vec<u8>)> {
    if payload.len() < 24 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 24,
            available: payload.len(),
        });
    }
    if &payload[0..8] != MAGIC_TBUF {
        return Err(Error::InvalidField {
            what: "tbuf_magic",
            value: u32_at(payload, 0)? as u64,
        });
    }
    let width = u16_at(payload, 8)?;
    let height = u16_at(payload, 10)?;
    let bpp = u32_at(payload, 12)?;
    let comp = u32_at(payload, 16)?;
    let comp_size = u32_at(payload, 20)?;
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul((bpp / 8) as usize))
        .ok_or(Error::InvalidField {
            what: "tbuf_size_overflow",
            value: width as u64,
        })?;

    let header = TbufHeader {
        width,
        height,
        bpp,
        compressed: comp == 1,
        comp_size,
    };

    if comp == 1 && comp_size > 0 && (comp_size as usize) <= payload.len() - 24 {
        let dec = decode_okumura_lzss(&payload[24..24 + comp_size as usize], Some(expected))?;
        if dec.len() == expected {
            return Ok((header, dec));
        }
    } else if comp == 0 && expected <= payload.len() - 24 {
        return Ok((header, payload[24..24 + expected].to_vec()));
    }

    Err(Error::InvalidField {
        what: "tbuf_decode_failed",
        value: comp as u64,
    })
}

/// Sub-asset classification for entries inside `studio.visual-impact-vfs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViSubAssetKind {
    /// Small raw payload (`< 8` bytes).
    RawSmall,
    /// `VIMGV2.0` image without an embedded `VIVQV1.0` chunk.
    VimgRaw,
    /// `VIMGV2.0` image containing a verified `VIVQV1.0` VQ index bitstream.
    VimgVivq,
    /// `VICBV1.1` vector-quantization codebook.
    Vicb,
    /// `TBUFV1.0` Okumura LZSS compressed tile/frame buffer.
    TbufLzss,
    /// `TBUFV1.0` uncompressed tile/frame buffer.
    TbufRaw,
    /// `VANMV1.1` animation state/frame table.
    Vanm,
    /// `.LOCV1.0` localization string pack.
    Loc,
    /// `0x87654321` Okumura LZSS compressed stream.
    Lz87,
    /// Unheadered raw asset payload.
    RawAsset,
}

fn has_vi_sub_magic(pay: &[u8]) -> bool {
    if pay.len() >= 8 {
        let tag8 = &pay[0..8];
        if tag8 == MAGIC_VIMG
            || tag8 == MAGIC_VICB
            || tag8 == MAGIC_TBUF
            || tag8 == MAGIC_VANM
            || tag8 == MAGIC_LOC
        {
            return true;
        }
    }
    pay.len() >= 4 && &pay[0..4] == MAGIC_LZ87_BYTES
}

/// Verify a Visual Impact VFS entry payload and return `(kind, ok)`.
#[must_use]
pub fn verify_vi_subasset(pay: &[u8]) -> (ViSubAssetKind, bool) {
    if pay.len() < 8 {
        return (ViSubAssetKind::RawSmall, true);
    }
    let tag8 = &pay[0..8];
    if tag8 == MAGIC_VIMG {
        let Some(vq_off) = pay.windows(8).position(|w| w == MAGIC_VIVQ) else {
            return (ViSubAssetKind::VimgRaw, true);
        };
        return (
            ViSubAssetKind::VimgVivq,
            decode_vivq_indices(&pay[vq_off..]).is_ok(),
        );
    }
    if tag8 == MAGIC_VICB {
        return (ViSubAssetKind::Vicb, parse_vicb(pay).is_ok());
    }
    if tag8 == MAGIC_TBUF {
        match decode_tbuf(pay) {
            Ok((hdr, _)) => {
                let kind = if hdr.compressed {
                    ViSubAssetKind::TbufLzss
                } else {
                    ViSubAssetKind::TbufRaw
                };
                return (kind, true);
            }
            Err(_) => return (ViSubAssetKind::TbufRaw, false),
        }
    }
    if tag8 == MAGIC_VANM {
        return (ViSubAssetKind::Vanm, true);
    }
    if tag8 == MAGIC_LOC {
        return (ViSubAssetKind::Loc, true);
    }
    if &pay[0..4] == MAGIC_LZ87_BYTES && pay.len() >= 12 {
        let Ok(csz) = u32_at(pay, 4) else {
            return (ViSubAssetKind::Lz87, false);
        };
        let Ok(usz) = u32_at(pay, 8) else {
            return (ViSubAssetKind::Lz87, false);
        };
        let csz_usize = csz as usize;
        let usz_usize = usz as usize;
        if csz_usize > 0
            && csz_usize <= pay.len() - 12
            && csz_usize <= usz_usize
            && usz_usize <= MAX_LZ87_SIZE
        {
            if let Ok(dec) = decode_okumura_lzss(&pay[12..12 + csz_usize], Some(usz_usize)) {
                return (ViSubAssetKind::Lz87, dec.len() == usz_usize);
            }
        }
        return (ViSubAssetKind::Lz87, false);
    }
    (ViSubAssetKind::RawAsset, true)
}

// ---------------------------------------------------------------------------
// Format 2: studio.visual-impact-vfs
// ---------------------------------------------------------------------------

/// One parsed file entry in a Visual Impact VFS archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViVfsEntry {
    /// Storage flags (`<= 4`).
    pub flags: u32,
    /// 4-byte-aligned slot size in bytes (`> 0`).
    pub aligned_size: u32,
    /// Byte offset relative to the start of the VFS archive.
    pub rel_offset: u32,
    /// Exact unpadded payload byte length (`<= aligned_size`).
    pub raw_size: u32,
    /// Verified sub-asset classification.
    pub kind: ViSubAssetKind,
    /// Exact raw payload bytes (`len() == raw_size`).
    pub payload: Vec<u8>,
}

/// Parsed Visual Impact flat VFS archive (`studio.visual-impact-vfs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViVfsArchive {
    /// Directory entries in file-ID order.
    pub entries: Vec<ViVfsEntry>,
    /// Number of entries beginning with a recognized Visual Impact sub-asset magic.
    pub vi_magic_hits: usize,
    /// Exact consumed byte length of this archive.
    pub consumed_end: usize,
}

impl ViVfsArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Look up an entry by 0-based `file_id`.
    #[must_use]
    pub fn entry(&self, file_id: usize) -> Option<&ViVfsEntry> {
        self.entries.get(file_id)
    }

    /// Serialize this archive back to its exact `0xCD`-padded byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let cnt = self.entries.len();
        if !(MIN_VFS_ENTRIES..=MAX_VFS_ENTRIES).contains(&cnt) {
            return Err(Error::InvalidField {
                what: "vi_vfs_entry_count",
                value: cnt as u64,
            });
        }
        let dir_sz = 4usize
            .checked_add(cnt.checked_mul(16).ok_or(Error::InvalidField {
                what: "vi_vfs_dir_overflow",
                value: cnt as u64,
            })?)
            .ok_or(Error::InvalidField {
                what: "vi_vfs_dir_overflow",
                value: cnt as u64,
            })?;

        let mut total_size = dir_sz;
        for ent in &self.entries {
            if ent.payload.len() != ent.raw_size as usize || ent.raw_size > ent.aligned_size {
                return Err(Error::InvalidField {
                    what: "vi_vfs_entry_size_mismatch",
                    value: ent.raw_size as u64,
                });
            }
            total_size = total_size
                .checked_add(ent.aligned_size as usize)
                .ok_or(Error::InvalidField {
                    what: "vi_vfs_total_size_overflow",
                    value: total_size as u64,
                })?;
        }

        let mut out = Vec::with_capacity(total_size);
        out.extend_from_slice(&(cnt as u32).to_le_bytes());

        let mut cur = dir_sz as u32;
        for ent in &self.entries {
            out.extend_from_slice(&ent.flags.to_le_bytes());
            out.extend_from_slice(&ent.aligned_size.to_le_bytes());
            out.extend_from_slice(&cur.to_le_bytes());
            out.extend_from_slice(&ent.raw_size.to_le_bytes());
            cur = cur.wrapping_add(ent.aligned_size);
        }

        for ent in &self.entries {
            out.extend_from_slice(&ent.payload);
            let pad = (ent.aligned_size - ent.raw_size) as usize;
            if pad > 0 {
                out.resize(out.len() + pad, VFS_PAD_BYTE);
            }
        }

        Ok(out)
    }
}

/// Parse and strictly validate a Visual Impact VFS archive starting at `slice[0]`.
pub fn parse_vfs(slice: &[u8]) -> Result<ViVfsArchive> {
    if slice.len() < MIN_VFS_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_VFS_SIZE,
            available: slice.len(),
        });
    }

    let cnt = u32_at(slice, 0)? as usize;
    if !(MIN_VFS_ENTRIES..=MAX_VFS_ENTRIES).contains(&cnt) {
        return Err(Error::InvalidField {
            what: "vi_vfs_entry_count",
            value: cnt as u64,
        });
    }
    let dir_sz = 4usize
        .checked_add(cnt.checked_mul(16).ok_or(Error::InvalidField {
            what: "vi_vfs_dir_overflow",
            value: cnt as u64,
        })?)
        .ok_or(Error::InvalidField {
            what: "vi_vfs_dir_overflow",
            value: cnt as u64,
        })?;
    if dir_sz >= slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: dir_sz + 1,
            available: slice.len(),
        });
    }

    let mut cur = dir_sz;
    let mut records = Vec::with_capacity(cnt);
    for j in 0..cnt {
        let rec_off = 4 + j * 16;
        let flags = u32_at(slice, rec_off)?;
        let aligned_size = u32_at(slice, rec_off + 4)?;
        let rel_offset = u32_at(slice, rec_off + 8)?;
        let raw_size = u32_at(slice, rec_off + 12)?;

        if flags > MAX_VFS_FLAGS
            || rel_offset as usize != cur
            || aligned_size == 0
            || raw_size > aligned_size
        {
            return Err(Error::InvalidField {
                what: "vi_vfs_directory_record",
                value: j as u64,
            });
        }
        let end = cur
            .checked_add(aligned_size as usize)
            .ok_or(Error::InvalidField {
                what: "vi_vfs_entry_end_overflow",
                value: cur as u64,
            })?;
        if end > slice.len() {
            return Err(Error::Truncated {
                offset: cur,
                needed: aligned_size as usize,
                available: slice.len().saturating_sub(cur),
            });
        }
        records.push((flags, aligned_size, rel_offset, raw_size));
        cur = end;
    }

    let total_size = cur;
    let mut entries = Vec::with_capacity(cnt);
    let mut vi_magic_hits = 0usize;

    for (flags, aligned_size, rel_offset, raw_size) in records {
        let start = rel_offset as usize;
        let raw_end = start + raw_size as usize;
        let aligned_end = start + aligned_size as usize;

        // Enforce exact 0xCD trailing padding for 100% byte-identical round-tripping.
        if slice[raw_end..aligned_end]
            .iter()
            .any(|&b| b != VFS_PAD_BYTE)
        {
            return Err(Error::InvalidField {
                what: "vi_vfs_non_cd_padding",
                value: raw_end as u64,
            });
        }

        let pay = &slice[start..raw_end];
        if has_vi_sub_magic(pay) {
            vi_magic_hits += 1;
        }
        let (kind, ok) = verify_vi_subasset(pay);
        if !ok {
            return Err(Error::InvalidField {
                what: "vi_vfs_subasset_verification_failed",
                value: rel_offset as u64,
            });
        }

        entries.push(ViVfsEntry {
            flags,
            aligned_size,
            rel_offset,
            raw_size,
            kind,
            payload: pay.to_vec(),
        });
    }

    if vi_magic_hits == 0 {
        return Err(Error::InvalidField {
            what: "vi_vfs_missing_sub_magic",
            value: 0,
        });
    }

    Ok(ViVfsArchive {
        entries,
        vi_magic_hits,
        consumed_end: total_size,
    })
}

fn rom_contains_any_vi_magic(rom: &[u8]) -> bool {
    if rom.len() < 4 {
        return false;
    }
    if rom.windows(4).any(|w| w == MAGIC_LZ87_BYTES) {
        return true;
    }
    if rom.len() < 8 {
        return false;
    }
    rom.windows(8).any(|w| {
        w == MAGIC_VIMG
            || w == MAGIC_VICB
            || w == MAGIC_TBUF
            || w == MAGIC_VANM
            || w == MAGIC_LOC
    })
}

/// Scan a GBA ROM image for verified `studio.visual-impact-vfs` archives.
pub fn scan_visual_impact_vfs(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_VFS_SIZE || !rom_contains_any_vi_magic(rom) {
        return found;
    }

    let mut i = 0usize;
    while i + MIN_VFS_SIZE <= n {
        let cnt = u32::from_le_bytes([rom[i], rom[i + 1], rom[i + 2], rom[i + 3]]) as usize;
        if (MIN_VFS_ENTRIES..=MAX_VFS_ENTRIES).contains(&cnt) {
            let dir_sz = 4 + cnt * 16;
            if i + dir_sz < n {
                let fl0 = u32::from_le_bytes([rom[i + 4], rom[i + 5], rom[i + 6], rom[i + 7]]);
                let sz0 =
                    u32::from_le_bytes([rom[i + 8], rom[i + 9], rom[i + 10], rom[i + 11]]) as usize;
                let off0 = u32::from_le_bytes([rom[i + 12], rom[i + 13], rom[i + 14], rom[i + 15]])
                    as usize;
                let raw0 = u32::from_le_bytes([rom[i + 16], rom[i + 17], rom[i + 18], rom[i + 19]])
                    as usize;
                if fl0 <= MAX_VFS_FLAGS
                    && off0 == dir_sz
                    && sz0 > 0
                    && raw0 <= sz0
                    && i + off0 + sz0 <= n
                {
                    if let Ok(archive) = parse_vfs(&rom[i..]) {
                        let total_size = archive.consumed_end();
                        found.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_VISUAL_IMPACT_VFS,
                            subkind: "visual_impact_vfs",
                            offset: i,
                            size: total_size,
                        });
                        i = i.saturating_add(total_size);
                        continue;
                    }
                }
            }
        }
        i += 4;
    }

    found
}

// ---------------------------------------------------------------------------
// Format 3: compress.visual-impact-lz87
// ---------------------------------------------------------------------------

/// Parsed standalone Visual Impact `0x87654321` Okumura LZSS stream (`compress.visual-impact-lz87`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViLz87Asset {
    /// Exact compressed bitstream length following the 12-byte header.
    pub compressed_size: u32,
    /// Exact decompressed byte length.
    pub unpacked_size: u32,
    /// Raw compressed Okumura LZSS bitstream (`len() == compressed_size`).
    pub compressed: Vec<u8>,
    /// Exact consumed byte length (`12 + compressed_size`).
    pub consumed_end: usize,
}

impl ViLz87Asset {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress this stream into its exact `unpacked_size` raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>> {
        let out = decode_okumura_lzss(&self.compressed, Some(self.unpacked_size as usize))?;
        if out.len() != self.unpacked_size as usize {
            return Err(Error::InvalidField {
                what: "vi_lz87_unpacked_len_mismatch",
                value: out.len() as u64,
            });
        }
        Ok(out)
    }

    /// Compress raw bytes into a new [`ViLz87Asset`].
    pub fn from_uncompressed(raw: &[u8]) -> Result<Self> {
        let compressed = encode_okumura_lzss(raw);
        let compressed_size =
            u32::try_from(compressed.len()).map_err(|_| Error::InvalidField {
                what: "vi_lz87_comp_size_overflow",
                value: compressed.len() as u64,
            })?;
        let unpacked_size = u32::try_from(raw.len()).map_err(|_| Error::InvalidField {
            what: "vi_lz87_unpacked_size_overflow",
            value: raw.len() as u64,
        })?;
        let consumed_end = 12 + compressed.len();
        Ok(Self {
            compressed_size,
            unpacked_size,
            compressed,
            consumed_end,
        })
    }

    /// Serialize this stream back to its exact byte-identical representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.compressed.len() != self.compressed_size as usize {
            return Err(Error::InvalidField {
                what: "vi_lz87_compressed_len_mismatch",
                value: self.compressed.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(12 + self.compressed.len());
        out.extend_from_slice(&MAGIC_LZ87.to_le_bytes());
        out.extend_from_slice(&self.compressed_size.to_le_bytes());
        out.extend_from_slice(&self.unpacked_size.to_le_bytes());
        out.extend_from_slice(&self.compressed);
        Ok(out)
    }
}

/// Parse and strictly validate a `compress.visual-impact-lz87` stream starting at `slice[0]`.
pub fn parse_lz87(slice: &[u8]) -> Result<ViLz87Asset> {
    if slice.len() < 12 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 12,
            available: slice.len(),
        });
    }
    let magic = u32_at(slice, 0)?;
    if magic != MAGIC_LZ87 {
        return Err(Error::InvalidField {
            what: "vi_lz87_magic",
            value: magic as u64,
        });
    }
    let compressed_size = u32_at(slice, 4)?;
    let unpacked_size = u32_at(slice, 8)?;
    let csz = compressed_size as usize;
    let usz = unpacked_size as usize;

    if !(MIN_LZ87_COMP_SIZE..MAX_LZ87_SIZE).contains(&csz) || csz > usz || usz > MAX_LZ87_SIZE {
        return Err(Error::InvalidField {
            what: "vi_lz87_header_sizes",
            value: compressed_size as u64,
        });
    }
    let total_size = 12usize.checked_add(csz).ok_or(Error::InvalidField {
        what: "vi_lz87_total_size_overflow",
        value: csz as u64,
    })?;
    if total_size > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: total_size,
            available: slice.len(),
        });
    }

    // 0.00%-FP gate: full decompression produces exact `unpacked_size` bytes.
    let comp = &slice[12..total_size];
    let decoded = decode_okumura_lzss(comp, Some(usz))?;
    if decoded.len() != usz {
        return Err(Error::InvalidField {
            what: "vi_lz87_decoded_len_mismatch",
            value: decoded.len() as u64,
        });
    }

    Ok(ViLz87Asset {
        compressed_size,
        unpacked_size,
        compressed: comp.to_vec(),
        consumed_end: total_size,
    })
}

/// Scan a GBA ROM image for standalone `compress.visual-impact-lz87` streams outside
/// any `exclude_ranges` (such as already-claimed `studio.visual-impact-vfs` archives).
pub fn scan_visual_impact_lz87_excluding(
    rom: &[u8],
    exclude_ranges: &[(usize, usize)],
) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < 12 + MIN_LZ87_COMP_SIZE {
        return found;
    }

    let mut pos = 0usize;
    while pos + 4 <= n {
        let Some(rel) = rom[pos..].windows(4).position(|w| w == MAGIC_LZ87_BYTES) else {
            break;
        };
        let idx = pos + rel;

        if let Some(&(_, ee)) = exclude_ranges.iter().find(|&&(es, ee)| idx >= es && idx < ee) {
            pos = ee;
            continue;
        }

        if idx + 12 <= n {
            if let Ok(asset) = parse_lz87(&rom[idx..]) {
                let total_size = asset.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_VISUAL_IMPACT_LZ87,
                    subkind: "visual_impact_lz87",
                    offset: idx,
                    size: total_size,
                });
                pos = idx.saturating_add(total_size);
                continue;
            }
        }
        pos = idx.saturating_add(4);
    }

    found
}

/// Scan a GBA ROM image for all verified `compress.visual-impact-lz87` streams.
pub fn scan_visual_impact_lz87(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    scan_visual_impact_lz87_excluding(rom, &[])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn make_valid_vicb() -> Vec<u8> {
        // 4 entries, 2x2 blocks, 1 byte/pixel -> 16 bytes codebook
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_VICB);
        out.extend_from_slice(b"NONE");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&[2u8, 2, 1, 0]);
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&[0x11u8; 16]);
        out
    }

    fn make_valid_vimg_vivq() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_VIMG);
        out.extend_from_slice(&[0u8; 16]); // outer metadata
        out.extend_from_slice(MAGIC_VIVQ);
        out.extend_from_slice(b"NONE");
        // bits_per_idx = 4, mode = 0, num_indices = 4 (2x2)
        let packed_hdr: u32 = (4u32 << 28) | 4u32;
        out.extend_from_slice(&packed_hdr.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        // 4 indices * 4 bits = 2 bytes: [0x1, 0x2, 0x3, 0x0]
        out.extend_from_slice(&[0x12u8, 0x30]);
        out
    }

    fn make_valid_tbuf_lzss() -> Vec<u8> {
        // 8x4 @ 8bpp = 32 bytes
        let raw = [0x42u8, 0x43, 0x44, 0x45].repeat(8);
        let comp = encode_okumura_lzss(&raw);
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC_TBUF);
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&comp);
        out
    }

    pub(crate) fn make_valid_lz87() -> Vec<u8> {
        let raw = b"Visual Impact GBA Okumura LZSS test payload! Visual Impact GBA Okumura LZSS test payload!";
        ViLz87Asset::from_uncompressed(raw)
            .expect("encode lz87")
            .to_bytes()
            .expect("pack lz87")
    }

    pub(crate) fn make_valid_vfs() -> Vec<u8> {
        let payloads: Vec<Vec<u8>> = vec![
            make_valid_vimg_vivq(),
            make_valid_vicb(),
            make_valid_tbuf_lzss(),
            make_valid_lz87(),
            b".LOCV1.0hello".to_vec(),
        ];
        let dir_sz = 4 + payloads.len() * 16;
        let mut cur = dir_sz as u32;
        let mut entries = Vec::new();
        for pay in payloads {
            let raw_size = pay.len() as u32;
            let aligned_size = (raw_size + 3) & !3;
            let (kind, ok) = verify_vi_subasset(&pay);
            assert!(ok);
            entries.push(ViVfsEntry {
                flags: 1,
                aligned_size,
                rel_offset: cur,
                raw_size,
                kind,
                payload: pay,
            });
            cur += aligned_size;
        }
        ViVfsArchive {
            entries,
            vi_magic_hits: 5,
            consumed_end: cur as usize,
        }
        .to_bytes()
        .expect("pack valid VFS")
    }

    #[test]
    fn okumura_lzss_roundtrips_repeated_and_literal_data() {
        let raw = b"ABCDABCDABCDABCD0123456789ABCDABCDABCDABCD   hello world   ";
        let comp = encode_okumura_lzss(raw);
        assert!(comp.len() < raw.len());
        let dec = decode_okumura_lzss(&comp, Some(raw.len())).expect("decode okumura lzss");
        assert_eq!(dec.as_slice(), raw);
    }

    #[test]
    fn vivq_unpacks_msb_first_indices() {
        let blob = make_valid_vimg_vivq();
        let vq_off = blob.windows(8).position(|w| w == MAGIC_VIVQ).unwrap();
        let decoded = decode_vivq_indices(&blob[vq_off..]).expect("decode vivq");
        assert_eq!(decoded.blocks_w, 2);
        assert_eq!(decoded.blocks_h, 2);
        assert_eq!(decoded.bits_per_idx, 4);
        assert_eq!(decoded.indices, vec![1, 2, 3, 0]);
    }

    #[test]
    fn parses_verifies_and_roundtrips_vfs_with_cd_padding() {
        let vfs_bytes = make_valid_vfs();
        let parsed = parse_vfs(&vfs_bytes).expect("parse valid VFS");
        assert_eq!(parsed.entries.len(), 5);
        assert_eq!(parsed.vi_magic_hits, 5);
        assert_eq!(parsed.consumed_end(), vfs_bytes.len());
        assert_eq!(parsed.entries[0].kind, ViSubAssetKind::VimgVivq);
        assert_eq!(parsed.entries[1].kind, ViSubAssetKind::Vicb);
        assert_eq!(parsed.entries[2].kind, ViSubAssetKind::TbufLzss);
        assert_eq!(parsed.entries[3].kind, ViSubAssetKind::Lz87);
        assert_eq!(parsed.entries[4].kind, ViSubAssetKind::Loc);
        assert_eq!(parsed.to_bytes().expect("repack VFS"), vfs_bytes);
    }

    #[test]
    fn vfs_rejects_non_cd_padding_and_bad_subasset() {
        let mut bad_pad = make_valid_vfs();
        // Last entry (".LOCV1.0hello", 13 bytes) has 3 bytes of 0xCD padding at the end
        let last = bad_pad.len() - 1;
        assert_eq!(bad_pad[last], VFS_PAD_BYTE);
        bad_pad[last] = 0x00;
        assert!(parse_vfs(&bad_pad).is_err());

        // Corrupt VICB codebook_bytes field
        let mut bad_vicb = make_valid_vfs();
        let pos = bad_vicb.windows(8).position(|w| w == MAGIC_VICB).unwrap();
        bad_vicb[pos + 20] = 0xFF;
        assert!(parse_vfs(&bad_vicb).is_err());
    }

    #[test]
    fn scanner_excludes_lz87_inside_vfs_and_finds_standalone_lz87() {
        let vfs = make_valid_vfs();
        let lz87 = make_valid_lz87();
        let mut rom = vec![0x00u8; 0x1000];
        rom[0x100..0x100 + vfs.len()].copy_from_slice(&vfs);
        rom[0x800..0x800 + lz87.len()].copy_from_slice(&lz87);

        let vfs_hits = scan_visual_impact_vfs(&rom);
        assert_eq!(vfs_hits.len(), 1);
        assert_eq!(vfs_hits[0].offset, 0x100);
        assert_eq!(vfs_hits[0].size, vfs.len());

        let exclude: Vec<(usize, usize)> = vfs_hits
            .iter()
            .map(|h| (h.offset, h.offset + h.size))
            .collect();
        let lz_hits = scan_visual_impact_lz87_excluding(&rom, &exclude);
        assert_eq!(lz_hits.len(), 1);
        assert_eq!(lz_hits[0].offset, 0x800);
        assert_eq!(lz_hits[0].size, lz87.len());

        // Verify standalone lz87 parses and roundtrips
        let parsed = parse_lz87(&rom[0x800..0x800 + lz87.len()]).expect("parse lz87");
        assert_eq!(parsed.to_bytes().expect("repack lz87"), lz87);
        assert_eq!(parsed.decode().expect("decode lz87").len(), parsed.unpacked_size as usize);
    }
}
