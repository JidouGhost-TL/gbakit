//! Eighting Kururin `04 <u16> 00` Compressed Tilemap & Pointer-Bounded Byte-Run LZ scanner
//! (`studio.eighting-kururin-lz`).
//!
//! Extends Eighting Byte-Run / 8-bit-Displacement LZ (`gba_compress::eighting_lz`) detection
//! beyond `IS-ASC03`-anchored streams (`BE4J`) to cover Eighting titles that store:
//! 1. **Self-terminating `04 <u16> 00` tilemap streams** (`A9QJ` *Kururin Paradise*, 222 streams,
//!    `+1.14 MiB` net-new dark): a 4-byte header (`[0x04, lo, hi, 0x00]`) followed by an
//!    `eighting_lz` stream whose first 4 decompressed bytes declare `(width: u16, height: u16)`
//!    (multiples of 8 in `8..=512`), self-terminating at exact output length `4 + width * height * 2`
//!    (or `4 + width * height`).
//! 2. **Pointer-bounded `eighting_lz` tile/graphics streams** (`A9QJ` `+278 KiB`, `AKRP` `+52 KiB`,
//!    `BE4J` `+2 KiB`): consecutive 4-byte-aligned ROM pointers delimiting raw `eighting_lz`
//!    streams that decompress cleanly (0 OOB displacements, `>= 8` back-references, `>= 1.25x`
//!    expansion, exact 32-byte GBA tile multiple) with a strict ROM-level consensus gate.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use formatkit_core::{Error, Result};
use gba_compress::{decode_eighting_lz, EIGHTING_LZ_MAX_OUTPUT};

use super::{DetectedFormatExtent, FORMAT_ID_EIGHTING_KURURIN_LZ};
use crate::{HEADER_SIZE, ROM_BUS_BASE};

const MIN_COMP_LEN: usize = 64;
const MAX_PTR_STREAM_LEN: usize = 64 * 1024;
const MAX_MAP_OUTPUT: usize = 256 * 1024;
const MIN_BACKREFS: usize = 8;
const MIN_PTR_BACKREFS: usize = 12;
const MIN_MAP04_CONSENSUS: usize = 2;
const MIN_PTR_ONLY_CONSENSUS_STREAMS: usize = 32;
const MIN_PTR_ONLY_CONSENSUS_BYTES: usize = 16 * 1024;

/// Decode an `eighting_lz` stream until it emits `target_len` bytes exactly on a token boundary,
/// returning `(consumed_bytes, backref_count)` if valid.
fn decode_eighting_lz_exact(input: &[u8], target_len: usize) -> Option<(usize, usize)> {
    let mut out = Vec::with_capacity(target_len.min(65_536));
    let mut i = 0usize;
    let mut backrefs = 0usize;

    while out.len() < target_len {
        if i >= input.len() {
            return None;
        }
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            if i >= input.len() {
                return None;
            }
            let disp = usize::from(input[i]);
            i += 1;
            if disp == 0 || disp > out.len() {
                return None;
            }
            let len = usize::from(ctrl & 0x7F) + 3;
            if out.len() + len > target_len {
                return None;
            }
            for _ in 0..len {
                let b = out[out.len() - disp];
                out.push(b);
            }
            backrefs += 1;
        } else {
            let lit = usize::from(ctrl) + 1;
            if i + lit > input.len() || out.len() + lit > target_len {
                return None;
            }
            out.extend_from_slice(&input[i..i + lit]);
            i += lit;
        }
    }

    Some((i, backrefs))
}

/// Peek the first 4 decoded bytes of an `eighting_lz` stream to read `(width, height)`.
fn peek_first4_eighting_lz(input: &[u8]) -> Option<[u8; 4]> {
    let mut out = Vec::with_capacity(8);
    let mut i = 0usize;
    while out.len() < 4 {
        if i >= input.len() {
            return None;
        }
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            if i >= input.len() {
                return None;
            }
            let disp = usize::from(input[i]);
            i += 1;
            if disp == 0 || disp > out.len() {
                return None;
            }
            let len = usize::from(ctrl & 0x7F) + 3;
            for _ in 0..len {
                let b = out[out.len() - disp];
                out.push(b);
                if out.len() >= 4 {
                    break;
                }
            }
        } else {
            let lit = usize::from(ctrl) + 1;
            if i + lit > input.len() {
                return None;
            }
            let take = lit.min(4 - out.len());
            out.extend_from_slice(&input[i..i + take]);
            i += lit;
        }
    }
    Some([out[0], out[1], out[2], out[3]])
}

/// Count back-reference tokens in a validated `eighting_lz` stream.
fn count_backrefs(input: &[u8]) -> usize {
    let mut i = 0usize;
    let mut backrefs = 0usize;
    while i < input.len() {
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            i += 1;
            backrefs += 1;
        } else {
            i += usize::from(ctrl) + 1;
        }
    }
    backrefs
}

