//! Vicarious Visions length-prefixed 4bpp/8bpp tileset pack parser, symmetric writer,
//! and ROM scanner (`studio.vicarious-visions-tiles`).
//!
//! Layout (little-endian):
//! - Contiguous chain at a 4-byte-aligned ROM offset of `>= 4` chunks totaling `>= 64 KiB`.
//! - Each chunk:
//!   - `+0x00`: `payload_size: u32 LE` (`0x400 <= size <= 0x80000`, `size % 32 == 0`).
//!   - `+0x04..+4 + payload_size`: raw tile bytes where tile #0 is blank (`payload[0..32]` all
//!     `0x00`) and the full payload is not all-zero (preventing zero-padding false positives).
//! - Each subsequent chunk begins immediately at `off + 4 + payload_size` (`0`-byte gap).

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VV_TILES};

/// Minimum payload size per tileset chunk (`1 KiB`).
pub const MIN_CHUNK_SIZE: usize = 0x400;
/// Maximum payload size per tileset chunk (`512 KiB`).
pub const MAX_CHUNK_SIZE: usize = 0x80000;
/// Tile alignment granularity (`32` bytes = one 4bpp 8x8 tile; `64` bytes = one 8bpp 8x8 tile).
pub const TILE_4BPP_BYTES: usize = 32;
/// 8bpp 8x8 tile byte size.
pub const TILE_8BPP_BYTES: usize = 64;
/// Minimum number of contiguous chunks in a verified pack.
pub const MIN_CHAIN_CHUNKS: usize = 4;
/// Minimum total byte span of a verified pack (`64 KiB`).
pub const MIN_CHAIN_BYTES: usize = 64 * 1024;

/// A single length-prefixed tileset chunk inside a [`VvTilePack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvTileChunk {
    /// Raw 4bpp or 8bpp tile data (length is a multiple of 32 bytes; tile #0 is blank).
    pub payload: Vec<u8>,
}

impl VvTileChunk {
    /// Serialized byte length of this chunk (`4 + payload.len()`).
    #[must_use]
    pub fn serialized_len(&self) -> usize {
        4 + self.payload.len()
    }

    /// Number of 4bpp 8x8 tiles (`payload.len() / 32`).
    #[must_use]
    pub fn tile_count_4bpp(&self) -> usize {
        self.payload.len() / TILE_4BPP_BYTES
    }

    /// Number of 8bpp 8x8 tiles (`payload.len() / 64`), if 8bpp-aligned.
    #[must_use]
    pub fn tile_count_8bpp(&self) -> Option<usize> {
        self.payload
            .len()
            .is_multiple_of(TILE_8BPP_BYTES)
            .then_some(self.payload.len() / TILE_8BPP_BYTES)
    }
}

/// Parsed contiguous chain of length-prefixed Vicarious Visions tileset chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvTilePack {
    /// Contiguous chunks in ROM order.
    pub chunks: Vec<VvTileChunk>,
    /// Exact consumed byte length of the entire chain.
    pub consumed_end: usize,
}

impl VvTilePack {
    /// Exact consumed byte length of this tileset pack.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Construct a validated pack from owned chunks.
    pub fn from_chunks(chunks: Vec<VvTileChunk>) -> Result<Self> {
        if chunks.len() < MIN_CHAIN_CHUNKS {
            return Err(Error::InvalidField {
                what: "VV tileset pack requires at least 4 chunks",
                value: chunks.len() as u64,
            });
        }
        let mut total = 0usize;
        for chunk in &chunks {
            validate_chunk_payload(&chunk.payload)?;
            total = total
                .checked_add(chunk.serialized_len())
                .ok_or(Error::InvalidField {
                    what: "VV tileset pack total size overflow",
                    value: chunk.payload.len() as u64,
                })?;
        }
        if total < MIN_CHAIN_BYTES {
            return Err(Error::InvalidField {
                what: "VV tileset pack below minimum 64 KiB span",
                value: total as u64,
            });
        }
        Ok(Self {
            chunks,
            consumed_end: total,
        })
    }

    /// Serialize this tileset pack back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.chunks.len() < MIN_CHAIN_CHUNKS {
            return Err(Error::InvalidField {
                what: "VV tileset pack requires at least 4 chunks",
                value: self.chunks.len() as u64,
            });
        }
        let mut out = Vec::with_capacity(self.consumed_end);
        for chunk in &self.chunks {
            validate_chunk_payload(&chunk.payload)?;
            let sz = u32::try_from(chunk.payload.len()).map_err(|_| Error::InvalidField {
                what: "VV tileset chunk size exceeds u32",
                value: chunk.payload.len() as u64,
            })?;
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&chunk.payload);
        }
        Ok(out)
    }
}

#[inline]
fn validate_chunk_payload(payload: &[u8]) -> Result<()> {
    let len = payload.len();
    if !(MIN_CHUNK_SIZE..=MAX_CHUNK_SIZE).contains(&len) || !len.is_multiple_of(TILE_4BPP_BYTES) {
        return Err(Error::InvalidField {
            what: "VV tileset chunk payload size",
            value: len as u64,
        });
    }
    if payload[..TILE_4BPP_BYTES] != [0u8; TILE_4BPP_BYTES] {
        return Err(Error::InvalidField {
            what: "VV tileset chunk tile #0 not blank",
            value: 0,
        });
    }
    if !payload[TILE_4BPP_BYTES..].iter().any(|&b| b != 0) {
        return Err(Error::InvalidField {
            what: "VV tileset chunk payload is all zeros",
            value: len as u64,
        });
    }
    Ok(())
}

