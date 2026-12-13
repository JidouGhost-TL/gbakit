//! Mobius Entertainment GBA engine asset parsers, symmetric writers, and ROM scanners:
//!
//! - [`FORMAT_ID_MOBIUS_CCSF`] (`audio.mobius-ccsf`): CCSF 16-bit LZ ring-buffer streaming audio archives.
//! - [`FORMAT_ID_MOBIUS_LZ_TILESET`] (`studio.mobius-lz-tileset`): 8bpp Mobius-LZ / raw 8x8 tilesets
//!   with leading 256-color GBA RGB555 palette.
//! - [`FORMAT_ID_MOBIUS_GSM_VOICE`] (`audio.mobius-gsm-voice`): GSM 06.10 Full-Rate voice clips
//!   (`u32` byte size + 33-byte `0xD0..0xDF` frames).
//! - [`FORMAT_ID_MOBIUS_SFX_PCM`] (`audio.mobius-sfx-pcm`): 12-byte-header signed 8-bit PCM SFX entries
//!   detected in contiguous chains of >= 3 entries.

use formatkit_core::{u16_at, u32_at, uint_le_at, Error, Result};

use super::{
    align_up_4, DetectedFormatExtent, FORMAT_ID_MOBIUS_CCSF, FORMAT_ID_MOBIUS_GSM_VOICE,
    FORMAT_ID_MOBIUS_LZ_TILESET, FORMAT_ID_MOBIUS_SFX_PCM,
};

/// Canonical Mobius LZ ARM decompressor prologue bytes.
pub const MOBIUS_LZ_ARM_SIG: [u8; 16] = [
    0x04, 0x40, 0x2D, 0xE5, 0xD1, 0x30, 0xD1, 0xE0, 0x00, 0x00, 0x53, 0xE3, 0x08, 0x00, 0x00, 0xBA,
];

/// Fixed CCSF codec header bytes at offset `+0x08..+0x12`:
/// `window_size=0x001000` (4096), `pad=0`, `min_len=5`, `max_len=12`, `len_bits=3`, `len_mask=7`, `lit_block=32`.
pub const CCSF_CODEC_PARAMS: [u8; 10] = [0x00, 0x00, 0x10, 0x00, 0x00, 0x05, 0x0C, 0x03, 0x07, 0x20];

/// Valid Mobius SFX PCM sample rates in Hz.
pub const MOBIUS_SFX_RATES: [u32; 8] = [
    8_000, 10_512, 11_025, 13_379, 16_000, 18_157, 21_024, 22_050,
];

const CCSF_MAGIC: &[u8; 4] = b"CCSF";
const CCSF_MIN_FILE_SIZE: usize = 32;
const CCSF_MAX_TRACKS: usize = 512;
const CCSF_MAX_TRAIL_BYTES: usize = 34;

const TILESET_PALETTE_BYTES: usize = 0x200;
const TILESET_MIN_TILES: usize = 64;
const TILESET_MAX_TILES: usize = 50_000;
const TILESET_MIN_COMPRESSED: usize = 10;
const TILESET_TILE_BYTES: usize = 64;

const GSM_FRAME_BYTES: usize = 33;
const GSM_MIN_FRAMES: usize = 12;
const GSM_MIN_PAYLOAD_BYTES: usize = GSM_MIN_FRAMES * GSM_FRAME_BYTES;
const GSM_MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

const SFX_HEADER_SIZE: u32 = 0x0000_000C;
const SFX_MIN_SAMPLES: usize = 128;
const SFX_MAX_SAMPLES: usize = 262_144;
const SFX_MIN_CHAIN: usize = 3;

#[inline]
fn is_valid_sfx_rate(rate: u32) -> bool {
    MOBIUS_SFX_RATES.contains(&rate)
}

// ---------------------------------------------------------------------------
// Core Codecs
// ---------------------------------------------------------------------------

/// Decompress a Mobius LZ stream starting at `data[offset..]` into `decomp_size` bytes.
///
/// Token encoding:
/// - `b0 < 0x80`: literal run of `b0 + 1` bytes (`1..=128`).
/// - `b0 >= 0x80`: 2-byte back-reference with `b1`:
///   - `disp = ((b0 as i8 as isize) << 2) | ((b1 >> 6) as isize)` (`-512..=-1`)
///   - `length = (b1 & 0x3F) + 3` (`3..=66`)
///
/// Returns `(decompressed_bytes, consumed_input_bytes)`.
pub fn decode_mobius_lz(data: &[u8], offset: usize, decomp_size: usize) -> Result<(Vec<u8>, usize)> {
    let initial_cap = decomp_size
        .min(data.len().saturating_sub(offset).saturating_mul(64))
        .min(64 * 1024);
    let mut out = Vec::with_capacity(initial_cap);
    let mut pos = offset;
    let mut rem = decomp_size;
    let n_data = data.len();

    while rem > 0 {
        if pos >= n_data {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let b0 = data[pos];
        pos += 1;
        if b0 < 0x80 {
            let n = usize::from(b0) + 1;
            if n > rem {
                return Err(Error::InvalidField {
                    what: "mobius_lz literal run exceeds remaining output",
                    value: n as u64,
                });
            }
            if pos + n > n_data {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: n,
                    available: n_data.saturating_sub(pos),
                });
            }
            out.extend_from_slice(&data[pos..pos + n]);
            pos += n;
            rem -= n;
        } else {
            if pos >= n_data {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: 1,
                    available: 0,
                });
            }
            let b1 = data[pos];
            pos += 1;
            let disp = ((b0 as i8) as isize) << 2 | isize::from(b1 >> 6);
            let dist = (-disp) as usize;
            let length = usize::from(b1 & 0x3F) + 3;
            if dist == 0 || dist > out.len() || length > rem {
                return Err(Error::InvalidField {
                    what: "mobius_lz back-reference out of bounds",
                    value: dist as u64,
                });
            }
            for _ in 0..length {
                let b = out[out.len() - dist];
                out.push(b);
            }
            rem -= length;
        }
    }

    Ok((out, pos - offset))
}