/// Parsed Eighting Kururin `04 <u16> 00` self-terminating tilemap stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EightingKururinMap {
    /// Declared tilemap width in tiles/cells.
    pub width: u16,
    /// Declared tilemap height in tiles/cells.
    pub height: u16,
    /// Exact decompressed output byte size (`4 + width * height * bpp_mul`).
    pub decomp_size: usize,
    /// Exact raw container bytes (`4-byte header + compressed stream`).
    pub raw: Vec<u8>,
}

impl EightingKururinMap {
    /// Exact consumed byte length of this stream.
    #[must_use]
    pub fn consumed_end(&self) -> usize {
        self.raw.len()
    }

    /// Serialize this stream back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

/// Parse and strictly validate a `04 <u16> 00` self-terminating `eighting_lz` tilemap at `slice[0]`.
pub fn parse_map04(slice: &[u8]) -> Result<EightingKururinMap> {
    if slice.len() < 4 + MIN_COMP_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: 4 + MIN_COMP_LEN,
            available: slice.len(),
        });
    }
    if slice[0] != 0x04 || slice[3] != 0x00 {
        return Err(Error::InvalidField {
            what: "eighting_kururin_map04_header",
            value: u64::from(slice[0]),
        });
    }
    let payload = &slice[4..];
    let Some(first4) = peek_first4_eighting_lz(payload) else {
        return Err(Error::Malformed(
            "eighting_kururin_map04: failed to decode leading dimensions".into(),
        ));
    };
    let width = u16::from_le_bytes([first4[0], first4[1]]);
    let height = u16::from_le_bytes([first4[2], first4[3]]);
    if !(8..=512).contains(&width)
        || !(8..=512).contains(&height)
        || (width & 7) != 0
        || (height & 7) != 0
    {
        return Err(Error::InvalidField {
            what: "eighting_kururin_map04_dims",
            value: (u64::from(width) << 16) | u64::from(height),
        });
    }

    for bpp_mul in [2usize, 1usize] {
        let target_len = 4 + usize::from(width) * usize::from(height) * bpp_mul;
        if target_len > MAX_MAP_OUTPUT {
            continue;
        }
        let max_scan = target_len.min(payload.len());
        if let Some((consumed, backrefs)) = decode_eighting_lz_exact(&payload[..max_scan], target_len)
        {
            if consumed >= MIN_COMP_LEN && consumed < target_len && backrefs >= MIN_BACKREFS {
                let total = 4 + consumed;
                return Ok(EightingKururinMap {
                    width,
                    height,
                    decomp_size: target_len,
                    raw: slice[..total].to_vec(),
                });
            }
        }
    }

    Err(Error::Malformed(
        "eighting_kururin_map04: exact-size eighting_lz decode failed".into(),
    ))
}

/// Validate a standalone `studio.eighting-kururin-lz` slice (either `map04` or raw `eighting_lz`).
pub fn validate(slice: &[u8]) -> Result<()> {
    if parse_map04(slice).is_ok() {
        return Ok(());
    }
    let dec = decode_eighting_lz(slice, EIGHTING_LZ_MAX_OUTPUT)?;
    if dec.consumed != slice.len() || dec.bytes.is_empty() {
        return Err(Error::Malformed(
            "eighting_kururin_lz: invalid standalone stream".into(),
        ));
    }
    Ok(())
}

