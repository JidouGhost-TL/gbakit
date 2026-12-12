//! Self-verifying RFC 1952 GZIP (`compress.gzip`) and RFC 1950 ZLIB (`compress.zlib`)
//! stream parsers, decompressors, symmetric writers, and 0%-FP ROM scanners.
//!
//! Uses pure-Rust `miniz_oxide` streaming DEFLATE inflation so `wasm32-unknown-unknown`
//! targets compile cleanly with zero C dependencies.

use formatkit_core::{Error, Result};
use miniz_oxide::inflate::stream::{inflate, InflateState};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};

use super::{DetectedFormatExtent, FORMAT_ID_GZIP, FORMAT_ID_ZLIB};

/// Maximum compressed input window considered for a single GZIP stream (4 MiB).
pub const MAX_GZIP_COMPRESSED: usize = 4 * 1024 * 1024;
/// Maximum uncompressed output size accepted for a single GZIP stream (32 MiB).
pub const MAX_GZIP_UNCOMPRESSED: usize = 32 * 1024 * 1024;
/// Minimum consumed byte length for a verified GZIP stream.
pub const MIN_GZIP_CONSUMED: usize = 20;
/// Minimum uncompressed byte length for a verified GZIP stream.
pub const MIN_GZIP_UNCOMPRESSED: usize = 16;

/// Maximum compressed input window considered for a single ZLIB stream (2 MiB).
pub const MAX_ZLIB_COMPRESSED: usize = 2 * 1024 * 1024;
/// Maximum uncompressed output size accepted for a single ZLIB stream (16 MiB).
pub const MAX_ZLIB_UNCOMPRESSED: usize = 16 * 1024 * 1024;
/// Minimum consumed byte length for a verified ZLIB stream.
pub const MIN_ZLIB_CONSUMED: usize = 16;
/// Minimum uncompressed byte length for a verified ZLIB stream.
pub const MIN_ZLIB_UNCOMPRESSED: usize = 32;

const GZIP_FHCRC: u8 = 0x02;
const GZIP_FEXTRA: u8 = 0x04;
const GZIP_FNAME: u8 = 0x08;
const GZIP_FCOMMENT: u8 = 0x10;
const GZIP_RESERVED_FLAGS: u8 = 0xE0;

/// Compute standard IEEE 802.3 CRC-32 (RFC 1952 GZIP trailer checksum).
#[must_use]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0usize;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                if (c & 1) != 0 {
                    c = 0xEDB8_8320 ^ (c >> 1);
                } else {
                    c >>= 1;
                }
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };

    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

/// Compute RFC 1950 Adler-32 checksum (ZLIB trailer checksum).
#[must_use]
pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MOD_ADLER;
        b %= MOD_ADLER;
    }
    (b << 16) | a
}

/// Parsed and CRC32/ISIZE-verified RFC 1952 GZIP stream (`compress.gzip`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GzipStream {
    /// GZIP `FLG` byte.
    pub flags: u8,
    /// GZIP `MTIME` field.
    pub mtime: u32,
    /// GZIP `XFL` byte.
    pub xfl: u8,
    /// GZIP `OS` byte.
    pub os: u8,
    /// Optional NUL-terminated original filename (`FNAME`).
    pub filename: Option<String>,
    /// Verified CRC-32 from the 8-byte trailer.
    pub crc32: u32,
    /// Verified uncompressed byte length.
    pub uncompressed_size: usize,
    /// Exact original GZIP stream bytes for byte-identical round-trip.
    pub raw_stream: Vec<u8>,
    /// Exact consumed byte length (`raw_stream.len()`).
    pub consumed_end: usize,
}

impl GzipStream {
    /// Exact consumed byte length of this GZIP stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Compress `plain` into a valid RFC 1952 GZIP stream.
    pub fn compress(plain: &[u8]) -> Result<Self> {
        let deflate = miniz_oxide::deflate::compress_to_vec(plain, 6);
        let crc = crc32_ieee(plain);
        let isize_val = plain.len() as u32;
        let mut raw = Vec::with_capacity(10 + deflate.len() + 8);
        raw.extend_from_slice(&[0x1F, 0x8B, 0x08, 0x00]);
        raw.extend_from_slice(&0u32.to_le_bytes()); // MTIME
        raw.push(0); // XFL
        raw.push(255); // OS (unknown)
        raw.extend_from_slice(&deflate);
        raw.extend_from_slice(&crc.to_le_bytes());
        raw.extend_from_slice(&isize_val.to_le_bytes());
        parse_gzip(&raw)
    }

    /// Decompress the GZIP payload and verify its CRC-32 and ISIZE trailer.
    pub fn decompress(&self) -> Result<Vec<u8>> {
        let mut state = InflateState::new_boxed(DataFormat::Raw);
        let mut out_chunk = vec![0u8; 8192];
        let (_, plain) = parse_gzip_with_state(&self.raw_stream, &mut state, &mut out_chunk)?;
        Ok(plain)
    }

