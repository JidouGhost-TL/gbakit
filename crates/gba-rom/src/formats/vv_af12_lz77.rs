//! Vicarious Visions GBA BIOS-LZ77-wrapped Autodesk FLIC (`0xAF12`) cutscene video container
//! parser, symmetric writer, and 0%-FP ROM scanner (`video.vv-af12-lz77`).
//!
//! Verified across 19+ retail Vicarious Visions GBA titles (*Crash & Spyro Superpack* `B53E`,
//! *Spyro Orange* `BSTE`, *Shark Tale* `BRVE`, *Finding Nemo* `BINP`/`BFNJ`/`AZIE`/`BFWP`/`BDZE`,
//! *Shrek 2* `BSIE`, *SpongeBob SquarePants* `ALEE`, *Spider-Man 2* `BS8J`, etc.).
//!
//! ## Binary Layout
//! - Standard GBA BIOS LZ77 (`0x10`) compressed stream whose uncompressed payload (`4 KiB..=4 MiB`)
//!   is a valid 128-byte-headed Autodesk FLIC (`0xAF12`) video stream:
//!   - `+0x00`: `u32 size == uncompressed_size` (exact match to the LZ77 header's 24-bit size)
//!   - `+0x04`: `u16 magic == 0xAF12`
//!   - `+0x06`: `u16 frames` (`1..=10_000`)
//!   - `+0x08`: `u16 width` (`16..=240`, multiple of 8)
//!   - `+0x0A`: `u16 height` (`16..=160`, multiple of 8)
//!   - `+0x0C`: `u16 depth == 8`
//!   - `+0x0E`: `u16 flags == 3`
//!
//! Generic `compress.bios-lz77` scanning caps output at 256 KiB and rejects low-ratio streams,
//! missing ~6 MiB of large full-screen (`240x160`) Vicarious Visions cutscenes across 19 ROMs.

#![forbid(unsafe_code)]

use formatkit_core::{u16_at, u32_at, Error, Result};
use gba_compress::{decode_lz77, encode_lz77};

use super::{DetectedFormatExtent, FORMAT_ID_VIDEO_VV_AF12_LZ77};
use crate::HEADER_SIZE;

/// Autodesk FLIC (`0xAF12`) magic word inside the decompressed payload.
pub const FLIC_MAGIC_AF12: u16 = 0xAF12;

/// Minimum decompressed FLIC container size accepted (`4 KiB`).
const MIN_UNPACKED_SIZE: usize = 4096;

/// Maximum decompressed FLIC container size accepted (`4 MiB`).
pub const VV_AF12_LZ77_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Minimum compressed stream length accepted (`64` bytes).
const MIN_COMPRESSED_SIZE: usize = 64;

/// Maximum frame count accepted in the FLIC header.
const MAX_FRAMES: u16 = 10_000;

/// Parsed FLIC (`0xAF12`) video header extracted from the decompressed LZ77 payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VvAf12Header {
    /// Total decompressed FLIC size in bytes (matches BIOS LZ77 24-bit header size).
    pub flic_size: u32,
    /// Number of animation frames.
    pub frames: u16,
    /// Frame width in pixels (`16..=240`, multiple of 8).
    pub width: u16,
    /// Frame height in pixels (`16..=160`, multiple of 8).
    pub height: u16,
    /// Color depth in bits per pixel (`8`).
    pub depth: u16,
    /// FLIC flags (`3`).
    pub flags: u16,
}

/// Parsed Vicarious Visions LZ77-wrapped `0xAF12` cutscene container (`video.vv-af12-lz77`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VvAf12Lz77Container {
    /// Parsed inner FLIC header.
    pub header: VvAf12Header,
    /// Exact verbatim compressed BIOS LZ77 bytes (`0..consumed_end`).
    pub raw: Vec<u8>,
    /// Exact consumed compressed byte length.
    pub consumed_end: usize,
}

impl VvAf12Lz77Container {
    /// Exact consumed byte length of this compressed video container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Decompress the underlying BIOS LZ77 stream into the raw Autodesk FLIC (`0xAF12`) bytes.
    pub fn decode_flic(&self) -> Result<Vec<u8>> {
        Ok(decode_lz77(&self.raw, VV_AF12_LZ77_MAX_OUTPUT)?.bytes)
    }

    /// Compress a valid Autodesk FLIC (`0xAF12`) payload into a [`VvAf12Lz77Container`].
    pub fn from_flic_payload(flic: &[u8]) -> Result<Self> {
        let _ = validate_flic_header(flic, flic.len())?;
        let compressed = encode_lz77(flic)?;
        parse(&compressed)
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(self.raw.clone())
    }
}

fn validate_flic_header(dec: &[u8], expected_size: usize) -> Result<VvAf12Header> {
    if dec.len() < 128 || dec.len() != expected_size {
        return Err(Error::Malformed(
            "vv-af12-lz77: decompressed payload too short or size mismatch".into(),
        ));
    }
    let flic_size = u32_at(dec, 0)?;
    if flic_size as usize != expected_size {
        return Err(Error::Malformed(format!(
            "vv-af12-lz77: inner FLIC size {flic_size} != LZ77 size {expected_size}"
        )));
    }
    let magic = u16_at(dec, 4)?;
    if magic != FLIC_MAGIC_AF12 {
        return Err(Error::Malformed(format!(
            "vv-af12-lz77: expected magic 0xAF12, got 0x{magic:04X}"
        )));
    }
    let frames = u16_at(dec, 6)?;
    let width = u16_at(dec, 8)?;
    let height = u16_at(dec, 10)?;
    let depth = u16_at(dec, 12)?;
    let flags = u16_at(dec, 14)?;

    if frames == 0 || frames > MAX_FRAMES {
        return Err(Error::Malformed("vv-af12-lz77: invalid frame count".into()));
    }
    if !(16..=240).contains(&width)
        || (width & 7) != 0
        || !(16..=160).contains(&height)
        || (height & 7) != 0
    {
        return Err(Error::Malformed("vv-af12-lz77: invalid GBA dimensions".into()));
    }
    if depth != 8 || flags != 3 {
        return Err(Error::Malformed("vv-af12-lz77: invalid depth or flags".into()));
    }

    Ok(VvAf12Header {
        flic_size,
        frames,
        width,
        height,
        depth,
        flags,
    })
}

