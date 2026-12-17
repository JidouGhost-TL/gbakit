//! Konami Mugenborg paletted LZ movie container parser, symmetric writer, and 0%-FP ROM scanner
//! (`video.konami-mugenborg-movie`).
//!
//! Verified byte-exact on Konami's *Mugenborg* (`AG6J`, `0x061E2F8..0x07CB61C`, 289/289 frames,
//! 1,757,988 bytes):
//! - 12-byte header:
//!   - `+0x00`: `frame_delay: u32 LE` (`1..=60`, `6` in `AG6J`)
//!   - `+0x04`: `param: u16 LE` (`0x0AD0` in `AG6J`)
//!   - `+0x06`: `frame_count: u16 LE` (`2..=4096`, `289` in `AG6J`)
//!   - `+0x08`: `width: u16 LE` (`16..=240`, multiple of 8, `112` in `AG6J`)
//!   - `+0x0A`: `height: u16 LE` (`16..=160`, multiple of 8, `72` in `AG6J`)
//! - Followed by `frame_count` frames, each:
//!   - `pal_len: u32 LE == 0x0200` (512 bytes) + 256-color BGR555 palette (all entries bit-15 clear)
//!   - `lz_len: u32 LE` (4-byte aligned, `4..=262_144`) + `compress.konami-mugenborg-lz` payload
//!     that decompresses to `width * height` bytes and consumes `lz_len - (0..=3)` bytes.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_konami_mugenborg_lz_with_stats, KONAMI_MUGENBORG_LZ_MAX_OUTPUT};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE};
use crate::HEADER_SIZE;

/// Fixed 12-byte container header size.
pub const KONAMI_MUGENBORG_MOVIE_HEADER_LEN: usize = 12;
/// Expected 256-color BGR555 palette byte size per frame.
pub const PALETTE_256_BYTES: usize = 512;
/// Minimum frame count required to admit a movie container.
const MIN_FRAME_COUNT: u16 = 2;
/// Maximum frame count allowed.
const MAX_FRAME_COUNT: u16 = 4096;
/// 4-byte LE encoding of `PALETTE_256_BYTES` (`0x00000200`) used for fast scan prefiltering.
const PAL_LEN_MARKER: [u8; 4] = [0x00, 0x02, 0x00, 0x00];

/// Parsed 12-byte `video.konami-mugenborg-movie` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KonamiMugenborgMovieHeader {
    /// VBlank frame delay (`1..=60`).
    pub frame_delay: u32,
    /// Auxiliary 16-bit header parameter.
    pub param: u16,
    /// Number of frames in the movie.
    pub frame_count: u16,
    /// Frame width in pixels (`16..=240`, multiple of 8).
    pub width: u16,
    /// Frame height in pixels (`16..=160`, multiple of 8).
    pub height: u16,
}

/// One paletted LZ-compressed frame in a `video.konami-mugenborg-movie` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiMugenborgMovieFrame {
    /// 256-color BGR555 palette (`512` bytes).
    pub palette_bgr555: Vec<u8>,
    /// Stored 4-byte-aligned `compress.konami-mugenborg-lz` chunk (including trailing 0..=3 pad bytes).
    pub lz_payload: Vec<u8>,
}

/// Parsed `video.konami-mugenborg-movie` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KonamiMugenborgMovie {
    /// 12-byte movie header.
    pub header: KonamiMugenborgMovieHeader,
    /// Verified frames (`frames.len() == header.frame_count`).
    pub frames: Vec<KonamiMugenborgMovieFrame>,
    /// Exact consumed byte length.
    pub consumed_end: usize,
}