/// Zero-allocation fast path for decoding a single 64-byte Mobius LZ 8x8 8bpp tile.
/// Returns `Some(consumed_input_bytes)` on success.
fn decode_mobius_lz_64(data: &[u8], offset: usize, dst: &mut [u8; TILESET_TILE_BYTES]) -> Option<usize> {
    let mut pos = offset;
    let mut out_len = 0usize;
    let n_data = data.len();

    while out_len < TILESET_TILE_BYTES {
        if pos >= n_data {
            return None;
        }
        let rem = TILESET_TILE_BYTES - out_len;
        let b0 = data[pos];
        pos += 1;
        if b0 < 0x80 {
            let n = usize::from(b0) + 1;
            if n > rem || pos + n > n_data {
                return None;
            }
            dst[out_len..out_len + n].copy_from_slice(&data[pos..pos + n]);
            out_len += n;
            pos += n;
        } else {
            if pos >= n_data {
                return None;
            }
            let b1 = data[pos];
            pos += 1;
            let disp = ((b0 as i8) as isize) << 2 | isize::from(b1 >> 6);
            let dist = (-disp) as usize;
            let length = usize::from(b1 & 0x3F) + 3;
            if dist == 0 || dist > out_len || length > rem {
                return None;
            }
            for _ in 0..length {
                dst[out_len] = dst[out_len - dist];
                out_len += 1;
            }
        }
    }

    Some(pos - offset)
}

/// Decompress a single Mobius CCSF streaming audio track.
///
/// Uses a 4096-byte zero-initialized ring buffer and 16-bit LE tokens:
/// - `tok == 0`: read `min(32, rem)` raw signed 8-bit PCM bytes into output and `ring[(wpos + i) & 0xFFF]`.
/// - `tok != 0`: copy `min((tok & 7) + 5, rem)` bytes from `ring[((tok >> 3) + i) & 0xFFF]` into output
///   without overwriting `ring`.
///
/// Returns `(pcm_bytes, consumed_input_bytes)`.
pub fn decode_ccsf_track(
    data: &[u8],
    offset: usize,
    uncomp_size: usize,
    end_limit: usize,
) -> Result<(Vec<u8>, usize)> {
    if end_limit > data.len() || offset > end_limit {
        return Err(Error::Truncated {
            offset,
            needed: end_limit.saturating_sub(offset),
            available: data.len().saturating_sub(offset),
        });
    }
    let mut ring = [0u8; 4096];
    let initial_cap = uncomp_size
        .min(end_limit.saturating_sub(offset).saturating_mul(16))
        .min(64 * 1024);
    let mut out = Vec::with_capacity(initial_cap);
    let mut wpos = 0usize;
    let mut pos = offset;
    let mut rem = uncomp_size;

    while rem > 0 {
        if pos + 2 > end_limit {
            return Err(Error::Truncated {
                offset: pos,
                needed: 2,
                available: end_limit.saturating_sub(pos),
            });
        }
        let tok = u16_at(data, pos)?;
        pos += 2;
        if tok == 0 {
            let n = rem.min(32);
            if pos + n > end_limit {
                return Err(Error::Truncated {
                    offset: pos,
                    needed: n,
                    available: end_limit.saturating_sub(pos),
                });
            }
            for i in 0..n {
                let b = data[pos];
                pos += 1;
                ring[(wpos + i) & 0xFFF] = b;
                out.push(b);
            }
            wpos = wpos.wrapping_add(n);
            rem -= n;
        } else {
            let length = usize::from(tok & 7) + 5;
            let rpos = usize::from(tok >> 3);
            let n = rem.min(length);
            for i in 0..n {
                out.push(ring[(rpos + i) & 0xFFF]);
            }
            wpos = wpos.wrapping_add(n);
            rem -= n;
        }
    }

    Ok((out, pos - offset))
}

/// Fast validation-only CCSF track decoder (avoids allocating `Vec<u8>` during scanning).
fn validate_ccsf_track(data: &[u8], offset: usize, uncomp_size: usize, end_limit: usize) -> Option<usize> {
    if end_limit > data.len() || offset > end_limit {
        return None;
    }
    let mut pos = offset;
    let mut rem = uncomp_size;
    while rem > 0 {
        if pos + 2 > end_limit {
            return None;
        }
        let tok = u16_at(data, pos).ok()?;
        pos += 2;
        if tok == 0 {
            let n = rem.min(32);
            if pos + n > end_limit {
                return None;
            }
            pos += n;
            rem -= n;
        } else {
            let length = usize::from(tok & 7) + 5;
            let n = rem.min(length);
            rem -= n;
        }
    }
    Some(pos - offset)
}

// ---------------------------------------------------------------------------
// 1. audio.mobius-ccsf
// ---------------------------------------------------------------------------

/// A single track entry inside a [`MobiusCcsfArchive`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusCcsfTrack {
    /// Byte offset relative to the start of the track payload area (`0x16 + 8 * num_tracks`).
    pub rel_offset: u32,
    /// Uncompressed signed 8-bit PCM byte length.
    pub uncompressed_size: u32,
    /// Raw compressed stream slice for this track.
    pub compressed_data: Vec<u8>,
}

/// Parsed `audio.mobius-ccsf` streaming audio archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusCcsfArchive {
    /// Unaligned total archive size encoded in the 24-bit header field.
    pub raw_size: usize,
    /// Ordered audio tracks in the archive.
    pub tracks: Vec<MobiusCcsfTrack>,
    /// Trailing 0..3 alignment bytes between `raw_size` and `consumed_end`.
    pub trailing_pad: Vec<u8>,
    /// Exact 4-byte-aligned consumed byte length (`<= input.len()`).
    pub consumed_end: usize,
}