    /// Return the exact original GZIP stream bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw_stream.clone())
    }
}

/// Parsed and Adler-32-verified RFC 1950 ZLIB stream (`compress.zlib`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZlibStream {
    /// ZLIB `CMF` byte (always `0x78`).
    pub cmf: u8,
    /// ZLIB `FLG` byte (`0x01`, `0x5E`, `0x9C`, or `0xDA`).
    pub flg: u8,
    /// Verified Adler-32 checksum from the 4-byte big-endian trailer.
    pub adler32: u32,
    /// Verified uncompressed byte length.
    pub uncompressed_size: usize,
    /// Exact original ZLIB stream bytes for byte-identical round-trip.
    pub raw_stream: Vec<u8>,
    /// Exact consumed byte length (`raw_stream.len()`).
    pub consumed_end: usize,
}

impl ZlibStream {
    /// Exact consumed byte length of this ZLIB stream.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Compress `plain` into a valid RFC 1950 ZLIB stream.
    pub fn compress(plain: &[u8]) -> Result<Self> {
        let raw = miniz_oxide::deflate::compress_to_vec_zlib(plain, 6);
        parse_zlib(&raw)
    }

    /// Decompress the ZLIB payload and verify its Adler-32 trailer.
    pub fn decompress(&self) -> Result<Vec<u8>> {
        let mut state = InflateState::new_boxed(DataFormat::Zlib);
        let mut out_chunk = vec![0u8; 8192];
        let (_, plain) = parse_zlib_with_state(&self.raw_stream, &mut state, &mut out_chunk)?;
        Ok(plain)
    }

    /// Return the exact original ZLIB stream bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw_stream.clone())
    }
}

fn parse_gzip_header(slice: &[u8]) -> Result<(usize, u8, u32, u8, u8, Option<String>)> {
    if slice.len() < 18 {
        return Err(Error::Truncated {
            offset: 0,
            needed: 18,
            available: slice.len(),
        });
    }
    if slice[0] != 0x1F || slice[1] != 0x8B || slice[2] != 0x08 {
        return Err(Error::BadMagic {
            offset: 0,
            expected: 0x1F8B_0800,
            found: u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]),
        });
    }
    let flags = slice[3];
    if (flags & GZIP_RESERVED_FLAGS) != 0 {
        return Err(Error::InvalidField {
            what: "gzip reserved flags",
            value: flags as u64,
        });
    }
    let mtime = u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
    let xfl = slice[8];
    let os = slice[9];
    let mut pos = 10usize;

    if (flags & GZIP_FEXTRA) != 0 {
        if pos + 2 > slice.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 2,
                available: slice.len() - pos,
            });
        }
        let xlen = u16::from_le_bytes([slice[pos], slice[pos + 1]]) as usize;
        pos += 2;
        if pos + xlen > slice.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: xlen,
                available: slice.len() - pos,
            });
        }
        pos += xlen;
    }

    let mut filename = None;
    if (flags & GZIP_FNAME) != 0 {
        let Some(nul) = slice[pos..].iter().position(|&b| b == 0) else {
            return Err(Error::InvalidField {
                what: "gzip FNAME missing NUL",
                value: pos as u64,
            });
        };
        filename = Some(String::from_utf8_lossy(&slice[pos..pos + nul]).into_owned());
        pos += nul + 1;
    }

    if (flags & GZIP_FCOMMENT) != 0 {
        let Some(nul) = slice[pos..].iter().position(|&b| b == 0) else {
            return Err(Error::InvalidField {
                what: "gzip FCOMMENT missing NUL",
                value: pos as u64,
            });
        };
        pos += nul + 1;
    }

    if (flags & GZIP_FHCRC) != 0 {
        if pos + 2 > slice.len() {
            return Err(Error::Truncated {
                offset: pos,
                needed: 2,
                available: slice.len() - pos,
            });
        }
        let expected_crc16 = u16::from_le_bytes([slice[pos], slice[pos + 1]]);
        let actual_crc16 = (crc32_ieee(&slice[..pos]) & 0xFFFF) as u16;
        if actual_crc16 != expected_crc16 {
            return Err(Error::InvalidField {
                what: "gzip FHCRC mismatch",
                value: expected_crc16 as u64,
            });
        }
        pos += 2;
    }

    if pos + 8 > slice.len() {
        return Err(Error::Truncated {
            offset: pos,
            needed: 8,
            available: slice.len().saturating_sub(pos),
        });
    }

    Ok((pos, flags, mtime, xfl, os, filename))
}