impl KonamiMugenborgMovie {
    /// Exact consumed byte length of this movie container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this movie back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.header.frame_delay.to_le_bytes());
        out.extend_from_slice(&self.header.param.to_le_bytes());
        out.extend_from_slice(&(self.frames.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.header.width.to_le_bytes());
        out.extend_from_slice(&self.header.height.to_le_bytes());
        for frame in &self.frames {
            out.extend_from_slice(&(frame.palette_bgr555.len() as u32).to_le_bytes());
            out.extend_from_slice(&frame.palette_bgr555);
            out.extend_from_slice(&(frame.lz_payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&frame.lz_payload);
        }
        Ok(out)
    }
}

/// Parse and strictly verify one `video.konami-mugenborg-movie` container starting at `data[0]`.
pub fn parse(data: &[u8]) -> Result<KonamiMugenborgMovie> {
    if data.len() < KONAMI_MUGENBORG_MOVIE_HEADER_LEN + 4 + PALETTE_256_BYTES + 4 {
        return Err(Error::Truncated {
            offset: 0,
            needed: KONAMI_MUGENBORG_MOVIE_HEADER_LEN + 4 + PALETTE_256_BYTES + 4,
            available: data.len(),
        });
    }

    let frame_delay = u32_at(data, 0)?;
    let param = u16_at(data, 4)?;
    let frame_count = u16_at(data, 6)?;
    let width = u16_at(data, 8)?;
    let height = u16_at(data, 10)?;

    if !(1..=60).contains(&frame_delay) {
        return Err(Error::InvalidField {
            what: "konami_mugenborg_movie_delay",
            value: u64::from(frame_delay),
        });
    }
    if !(MIN_FRAME_COUNT..=MAX_FRAME_COUNT).contains(&frame_count) {
        return Err(Error::InvalidField {
            what: "konami_mugenborg_movie_frame_count",
            value: u64::from(frame_count),
        });
    }
    if !(16..=240).contains(&width)
        || !(16..=160).contains(&height)
        || (width & 7) != 0
        || (height & 7) != 0
    {
        return Err(Error::InvalidField {
            what: "konami_mugenborg_movie_dimensions",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }

    let expected_frame_bytes = usize::from(width) * usize::from(height);
    if expected_frame_bytes == 0 || expected_frame_bytes > KONAMI_MUGENBORG_LZ_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "konami_mugenborg_movie_frame_bytes",
            value: expected_frame_bytes as u64,
        });
    }

    let mut pos = KONAMI_MUGENBORG_MOVIE_HEADER_LEN;
    let mut frames = Vec::with_capacity(usize::from(frame_count));

    for _ in 0..usize::from(frame_count) {
        if pos + 4 + PALETTE_256_BYTES + 4 > data.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 4 + PALETTE_256_BYTES + 4,
                available: data.len().saturating_sub(pos),
            });
        }
        let pal_len = u32_at(data, pos)? as usize;
        if pal_len != PALETTE_256_BYTES {
            return Err(Error::InvalidField {
                what: "konami_mugenborg_movie_pal_len",
                value: pal_len as u64,
            });
        }
        let pal_slice = &data[pos + 4..pos + 4 + PALETTE_256_BYTES];
        for &[lo, hi] in pal_slice.as_chunks::<2>().0 {
            if (hi & 0x80) != 0 {
                return Err(Error::InvalidField {
                    what: "konami_mugenborg_movie_palette_bit15",
                    value: u64::from(u16::from_le_bytes([lo, hi])),
                });
            }
        }
        pos += 4 + PALETTE_256_BYTES;

        let lz_len = u32_at(data, pos)? as usize;
        if lz_len < 4
            || (lz_len & 3) != 0
            || lz_len > KONAMI_MUGENBORG_LZ_MAX_OUTPUT
            || pos + 4 + lz_len > data.len()
        {
            return Err(Error::InvalidField {
                what: "konami_mugenborg_movie_lz_len",
                value: lz_len as u64,
            });
        }
        let lz_slice = &data[pos + 4..pos + 4 + lz_len];
        let (_outcome, stats) =
            decode_konami_mugenborg_lz_with_stats(lz_slice, expected_frame_bytes)?;
        if stats.decoded_len != expected_frame_bytes
            || stats.consumed > lz_len
            || (lz_len - stats.consumed) > 3
        {
            return Err(Error::InvalidField {
                what: "konami_mugenborg_movie_lz_verify",
                value: stats.decoded_len as u64,
            });
        }

        frames.push(KonamiMugenborgMovieFrame {
            palette_bgr555: pal_slice.to_vec(),
            lz_payload: lz_slice.to_vec(),
        });
        pos += 4 + lz_len;
    }

    Ok(KonamiMugenborgMovie {
        header: KonamiMugenborgMovieHeader {
            frame_delay,
            param,
            frame_count,
            width,
            height,
        },
        frames,
        consumed_end: pos,
    })
}