impl MobiusCcsfArchive {
    /// Exact consumed byte length of this archive.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode track `index` into signed 8-bit mono PCM samples.
    pub fn decode_track(&self, index: usize) -> Result<Vec<u8>> {
        let track = self.tracks.get(index).ok_or(Error::InvalidField {
            what: "mobius_ccsf track index out of bounds",
            value: index as u64,
        })?;
        let (pcm, _) = decode_ccsf_track(
            &track.compressed_data,
            0,
            track.uncompressed_size as usize,
            track.compressed_data.len(),
        )?;
        Ok(pcm)
    }

    /// Serialize this archive back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.tracks.is_empty() || self.tracks.len() > CCSF_MAX_TRACKS {
            return Err(Error::InvalidField {
                what: "mobius_ccsf track count out of range",
                value: self.tracks.len() as u64,
            });
        }
        if self.raw_size > 0x00FF_FFFF {
            return Err(Error::InvalidField {
                what: "mobius_ccsf raw_size exceeds 24-bit limit",
                value: self.raw_size as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(CCSF_MAGIC);
        let size_word = (self.raw_size as u32) << 8;
        out.extend_from_slice(&size_word.to_le_bytes());
        out.extend_from_slice(&CCSF_CODEC_PARAMS);
        out.extend_from_slice(&(self.tracks.len() as u32).to_le_bytes());
        for tr in &self.tracks {
            out.extend_from_slice(&tr.rel_offset.to_le_bytes());
            out.extend_from_slice(&tr.uncompressed_size.to_le_bytes());
        }
        for tr in &self.tracks {
            out.extend_from_slice(&tr.compressed_data);
        }
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parse a Mobius `CCSF` streaming audio archive starting at `data[0]`.
pub fn parse_ccsf(data: &[u8]) -> Result<MobiusCcsfArchive> {
    if data.len() < 22 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 22,
            available: data.len(),
        });
    }
    if &data[0..4] != CCSF_MAGIC {
        return Err(Error::InvalidField {
            what: "mobius_ccsf magic mismatch",
            value: u64::from(u32_at(data, 0)?),
        });
    }
    if data[4] != 0 {
        return Err(Error::InvalidField {
            what: "mobius_ccsf flags must be 0",
            value: u64::from(data[4]),
        });
    }
    let file_size = (u32_at(data, 4)? >> 8) as usize;
    if file_size < CCSF_MIN_FILE_SIZE || file_size > data.len() {
        return Err(Error::InvalidField {
            what: "mobius_ccsf file_size out of bounds",
            value: file_size as u64,
        });
    }
    if data[8..18] != CCSF_CODEC_PARAMS {
        return Err(Error::InvalidField {
            what: "mobius_ccsf codec params mismatch",
            value: 0,
        });
    }
    let num_tracks = u32_at(data, 18)? as usize;
    if !(1..=CCSF_MAX_TRACKS).contains(&num_tracks) {
        return Err(Error::InvalidField {
            what: "mobius_ccsf num_tracks out of range",
            value: num_tracks as u64,
        });
    }
    let data_base = 22usize
        .checked_add(num_tracks * 8)
        .ok_or(Error::InvalidField {
            what: "mobius_ccsf toc overflow",
            value: num_tracks as u64,
        })?;
    if data_base >= file_size {
        return Err(Error::InvalidField {
            what: "mobius_ccsf toc exceeds file_size",
            value: data_base as u64,
        });
    }

    let mut toc = Vec::with_capacity(num_tracks);
    for i in 0..num_tracks {
        let rel = u32_at(data, 22 + i * 8)?;
        let usz = u32_at(data, 22 + i * 8 + 4)?;
        toc.push((rel, usz));
    }

    let mut tracks = Vec::with_capacity(num_tracks);
    for (i, &(rel, usz)) in toc.iter().enumerate() {
        let rel_usize = rel as usize;
        let nxt_rel = if i + 1 < num_tracks {
            toc[i + 1].0 as usize
        } else {
            file_size - data_base
        };
        if nxt_rel < rel_usize || data_base + nxt_rel > file_size || usz == 0 {
            return Err(Error::InvalidField {
                what: "mobius_ccsf invalid track span",
                value: u64::from(rel),
            });
        }
        let expected_csz = nxt_rel - rel_usize;
        let consumed = validate_ccsf_track(data, data_base + rel_usize, usz as usize, data_base + nxt_rel)
            .ok_or(Error::InvalidField {
                what: "mobius_ccsf track decode failed",
                value: i as u64,
            })?;
        if consumed > expected_csz || (expected_csz - consumed) > CCSF_MAX_TRAIL_BYTES {
            return Err(Error::InvalidField {
                what: "mobius_ccsf track trailing bytes out of range",
                value: expected_csz.saturating_sub(consumed) as u64,
            });
        }
        tracks.push(MobiusCcsfTrack {
            rel_offset: rel,
            uncompressed_size: usz,
            compressed_data: data[data_base + rel_usize..data_base + nxt_rel].to_vec(),
        });
    }

    let consumed_end = align_up_4(file_size).min(data.len());
    let trailing_pad = data[file_size..consumed_end].to_vec();

    Ok(MobiusCcsfArchive {
        raw_size: file_size,
        tracks,
        trailing_pad,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `audio.mobius-ccsf` streaming audio archives.
pub fn scan_mobius_ccsf(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let mut pos = 0usize;
    while pos + 22 <= rom.len() {
        let Some(rel_idx) = rom[pos..]
            .windows(4)
            .position(|w| w == CCSF_MAGIC)
        else {
            break;
        };
        let idx = pos + rel_idx;
        if let Ok(archive) = parse_ccsf(&rom[idx..]) {
            let size = archive.consumed_end();
            hits.push(DetectedFormatExtent {
                format_id: FORMAT_ID_MOBIUS_CCSF,
                subkind: "mobius_ccsf",
                offset: idx,
                size,
            });
            pos = idx + size;
        } else {
            pos = idx + 4;
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// 2. studio.mobius-lz-tileset
// ---------------------------------------------------------------------------

/// Parsed `studio.mobius-lz-tileset` (512-byte RGB555 palette + 24-bit offset table + tile pool).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusLzTileset {
    /// Leading 256-color GBA RGB555 palette (512 bytes, all bit-15 clear).
    pub palette: [u8; TILESET_PALETTE_BYTES],
    /// Total tile count (`1`-indexed; tile 0 is implicit empty).
    pub num_tiles: u16,
    /// Raw 24-bit LE offset entries for tiles `1..num_tiles` (bit 23 = raw 64B, else Mobius LZ).
    pub entries: Vec<u32>,
    /// Number of Mobius-LZ compressed tiles.
    pub compressed_tiles: usize,
    /// Number of raw 64-byte tiles.
    pub raw_tiles: usize,
    /// Exact byte pool from `0x200 + 3 * num_tiles` to `consumed_end`.
    pub tile_pool: Vec<u8>,
    /// Exact 4-byte-aligned consumed byte length starting at the palette (`0x000`).
    pub consumed_end: usize,
}

impl MobiusLzTileset {
    /// Exact consumed byte length of this tileset container (including leading 512-byte palette).
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decode all `num_tiles - 1` 8x8 8bpp tiles (64 bytes each).
    pub fn decode_tiles(&self) -> Result<Vec<[u8; TILESET_TILE_BYTES]>> {
        let tbl_end = usize::from(self.num_tiles) * 3;
        let mut tiles = Vec::with_capacity(self.entries.len());
        for &u in &self.entries {
            let rel = (u & 0x7F_FFFF) as usize;
            let pool_off = rel.checked_sub(tbl_end).ok_or(Error::InvalidField {
                what: "mobius_lz_tileset entry offset before pool",
                value: u64::from(u),
            })?;
            if (u & 0x80_0000) == 0 {
                let mut tile = [0u8; TILESET_TILE_BYTES];
                let csz = decode_mobius_lz_64(&self.tile_pool, pool_off, &mut tile).ok_or(
                    Error::InvalidField {
                        what: "mobius_lz_tileset compressed tile decode failed",
                        value: rel as u64,
                    },
                )?;
                if csz >= TILESET_TILE_BYTES {
                    return Err(Error::InvalidField {
                        what: "mobius_lz_tileset compressed tile did not shrink",
                        value: csz as u64,
                    });
                }
                tiles.push(tile);
            } else {
                if pool_off + TILESET_TILE_BYTES > self.tile_pool.len() {
                    return Err(Error::Truncated {
                        offset: pool_off,
                        needed: TILESET_TILE_BYTES,
                        available: self.tile_pool.len().saturating_sub(pool_off),
                    });
                }
                let mut tile = [0u8; TILESET_TILE_BYTES];
                tile.copy_from_slice(&self.tile_pool[pool_off..pool_off + TILESET_TILE_BYTES]);
                tiles.push(tile);
            }
        }
        Ok(tiles)
    }

    /// Serialize this tileset container back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.entries.len() + 1 != usize::from(self.num_tiles) {
            return Err(Error::InvalidField {
                what: "mobius_lz_tileset entry count mismatch",
                value: self.entries.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.palette);
        out.extend_from_slice(&self.num_tiles.to_le_bytes());
        out.push(0x00);
        for &u in &self.entries {
            out.push((u & 0xFF) as u8);
            out.push(((u >> 8) & 0xFF) as u8);
            out.push(((u >> 16) & 0xFF) as u8);
        }
        out.extend_from_slice(&self.tile_pool);
        Ok(out)
    }
}

/// Fast validation-only helper for a Mobius LZ tileset whose palette begins at `data[0]`
/// and whose header begins at `data[0x200]`.
/// Returns `Some((consumed_end, num_tiles, n_comp, n_raw))`.
fn validate_lz_tileset_slice(data: &[u8]) -> Option<(usize, u16, usize, usize)> {
    let n = data.len();
    if n < TILESET_PALETTE_BYTES + 16 {
        return None;
    }
    let base = TILESET_PALETTE_BYTES;
    let ntiles = usize::from(u16_at(data, base).ok()?);
    if !(TILESET_MIN_TILES..=TILESET_MAX_TILES).contains(&ntiles) || data[base + 2] != 0 {
        return None;
    }
    let tbl_end = ntiles * 3;
    if base + tbl_end >= n {
        return None;
    }

    // Preceding 256-color GBA RGB555 palette must have bit 15 == 0 on all 256 entries.
    for i in 0..256 {
        if (data[i * 2 + 1] & 0x80) != 0 {
            return None;
        }
    }

    let mut max_end = base + tbl_end;
    let mut min_rel = n;
    let mut n_comp = 0usize;
    let mut n_raw = 0usize;
    let mut tile_buf = [0u8; TILESET_TILE_BYTES];

    for t in 1..ntiles {
        let e = base + t * 3;
        let u = uint_le_at::<3>(data, e).ok()? as u32;
        let rel = (u & 0x7F_FFFF) as usize;
        if rel < tbl_end || base + rel >= n {
            return None;
        }
        if rel < min_rel {
            min_rel = rel;
        }
        let end = if (u & 0x80_0000) == 0 {
            let csz = decode_mobius_lz_64(data, base + rel, &mut tile_buf)?;
            if csz >= TILESET_TILE_BYTES {
                return None;
            }
            n_comp += 1;
            base + rel + csz
        } else {
            if base + rel + TILESET_TILE_BYTES > n {
                return None;
            }
            n_raw += 1;
            base + rel + TILESET_TILE_BYTES
        };
        if end > max_end {
            max_end = end;
        }
    }

    if n_comp < TILESET_MIN_COMPRESSED || min_rel.saturating_sub(tbl_end) > 4 {
        return None;
    }

    let end_aligned = align_up_4(max_end).min(n);
    Some((end_aligned, ntiles as u16, n_comp, n_raw))
}

/// Parse a `studio.mobius-lz-tileset` starting at its 512-byte RGB555 palette (`data[0]`).
pub fn parse_lz_tileset(data: &[u8]) -> Result<MobiusLzTileset> {
    let (consumed_end, num_tiles, compressed_tiles, raw_tiles) =
        validate_lz_tileset_slice(data).ok_or(Error::InvalidField {
            what: "mobius_lz_tileset structural validation failed",
            value: 0,
        })?;
    let mut palette = [0u8; TILESET_PALETTE_BYTES];
    palette.copy_from_slice(&data[..TILESET_PALETTE_BYTES]);

    let base = TILESET_PALETTE_BYTES;
    let ntiles = usize::from(num_tiles);
    let mut entries = Vec::with_capacity(ntiles - 1);
    for t in 1..ntiles {
        entries.push(uint_le_at::<3>(data, base + t * 3)? as u32);
    }
    let pool_start = base + ntiles * 3;
    let tile_pool = data[pool_start..consumed_end].to_vec();

    Ok(MobiusLzTileset {
        palette,
        num_tiles,
        entries,
        compressed_tiles,
        raw_tiles,
        tile_pool,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `studio.mobius-lz-tileset` containers.
pub fn scan_mobius_lz_tilesets(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len();
    if n < TILESET_PALETTE_BYTES + 0x400 {
        return hits;
    }
    let mut base = TILESET_PALETTE_BYTES;
    let mut tile_buf = [0u8; TILESET_TILE_BYTES];

    while base + 0x400 < n {
        if rom[base + 2] == 0 {
            let ntiles = u16_at(rom, base).map(usize::from).unwrap_or(0);
            if (TILESET_MIN_TILES..=TILESET_MAX_TILES).contains(&ntiles) {
                let tbl_end = ntiles * 3;
                if base + tbl_end < n {
                    // Quick pre-filter on first <= 15 entries before full palette + tileset verification.
                    let mut ok = true;
                    let mut comp_checked = 0usize;
                    let limit = ntiles.min(16);
                    for t in 1..limit {
                        let Ok(u_val) = uint_le_at::<3>(rom, base + t * 3) else {
                            ok = false;
                            break;
                        };
                        let u = u_val as u32;
                        let rel = (u & 0x7F_FFFF) as usize;
                        if rel < tbl_end || base + rel >= n {
                            ok = false;
                            break;
                        }
                        if (u & 0x80_0000) == 0 && comp_checked < 6 {
                            match decode_mobius_lz_64(rom, base + rel, &mut tile_buf) {
                                Some(csz) if csz < TILESET_TILE_BYTES => comp_checked += 1,
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                    }
                    if ok && comp_checked > 0 {
                        let pal_start = base - TILESET_PALETTE_BYTES;
                        if let Some((consumed_end, _, _, _)) =
                            validate_lz_tileset_slice(&rom[pal_start..])
                        {
                            hits.push(DetectedFormatExtent {
                                format_id: FORMAT_ID_MOBIUS_LZ_TILESET,
                                subkind: "mobius_lz_tileset",
                                offset: pal_start,
                                size: consumed_end,
                            });
                            let next_min = pal_start + consumed_end;
                            base = align_up_4(next_min).max(base + 4);
                            continue;
                        }
                    }
                }
            }
        }
        base += 4;
    }

    hits
}

// ---------------------------------------------------------------------------
// 3. audio.mobius-gsm-voice
// ---------------------------------------------------------------------------

/// Parsed `audio.mobius-gsm-voice` GSM 06.10 Full-Rate voice clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusGsmVoice {
    /// Byte length of the GSM bitstream (`frames.len() * 33`).
    pub payload_size: u32,
    /// Standard 33-byte GSM 06.10 Full-Rate frames (`(frame[0] & 0xF0) == 0xD0`).
    pub frames: Vec<[u8; GSM_FRAME_BYTES]>,
    /// Trailing 0..3 alignment bytes between `4 + payload_size` and `consumed_end`.
    pub trailing_pad: Vec<u8>,
    /// Exact 4-byte-aligned consumed byte length (`<= input.len()`).
    pub consumed_end: usize,
}

impl MobiusGsmVoice {
    /// Exact consumed byte length of this GSM voice clip.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this GSM voice clip back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let expected_sz = self.frames.len() * GSM_FRAME_BYTES;
        if expected_sz != self.payload_size as usize || self.frames.len() < GSM_MIN_FRAMES {
            return Err(Error::InvalidField {
                what: "mobius_gsm_voice frame count mismatch",
                value: self.frames.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.payload_size.to_le_bytes());
        for frame in &self.frames {
            out.extend_from_slice(frame);
        }
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parse a `audio.mobius-gsm-voice` clip starting at `data[0]`.
pub fn parse_gsm_voice(data: &[u8]) -> Result<MobiusGsmVoice> {
    if data.len() < 4 + GSM_MIN_PAYLOAD_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4 + GSM_MIN_PAYLOAD_BYTES,
            available: data.len(),
        });
    }
    let payload_size = u32_at(data, 0)? as usize;
    if !(GSM_MIN_PAYLOAD_BYTES..=GSM_MAX_PAYLOAD_BYTES).contains(&payload_size)
        || !payload_size.is_multiple_of(GSM_FRAME_BYTES)
    {
        return Err(Error::InvalidField {
            what: "mobius_gsm_voice invalid payload_size",
            value: payload_size as u64,
        });
    }
    if 4 + payload_size > data.len() {
        return Err(Error::Truncated {
            offset: 4,
            needed: payload_size,
            available: data.len() - 4,
        });
    }

    let nframes = payload_size / GSM_FRAME_BYTES;
    let mut frames = Vec::with_capacity(nframes);
    for k in 0..nframes {
        let start = 4 + k * GSM_FRAME_BYTES;
        if (data[start] & 0xF0) != 0xD0 {
            return Err(Error::InvalidField {
                what: "mobius_gsm_voice frame magic nibble mismatch",
                value: u64::from(data[start]),
            });
        }
        let mut frame = [0u8; GSM_FRAME_BYTES];
        frame.copy_from_slice(&data[start..start + GSM_FRAME_BYTES]);
        frames.push(frame);
    }

    let consumed_end = align_up_4(4 + payload_size).min(data.len());
    let trailing_pad = data[4 + payload_size..consumed_end].to_vec();

    Ok(MobiusGsmVoice {
        payload_size: payload_size as u32,
        frames,
        trailing_pad,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `audio.mobius-gsm-voice` clips.
pub fn scan_mobius_gsm_voice(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len();
    let mut off = 0usize;

    while off + 4 + GSM_MIN_PAYLOAD_BYTES <= n {
        // Fast pre-filter: payload_size <= 4 MiB implies high byte == 0,
        // and first 3 frames must start with 0xD0..0xDF.
        if rom[off + 3] == 0
            && (rom[off + 4] & 0xF0) == 0xD0
            && (rom[off + 4 + GSM_FRAME_BYTES] & 0xF0) == 0xD0
            && (rom[off + 4 + 2 * GSM_FRAME_BYTES] & 0xF0) == 0xD0
        {
            let sz = u32_at(rom, off).unwrap_or(0) as usize;
            if (GSM_MIN_PAYLOAD_BYTES..=GSM_MAX_PAYLOAD_BYTES).contains(&sz)
                && sz.is_multiple_of(GSM_FRAME_BYTES)
                && off + 4 + sz <= n
            {
                let nframes = sz / GSM_FRAME_BYTES;
                let base = off + 4;
                let mut ok = true;
                for k in 3..nframes {
                    if (rom[base + k * GSM_FRAME_BYTES] & 0xF0) != 0xD0 {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    let span = align_up_4(4 + sz).min(n - off);
                    hits.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_MOBIUS_GSM_VOICE,
                        subkind: "mobius_gsm_voice",
                        offset: off,
                        size: span,
                    });
                    off = align_up_4(off + span);
                    continue;
                }
            }
        }
        off += 4;
    }

    hits
}

// ---------------------------------------------------------------------------
// 4. audio.mobius-sfx-pcm
// ---------------------------------------------------------------------------

/// Parsed single `audio.mobius-sfx-pcm` 12-byte-header signed 8-bit PCM sound effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobiusSfxPcm {
    /// Sample count (`128..=262_144`).
    pub num_samples: u32,
    /// Playback sample rate in Hz (one of [`MOBIUS_SFX_RATES`]).
    pub sample_rate: u32,
    /// Signed 8-bit mono PCM samples (`pcm.len() == num_samples`).
    pub pcm: Vec<u8>,
    /// Trailing 0..3 alignment bytes between `12 + num_samples` and `consumed_end`.
    pub trailing_pad: Vec<u8>,
    /// Exact 4-byte-aligned consumed byte length (`<= input.len()`).
    pub consumed_end: usize,
}

impl MobiusSfxPcm {
    /// Exact consumed byte length of this SFX entry.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this SFX entry back into its exact binary representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.pcm.len() != self.num_samples as usize
            || !(SFX_MIN_SAMPLES..=SFX_MAX_SAMPLES).contains(&self.pcm.len())
            || !is_valid_sfx_rate(self.sample_rate)
        {
            return Err(Error::InvalidField {
                what: "mobius_sfx_pcm invalid header fields",
                value: u64::from(self.num_samples),
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&SFX_HEADER_SIZE.to_le_bytes());
        out.extend_from_slice(&self.num_samples.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&self.pcm);
        out.extend_from_slice(&self.trailing_pad);
        Ok(out)
    }
}

/// Parse a single `audio.mobius-sfx-pcm` entry starting at `data[0]`.
pub fn parse_sfx_pcm(data: &[u8]) -> Result<MobiusSfxPcm> {
    if data.len() < 12 + SFX_MIN_SAMPLES {
        return Err(Error::Truncated {
            offset: 0,
            needed: 12 + SFX_MIN_SAMPLES,
            available: data.len(),
        });
    }
    let hdr_size = u32_at(data, 0)?;
    if hdr_size != SFX_HEADER_SIZE {
        return Err(Error::InvalidField {
            what: "mobius_sfx_pcm header size must be 12",
            value: u64::from(hdr_size),
        });
    }
    let num_samples = u32_at(data, 4)? as usize;
    let sample_rate = u32_at(data, 8)?;
    if !(SFX_MIN_SAMPLES..=SFX_MAX_SAMPLES).contains(&num_samples) {
        return Err(Error::InvalidField {
            what: "mobius_sfx_pcm num_samples out of range",
            value: num_samples as u64,
        });
    }
    if !is_valid_sfx_rate(sample_rate) {
        return Err(Error::InvalidField {
            what: "mobius_sfx_pcm unsupported sample_rate",
            value: u64::from(sample_rate),
        });
    }
    if 12 + num_samples > data.len() {
        return Err(Error::Truncated {
            offset: 12,
            needed: num_samples,
            available: data.len() - 12,
        });
    }

    let consumed_end = align_up_4(12 + num_samples).min(data.len());
    Ok(MobiusSfxPcm {
        num_samples: num_samples as u32,
        sample_rate,
        pcm: data[12..12 + num_samples].to_vec(),
        trailing_pad: data[12 + num_samples..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for contiguous chains of >= 3 verified `audio.mobius-sfx-pcm` entries.
pub fn scan_mobius_sfx_pcm(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits = Vec::new();
    let n = rom.len();
    let mut off = 0usize;

    while off + 12 < n {
        if u32_at(rom, off).unwrap_or(0) == SFX_HEADER_SIZE {
            let sz = u32_at(rom, off + 4).unwrap_or(0) as usize;
            let rate = u32_at(rom, off + 8).unwrap_or(0);
            if (SFX_MIN_SAMPLES..=SFX_MAX_SAMPLES).contains(&sz)
                && is_valid_sfx_rate(rate)
                && off + 12 + sz <= n
            {
                let mut chain: Vec<(usize, usize)> = Vec::new();
                let mut cur = off;
                while cur + 12 < n {
                    let ch = u32_at(rom, cur).unwrap_or(0);
                    let csz = u32_at(rom, cur + 4).unwrap_or(0) as usize;
                    let crate_hz = u32_at(rom, cur + 8).unwrap_or(0);
                    if ch == SFX_HEADER_SIZE
                        && (SFX_MIN_SAMPLES..=SFX_MAX_SAMPLES).contains(&csz)
                        && is_valid_sfx_rate(crate_hz)
                        && cur + 12 + csz <= n
                    {
                        let span = align_up_4(12 + csz).min(n - cur);
                        chain.push((cur, span));
                        cur += span;
                    } else {
                        break;
                    }
                }
                if chain.len() >= SFX_MIN_CHAIN {
                    for (c_off, c_span) in chain {
                        hits.push(DetectedFormatExtent {
                            format_id: FORMAT_ID_MOBIUS_SFX_PCM,
                            subkind: "mobius_sfx_pcm",
                            offset: c_off,
                            size: c_span,
                        });
                    }
                    off = align_up_4(cur);
                    continue;
                }
            }
        }
        off += 4;
    }

    hits
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Encode a 64-byte tile using Mobius LZ literals + RLE back-reference so it strictly shrinks (< 64 bytes).
    fn encode_synthetic_compressed_tile(fill: u8) -> Vec<u8> {
        // 1 literal byte (`0x00, fill`), then back-ref dist=1, len=63 (`0xFF` => sb0=-1, b1=(3<<6)|(60) = 0xFC)
        // disp = (-1 << 2) | 3 = -1, length = 60 + 3 = 63. Total output = 1 + 63 = 64 bytes, input = 4 bytes!
        vec![0x00, fill, 0xFF, 0xFC]
    }

    pub(crate) fn make_valid_ccsf() -> Vec<u8> {
        // 2 tracks:
        // Track 0: 64 bytes uncompressed -> 32 literal bytes (tok=0 + 32 bytes) + 4 back-refs of 8 bytes (tok=(0<<3)|3 = 3)
        let mut t0 = Vec::new();
        t0.extend_from_slice(&0u16.to_le_bytes());
        for i in 0..32u8 {
            t0.push(i.wrapping_mul(3));
        }
        for _ in 0..4 {
            // rpos = 0, len = (3 & 7) + 5 = 8
            t0.extend_from_slice(&3u16.to_le_bytes());
        }

        // Track 1: 40 bytes uncompressed -> 32 literal bytes + 1 back-ref of 8 bytes
        let mut t1 = Vec::new();
        t1.extend_from_slice(&0u16.to_le_bytes());
        for i in 0..32u8 {
            t1.push(0x80u8.wrapping_add(i));
        }
        t1.extend_from_slice(&3u16.to_le_bytes());

        let data_base = 22 + 2 * 8;
        let file_size = data_base + t0.len() + t1.len();

        let mut out = Vec::new();
        out.extend_from_slice(CCSF_MAGIC);
        out.extend_from_slice(&((file_size as u32) << 8).to_le_bytes());
        out.extend_from_slice(&CCSF_CODEC_PARAMS);
        out.extend_from_slice(&2u32.to_le_bytes());
        // TOC
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&64u32.to_le_bytes());
        out.extend_from_slice(&(t0.len() as u32).to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        // Payloads
        out.extend_from_slice(&t0);
        out.extend_from_slice(&t1);
        while (out.len() & 3) != 0 {
            out.push(0x00);
        }
        out
    }

    pub(crate) fn make_valid_lz_tileset(num_tiles: u16) -> Vec<u8> {
        assert!(num_tiles >= 64);
        let mut out = Vec::new();
        // 512-byte RGB555 palette (bit 15 == 0)
        for i in 0..256u16 {
            let color = (i & 0x1F) | (((i >> 3) & 0x1F) << 5);
            out.extend_from_slice(&color.to_le_bytes());
        }
        // Header at 0x200
        out.extend_from_slice(&num_tiles.to_le_bytes());
        out.push(0x00);

        let tbl_end = usize::from(num_tiles) * 3;
        let mut pool = Vec::new();
        let mut entries = Vec::with_capacity(usize::from(num_tiles) - 1);

        for t in 1..usize::from(num_tiles) {
            let rel = tbl_end + pool.len();
            if t % 4 == 0 {
                // Raw 64B tile (bit 23 set)
                entries.push((rel as u32) | 0x80_0000);
                pool.extend_from_slice(&[(t as u8); 64]);
            } else {
                // Compressed tile
                entries.push(rel as u32);
                pool.extend_from_slice(&encode_synthetic_compressed_tile(t as u8));
            }
        }

        for u in entries {
            out.push((u & 0xFF) as u8);
            out.push(((u >> 8) & 0xFF) as u8);
            out.push(((u >> 16) & 0xFF) as u8);
        }
        out.extend_from_slice(&pool);
        while (out.len() & 3) != 0 {
            out.push(0x00);
        }
        out
    }

    pub(crate) fn make_valid_gsm_voice(nframes: usize) -> Vec<u8> {
        let payload_size = (nframes * GSM_FRAME_BYTES) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(&payload_size.to_le_bytes());
        for k in 0..nframes {
            out.push(0xD0 | ((k & 0x0F) as u8));
            for j in 1..GSM_FRAME_BYTES {
                out.push(((k + j) & 0xFF) as u8);
            }
        }
        while (out.len() & 3) != 0 {
            out.push(0x00);
        }
        out
    }

    pub(crate) fn make_valid_sfx_entry(num_samples: usize, sample_rate: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&SFX_HEADER_SIZE.to_le_bytes());
        out.extend_from_slice(&(num_samples as u32).to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        for i in 0..num_samples {
            out.push((i as i8).wrapping_mul(3) as u8);
        }
        while (out.len() & 3) != 0 {
            out.push(0x00);
        }
        out
    }

    #[test]
    fn mobius_lz_decodes_literals_and_overlapping_rle() {
        let enc = encode_synthetic_compressed_tile(0x5A);
        let (dec, consumed) = decode_mobius_lz(&enc, 0, 64).expect("decode mobius lz");
        assert_eq!(consumed, 4);
        assert_eq!(dec, vec![0x5Au8; 64]);

        let mut fast = [0u8; 64];
        let fast_csz = decode_mobius_lz_64(&enc, 0, &mut fast).expect("fast decode");
        assert_eq!(fast_csz, 4);
        assert_eq!(fast, [0x5Au8; 64]);
    }

    #[test]
    fn mobius_lz_rejects_invalid_backref_and_truncation() {
        // Back-ref at offset 0 (no prior output)
        assert!(decode_mobius_lz(&[0xFF, 0xFC], 0, 64).is_err());
        // Truncated literal
        assert!(decode_mobius_lz(&[0x05, 0x11, 0x22], 0, 6).is_err());
    }

    #[test]
    fn ccsf_parse_decode_roundtrip_and_scan() {
        let ccsf = make_valid_ccsf();
        let parsed = parse_ccsf(&ccsf).expect("parse ccsf");
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(parsed.consumed_end(), ccsf.len());
        assert_eq!(parsed.to_bytes().expect("repack"), ccsf);

        let pcm0 = parsed.decode_track(0).expect("decode track 0");
        assert_eq!(pcm0.len(), 64);
        assert_eq!(&pcm0[0..8], &pcm0[32..40]);

        let pcm1 = parsed.decode_track(1).expect("decode track 1");
        assert_eq!(pcm1.len(), 40);
        assert_eq!(&pcm1[0..8], &pcm1[32..40]);

        let mut rom = vec![0xFFu8; 0x1000];
        rom[0x200..0x200 + ccsf.len()].copy_from_slice(&ccsf);
        let hits = scan_mobius_ccsf(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_MOBIUS_CCSF);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, ccsf.len());

        // Negative: corrupt codec params
        let mut bad = ccsf.clone();
        bad[10] ^= 0xFF;
        assert!(parse_ccsf(&bad).is_err());
    }

    #[test]
    fn lz_tileset_parse_decode_roundtrip_and_scan() {
        let ts = make_valid_lz_tileset(72);
        let parsed = parse_lz_tileset(&ts).expect("parse lz tileset");
        assert_eq!(parsed.num_tiles, 72);
        assert_eq!(parsed.consumed_end(), ts.len());
        assert_eq!(parsed.to_bytes().expect("repack"), ts);

        let tiles = parsed.decode_tiles().expect("decode tiles");
        assert_eq!(tiles.len(), 71);
        assert_eq!(tiles[0], [1u8; 64]);
        assert_eq!(tiles[3], [4u8; 64]);

        let mut rom = vec![0xFFu8; 0x4000];
        rom[0x400..0x400 + ts.len()].copy_from_slice(&ts);
        let hits = scan_mobius_lz_tilesets(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_MOBIUS_LZ_TILESET);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, ts.len());

        // Negative: set bit 15 in palette
        let mut bad = ts.clone();
        bad[1] |= 0x80;
        assert!(parse_lz_tileset(&bad).is_err());
    }

    #[test]
    fn gsm_voice_parse_roundtrip_and_scan() {
        let gsm = make_valid_gsm_voice(14);
        let parsed = parse_gsm_voice(&gsm).expect("parse gsm");
        assert_eq!(parsed.frames.len(), 14);
        assert_eq!(parsed.consumed_end(), gsm.len());
        assert_eq!(parsed.to_bytes().expect("repack"), gsm);

        let mut rom = vec![0x00u8; 0x1000];
        rom[0x200..0x200 + gsm.len()].copy_from_slice(&gsm);
        let hits = scan_mobius_gsm_voice(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_MOBIUS_GSM_VOICE);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, gsm.len());

        // Negative: too few frames (< 12)
        let short = make_valid_gsm_voice(11);
        assert!(parse_gsm_voice(&short).is_err());

        // Negative: bad magic nibble on last frame
        let mut bad = gsm.clone();
        bad[4 + 13 * GSM_FRAME_BYTES] = 0xC0;
        assert!(parse_gsm_voice(&bad).is_err());
    }

    #[test]
    fn sfx_pcm_chain_scan_and_single_roundtrip() {
        let e0 = make_valid_sfx_entry(200, 11_025);
        let e1 = make_valid_sfx_entry(301, 16_000);
        let e2 = make_valid_sfx_entry(128, 22_050);

        let p1 = parse_sfx_pcm(&e1).expect("parse sfx");
        assert_eq!(p1.num_samples, 301);
        assert_eq!(p1.sample_rate, 16_000);
        assert_eq!(p1.consumed_end(), e1.len());
        assert_eq!(p1.to_bytes().expect("repack"), e1);

        // Chain of 2 must NOT trigger scanner (requires >= 3)
        let mut rom_two = vec![0xFFu8; 0x1000];
        rom_two[0x200..0x200 + e0.len()].copy_from_slice(&e0);
        rom_two[0x200 + e0.len()..0x200 + e0.len() + e1.len()].copy_from_slice(&e1);
        assert!(scan_mobius_sfx_pcm(&rom_two).is_empty());

        // Chain of 3 triggers scanner and emits 3 entries
        let mut rom_three = rom_two;
        let off2 = 0x200 + e0.len() + e1.len();
        rom_three[off2..off2 + e2.len()].copy_from_slice(&e2);
        let hits = scan_mobius_sfx_pcm(&rom_three);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, e0.len());
        assert_eq!(hits[1].offset, 0x200 + e0.len());
        assert_eq!(hits[1].size, e1.len());
        assert_eq!(hits[2].offset, off2);
        assert_eq!(hits[2].size, e2.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_MOBIUS_SFX_PCM);

        // Negative: invalid sample rate
        let mut bad = e0.clone();
        bad[8..12].copy_from_slice(&12_345u32.to_le_bytes());
        assert!(parse_sfx_pcm(&bad).is_err());
    }
}
