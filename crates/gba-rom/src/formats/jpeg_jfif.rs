//! Embedded JFIF JPEG parser, Digital Eclipse `0xFF1A` SOS normalizer,
//! symmetric serializer, and 1-byte-unaligned ROM scanner (`gfx.jpeg-jfif`).
//!
//! Strictly walks every JPEG marker segment from `SOI` (`FF D8`) + `APP0 JFIF\0`
//! through `DQT` (`FF DB`), `SOF0`/`SOF1`/`SOF2` (`FF C0..C2`), `DHT` (`FF C4`),
//! `SOS` (`FF DA` or Digital Eclipse's `FF 1A` variant), entropy-coded scan data
//! (respecting `FF 00` byte stuffing and `FF D0..D7` restart markers), and `EOI` (`FF D9`).

use formatkit_core::{Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_JPEG_JFIF};

/// Minimum accepted JFIF JPEG image dimension in pixels.
pub const JPEG_MIN_DIM: u16 = 8;
/// Maximum accepted JFIF JPEG image dimension in pixels.
pub const JPEG_MAX_DIM: u16 = 2048;
/// Maximum number of marker segments walked per candidate image.
const JPEG_MAX_SEGMENTS: usize = 256;

/// Standard JPEG Start-of-Scan marker byte (`0xFFDA`).
pub const JPEG_SOS_STANDARD: u8 = 0xDA;
/// Digital Eclipse GBA Start-of-Scan marker byte (`0xFF1A`).
pub const JPEG_SOS_DE_VARIANT: u8 = 0x1A;

/// Parsed embedded JFIF JPEG image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegJfifAsset {
    /// Exact raw embedded JPEG bytes (`FF D8` through `FF D9`).
    pub raw: Vec<u8>,
    /// Image width in pixels (`8..=2048`).
    pub width: u16,
    /// Image height in pixels (`8..=2048`).
    pub height: u16,
    /// Number of color components (`1`, `3`, or `4`).
    pub components: u8,
    /// Start-of-Scan marker byte (`0xDA` standard, or `0x1A` Digital Eclipse variant).
    pub sos_marker: u8,
    /// Byte offset of the `sos_marker` byte relative to the start of `raw`.
    pub sos_marker_offset: usize,
    /// Exact consumed byte length (`raw.len()`).
    pub consumed_end: usize,
}

impl JpegJfifAsset {
    /// Exact consumed byte length of this JPEG bitstream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Returns `true` if this image uses Digital Eclipse's `0xFF1A` SOS marker variant.
    #[must_use]
    pub const fn is_de_ff1a_variant(&self) -> bool {
        self.sos_marker == JPEG_SOS_DE_VARIANT
    }

    /// Serialize this JPEG back into its exact byte-identical ROM representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }

    /// Return a standard JFIF JPEG bitstream, normalizing Digital Eclipse's `0xFF1A`
    /// SOS marker to `0xFFDA` when present.
    #[must_use]
    pub fn to_standard_jpeg(&self) -> Vec<u8> {
        let mut out = self.raw.clone();
        if self.sos_marker == JPEG_SOS_DE_VARIANT && self.sos_marker_offset < out.len() {
            out[self.sos_marker_offset] = JPEG_SOS_STANDARD;
        }
        out
    }
}

#[inline]
fn read_u16_be(buf: &[u8], off: usize) -> Option<u16> {
    let b0 = *buf.get(off)?;
    let b1 = *buf.get(off + 1)?;
    Some(u16::from_be_bytes([b0, b1]))
}

struct ParsedJpegMeta {
    width: u16,
    height: u16,
    components: u8,
    sos_marker: u8,
    sos_marker_offset: usize,
    consumed_end: usize,
}