/// Parse and strictly validate a `video.vv-af12-lz77` container starting at `slice[0]`.
pub fn parse(slice: &[u8]) -> Result<VvAf12Lz77Container> {
    if slice.len() < MIN_COMPRESSED_SIZE {
        return Err(Error::Truncated {
            offset: 0,
            needed: MIN_COMPRESSED_SIZE,
            available: slice.len(),
        });
    }
    if slice[0] != 0x10 {
        return Err(Error::Malformed(format!(
            "vv-af12-lz77: expected BIOS LZ77 tag 0x10, got 0x{:02X}",
            slice[0]
        )));
    }
    let declared = (u32_at(slice, 0)? >> 8) as usize;
    if !(MIN_UNPACKED_SIZE..=VV_AF12_LZ77_MAX_OUTPUT).contains(&declared) {
        return Err(Error::Malformed(format!(
            "vv-af12-lz77: declared size {declared} out of bounds"
        )));
    }
    let outcome = decode_lz77(slice, VV_AF12_LZ77_MAX_OUTPUT)?;
    let header = validate_flic_header(&outcome.bytes, declared)?;
    Ok(VvAf12Lz77Container {
        header,
        raw: slice[..outcome.consumed].to_vec(),
        consumed_end: outcome.consumed,
    })
}

/// Scan a GBA ROM image for verified 0%-FP Vicarious Visions LZ77-wrapped `0xAF12` cutscenes.
pub fn scan_vv_af12_lz77(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut found = Vec::new();
    if rom.len() < HEADER_SIZE + MIN_COMPRESSED_SIZE {
        return found;
    }

    let mut pos = HEADER_SIZE + 9;
    while pos + 13 <= rom.len() {
        // Fast pre-filter for the literal `0x12 0xAF` magic inside the first LZ77 literal block.
        let Some(rel) = rom[pos..rom.len() - 12]
            .windows(2)
            .position(|w| w == [0x12, 0xAF])
        else {
            break;
        };
        let idx = pos + rel;
        let start = idx - 9;

        if start >= HEADER_SIZE && rom[start] == 0x10 && rom[start + 4] == 0x00 {
            let declared = (u32::from_le_bytes([
                rom[start],
                rom[start + 1],
                rom[start + 2],
                rom[start + 3],
            ]) >> 8) as usize;
            let inner_size = u32::from_le_bytes([
                rom[start + 5],
                rom[start + 6],
                rom[start + 7],
                rom[start + 8],
            ]) as usize;

            if declared == inner_size
                && (MIN_UNPACKED_SIZE..=VV_AF12_LZ77_MAX_OUTPUT).contains(&declared)
            {
                if let Ok(parsed) = parse(&rom[start..]) {
                    found.push(DetectedFormatExtent {
                        format_id: FORMAT_ID_VIDEO_VV_AF12_LZ77,
                        subkind: "vv-af12-lz77",
                        offset: start,
                        size: parsed.consumed_end,
                    });
                    pos = start.saturating_add(parsed.consumed_end).saturating_add(9);
                    continue;
                }
            }
        }
        pos = idx + 1;
    }

    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_flic(size: usize) -> Vec<u8> {
        let mut flic = vec![0u8; size];
        flic[0..4].copy_from_slice(&(size as u32).to_le_bytes());
        flic[4..6].copy_from_slice(&FLIC_MAGIC_AF12.to_le_bytes());
        flic[6..8].copy_from_slice(&20u16.to_le_bytes()); // frames
        flic[8..10].copy_from_slice(&240u16.to_le_bytes()); // width
        flic[10..12].copy_from_slice(&160u16.to_le_bytes()); // height
        flic[12..14].copy_from_slice(&8u16.to_le_bytes()); // depth
        flic[14..16].copy_from_slice(&3u16.to_le_bytes()); // flags
        for (i, b) in flic[128..].iter_mut().enumerate() {
            *b = ((i * 13) ^ (i >> 3)) as u8;
        }
        flic
    }

    #[test]
    fn roundtrip_and_scan_vv_af12_lz77() {
        let flic = synthetic_flic(8192);
        let container = VvAf12Lz77Container::from_flic_payload(&flic).expect("encode");
        assert_eq!(container.header.width, 240);
        assert_eq!(container.header.height, 160);
        assert_eq!(container.header.frames, 20);
        assert_eq!(container.decode_flic().expect("decode"), flic);

        let bytes = container.to_bytes().expect("to_bytes");
        let mut rom = vec![0xFFu8; 0x4000];
        rom[0x400..0x400 + bytes.len()].copy_from_slice(&bytes);

        let hits = scan_vv_af12_lz77(&rom);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].offset, 0x400);
        assert_eq!(hits[0].size, bytes.len());
    }
}
