//! ZLIB-headered raw DEFLATE compression without Adler-32 trailer (`compress.zlib-notrailer`).
//!
//! Used by Lucky Chicken Games / Conspiracy (*An American Tail - Fievel's Gold Rush* `AFGE`),
//! which prefixes RFC 1951 raw DEFLATE payloads with the 2-byte RFC 1950 ZLIB header
//! (`0x78` + `0x01`/`0x5E`/`0x9C`/`0xDA`) while omitting the trailing 4-byte Adler-32 checksum.

#![forbid(unsafe_code)]

use formatkit_codec::deflate::deflate_compress;
use formatkit_codec::inflate::inflate_one_with_limit;
use formatkit_codec::DecodeOutcome;
use formatkit_core::{Error, Result};

/// Fixed 2-byte RFC 1950 ZLIB header length (`CMF`, `FLG`).
pub const ZLIB_NOTRAILER_HEADER_LEN: usize = 2;

/// Maximum compressed slice window scanned for a single stream (2 MiB).
pub const ZLIB_NOTRAILER_MAX_COMPRESSED: usize = 2 * 1024 * 1024;

/// Maximum uncompressed output size accepted (16 MiB).
pub const ZLIB_NOTRAILER_MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// Decode-time metadata for a ZLIB-headered raw DEFLATE stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZlibNoTrailerStats {
    /// ZLIB `CMF` byte (`0x78`).
    pub cmf: u8,
    /// ZLIB `FLG` byte (`0x01 | 0x5E | 0x9C | 0xDA`).
    pub flg: u8,
    /// Exact compressed bytes consumed (including the 2-byte header).
    pub consumed: usize,
    /// Exact decompressed output length in bytes.
    pub output_len: usize,
}

/// Returns `true` if `(cmf, flg)` is a standard 32 KiB-window RFC 1950 ZLIB header without FDICT.
#[must_use]
pub const fn is_valid_zlib_notrailer_header(cmf: u8, flg: u8) -> bool {
    cmf == 0x78 && matches!(flg, 0x01 | 0x5E | 0x9C | 0xDA)
}

/// Decompress one ZLIB-headered raw DEFLATE stream (no Adler-32 trailer) starting at `input[0]`.
pub fn decode_zlib_notrailer_with_stats(
    input: &[u8],
    max_output: usize,
) -> Result<(DecodeOutcome, ZlibNoTrailerStats)> {
    if input.len() < ZLIB_NOTRAILER_HEADER_LEN + 2 {
        return Err(Error::Truncated {
            offset: 0,
            needed: ZLIB_NOTRAILER_HEADER_LEN + 2,
            available: input.len(),
        });
    }
    let cmf = input[0];
    let flg = input[1];
    if !is_valid_zlib_notrailer_header(cmf, flg) {
        return Err(Error::InvalidField {
            what: "zlib_notrailer_header",
            value: u16::from_be_bytes([cmf, flg]) as u64,
        });
    }

    let bound = input.len().min(ZLIB_NOTRAILER_MAX_COMPRESSED);
    let cap = max_output.min(ZLIB_NOTRAILER_MAX_OUTPUT);
    let outcome = inflate_one_with_limit(&input[ZLIB_NOTRAILER_HEADER_LEN..bound], cap)?;
    let consumed = ZLIB_NOTRAILER_HEADER_LEN + outcome.consumed;
    let output_len = outcome.bytes.len();
    let stats = ZlibNoTrailerStats {
        cmf,
        flg,
        consumed,
        output_len,
    };
    Ok((
        DecodeOutcome {
            bytes: outcome.bytes,
            consumed,
        },
        stats,
    ))
}

/// Decompress one ZLIB-headered raw DEFLATE stream starting at `input[0]`.
pub fn decode_zlib_notrailer(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    let (outcome, _) = decode_zlib_notrailer_with_stats(input, max_output)?;
    Ok(outcome)
}

/// Compress raw bytes into a 2-byte ZLIB header (`0x78 0x9C`) + raw DEFLATE payload (no trailer).
pub fn encode_zlib_notrailer(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() > ZLIB_NOTRAILER_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "zlib_notrailer_encode_len",
            value: data.len() as u64,
        });
    }
    let body = deflate_compress(data);
    let mut out = Vec::with_capacity(ZLIB_NOTRAILER_HEADER_LEN + body.len());
    out.push(0x78);
    out.push(0x9C);
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_trailing_garbage_ignored() {
        let plain = b"An American Tail - Fievel's Gold Rush (AFGE) stripped-Adler32 ZLIB stream! ".repeat(8);
        let mut encoded = encode_zlib_notrailer(&plain).expect("encode");
        let exact_len = encoded.len();
        // Append arbitrary non-Adler32 trailing bytes.
        encoded.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x12, 0x34]);

        let (decoded, stats) =
            decode_zlib_notrailer_with_stats(&encoded, ZLIB_NOTRAILER_MAX_OUTPUT).expect("decode");
        assert_eq!(decoded.bytes, plain);
        assert_eq!(decoded.consumed, exact_len);
        assert_eq!(stats.consumed, exact_len);
        assert_eq!(stats.output_len, plain.len());
    }

    #[test]
    fn rejects_invalid_header() {
        assert!(decode_zlib_notrailer(&[0x00, 0x00, 0x03, 0x00], 1024).is_err());
        assert!(decode_zlib_notrailer(&[0x78, 0x00, 0x03, 0x00], 1024).is_err());
    }
}
