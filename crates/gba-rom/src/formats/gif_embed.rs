//! Embedded `GIF87a` / `GIF89a` graphics asset parser, symmetric serializer, and
//! 1-byte-unaligned ROM scanner (`gfx.gif`).
//!
//! Strictly walks the complete GIF block structure:
//! - 6-byte signature (`b"GIF87a"` or `b"GIF89a"`)
//! - 7-byte Logical Screen Descriptor (`0 < width, height <= 4096`)
//! - Optional Global Color Table (`3 * 2^(packed_low3 + 1)` bytes)
//! - Sequence of blocks:
//!   - `0x2C` Image Descriptor (`iw > 0 && ih > 0`, optional Local Color Table,
//!     `2 <= lzw_min_code_size <= 12`, `>= 1` non-empty data sub-block terminated by `0x00`)
//!   - `0x21` Extension Introducer (1-byte label + sub-blocks terminated by `0x00`)
//!   - `0x3B` Trailer (requires `frames >= 1`)
//!
//! Exact span is `[start, trailer_pos + 1)`.

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_GIF};

/// Maximum accepted GIF canvas dimension in pixels.
pub const GIF_MAX_DIM: u16 = 4096;

/// GIF format version tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifVersion {
    /// `GIF87a`
    Gif87a,
    /// `GIF89a`
    Gif89a,
}

/// Parsed embedded GIF asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifAsset {
    /// Raw embedded GIF bytes (`GIF87a`/`GIF89a` through `0x3B` trailer).
    pub raw: Vec<u8>,
    /// GIF header version (`GIF87a` or `GIF89a`).
    pub version: GifVersion,
    /// Logical screen width in pixels.
    pub width: u16,
    /// Logical screen height in pixels.
    pub height: u16,
    /// Number of image frames (`0x2C` blocks) verified in the stream.
    pub frame_count: usize,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl GifAsset {
    /// Exact consumed byte length of this GIF stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this GIF back into its exact byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn walk_gif_header_and_blocks(slice: &[u8]) -> Result<(GifVersion, u16, u16, usize, usize)> {
    if slice.len() < 14 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 14,
            available: slice.len(),
        });
    }
    let version = match &slice[..6] {
        b"GIF87a" => GifVersion::Gif87a,
        b"GIF89a" => GifVersion::Gif89a,
        _ => {
            return Err(Error::BadMagic {
                offset: 0,
                expected: u32::from_le_bytes(*b"GIF8"),
                found: u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]),
            });
        }
    };

    let width = u16::from_le_bytes([slice[6], slice[7]]);
    let height = u16::from_le_bytes([slice[8], slice[9]]);
    let packed = slice[10];
    if width == 0 || width > GIF_MAX_DIM || height == 0 || height > GIF_MAX_DIM {
        return Err(Error::InvalidField {
            what: "GIF logical screen dimensions",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }

    let mut pos = 13usize;
    if (packed & 0x80) != 0 {
        let gct_len = 3usize << ((packed & 0x07) + 1);
        pos = pos
            .checked_add(gct_len)
            .filter(|&e| e <= slice.len())
            .ok_or(Error::Truncated {
                offset: 13,
                needed: gct_len,
                available: slice.len().saturating_sub(13),
            })?;
    }

    let mut frames = 0usize;
    while pos < slice.len() {
        let intro = slice[pos];
        pos += 1;
        match intro {
            0x3B => {
                if frames == 0 {
                    return Err(Error::InvalidField {
                        what: "GIF frame count",
                        value: 0,
                    });
                }
                return Ok((version, width, height, frames, pos));
            }
            0x2C => {
                if pos + 9 > slice.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 9,
                        available: slice.len().saturating_sub(pos),
                    });
                }
                let iw = u16::from_le_bytes([slice[pos + 4], slice[pos + 5]]);
                let ih = u16::from_le_bytes([slice[pos + 6], slice[pos + 7]]);
                let ipacked = slice[pos + 8];
                pos += 9;
                if iw == 0 || ih == 0 {
                    return Err(Error::InvalidField {
                        what: "GIF image descriptor dimensions",
                        value: 0,
                    });
                }
                if (ipacked & 0x80) != 0 {
                    let lct_len = 3usize << ((ipacked & 0x07) + 1);
                    pos = pos
                        .checked_add(lct_len)
                        .filter(|&e| e <= slice.len())
                        .ok_or(Error::Truncated {
                            offset: pos,
                            needed: lct_len,
                            available: slice.len().saturating_sub(pos),
                        })?;
                }
                if pos >= slice.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let lzw_min = slice[pos];
                pos += 1;
                if !(2..=12).contains(&lzw_min) {
                    return Err(Error::InvalidField {
                        what: "GIF LZW minimum code size",
                        value: u64::from(lzw_min),
                    });
                }
                let mut sub_blocks = 0usize;
                loop {
                    if pos >= slice.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let blen = usize::from(slice[pos]);
                    pos += 1;
                    if blen == 0 {
                        break;
                    }
                    pos = pos
                        .checked_add(blen)
                        .filter(|&e| e <= slice.len())
                        .ok_or(Error::Truncated {
                            offset: pos,
                            needed: blen,
                            available: slice.len().saturating_sub(pos),
                        })?;
                    sub_blocks += 1;
                }
                if sub_blocks == 0 {
                    return Err(Error::InvalidField {
                        what: "GIF image data sub-blocks",
                        value: 0,
                    });
                }
                frames += 1;
            }
            0x21 => {
                if pos >= slice.len() {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                // Extension label
                pos += 1;
                loop {
                    if pos >= slice.len() {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 1,
                            available: 0,
                        });
                    }
                    let blen = usize::from(slice[pos]);
                    pos += 1;
                    if blen == 0 {
                        break;
                    }
                    pos = pos
                        .checked_add(blen)
                        .filter(|&e| e <= slice.len())
                        .ok_or(Error::Truncated {
                            offset: pos,
                            needed: blen,
                            available: slice.len().saturating_sub(pos),
                        })?;
                }
            }
            other => {
                return Err(Error::InvalidField {
                    what: "GIF block introducer",
                    value: u64::from(other),
                });
            }
        }
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 1,
        available: 0,
    })
}

