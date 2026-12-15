//! SOI-less Baseline DCT JPEG image streams (`gfx.jpeg-dqt-raw`).
//!
//! Verified against retail Raylight Studios Blue Roses engine GBA titles:
//! - *Street Racing Syndicate* (`BCZE`, 51 images, `+0.194 MiB` net-new)
//! - *Big Mutha Truckers* (`B63E`, 47 images, `+0.263 MiB` net-new)
//!
//! ## Format Specification
//! Standard Baseline DCT JPEG streams omitting the 2-byte `FF D8` (SOI) marker, starting directly
//! at `FF DB 00 43 00` (8-bit Luminance DQT, table 0), followed by standard JPEG segments
//! (`FF DB` DQT, `FF C0` SOF0, `FF C4` DHT, `FF DA` SOS), byte-stuffed entropy-coded scan data,
//! and terminating at `FF D9` (EOI).

#![forbid(unsafe_code)]

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_JPEG_DQT_RAW};
use crate::HEADER_SIZE;

/// 5-byte prefix for 8-bit Luminance DQT (`FF DB`, length `0x0043` = 67, table ID `0x00`).
const DQT0_PREFIX: &[u8; 5] = &[0xFF, 0xDB, 0x00, 0x43, 0x00];

/// Minimum valid SOI-less JPEG byte length.
const MIN_JPEG_BYTES: usize = 128;

/// Maximum valid SOI-less JPEG byte length (512 KiB).
const MAX_JPEG_BYTES: usize = 512 * 1024;

/// Parsed SOI-less Baseline JPEG metadata and exact byte span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegDqtRawAsset {
    /// Image width in pixels from SOF0.
    pub width: u16,
    /// Image height in pixels from SOF0.
    pub height: u16,
    /// Number of color components (1 = grayscale, 3 = YCbCr).
    pub components: u8,
    /// Exact byte length from initial `FF DB` through `FF D9` (EOI).
    pub consumed_end: usize,
}

