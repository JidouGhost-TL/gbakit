//! Self-verifying RFC 1952 GZIP (`compress.gzip`) and RFC 1950 ZLIB (`compress.zlib`)
//! stream parsers, decompressors, symmetric writers, and 0%-FP ROM scanners.
//!
//! Delegates DEFLATE/GZIP/ZLIB inflation, compression, and CRC-32/Adler-32
//! verification to `formatkit-codec` and `formatkit-core` so `wasm32-unknown-unknown`
//! targets compile cleanly with zero C dependencies.

use formatkit_codec::deflate::zlib_compress_level;
use formatkit_codec::gzip::{gzip_compress, gzip_decompress_one_with_limit};
use formatkit_codec::inflate::{inflate_one_with_limit, zlib_inflate_one_with_limit};
use formatkit_core::checksum::{adler32 as core_adler32, crc32_iso_hdlc};
use formatkit_core::text::nul_terminated;
use formatkit_core::{u16_at, u32_at, u32_at_endian, Endian, Error, Result};

use super::{DetectedFormatExtent, FORMAT_ID_GZIP, FORMAT_ID_ZLIB, FORMAT_ID_ZLIB_NOTRAILER};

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

const GZIP_FEXTRA: u8 = 0x04;
const GZIP_FNAME: u8 = 0x08;
const GZIP_RESERVED_FLAGS: u8 = 0xE0;

/// Compute standard IEEE 802.3 CRC-32 (RFC 1952 GZIP trailer checksum).
#[must_use]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    crc32_iso_hdlc(data)
}

/// Compute RFC 1950 Adler-32 checksum (ZLIB trailer checksum).
#[must_use]
pub fn adler32(data: &[u8]) -> u32 {
    core_adler32(data)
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
        let raw = gzip_compress(plain);
        parse_gzip(&raw)
    }

    /// Decompress the GZIP payload and verify its CRC-32 and ISIZE trailer.
    pub fn decompress(&self) -> Result<Vec<u8>> {
        let outcome = gzip_decompress_one_with_limit(&self.raw_stream, MAX_GZIP_UNCOMPRESSED)?;
        Ok(outcome.bytes)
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
        let raw = zlib_compress_level(plain, 6);
        parse_zlib(&raw)
    }

    /// Decompress the ZLIB payload and verify its Adler-32 trailer (or inflate raw DEFLATE
    /// when `adler32 == 0` for zeroed-trailer GBA ZLIB streams).
    pub fn decompress(&self) -> Result<Vec<u8>> {
        if self.adler32 == 0 && self.raw_stream.len() >= 6 {
            let outcome = inflate_one_with_limit(
                &self.raw_stream[2..self.raw_stream.len() - 4],
                MAX_ZLIB_UNCOMPRESSED,
            )?;
            return Ok(outcome.bytes);
        }
        let outcome = zlib_inflate_one_with_limit(&self.raw_stream, MAX_ZLIB_UNCOMPRESSED)?;
        Ok(outcome.bytes)
    }

    /// Return the exact original ZLIB stream bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw_stream.clone())
    }
}

#[inline]
const fn is_valid_zlib_header(cmf: u8, flg: u8) -> bool {
    cmf == 0x78 && matches!(flg, 0x01 | 0x5E | 0x9C | 0xDA)
}

fn extract_gzip_filename(stream: &[u8], flags: u8) -> Result<Option<String>> {
    if (flags & GZIP_FNAME) == 0 {
        return Ok(None);
    }
    let mut pos = 10usize;
    if (flags & GZIP_FEXTRA) != 0 {
        let xlen = usize::from(u16_at(stream, pos)?);
        pos = pos
            .checked_add(2)
            .and_then(|v| v.checked_add(xlen))
            .ok_or(Error::InvalidField {
                what: "gzip FEXTRA length overflow",
                value: xlen as u64,
            })?;
    }
    let tail = stream.get(pos..).ok_or(Error::Truncated {
        offset: pos,
        needed: 1,
        available: 0,
    })?;
    let name_bytes = nul_terminated(tail, tail.len())?;
    Ok(Some(String::from_utf8_lossy(name_bytes).into_owned()))
}