/// Parse and strictly validate an embedded GIF starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<GifAsset> {
    let (version, width, height, frame_count, consumed_end) = walk_gif_header_and_blocks(slice)?;
    Ok(GifAsset {
        raw: slice[..consumed_end].to_vec(),
        version,
        width,
        height,
        frame_count,
        consumed_end,
    })
}

/// Perform a 1-byte-unaligned scan of a GBA ROM for embedded `GIF87a` / `GIF89a` assets.
pub fn scan_gif(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < 0x100 + 14 {
        return found;
    }

    let mut pos = 0x100usize;
    while pos + 14 <= rom.len() {
        // Fast byte search for 'G' followed by "IF87a" or "IF89a"
        let Some(rel) = rom[pos..].iter().position(|&b| b == b'G') else {
            break;
        };
        let start = pos + rel;
        if start + 14 > rom.len() {
            break;
        }
        let tag = &rom[start..start + 6];
        if tag == b"GIF87a" || tag == b"GIF89a" {
            if let Ok((ver, _, _, _, consumed)) = walk_gif_header_and_blocks(&rom[start..]) {
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_GIF,
                    subkind: match ver {
                        GifVersion::Gif87a => "gif87a",
                        GifVersion::Gif89a => "gif89a",
                    },
                    offset: start,
                    size: consumed,
                });
                pos = start + consumed;
                continue;
            }
        }
        pos = start + 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal valid 1x1 GIF89a image (35 bytes).
    fn sample_gif89a() -> Vec<u8> {
        vec![
            b'G', b'I', b'F', b'8', b'9', b'a', // signature
            1, 0, 1, 0, // 1x1
            0x80, 0, 0, // GCT flag, 2 colors
            0, 0, 0, 255, 255, 255, // 2-entry GCT
            0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, // Image Descriptor
            2, // LZW min code size
            2, 0x4C, 0x01, 0, // 1 sub-block + terminator
            0x3B, // trailer
        ]
    }

    #[test]
    fn parses_and_scans_unaligned_gif() {
        let gif = sample_gif89a();
        let asset = parse(&gif).unwrap();
        assert_eq!(asset.version, GifVersion::Gif89a);
        assert_eq!(asset.width, 1);
        assert_eq!(asset.height, 1);
        assert_eq!(asset.frame_count, 1);
        assert_eq!(asset.consumed_end(), gif.len());
        assert_eq!(asset.to_bytes().unwrap(), gif);

        // Place at unaligned offset 0x103
        let mut rom = vec![0xFFu8; 0x103];
        rom.extend_from_slice(&gif);
        rom.extend_from_slice(&[0u8; 32]);

        let hits = scan_gif(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].format_id, FORMAT_ID_GIF);
        assert_eq!(hits[0].offset, 0x103);
        assert_eq!(hits[0].size, gif.len());
    }

    #[test]
    fn rejects_invalid_gif_streams() {
        assert!(parse(b"GIF89a\x00\x00\x01\x00\x00\x00\x00\x3B").is_err());
        // Missing image frame before trailer
        assert!(parse(b"GIF87a\x01\x00\x01\x00\x00\x00\x00\x3B").is_err());
    }
}