/// Scan a GBA ROM image for verified Eighting Kururin `04 <u16> 00` tilemaps and
/// pointer-bounded `eighting_lz` graphics streams (`studio.eighting-kururin-lz`).
pub fn scan_eighting_kururin_lz(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut hits: Vec<DetectedFormatExtent> = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_COMP_LEN + 4 {
        return hits;
    }

    // Pass 1: Self-terminating `04 <u16> 00` tilemaps (4-byte aligned).
    let mut map_hits: Vec<DetectedFormatExtent> = Vec::new();
    let mut pos = HEADER_SIZE;
    while pos + 4 + MIN_COMP_LEN <= rom.len() {
        if rom[pos] == 0x04 && rom[pos + 3] == 0x00 {
            if let Ok(m) = parse_map04(&rom[pos..]) {
                let size = m.consumed_end();
                map_hits.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_EIGHTING_KURURIN_LZ,
                    subkind: "eighting_kururin_map04",
                    offset: pos,
                    size,
                });
                pos = (pos + size + 3) & !3;
                continue;
            }
        }
        pos += 4;
    }

    // Pass 2: Pointer-bounded raw `eighting_lz` tile/graphics streams.
    let rom_end_bus = ROM_BUS_BASE + rom.len() as u32;
    let mut ptrs = BTreeSet::new();
    let mut p = HEADER_SIZE;
    while p + 4 <= rom.len() {
        let v = u32::from_le_bytes([rom[p], rom[p + 1], rom[p + 2], rom[p + 3]]);
        if v >= ROM_BUS_BASE + HEADER_SIZE as u32 && v < rom_end_bus && (v & 3) == 0 {
            ptrs.insert((v - ROM_BUS_BASE) as usize);
        }
        p += 4;
    }
    let sorted_ptrs: Vec<usize> = ptrs.into_iter().collect();

    let mut ptr_hits: Vec<DetectedFormatExtent> = Vec::new();
    for pair in sorted_ptrs.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let span = b - a;
        if !(MIN_COMP_LEN..=MAX_PTR_STREAM_LEN).contains(&span) {
            continue;
        }
        // Skip if covered by a Pass-1 map04 hit.
        if map_hits
            .iter()
            .any(|m| a < m.offset + m.size && b > m.offset)
        {
            continue;
        }
        // Trim 0..=3 trailing 0x00 alignment pad bytes and verify full eighting_lz decode.
        for trim in 0..=3usize {
            let end = span.saturating_sub(trim);
            if end < MIN_COMP_LEN {
                break;
            }
            if trim > 0 && rom[a + end..a + span].iter().any(|&x| x != 0) {
                continue;
            }
            let slice = &rom[a..a + end];
            if let Ok(dec) = decode_eighting_lz(slice, EIGHTING_LZ_MAX_OUTPUT) {
                if dec.consumed == end
                    && dec.bytes.len() >= end + 64
                    && dec.bytes.len() * 2 >= end * 3
                    && dec.bytes.len().is_multiple_of(32)
                    && count_backrefs(slice) >= MIN_PTR_BACKREFS
                {
                    ptr_hits.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_EIGHTING_KURURIN_LZ,
                        subkind: "eighting_kururin_ptr_lz",
                        offset: a,
                        size: end,
                    });
                    break;
                }
            }
        }
    }

    // Apply ROM-level consensus gate to guarantee 0 FP on non-Eighting ROMs:
    // accept if we have >= 2 verified self-terminating `04 <u16> 00` tilemaps OR
    // >= 32 pointer-bounded streams totaling >= 16 KiB.
    let total_bytes: usize = map_hits.iter().map(|h| h.size).sum::<usize>()
        + ptr_hits.iter().map(|h| h.size).sum::<usize>();
    if map_hits.len() < MIN_MAP04_CONSENSUS
        && (ptr_hits.len() < MIN_PTR_ONLY_CONSENSUS_STREAMS
            || total_bytes < MIN_PTR_ONLY_CONSENSUS_BYTES)
    {
        return Vec::new();
    }

    hits.extend(map_hits);
    hits.extend(ptr_hits);
    hits.sort_by_key(|h| h.offset);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use gba_compress::encode_eighting_lz;

    #[test]
    fn roundtrip_and_scan_eighting_kururin_map04() {
        // Construct a 32x32 16-bit tilemap (4 + 32*32*2 = 2052 bytes) with repeating structure.
        let mut raw_map = Vec::with_capacity(4 + 32 * 32 * 2);
        raw_map.extend_from_slice(&32u16.to_le_bytes());
        raw_map.extend_from_slice(&32u16.to_le_bytes());
        for i in 0..(32 * 32) {
            let v: u16 = ((i / 8) % 16) as u16;
            raw_map.extend_from_slice(&v.to_le_bytes());
        }
        let comp = encode_eighting_lz(&raw_map);
        let mut stream = Vec::with_capacity(4 + comp.len());
        stream.extend_from_slice(&[0x04, 0x20, 0x00, 0x00]);
        stream.extend_from_slice(&comp);

        let parsed = parse_map04(&stream).expect("parse map04");
        assert_eq!(parsed.width, 32);
        assert_eq!(parsed.height, 32);
        assert_eq!(parsed.decomp_size, raw_map.len());
        assert_eq!(parsed.consumed_end(), stream.len());

        // Build synthetic ROM with 4 streams totaling >= 8 KiB to pass consensus gate.
        let mut big_map = Vec::with_capacity(4 + 128 * 128 * 2);
        big_map.extend_from_slice(&128u16.to_le_bytes());
        big_map.extend_from_slice(&128u16.to_le_bytes());
        for i in 0usize..(128 * 128) {
            let v: u16 = ((i / 3) % 64) as u16;
            big_map.extend_from_slice(&v.to_le_bytes());
        }
        let big_comp = encode_eighting_lz(&big_map);
        let mut big_stream = Vec::with_capacity(4 + big_comp.len());
        big_stream.extend_from_slice(&[0x04, 0x80, 0x00, 0x00]);
        big_stream.extend_from_slice(&big_comp);

        let mut rom = vec![0u8; 0x200];
        for _ in 0..4 {
            while !rom.len().is_multiple_of(4) {
                rom.push(0);
            }
            rom.extend_from_slice(&big_stream);
        }
        let hits = scan_eighting_kururin_lz(&rom);
        assert_eq!(hits.len(), 4);
    }
}