/// Strictly validate a JFIF JPEG starting at `slice[0]` without allocating.
fn walk_jpeg_jfif(slice: &[u8]) -> Result<ParsedJpegMeta> {
    let n = slice.len();
    if n < 20 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 20,
            available: n,
        });
    }
    if &slice[..4] != b"\xFF\xD8\xFF\xE0" {
        return Err(Error::BadMagic {
            offset: 0,
            expected: u32::from_be_bytes(*b"\xFF\xD8\xFF\xE0"),
            found: u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]),
        });
    }
    let app0_len = u16::from_be_bytes([slice[4], slice[5]]) as usize;
    if app0_len < 16 || 4 + app0_len > n {
        return Err(Error::InvalidField {
            what: "JPEG APP0 JFIF length",
            value: app0_len as u64,
        });
    }
    if &slice[6..11] != b"JFIF\0" {
        return Err(Error::InvalidField {
            what: "JPEG APP0 JFIF identifier",
            value: u64::from(slice[6]),
        });
    }

    let mut pos = 2usize;
    let mut sof: Option<(u16, u16, u8)> = None;
    let mut has_dqt = false;
    let mut has_dht = false;
    let mut sos_marker: Option<u8> = None;
    let mut sos_marker_offset: Option<usize> = None;
    let mut segs = 0usize;

    while pos + 2 <= n && segs < JPEG_MAX_SEGMENTS {
        if slice[pos] != 0xFF {
            return Err(Error::InvalidField {
                what: "JPEG marker prefix",
                value: u64::from(slice[pos]),
            });
        }
        while pos < n && slice[pos] == 0xFF {
            pos += 1;
        }
        if pos >= n {
            return Err(Error::Truncated {
                offset: pos,
                needed: 1,
                available: 0,
            });
        }
        let marker_pos = pos;
        let marker = slice[pos];
        pos += 1;
        segs += 1;

        if marker == 0xD9 {
            // EOI
            if let (Some((width, height, components)), Some(sm), Some(smo)) =
                (sof, sos_marker, sos_marker_offset)
            {
                if has_dqt && has_dht {
                    return Ok(ParsedJpegMeta {
                        width,
                        height,
                        components,
                        sos_marker: sm,
                        sos_marker_offset: smo,
                        consumed_end: pos,
                    });
                }
            }
            return Err(Error::InvalidField {
                what: "JPEG EOI before required segments",
                value: 0xD9,
            });
        }

        if marker == 0x00 || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }

        let seg_len = read_u16_be(slice, pos).ok_or(Error::Truncated {
            offset: pos,
            needed: 2,
            available: n.saturating_sub(pos),
        })? as usize;
        if seg_len < 2 || pos + seg_len > n {
            return Err(Error::InvalidField {
                what: "JPEG segment length",
                value: seg_len as u64,
            });
        }

        match marker {
            0xC0..=0xC2 => {
                // SOF0 / SOF1 / SOF2
                if seg_len < 8 {
                    return Err(Error::InvalidField {
                        what: "JPEG SOF segment length",
                        value: seg_len as u64,
                    });
                }
                let prec = slice[pos + 2];
                let h = u16::from_be_bytes([slice[pos + 3], slice[pos + 4]]);
                let w = u16::from_be_bytes([slice[pos + 5], slice[pos + 6]]);
                let comps = slice[pos + 7];
                if prec != 8
                    || !(JPEG_MIN_DIM..=JPEG_MAX_DIM).contains(&w)
                    || !(JPEG_MIN_DIM..=JPEG_MAX_DIM).contains(&h)
                    || !matches!(comps, 1 | 3 | 4)
                {
                    return Err(Error::InvalidField {
                        what: "JPEG SOF parameters",
                        value: (u64::from(w) << 16) | u64::from(h),
                    });
                }
                sof = Some((w, h, comps));
                pos += seg_len;
            }
            0xDB => {
                // DQT
                has_dqt = true;
                pos += seg_len;
            }
            0xC4 => {
                // DHT
                has_dht = true;
                pos += seg_len;
            }
            JPEG_SOS_STANDARD | JPEG_SOS_DE_VARIANT => {
                // SOS (standard 0xFFDA or Digital Eclipse 0xFF1A)
                let Some((_, _, comps)) = sof else {
                    return Err(Error::InvalidField {
                        what: "JPEG SOS before SOF",
                        value: u64::from(marker),
                    });
                };
                if seg_len < 6 {
                    return Err(Error::InvalidField {
                        what: "JPEG SOS segment length",
                        value: seg_len as u64,
                    });
                }
                let ns = slice[pos + 2];
                if ns != comps || seg_len != 6 + 2 * usize::from(ns) {
                    return Err(Error::InvalidField {
                        what: "JPEG SOS component count",
                        value: u64::from(ns),
                    });
                }
                sos_marker = Some(marker);
                sos_marker_offset = Some(marker_pos);
                pos += seg_len;

                // Walk entropy-coded scan respecting FF 00 byte-stuffing & FF D0..D7 RST markers
                let mut found_next_marker = false;
                while pos + 1 < n {
                    let Some(rel_ff) = slice[pos..].iter().position(|&b| b == 0xFF) else {
                        break;
                    };
                    let ff = pos + rel_ff;
                    if ff + 1 >= n {
                        break;
                    }
                    let nxt = slice[ff + 1];
                    if nxt == 0x00 || (0xD0..=0xD7).contains(&nxt) {
                        pos = ff + 2;
                        continue;
                    }
                    if nxt == 0xFF {
                        pos = ff + 1;
                        continue;
                    }
                    pos = ff;
                    found_next_marker = true;
                    break;
                }
                if !found_next_marker {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 2,
                        available: n.saturating_sub(pos),
                    });
                }
            }
            0xDD | 0xFE | 0xE0..=0xEF => {
                pos += seg_len;
            }
            other => {
                return Err(Error::InvalidField {
                    what: "JPEG marker",
                    value: u64::from(other),
                });
            }
        }
    }

    Err(Error::Truncated {
        offset: pos,
        needed: 2,
        available: n.saturating_sub(pos),
    })
}