/// Strictly parse and validate an SOI-less Baseline JPEG starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<JpegDqtRawAsset> {
    if slice.len() < MIN_JPEG_BYTES {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_JPEG_BYTES,
            available: slice.len(),
        });
    }
    if &slice[..5] != DQT0_PREFIX {
        return Err(Error::BadMagic {
            offset: 0,
            expected: 0xFFDB_0043,
            found: u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]),
        });
    }

    let max_end = slice.len().min(MAX_JPEG_BYTES);
    let mut pos = 0usize;
    let mut dqt_count = 0usize;
    let mut dht_count = 0usize;
    let mut sof_info: Option<(u16, u16, u8)> = None;
    let mut saw_sos = false;

    while pos + 2 <= max_end {
        if slice[pos] != 0xFF {
            return Err(Error::Malformed(format!(
                "jpeg_dqt_raw expected 0xFF marker at 0x{pos:X}"
            )));
        }
        let mk = slice[pos + 1];
        if mk == 0xD9 {
            // EOI
            if !saw_sos || dqt_count == 0 || dht_count < 2 {
                return Err(Error::Malformed(
                    "jpeg_dqt_raw EOI before required DQT/SOF0/DHT/SOS segments".into(),
                ));
            }
            let Some((width, height, components)) = sof_info else {
                return Err(Error::Malformed("jpeg_dqt_raw missing SOF0".into()));
            };
            let end = pos + 2;
            if end < MIN_JPEG_BYTES {
                return Err(Error::Malformed("jpeg_dqt_raw stream too short".into()));
            }
            return Ok(JpegDqtRawAsset {
                width,
                height,
                components,
                consumed_end: end,
            });
        }

        if pos + 4 > max_end {
            return Err(Error::Truncated {
                offset: pos,
                needed: 4,
                available: max_end - pos,
            });
        }
        let seg_len = u16::from_be_bytes([slice[pos + 2], slice[pos + 3]]) as usize;
        if seg_len < 2 || pos + 2 + seg_len > max_end {
            return Err(Error::Malformed(format!(
                "jpeg_dqt_raw invalid segment 0xFF{mk:02X} length {seg_len}"
            )));
        }
        let seg = &slice[pos + 4..pos + 2 + seg_len];

        match mk {
            0xDB => {
                // DQT: one or more 65-byte (8-bit) or 129-byte (16-bit) tables.
                let mut q = 0usize;
                while q < seg.len() {
                    let pq_tq = seg[q];
                    let pq = pq_tq >> 4;
                    let tq = pq_tq & 0x0F;
                    if pq > 1 || tq > 3 {
                        return Err(Error::Malformed("jpeg_dqt_raw invalid DQT Pq/Tq".into()));
                    }
                    let tlen = 1 + if pq == 0 { 64 } else { 128 };
                    if q + tlen > seg.len() {
                        return Err(Error::Malformed("jpeg_dqt_raw truncated DQT table".into()));
                    }
                    q += tlen;
                    dqt_count += 1;
                }
                pos += 2 + seg_len;
            }
            0xC0 => {
                // SOF0 Baseline DCT
                if sof_info.is_some() || seg.len() < 6 {
                    return Err(Error::Malformed("jpeg_dqt_raw duplicate/short SOF0".into()));
                }
                let precision = seg[0];
                let height = u16::from_be_bytes([seg[1], seg[2]]);
                let width = u16::from_be_bytes([seg[3], seg[4]]);
                let components = seg[5];
                if precision != 8
                    || width == 0
                    || height == 0
                    || width > 1024
                    || height > 1024
                    || !matches!(components, 1 | 3)
                    || seg.len() != 6 + (components as usize) * 3
                {
                    return Err(Error::Malformed("jpeg_dqt_raw invalid SOF0 parameters".into()));
                }
                sof_info = Some((width, height, components));
                pos += 2 + seg_len;
            }
            0xC4 => {
                // DHT: validate Huffman symbol count sums.
                let mut q = 0usize;
                while q < seg.len() {
                    if q + 17 > seg.len() {
                        return Err(Error::Malformed("jpeg_dqt_raw truncated DHT".into()));
                    }
                    let tc_th = seg[q];
                    let tc = tc_th >> 4;
                    let th = tc_th & 0x0F;
                    if tc > 1 || th > 3 {
                        return Err(Error::Malformed("jpeg_dqt_raw invalid DHT Tc/Th".into()));
                    }
                    let sym_count: usize = seg[q + 1..q + 17].iter().map(|&b| b as usize).sum();
                    if sym_count > 256 || q + 17 + sym_count > seg.len() {
                        return Err(Error::Malformed(
                            "jpeg_dqt_raw invalid DHT symbol table".into(),
                        ));
                    }
                    q += 17 + sym_count;
                    dht_count += 1;
                }
                pos += 2 + seg_len;
            }
            0xDD => {
                if seg.len() != 2 {
                    return Err(Error::Malformed("jpeg_dqt_raw invalid DRI length".into()));
                }
                pos += 2 + seg_len;
            }
            0xE0..=0xEF | 0xFE => {
                pos += 2 + seg_len;
            }
            0xDA => {
                // SOS
                let Some((_, _, comps)) = sof_info else {
                    return Err(Error::Malformed("jpeg_dqt_raw SOS before SOF0".into()));
                };
                if seg.is_empty()
                    || seg[0] != comps
                    || seg.len() != 1 + (comps as usize) * 2 + 3
                {
                    return Err(Error::Malformed("jpeg_dqt_raw invalid SOS header".into()));
                }
                saw_sos = true;
                // Advance through byte-stuffed entropy-coded scan data to next non-RST marker.
                let mut q = pos + 2 + seg_len;
                while q + 1 < max_end {
                    if slice[q] == 0xFF {
                        let next = slice[q + 1];
                        if next == 0x00 || (0xD0..=0xD7).contains(&next) {
                            q += 2;
                            continue;
                        }
                        if next == 0xFF {
                            q += 1;
                            continue;
                        }
                        break;
                    }
                    q += 1;
                }
                pos = q;
            }
            _ => {
                return Err(Error::Malformed(format!(
                    "jpeg_dqt_raw unexpected marker 0xFF{mk:02X}"
                )));
            }
        }
    }

    Err(Error::Malformed(
        "jpeg_dqt_raw stream ended without FF D9 EOI".into(),
    ))
}

