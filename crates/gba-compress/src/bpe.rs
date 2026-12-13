//! Philip Gage Byte-Pair Encoding (`compress.bpe`) decompressor and encoder.
//!
//! Used by Marvelous (`DATA` archives: `comp_size` excludes the 8-byte header) and
//! Namco (`KW\0\0` and `Pf` archives: `comp_size` includes the 8-byte header).

use formatkit_codec::bpe::{decode_bpe as codec_decode_bpe, encode_bpe_stored};
use formatkit_codec::DecodeOutcome;
use formatkit_core::{u32_at, Error, Result};

/// Fixed 8-byte BPE stream header (`<u32 size, u32 uncomp_size>`).
pub const BPE_HEADER_LEN: usize = 8;

/// Maximum compressed payload size accepted for a single BPE stream (2 MiB).
pub const BPE_MAX_COMP: usize = 0x20_0000;

/// Maximum decompressed output size accepted for a single BPE stream (4 MiB).
pub const BPE_MAX_OUTPUT: usize = 0x40_0000;

/// Interpretation of the leading `u32 LE` size field in an 8-byte BPE header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BpeSizeMode {
    /// Marvelous convention (`BRNJ`, `AAJJ`): `size` is payload bytes *excluding* the 8-byte header.
    PayloadOnly,
    /// Namco convention (`AK7J`): `size` is total stream bytes *including* the 8-byte header.
    IncludesHeader,
}

/// Parsed 8-byte Philip Gage BPE stream header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BpeHeader {
    /// Raw `u32 LE` size field from offset `+0x00`.
    pub raw_size: u32,
    /// Compressed payload length in bytes (excluding the 8-byte header).
    pub payload_size: usize,
    /// Expected exact decompressed output length in bytes (`+0x04`).
    pub uncomp_size: usize,
    /// Header size interpretation mode.
    pub mode: BpeSizeMode,
}

fn trunc(offset: usize, needed: usize, total: usize) -> Error {
    Error::Truncated {
        offset,
        needed,
        available: total.saturating_sub(offset),
    }
}

/// Parse an 8-byte Philip Gage BPE header using the specified `mode`.
pub fn parse_bpe_header(input: &[u8], mode: BpeSizeMode) -> Result<BpeHeader> {
    if input.len() < BPE_HEADER_LEN {
        return Err(trunc(0, BPE_HEADER_LEN, input.len()));
    }
    let raw_size = u32_at(input, 0)?;
    let uncomp_size = u32_at(input, 4)? as usize;

    let payload_size = match mode {
        BpeSizeMode::PayloadOnly => raw_size as usize,
        BpeSizeMode::IncludesHeader => (raw_size as usize).checked_sub(BPE_HEADER_LEN).ok_or(
            Error::InvalidField {
                what: "bpe_total_size",
                value: raw_size as u64,
            },
        )?,
    };

    if payload_size == 0 || payload_size > BPE_MAX_COMP {
        return Err(Error::InvalidField {
            what: "bpe_payload_size",
            value: payload_size as u64,
        });
    }
    if uncomp_size == 0 || uncomp_size > BPE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "bpe_uncomp_size",
            value: uncomp_size as u64,
        });
    }

    Ok(BpeHeader {
        raw_size,
        payload_size,
        uncomp_size,
        mode,
    })
}

/// Decode a Philip Gage BPE stream starting at `input[0]` with the given [`BpeSizeMode`].
///
/// Strictly requires exact consumption of the declared compressed payload AND exact match
/// with `uncomp_size`. Guards against cyclic dictionaries with a bounded expansion stack.
pub fn decode_bpe(input: &[u8], mode: BpeSizeMode, max_output: usize) -> Result<DecodeOutcome> {
    let hdr = parse_bpe_header(input, mode)?;
    let cap = max_output.min(BPE_MAX_OUTPUT);
    if hdr.uncomp_size > cap {
        return Err(Error::ResourceLimit {
            resource: "bpe_decoded_bytes",
            requested: hdr.uncomp_size as u64,
            limit: cap as u64,
        });
    }

    let end = BPE_HEADER_LEN
        .checked_add(hdr.payload_size)
        .ok_or(Error::InvalidField {
            what: "bpe_stream_end",
            value: hdr.payload_size as u64,
        })?;
    if end > input.len() {
        return Err(trunc(BPE_HEADER_LEN, hdr.payload_size, input.len()));
    }

    let outcome = codec_decode_bpe(&input[BPE_HEADER_LEN..end], hdr.uncomp_size)?;
    if outcome.consumed != hdr.payload_size || outcome.bytes.len() != hdr.uncomp_size {
        return Err(Error::Malformed(format!(
            "BPE stream mismatch: consumed={} (expected={}), out={} (expected={})",
            outcome.consumed,
            hdr.payload_size,
            outcome.bytes.len(),
            hdr.uncomp_size
        )));
    }

    Ok(DecodeOutcome {
        bytes: outcome.bytes,
        consumed: end,
    })
}