/// Validate a `video.konami-mugenborg-movie` slice for `gbakit map verify`.
pub fn validate(slice: &[u8]) -> Result<()> {
    let parsed = parse(slice)?;
    if parsed.consumed_end() != slice.len() {
        return Err(Error::InvalidField {
            what: "konami_mugenborg_movie_slice_len",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Scan a GBA ROM for strictly verified `video.konami-mugenborg-movie` containers.
#[must_use]
pub fn scan_konami_mugenborg_movies(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    if rom.len() < HEADER_SIZE + KONAMI_MUGENBORG_MOVIE_HEADER_LEN + 4 + PALETTE_256_BYTES + 8 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut search = HEADER_SIZE + KONAMI_MUGENBORG_MOVIE_HEADER_LEN;
    while search + 4 <= rom.len() {
        let Some(rel) = rom[search..]
            .windows(PAL_LEN_MARKER.len())
            .position(|w| w == PAL_LEN_MARKER)
        else {
            break;
        };
        let pal_len_off = search + rel;
        if pal_len_off >= HEADER_SIZE + KONAMI_MUGENBORG_MOVIE_HEADER_LEN && (pal_len_off & 3) == 0
        {
            let base = pal_len_off - KONAMI_MUGENBORG_MOVIE_HEADER_LEN;
            if let Ok(parsed) = parse(&rom[base..]) {
                let size = parsed.consumed_end();
                out.push(DetectedFormatExtent {
                    offset: base,
                    size,
                    format_id: FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE,
                    subkind: "konami_mugenborg_movie",
                });
                search = align_up_4(base + size) + KONAMI_MUGENBORG_MOVIE_HEADER_LEN;
                continue;
            }
        }
        search = pal_len_off + 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use gba_compress::encode_konami_mugenborg_lz;

    use super::*;

    fn build_synthetic_movie() -> Vec<u8> {
        let w = 16u16;
        let h = 16u16;
        let mut frames = Vec::new();
        for idx in 0u8..3 {
            let mut pal = vec![0u8; PALETTE_256_BYTES];
            pal[2] = idx;
            pal[3] = 0x7F;
            let raw_frame = vec![idx.wrapping_add(1); usize::from(w) * usize::from(h)];
            let mut lz = encode_konami_mugenborg_lz(&raw_frame).expect("encode mugenborg lz");
            while (lz.len() & 3) != 0 {
                lz.push(0);
            }
            frames.push(KonamiMugenborgMovieFrame {
                palette_bgr555: pal,
                lz_payload: lz,
            });
        }
        let movie = KonamiMugenborgMovie {
            header: KonamiMugenborgMovieHeader {
                frame_delay: 6,
                param: 0x0AD0,
                frame_count: frames.len() as u16,
                width: w,
                height: h,
            },
            frames,
            consumed_end: 0,
        };
        movie.to_bytes().expect("serialize synthetic movie")
    }

    #[test]
    fn roundtrip_and_scan_synthetic_movie() {
        let raw = build_synthetic_movie();
        let parsed = parse(&raw).expect("parse synthetic movie");
        assert_eq!(parsed.header.frame_count, 3);
        assert_eq!(parsed.header.width, 16);
        assert_eq!(parsed.header.height, 16);
        assert_eq!(parsed.consumed_end(), raw.len());
        assert_eq!(parsed.to_bytes().expect("reserialize"), raw);

        let mut rom = vec![0xFFu8; 0x2000];
        rom[0x200..0x200 + raw.len()].copy_from_slice(&raw);
        let hits = scan_konami_mugenborg_movies(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x200);
        assert_eq!(hits[0].size, raw.len());
        assert_eq!(hits[0].format_id, FORMAT_ID_VIDEO_KONAMI_MUGENBORG_MOVIE);
    }

    #[test]
    fn rejects_invalid_palette_bit15() {
        let mut bad = build_synthetic_movie();
        bad[16 + 1] = 0x80;
        assert!(parse(&bad).is_err());
    }
}