fn inflate_stream_bounded(
    input: &[u8],
    format: DataFormat,
    max_uncompressed: usize,
    state: &mut InflateState,
    out_chunk: &mut [u8],
) -> Result<(usize, Vec<u8>)> {
    state.reset(format);
    let mut in_pos = 0usize;
    let mut decompressed = Vec::new();

    loop {
        let res = inflate(state, &input[in_pos..], out_chunk, MZFlush::None);
        in_pos += res.bytes_consumed;
        if res.bytes_written > 0 {
            if decompressed.len() + res.bytes_written > max_uncompressed {
                return Err(Error::InvalidField {
                    what: "deflate uncompressed size limit",
                    value: (decompressed.len() + res.bytes_written) as u64,
                });
            }
            decompressed.extend_from_slice(&out_chunk[..res.bytes_written]);
        }

        match res.status {
            Ok(MZStatus::StreamEnd) => return Ok((in_pos, decompressed)),
            Ok(MZStatus::Ok) => {
                if res.bytes_consumed == 0 && res.bytes_written == 0 {
                    return Err(Error::InvalidField {
                        what: "deflate stalled before EOF",
                        value: in_pos as u64,
                    });
                }
            }
            Ok(MZStatus::NeedDict) | Err(_) => {
                return Err(Error::InvalidField {
                    what: "deflate inflate error",
                    value: in_pos as u64,
                });
            }
        }
    }
}

fn parse_gzip_with_state(
    slice: &[u8],
    state: &mut InflateState,
    out_chunk: &mut [u8],
) -> Result<(GzipStream, Vec<u8>)> {
    let bounded = &slice[..slice.len().min(MAX_GZIP_COMPRESSED)];
    let (deflate_start, flags, mtime, xfl, os, filename) = parse_gzip_header(bounded)?;
    let (deflate_consumed, plain) = inflate_stream_bounded(
        &bounded[deflate_start..],
        DataFormat::Raw,
        MAX_GZIP_UNCOMPRESSED,
        state,
        out_chunk,
    )?;

    let consumed = deflate_start + deflate_consumed + 8;
    if consumed > bounded.len() {
        return Err(Error::Truncated {
            offset: deflate_start + deflate_consumed,
            needed: 8,
            available: bounded.len().saturating_sub(deflate_start + deflate_consumed),
        });
    }
    if consumed < MIN_GZIP_CONSUMED || plain.len() < MIN_GZIP_UNCOMPRESSED {
        return Err(Error::InvalidField {
            what: "gzip stream too small",
            value: consumed as u64,
        });
    }

    let trailer = &bounded[consumed - 8..consumed];
    let trailer_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let trailer_isize = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);

    if crc32_ieee(&plain) != trailer_crc || (plain.len() as u32) != trailer_isize {
        return Err(Error::InvalidField {
            what: "gzip trailer CRC32/ISIZE mismatch",
            value: trailer_crc as u64,
        });
    }

    let stream = GzipStream {
        flags,
        mtime,
        xfl,
        os,
        filename,
        crc32: trailer_crc,
        uncompressed_size: plain.len(),
        raw_stream: bounded[..consumed].to_vec(),
        consumed_end: consumed,
    };
    Ok((stream, plain))
}

#[inline]
const fn is_valid_zlib_header(cmf: u8, flg: u8) -> bool {
    cmf == 0x78 && matches!(flg, 0x01 | 0x5E | 0x9C | 0xDA)
}

fn parse_zlib_with_state(
    slice: &[u8],
    state: &mut InflateState,
    out_chunk: &mut [u8],
) -> Result<(ZlibStream, Vec<u8>)> {
    if slice.len() < MIN_ZLIB_CONSUMED {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_ZLIB_CONSUMED,
            available: slice.len(),
        });
    }
    let cmf = slice[0];
    let flg = slice[1];
    if !is_valid_zlib_header(cmf, flg) {
        return Err(Error::BadMagic {
            offset: 0,
            expected: 0x0000_789C,
            found: u32::from(u16::from_be_bytes([cmf, flg])),
        });
    }

    let bounded = &slice[..slice.len().min(MAX_ZLIB_COMPRESSED)];
    let (consumed, plain) = inflate_stream_bounded(
        bounded,
        DataFormat::Zlib,
        MAX_ZLIB_UNCOMPRESSED,
        state,
        out_chunk,
    )?;

    if consumed < MIN_ZLIB_CONSUMED || consumed > bounded.len() || plain.len() < MIN_ZLIB_UNCOMPRESSED
    {
        return Err(Error::InvalidField {
            what: "zlib stream too small",
            value: consumed as u64,
        });
    }

    let trailer = &bounded[consumed - 4..consumed];
    let trailer_adler = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    if adler32(&plain) != trailer_adler {
        return Err(Error::InvalidField {
            what: "zlib trailer Adler-32 mismatch",
            value: trailer_adler as u64,
        });
    }

    let stream = ZlibStream {
        cmf,
        flg,
        adler32: trailer_adler,
        uncompressed_size: plain.len(),
        raw_stream: bounded[..consumed].to_vec(),
        consumed_end: consumed,
    };
    Ok((stream, plain))
}