/// Decode a Marvelous-style Philip Gage BPE stream (`size` excludes 8-byte header).
pub fn decode_bpe_marvelous(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_bpe(input, BpeSizeMode::PayloadOnly, max_output)
}

/// Decode a Namco-style Philip Gage BPE stream (`size` includes 8-byte header).
pub fn decode_bpe_namco(input: &[u8], max_output: usize) -> Result<DecodeOutcome> {
    decode_bpe(input, BpeSizeMode::IncludesHeader, max_output)
}

/// Encode bytes into a valid Philip Gage BPE stream (stored-block encoding) with the given
/// header size convention.
pub fn encode_bpe(data: &[u8], mode: BpeSizeMode) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > BPE_MAX_OUTPUT {
        return Err(Error::InvalidField {
            what: "bpe_encode_size",
            value: data.len() as u64,
        });
    }

    let payload = encode_bpe_stored(data, usize::from(u16::MAX))?;

    let raw_size = match mode {
        BpeSizeMode::PayloadOnly => payload.len() as u32,
        BpeSizeMode::IncludesHeader => (BPE_HEADER_LEN + payload.len()) as u32,
    };

    let mut out = Vec::with_capacity(BPE_HEADER_LEN + payload.len());
    out.extend_from_slice(&raw_size.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_both_bpe_size_modes() {
        let src: Vec<u8> = (0..512).map(|i| ((i * 37) ^ (i >> 2)) as u8).collect();

        let mut marv = encode_bpe(&src, BpeSizeMode::PayloadOnly).unwrap();
        let marv_len = marv.len();
        marv.extend_from_slice(&[0xAA, 0xBB]);
        let dec_m = decode_bpe_marvelous(&marv, BPE_MAX_OUTPUT).unwrap();
        assert_eq!(dec_m.bytes, src);
        assert_eq!(dec_m.consumed, marv_len);

        let mut namco = encode_bpe(&src, BpeSizeMode::IncludesHeader).unwrap();
        let namco_len = namco.len();
        namco.extend_from_slice(&[0xCC, 0xDD]);
        let dec_n = decode_bpe_namco(&namco, BPE_MAX_OUTPUT).unwrap();
        assert_eq!(dec_n.bytes, src);
        assert_eq!(dec_n.consumed, namco_len);
    }

    #[test]
    fn decodes_nested_pair_expansion() {
        // Define pair 0x00 -> ('A', 'B') and pair 0x01 -> (0x00, 'C') => "ABC".
        // Dictionary:
        //   ctrl = 1 (2 entries: c=0, c=1)
        //     c=0: left=b'A', right=b'B'
        //     c=1: left=0x00, right=b'C'
        //   skip remaining 254 entries:
        //     ctrl = 0x7F + 128 = 0xFF (c=130), wait: after ctrl>0x7F, ctrl becomes 0 so it ALSO reads 1 entry!
        //     Actually: ctrl=0xFE -> c += 127 -> c=129, then reads c=129 as literal 129 (c=130).
        //     Then ctrl=0xFD -> c += 126 -> c=256 -> break!
        let mut payload = vec![
            1, // ctrl=1 -> 2 entries (c=0, c=1)
            b'A', b'B', 0x00, b'C', 0xFE, // c = 2 + 127 = 129, then 1 literal entry c=129
            129, 0xFD, // c = 130 + 126 = 256 -> break
        ];
        // Block data: 2 symbols [0x01, 0x01] -> "ABCABC" (6 bytes)
        payload.extend_from_slice(&2u16.to_be_bytes());
        payload.extend_from_slice(&[0x01, 0x01]);

        let mut stream = Vec::new();
        stream.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        stream.extend_from_slice(&6u32.to_le_bytes());
        stream.extend_from_slice(&payload);

        let dec = decode_bpe_marvelous(&stream, BPE_MAX_OUTPUT).unwrap();
        assert_eq!(dec.bytes, b"ABCABC");
        assert_eq!(dec.consumed, stream.len());
    }

    #[test]
    fn rejects_cyclic_dictionary_and_malformed_bpe() {
        // Cyclic dictionary: 0x00 -> (0x01, b'X'), 0x01 -> (0x00, b'Y')
        let mut payload = vec![1, 0x01, b'X', 0x00, b'Y', 0xFE, 129, 0xFD];
        payload.extend_from_slice(&1u16.to_be_bytes());
        payload.push(0x00);

        let mut stream = Vec::new();
        stream.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        stream.extend_from_slice(&16u32.to_le_bytes());
        stream.extend_from_slice(&payload);

        assert!(decode_bpe_marvelous(&stream, BPE_MAX_OUTPUT).is_err());

        // Truncated stream
        let good = encode_bpe(b"TEST BPE STREAM", BpeSizeMode::IncludesHeader).unwrap();
        assert!(decode_bpe_namco(&good[..good.len() - 1], BPE_MAX_OUTPUT).is_err());

        // Declared uncomp_size mismatch
        let mut bad_sz = good.clone();
        bad_sz[4] ^= 0x01;
        assert!(decode_bpe_namco(&bad_sz, BPE_MAX_OUTPUT).is_err());
    }
}