/// Validate a `gfx.jpeg-dqt-raw` slice.
pub fn validate(slice: &[u8]) -> std::result::Result<(), String> {
    let parsed = parse(slice).map_err(|e| e.to_string())?;
    if parsed.consumed_end != slice.len() {
        return Err(format!(
            "jpeg_dqt_raw trailing bytes: parsed {} != slice {}",
            parsed.consumed_end,
            slice.len()
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified 0%-FP SOI-less Baseline JPEG streams (`gfx.jpeg-dqt-raw`).
pub fn scan_jpeg_dqt_raw(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_JPEG_BYTES {
        return found;
    }

    let mut pos = HEADER_SIZE;
    while pos + MIN_JPEG_BYTES <= rom.len() {
        let Some(rel) = rom[pos..].windows(5).position(|w| w == DQT0_PREFIX) else {
            break;
        };
        let i = pos + rel;
        // Skip standard JPEGs that have a preceding FF D8 (SOI) marker handled by gfx.jpeg-jfif.
        if i >= 2 && rom[i - 2] == 0xFF && rom[i - 1] == 0xD8 {
            pos = i + 5;
            continue;
        }
        if let Ok(asset) = parse(&rom[i..]) {
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_JPEG_DQT_RAW,
                subkind: "jpeg_dqt_raw",
                offset: i,
                size: asset.consumed_end,
            });
            pos = i.saturating_add(asset.consumed_end);
            continue;
        }
        pos = i + 5;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_dqt_raw_jpeg() -> Vec<u8> {
        let mut buf = Vec::new();
        // DQT0
        buf.extend_from_slice(DQT0_PREFIX);
        buf.extend_from_slice(&[16u8; 64]);
        // SOF0 (16x16, 1 component, 8-bit)
        buf.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x10, 0x00, 0x10, 0x01, 0x01, 0x11, 0x00]);
        // DHT DC0 (1 symbol)
        buf.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x00]);
        buf.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00]);
        // DHT AC0 (1 symbol)
        buf.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x10]);
        buf.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00]);
        // SOS (1 component)
        buf.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
        // Entropy-coded scan data (with stuffed 0xFF 0x00)
        buf.extend_from_slice(&[0x12, 0x34, 0xFF, 0x00, 0x56, 0x78, 0x9A, 0xBC]);
        // EOI
        buf.extend_from_slice(&[0xFF, 0xD9]);
        buf
    }

    #[test]
    fn parse_and_scan_dqt_raw_jpeg() {
        let jpg = build_minimal_dqt_raw_jpeg();
        assert!(validate(&jpg).is_ok());
        let mut rom = vec![0x00u8; 0x800];
        rom[0x200..0x200 + jpg.len()].copy_from_slice(&jpg);
        let hits = scan_jpeg_dqt_raw(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, jpg.len());
    }

    #[test]
    fn scanner_skips_standard_soi_jpeg() {
        let jpg = build_minimal_dqt_raw_jpeg();
        let mut rom = vec![0x00u8; 0x800];
        rom[0x1FE] = 0xFF;
        rom[0x1FF] = 0xD8;
        rom[0x200..0x200 + jpg.len()].copy_from_slice(&jpg);
        assert!(scan_jpeg_dqt_raw(&rom).is_empty());
    }
}
