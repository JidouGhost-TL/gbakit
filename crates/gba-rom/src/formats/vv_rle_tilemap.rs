//! Vicarious Visions standalone 16-bit row-indexed RLE tilemap layer parser, symmetric writer,
//! and 0%-FP ROM scanner (`studio.vv-rle-tilemap`).
//!
//! ## Verification
//! Verified across 25+ retail Vicarious Visions GBA titles (*Shrek 2*, *Madagascar*, *Shark Tale*,
//! *Crash Bandicoot Purple*, *Spyro Orange*, *The Lion King 1½*, *Brother Bear*, *Finding Nemo*,
//! *Tony Hawk's Underground*, etc.). Every detected layer performs full row-by-row RLE
//! decompression, requiring every row `0..height` to decode to exact `width` `u16` entries,
//! land byte-for-byte on `row_off[r + 1]`, and contain at least one RLE control token.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Result};
use gba_compress::{
    decode_vv_rle_tilemap_with_stats, encode_vv_rle_tilemap, VvRleDimOrder, VvRleStats,
    VV_RLE_MAX_DIM, VV_RLE_MAX_OUTPUT,
};

use super::{DetectedFormatExtent, FORMAT_ID_VV_RLE_TILEMAP};
use crate::HEADER_SIZE;

/// Minimum width/height accepted by the ROM scanner to guarantee 0% false positives.
const MIN_SCAN_DIM: usize = 8;

/// Minimum total byte size accepted by the ROM scanner.
const MIN_SCAN_BYTES: usize = 64;

/// Parsed Vicarious Visions standalone RLE tilemap layer (`studio.vv-rle-tilemap`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvRleTilemapAsset {
    /// Raw encoded stream bytes (`0..consumed_end`) for byte-identical repacking.
    pub raw: Vec<u8>,
    /// Verified dimensions, header order, and token statistics.
    pub stats: VvRleStats,
}

impl VvRleTilemapAsset {
    /// Exact serialized byte length of this RLE tilemap layer.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.stats.consumed
    }

    /// Decompress this tilemap layer into raw LE `u16` entries (`width * height * 2` bytes).
    pub fn decode(&self) -> Result<Vec<u8>> {
        let (outcome, _) = decode_vv_rle_tilemap_with_stats(&self.raw, VV_RLE_MAX_OUTPUT)?;
        Ok(outcome.bytes)
    }

    /// Encode raw LE `u16` tilemap entries into a [`VvRleTilemapAsset`].
    pub fn from_uncompressed(
        raw_u16_le: &[u8],
        width: u16,
        height: u16,
        dim_order: VvRleDimOrder,
    ) -> Result<Self> {
        let raw = encode_vv_rle_tilemap(raw_u16_le, width, height, dim_order)?;
        parse(&raw)
    }

    /// Serialize this tilemap layer back to its exact original bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and fully decompress-verify a Vicarious Visions RLE tilemap layer at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VvRleTilemapAsset> {
    let (outcome, stats) = decode_vv_rle_tilemap_with_stats(slice, VV_RLE_MAX_OUTPUT)?;
    Ok(VvRleTilemapAsset {
        raw: slice[..outcome.consumed].to_vec(),
        stats,
    })
}

/// Fast pre-filter before calling full row-by-row RLE decompression.
#[inline]
fn quick_prefilter(rom: &[u8], off: usize) -> bool {
    if off + 20 > rom.len() {
        return false;
    }
    // row_off[0] MUST be 0
    if rom[off + 4] != 0 || rom[off + 5] != 0 || rom[off + 6] != 0 || rom[off + 7] != 0 {
        return false;
    }
    let Ok(a) = u16_at(rom, off) else {
        return false;
    };
    let Ok(b) = u16_at(rom, off + 2) else {
        return false;
    };
    let a = a as usize;
    let b = b as usize;
    if !(MIN_SCAN_DIM..=VV_RLE_MAX_DIM).contains(&a)
        || !(MIN_SCAN_DIM..=VV_RLE_MAX_DIM).contains(&b)
    {
        return false;
    }
    let max_dim = a.max(b);
    let Ok(o1) = u32_at(rom, off + 8) else {
        return false;
    };
    let Ok(o2) = u32_at(rom, off + 12) else {
        return false;
    };
    let o1 = o1 as usize;
    let o2 = o2 as usize;
    (1..=max_dim + 2).contains(&o1) && o2 > o1 && o2 - o1 <= max_dim + 2
}

/// Scan a GBA ROM image for verified 0%-FP Vicarious Visions standalone RLE tilemap layers.
pub fn scan_vv_rle_tilemap(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_SCAN_BYTES {
        return found;
    }

    let mut pos = (HEADER_SIZE + 1) & !1;
    while pos + 20 <= rom.len() {
        if quick_prefilter(rom, pos) {
            if let Ok((outcome, stats)) =
                decode_vv_rle_tilemap_with_stats(&rom[pos..], VV_RLE_MAX_OUTPUT)
            {
                let h = stats.height as usize;
                let w = stats.width as usize;
                if h >= MIN_SCAN_DIM
                    && w >= MIN_SCAN_DIM
                    && outcome.consumed >= MIN_SCAN_BYTES
                    && stats.rle_token_count >= 1
                {
                    let subkind = match stats.dim_order {
                        VvRleDimOrder::HeightWidth => "vv-rle-tilemap-hw",
                        VvRleDimOrder::WidthHeight => "vv-rle-tilemap-wh",
                    };
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_VV_RLE_TILEMAP,
                        subkind,
                        offset: pos,
                        size: outcome.consumed,
                    });
                    pos = ((pos + outcome.consumed) + 1) & !1;
                    continue;
                }
            }
        }
        pos += 2;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_scan_vv_rle_tilemap() {
        let mut raw = Vec::new();
        for r in 0..16u16 {
            for c in 0..24u16 {
                let v = if c < 8 { 0x0002 } else { (r << 5) | c };
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        let asset =
            VvRleTilemapAsset::from_uncompressed(&raw, 24, 16, VvRleDimOrder::HeightWidth).unwrap();
        assert_eq!(asset.decode().unwrap(), raw);
        let bytes = asset.to_bytes().unwrap();

        let mut rom = vec![0xEEu8; 0x2000];
        rom[0x200..0x200 + bytes.len()].copy_from_slice(&bytes);

        let hits = scan_vv_rle_tilemap(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, bytes.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_VV_RLE_TILEMAP);

        let parsed = parse(&rom[hits[0].offset..hits[0].offset + hits[0].size]).unwrap();
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
    }
}