/// Probe a single chunk starting at `slice[cur..]` without allocating.
#[inline]
fn probe_chunk_len(slice: &[u8], cur: usize) -> Option<usize> {
    if cur + 4 > slice.len() {
        return None;
    }
    let sz = u32_at(slice, cur).ok()? as usize;
    if !(MIN_CHUNK_SIZE..=MAX_CHUNK_SIZE).contains(&sz) || !sz.is_multiple_of(TILE_4BPP_BYTES) {
        return None;
    }
    let end = cur.checked_add(4)?.checked_add(sz)?;
    if end > slice.len() {
        return None;
    }
    let payload = &slice[cur + 4..end];
    if payload[..TILE_4BPP_BYTES] != [0u8; TILE_4BPP_BYTES] {
        return None;
    }
    if !payload[TILE_4BPP_BYTES..].iter().any(|&b| b != 0) {
        return None;
    }
    Some(sz)
}

/// Parse a contiguous length-prefixed Vicarious Visions tileset pack starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VvTilePack> {
    if slice.len() < MIN_CHAIN_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_CHAIN_BYTES,
            available: slice.len(),
        });
    }

    let mut chunks = Vec::new();
    let mut cur = 0usize;
    while let Some(sz) = probe_chunk_len(slice, cur) {
        let payload = slice[cur + 4..cur + 4 + sz].to_vec();
        chunks.push(VvTileChunk { payload });
        cur += 4 + sz;
    }

    if chunks.len() < MIN_CHAIN_CHUNKS {
        return Err(Error::InvalidField {
            what: "VV tileset pack chunk count below minimum",
            value: chunks.len() as u64,
        });
    }
    if cur < MIN_CHAIN_BYTES {
        return Err(Error::InvalidField {
            what: "VV tileset pack total bytes below minimum",
            value: cur as u64,
        });
    }

    Ok(VvTilePack {
        chunks,
        consumed_end: cur,
    })
}

/// Scan a GBA ROM image for verified Vicarious Visions length-prefixed tileset packs.
#[must_use]
pub fn scan_vv_tiles(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    if rom.len() < MIN_CHAIN_BYTES {
        return out;
    }

    let mut off = 0usize;
    while off + MIN_CHAIN_BYTES <= rom.len() {
        let mut cur = off;
        let mut count = 0usize;
        while let Some(sz) = probe_chunk_len(rom, cur) {
            cur += 4 + sz;
            count += 1;
        }
        let span = cur - off;
        if count >= MIN_CHAIN_CHUNKS && span >= MIN_CHAIN_BYTES {
            out.push(DetectedFormatExtent {
                format_id: FORMAT_ID_VV_TILES,
                subkind: "vv-tileset-pack",
                offset: off,
                size: span,
            });
            off = align_up_4(cur);
        } else {
            off += 4;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_chunk(size: usize, seed: u8) -> Vec<u8> {
        let mut buf = Vec::with_capacity(4 + size);
        buf.extend_from_slice(&(size as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; TILE_4BPP_BYTES]);
        for i in TILE_4BPP_BYTES..size {
            buf.push(seed.wrapping_add((i & 0xFF) as u8) | 1);
        }
        buf
    }

    #[test]
    fn roundtrip_synthetic_vv_pack() {
        let mut raw = Vec::new();
        for i in 0..4u8 {
            raw.extend_from_slice(&make_chunk(0x4000, i.wrapping_mul(17) + 1));
        }
        let pack = parse(&raw).expect("valid VV tileset pack");
        assert_eq!(pack.chunks.len(), 4);
        assert_eq!(pack.consumed_end(), raw.len());
        assert_eq!(pack.chunks[0].tile_count_4bpp(), 0x4000 / 32);
        assert_eq!(pack.chunks[0].tile_count_8bpp(), Some(0x4000 / 64));
        assert_eq!(pack.to_bytes().expect("repack"), raw);

        let mut rom = vec![0xFFu8; 0x200];
        rom.extend_from_slice(&raw);
        rom.extend_from_slice(&[0xFFu8; 0x200]);
        let found = scan_vv_tiles(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].offset, 0x200);
        assert_eq!(found[0].size, raw.len());
        assert_eq!(found[0].format_id, FORMAT_ID_VV_TILES);
    }

    #[test]
    fn rejects_zero_padding_and_truncated_inputs() {
        assert!(parse(&[]).is_err());
        assert!(parse(&[0u8; 1024]).is_err());

        // All-zero payloads with valid length prefixes must be rejected.
        let mut all_zero = Vec::new();
        for _ in 0..4 {
            all_zero.extend_from_slice(&0x4000u32.to_le_bytes());
            all_zero.extend_from_slice(&vec![0u8; 0x4000]);
        }
        assert!(parse(&all_zero).is_err());
        assert!(scan_vv_tiles(&all_zero).is_empty());

        // Non-blank tile #0 must be rejected.
        let mut non_blank = Vec::new();
        for _ in 0..4 {
            non_blank.extend_from_slice(&0x4000u32.to_le_bytes());
            non_blank.extend_from_slice(&vec![0x55u8; 0x4000]);
        }
        assert!(parse(&non_blank).is_err());

        // Fewer than 4 chunks must be rejected even if >= 64 KiB.
        let mut too_few = Vec::new();
        for i in 0..3u8 {
            too_few.extend_from_slice(&make_chunk(0x8000, i + 1));
        }
        assert!(parse(&too_few).is_err());
    }
}