/// Parse and verify a single RFC 1952 GZIP stream starting at `slice[0]`.
pub fn parse_gzip(slice: &[u8]) -> Result<GzipStream> {
    let bounded = &slice[..slice.len().min(MAX_GZIP_COMPRESSED)];
    let outcome = gzip_decompress_one_with_limit(bounded, MAX_GZIP_UNCOMPRESSED)?;
    let consumed = outcome.consumed;
    if consumed < MIN_GZIP_CONSUMED || outcome.bytes.len() < MIN_GZIP_UNCOMPRESSED {
        return Err(Error::InvalidField {
            what: "gzip stream too small",
            value: consumed as u64,
        });
    }

    let raw = &bounded[..consumed];
    let flags = raw[3];
    let mtime = u32_at(raw, 4)?;
    let xfl = raw[8];
    let os = raw[9];
    let filename = extract_gzip_filename(raw, flags)?;
    let trailer_crc = u32_at(raw, consumed - 8)?;

    Ok(GzipStream {
        flags,
        mtime,
        xfl,
        os,
        filename,
        crc32: trailer_crc,
        uncompressed_size: outcome.bytes.len(),
        raw_stream: raw.to_vec(),
        consumed_end: consumed,
    })
}

/// Parse and verify a single RFC 1950 ZLIB stream starting at `slice[0]`.
pub fn parse_zlib(slice: &[u8]) -> Result<ZlibStream> {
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
    let outcome = zlib_inflate_one_with_limit(bounded, MAX_ZLIB_UNCOMPRESSED)?;
    let consumed = outcome.consumed;

    if consumed < MIN_ZLIB_CONSUMED
        || consumed > bounded.len()
        || outcome.bytes.len() < MIN_ZLIB_UNCOMPRESSED
    {
        return Err(Error::InvalidField {
            what: "zlib stream too small",
            value: consumed as u64,
        });
    }

    let trailer_adler = u32_at_endian(bounded, consumed - 4, Endian::Big)?;

    Ok(ZlibStream {
        cmf,
        flg,
        adler32: trailer_adler,
        uncompressed_size: outcome.bytes.len(),
        raw_stream: bounded[..consumed].to_vec(),
        consumed_end: consumed,
    })
}