/// Parse and verify a single RFC 1952 GZIP stream starting at `slice[0]`.
pub fn parse_gzip(slice: &[u8]) -> Result<GzipStream> {
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut out_chunk = vec![0u8; 8192];
    let (stream, _) = parse_gzip_with_state(slice, &mut state, &mut out_chunk)?;
    Ok(stream)
}

/// Parse and verify a single RFC 1950 ZLIB stream starting at `slice[0]`.
pub fn parse_zlib(slice: &[u8]) -> Result<ZlibStream> {
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let mut out_chunk = vec![0u8; 8192];
    let (stream, _) = parse_zlib_with_state(slice, &mut state, &mut out_chunk)?;
    Ok(stream)
}

/// Scan a GBA ROM image for self-verifying RFC 1952 GZIP streams (`compress.gzip`).
pub fn scan_gzip_streams(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_GZIP_CONSUMED {
        return found;
    }

    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut out_chunk = vec![0u8; 8192];
    let mut pos = 0usize;

    while pos + MIN_GZIP_CONSUMED <= n {
        if rom[pos] == 0x1F
            && rom[pos + 1] == 0x8B
            && rom[pos + 2] == 0x08
            && (rom[pos + 3] & GZIP_RESERVED_FLAGS) == 0
        {
            if let Ok((stream, _)) = parse_gzip_with_state(&rom[pos..], &mut state, &mut out_chunk) {
                let sz = stream.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_GZIP,
                    subkind: "gzip",
                    offset: pos,
                    size: sz,
                });
                pos += sz;
                continue;
            }
        }
        pos += 1;
    }
    found
}

/// Scan a GBA ROM image for self-verifying RFC 1950 ZLIB streams (`compress.zlib`).
pub fn scan_zlib_streams(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_ZLIB_CONSUMED {
        return found;
    }

    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let mut out_chunk = vec![0u8; 8192];
    let mut pos = 0usize;

    while pos + MIN_ZLIB_CONSUMED <= n {
        if is_valid_zlib_header(rom[pos], rom[pos + 1]) {
            if let Ok((stream, _)) = parse_zlib_with_state(&rom[pos..], &mut state, &mut out_chunk) {
                let sz = stream.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_ZLIB,
                    subkind: "zlib",
                    offset: pos,
                    size: sz,
                });
                pos += sz;
                continue;
            }
        }
        pos += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_vectors_match_rfc() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn gzip_compress_parse_decompress_and_scan_roundtrip() {
        let plain = b"Hello GBA GZIP world! Repeating pattern for DEFLATE compression 0123456789.";
        let gz = GzipStream::compress(plain).unwrap();
        let raw = gz.to_bytes().unwrap();
        assert_eq!(gz.uncompressed_size, plain.len());
        assert_eq!(gz.crc32, crc32_ieee(plain));
        assert_eq!(gz.decompress().unwrap(), plain);

        let mut rom = vec![0xEEu8; 0x1000];
        rom[0x203..0x203 + raw.len()].copy_from_slice(&raw);
        // Corrupt GZIP trailer at 0x600 -> must be rejected
        let mut bad = raw.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        rom[0x600..0x600 + bad.len()].copy_from_slice(&bad);

        let found = scan_gzip_streams(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_GZIP);
        assert_eq!(found[0].offset, 0x203);
        assert_eq!(found[0].size, raw.len());
    }

    #[test]
    fn zlib_compress_parse_decompress_and_scan_roundtrip() {
        let plain = b"Hello GBA ZLIB world! Repeating pattern for DEFLATE compression 0123456789.";
        let zl = ZlibStream::compress(plain).unwrap();
        let raw = zl.to_bytes().unwrap();
        assert_eq!(zl.uncompressed_size, plain.len());
        assert_eq!(zl.adler32, adler32(plain));
        assert_eq!(zl.decompress().unwrap(), plain);

        let mut rom = vec![0xAAu8; 0x1000];
        rom[0x310..0x310 + raw.len()].copy_from_slice(&raw);
        // Corrupt Adler-32 trailer at 0x700 -> must be rejected
        let mut bad = raw.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0x01;
        rom[0x700..0x700 + bad.len()].copy_from_slice(&bad);

        let found = scan_zlib_streams(&rom);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].format_id, FORMAT_ID_ZLIB);
        assert_eq!(found[0].offset, 0x310);
        assert_eq!(found[0].size, raw.len());
    }
}