/// Parse and strictly validate an embedded JFIF JPEG image starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<JpegJfifAsset> {
    let meta = walk_jpeg_jfif(slice)?;
    Ok(JpegJfifAsset {
        raw: slice[..meta.consumed_end].to_vec(),
        width: meta.width,
        height: meta.height,
        components: meta.components,
        sos_marker: meta.sos_marker,
        sos_marker_offset: meta.sos_marker_offset,
        consumed_end: meta.consumed_end,
    })
}

/// Scan a GBA ROM image for strictly validated JFIF JPEG images (`gfx.jpeg-jfif`).
#[must_use]
pub fn scan_jpeg_jfif(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    let mut pos = 0usize;
    while pos + 20 <= n {
        // Fast scan for 0xFF 0xD8 0xFF 0xE0
        let Some(rel) = rom[pos..n.saturating_sub(3)]
            .windows(4)
            .position(|w| w == [0xFF, 0xD8, 0xFF, 0xE0])
        else {
            break;
        };
        let p = pos + rel;
        if let Ok(meta) = walk_jpeg_jfif(&rom[p..]) {
            let subkind = if meta.sos_marker == JPEG_SOS_DE_VARIANT {
                "jpeg_jfif_ff1a"
            } else {
                "jpeg_jfif"
            };
            found.push(DetectedFormatExtent {
                format_id: FORMAT_ID_JPEG_JFIF,
                subkind,
                offset: p,
                size: meta.consumed_end,
            });
            pos = p + meta.consumed_end;
        } else {
            pos = p + 4;
        }
    }
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_valid_jfif(width: u16, height: u16, sos_marker: u8) -> Vec<u8> {
        let mut out = Vec::new();
        // SOI
        out.extend_from_slice(&[0xFF, 0xD8]);
        // APP0 JFIF (len = 16)
        out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        out.extend_from_slice(b"JFIF\0");
        out.extend_from_slice(&[0x01, 0x02, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        // DQT (len = 67: 2 + 1 + 64)
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
        out.extend_from_slice(&[16u8; 64]);
        // SOF0 (len = 17 for 3 components: 2 + 1 + 2 + 2 + 1 + 3*3)
        out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&width.to_be_bytes());
        out.push(3); // 3 components
        out.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        // DHT (len = 2 + 1 + 16 + 1 = 20)
        out.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x00]);
        out.extend_from_slice(&[0u8; 15]);
        out.push(1);
        out.push(0x00);
        // SOS (len = 6 + 2*3 = 12)
        out.extend_from_slice(&[0xFF, sos_marker, 0x00, 0x0C, 0x03]);
        out.extend_from_slice(&[1, 0x00, 2, 0x00, 3, 0x00, 0x00, 0x3F, 0x00]);
        // Entropy data with byte stuffing (FF 00) and restart marker (FF D0)
        out.extend_from_slice(&[0x12, 0x34, 0xFF, 0x00, 0x56, 0xFF, 0xD0, 0x78, 0x9A]);
        // EOI
        out.extend_from_slice(&[0xFF, 0xD9]);
        out
    }

    #[test]
    fn parse_and_roundtrip_standard_jfif() {
        let jpg = make_valid_jfif(240, 160, JPEG_SOS_STANDARD);
        let parsed = parse(&jpg).expect("valid standard JFIF");
        assert_eq!(parsed.width, 240);
        assert_eq!(parsed.height, 160);
        assert_eq!(parsed.components, 3);
        assert_eq!(parsed.sos_marker, JPEG_SOS_STANDARD);
        assert!(!parsed.is_de_ff1a_variant());
        assert_eq!(parsed.consumed_end(), jpg.len());
        assert_eq!(parsed.to_bytes().unwrap(), jpg);
        assert_eq!(parsed.to_standard_jpeg(), jpg);
    }

    #[test]
    fn parse_and_normalize_de_ff1a_jfif() {
        let jpg = make_valid_jfif(240, 160, JPEG_SOS_DE_VARIANT);
        let parsed = parse(&jpg).expect("valid DE 0xFF1A JFIF");
        assert!(parsed.is_de_ff1a_variant());
        assert_eq!(parsed.sos_marker, JPEG_SOS_DE_VARIANT);
        assert_eq!(parsed.to_bytes().unwrap(), jpg);

        let normalized = parsed.to_standard_jpeg();
        assert_ne!(normalized, jpg);
        let reparsed = parse(&normalized).expect("normalized standard JFIF");
        assert_eq!(reparsed.sos_marker, JPEG_SOS_STANDARD);
        assert!(!reparsed.is_de_ff1a_variant());
    }

    #[test]
    fn scan_finds_both_variants_at_unaligned_offsets() {
        let mut rom = vec![0xAAu8; 0x1000];
        let jpg1 = make_valid_jfif(64, 64, JPEG_SOS_STANDARD);
        let jpg2 = make_valid_jfif(240, 160, JPEG_SOS_DE_VARIANT);
        rom[0x103..0x103 + jpg1.len()].copy_from_slice(&jpg1);
        rom[0x501..0x501 + jpg2.len()].copy_from_slice(&jpg2);

        let hits = scan_jpeg_jfif(&rom);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].offset, 0x103);
        assert_eq!(hits[0].size, jpg1.len());
        assert_eq!(hits[0].subkind, "jpeg_jfif");
        assert_eq!(hits[1].offset, 0x501);
        assert_eq!(hits[1].size, jpg2.len());
        assert_eq!(hits[1].subkind, "jpeg_jfif_ff1a");
    }

    #[test]
    fn rejects_truncated_or_unknown_marker_jpeg() {
        let mut jpg = make_valid_jfif(64, 64, JPEG_SOS_STANDARD);
        // Truncate before EOI
        assert!(parse(&jpg[..jpg.len() - 2]).is_err());

        // Corrupt JFIF signature
        jpg[6] = b'X';
        assert!(parse(&jpg).is_err());

        // Unknown marker inside header
        let mut bad_marker = make_valid_jfif(64, 64, JPEG_SOS_STANDARD);
        // Replace DQT marker (0xDB) with invalid 0xC8
        bad_marker[21] = 0xC8;
        assert!(parse(&bad_marker).is_err());
    }
}