/// Scan a GBA ROM image for self-verifying RFC 1952 GZIP streams (`compress.gzip`).
pub fn scan_gzip_streams(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_GZIP_CONSUMED {
        return found;
    }

    let mut pos = 0usize;
    while pos + MIN_GZIP_CONSUMED <= n {
        if rom[pos] == 0x1F
            && rom[pos + 1] == 0x8B
            && rom[pos + 2] == 0x08
            && (rom[pos + 3] & GZIP_RESERVED_FLAGS) == 0
        {
            if let Ok(stream) = parse_gzip(&rom[pos..]) {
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

    let mut pos = 0usize;
    while pos + MIN_ZLIB_CONSUMED <= n {
        if is_valid_zlib_header(rom[pos], rom[pos + 1]) {
            if let Ok(stream) = parse_zlib(&rom[pos..]) {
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

/// Minimum number of zeroed-trailer ZLIB streams required in a ROM to accept
/// `compress.zlib-notrailer` (eliminates isolated coincidental DEFLATE hits corpus-wide).
pub const MIN_ZLIB_NOTRAILER_ROM_STREAMS: usize = 4;

/// Parse and verify a ZLIB stream with a zeroed 4-byte Adler-32 trailer (`00 00 00 00`),
/// as used in GBA builds compiled without Adler-32 verification (`compress.zlib-notrailer`).
pub fn parse_zlib_notrailer(slice: &[u8]) -> Result<ZlibStream> {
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
            expected: 0x0000_78DA,
            found: u32::from(u16::from_be_bytes([cmf, flg])),
        });
    }

    let bounded = &slice[..slice.len().min(MAX_ZLIB_COMPRESSED)];
    let outcome = inflate_one_with_limit(&bounded[2..], MAX_ZLIB_UNCOMPRESSED)?;
    let deflate_end = 2usize.checked_add(outcome.consumed).ok_or(Error::InvalidField {
        what: "zlib-notrailer length overflow",
        value: outcome.consumed as u64,
    })?;
    let consumed = deflate_end.checked_add(4).ok_or(Error::InvalidField {
        what: "zlib-notrailer trailer overflow",
        value: deflate_end as u64,
    })?;

    if consumed < MIN_ZLIB_CONSUMED
        || consumed > bounded.len()
        || outcome.bytes.len() < MIN_ZLIB_UNCOMPRESSED
    {
        return Err(Error::InvalidField {
            what: "zlib-notrailer stream too small",
            value: consumed as u64,
        });
    }

    let trailer = &bounded[deflate_end..consumed];
    if trailer != [0, 0, 0, 0] {
        return Err(Error::InvalidField {
            what: "zlib-notrailer expected zeroed 4-byte trailer",
            value: u64::from(u32::from_be_bytes([
                trailer[0], trailer[1], trailer[2], trailer[3],
            ])),
        });
    }

    Ok(ZlibStream {
        cmf,
        flg,
        adler32: 0,
        uncompressed_size: outcome.bytes.len(),
        raw_stream: bounded[..consumed].to_vec(),
        consumed_end: consumed,
    })
}

/// Scan a GBA ROM image for ZLIB streams with zeroed 4-byte Adler-32 trailers
/// (`compress.zlib-notrailer`), gated by a ROM-level quorum of at least
/// [`MIN_ZLIB_NOTRAILER_ROM_STREAMS`] valid streams.
pub fn scan_zlib_notrailer_streams(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    let n = rom.len();
    if n < MIN_ZLIB_CONSUMED {
        return found;
    }

    let mut pos = 0usize;
    while pos + MIN_ZLIB_CONSUMED <= n {
        if is_valid_zlib_header(rom[pos], rom[pos + 1]) {
            if let Ok(stream) = parse_zlib_notrailer(&rom[pos..]) {
                let sz = stream.consumed_end();
                found.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_ZLIB_NOTRAILER,
                    subkind: "zlib_notrailer",
                    offset: pos,
                    size: sz,
                });
                pos += sz;
                continue;
            }
        }
        pos += 1;
    }

    if found.len() < MIN_ZLIB_NOTRAILER_ROM_STREAMS {
        found.clear();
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

    #[test]
    fn zlib_notrailer_parse_decompress_and_quorum_scan() {
        let plain = b"Hello GBA zero-trailer ZLIB world! Repeating pattern 0123456789abcdef.";
        let mut raw = zlib_compress_level(plain, 9);
        let len = raw.len();
        raw[len - 4..len].fill(0);

        let parsed = parse_zlib_notrailer(&raw).expect("zero-trailer zlib should parse");
        assert_eq!(parsed.adler32, 0);
        assert_eq!(parsed.uncompressed_size, plain.len());
        assert_eq!(parsed.decompress().unwrap(), plain);
        assert_eq!(parsed.to_bytes().unwrap(), raw);

        // Single stream in ROM must be rejected by ROM-level quorum (< 4)
        let mut rom_single = vec![0xEEu8; 0x1000];
        rom_single[0x200..0x200 + raw.len()].copy_from_slice(&raw);
        assert!(scan_zlib_notrailer_streams(&rom_single).is_empty());

        // 4 streams in ROM must all be recovered
        let mut rom_multi = vec![0xEEu8; 0x2000];
        for i in 0..4usize {
            let off = 0x200 + i * 0x200;
            rom_multi[off..off + raw.len()].copy_from_slice(&raw);
        }
        let found = scan_zlib_notrailer_streams(&rom_multi);
        assert_eq!(found.len(), 4);
        assert!(found.iter().all(|e| e.format_id == FORMAT_ID_ZLIB_NOTRAILER));
    }
}
