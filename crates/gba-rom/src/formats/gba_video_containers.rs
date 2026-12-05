//! `FVGB` and SVQ1 GBA video container parsers, symmetric writers, and ROM scanners
//! (`video.fvgb` and `video.svq1-gba`).
//!
//! ## `video.fvgb`
//! 32-byte header (`b"FVGB"`, `frame_count`, `width == 240`, `height == 160`, `audio_param`,
//! `buf_size`, `audio_offset`, `seek_offset`), followed by `frame_count` length-prefixed
//! (`u32 LE`) video frames that land exactly at `audio_offset`, raw audio payload up to
//! `seek_offset`, and a chapter seek table (`u32 count` + `count × 16` bytes).
//!
//! ## `video.svq1-gba`
//! 32-byte header (`fps` in `1..=30`, `video_size`, `last_keyframe_idx < total_frames`,
//! `total_frames`, `num_keyframes`, `height == 160`, `audio_half_bytes`, `flags`), followed by
//! `total_frames` binary timing bytes (`0x00`/`0x01`, padded to 4 bytes), `num_keyframes × u32`
//! strictly monotonic keyframe byte offsets, `num_keyframes × u32` strictly monotonic keyframe
//! frame indices ending at `last_keyframe_idx`, the SVQ1 video bitstream (whose first keyframe
//! begins with the 22-bit picture start code `00 00 80`..`00 00 8F`), and optional 4-byte-aligned
//! audio (`audio_half_bytes * 2` bytes).

use formatkit_core::{u32_at, Error, Result};

use super::{align_up_4, DetectedFormatExtent, FORMAT_ID_VIDEO_FVGB, FORMAT_ID_VIDEO_SVQ1_GBA};

const HEADER_LEN: usize = 32;
const FVGB_MAGIC: &[u8; 4] = b"FVGB";
const GBA_WIDTH: u32 = 240;
const GBA_HEIGHT: u32 = 160;
const MAX_FRAMES: u32 = 500_000;
const MAX_SEEK_ENTRIES: u32 = 10_000;
const SEEK_ENTRY_LEN: usize = 16;

/// Parsed 32-byte `FVGB` video container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FvgbHeader {
    /// Total number of video frames.
    pub frame_count: u32,
    /// Frame width in pixels (always `240`).
    pub width: u32,
    /// Frame height in pixels (always `160`).
    pub height: u32,
    /// Audio playback / rate parameter.
    pub audio_param: u32,
    /// Decoder buffer size hint.
    pub buf_size: u32,
    /// Byte offset from container start to the audio track.
    pub audio_offset: u32,
    /// Byte offset from container start to the chapter seek table.
    pub seek_offset: u32,
}

/// One 16-byte chapter seek table record inside an `FVGB` container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FvgbSeekEntry {
    /// Raw 16-byte seek record preserved verbatim for byte-identical repacking.
    pub raw: [u8; SEEK_ENTRY_LEN],
}

/// Parsed `FVGB` video container (`video.fvgb`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FvgbContainer {
    /// 32-byte header.
    pub header: FvgbHeader,
    /// Variable-length video frame payloads (`frame_count` frames).
    pub frames: Vec<Vec<u8>>,
    /// Raw audio track bytes (`audio_offset..seek_offset`).
    pub audio_data: Vec<u8>,
    /// Chapter seek table entries.
    pub seek_entries: Vec<FvgbSeekEntry>,
    /// Exact consumed byte length of the container.
    pub consumed_end: usize,
}

impl FvgbContainer {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(FVGB_MAGIC);
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.header.width.to_le_bytes());
        out.extend_from_slice(&self.header.height.to_le_bytes());
        out.extend_from_slice(&self.header.audio_param.to_le_bytes());
        out.extend_from_slice(&self.header.buf_size.to_le_bytes());

        let video_bytes: usize = self.frames.iter().map(|f| 4 + f.len()).sum();
        let audio_offset = (HEADER_LEN + video_bytes) as u32;
        let seek_offset = audio_offset + self.audio_data.len() as u32;
        out.extend_from_slice(&audio_offset.to_le_bytes());
        out.extend_from_slice(&seek_offset.to_le_bytes());

        for frame in &self.frames {
            out.extend_from_slice(&(frame.len() as u32).to_le_bytes());
            out.extend_from_slice(frame);
        }
        out.extend_from_slice(&self.audio_data);
        out.extend_from_slice(&(self.seek_entries.len() as u32).to_le_bytes());
        for entry in &self.seek_entries {
            out.extend_from_slice(&entry.raw);
        }
        Ok(out)
    }
}

/// Parse an `FVGB` video container starting at `slice[0]`.
pub fn parse_fvgb(slice: &[u8]) -> Result<FvgbContainer> {
    if slice.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: slice.len(),
        });
    }
    if &slice[0..4] != FVGB_MAGIC {
        return Err(Error::InvalidField { what: "missing FVGB magic", value: 0 });
    }

    let frame_count = u32_at(slice, 4)?;
    let width = u32_at(slice, 8)?;
    let height = u32_at(slice, 12)?;
    let audio_param = u32_at(slice, 16)?;
    let buf_size = u32_at(slice, 20)?;
    let audio_offset = u32_at(slice, 24)?;
    let seek_offset = u32_at(slice, 28)?;

    if frame_count == 0 || frame_count > MAX_FRAMES {
        return Err(Error::InvalidField { what: "invalid header", value: 4 });
    }
    if width != GBA_WIDTH || height != GBA_HEIGHT {
        return Err(Error::InvalidField { what: "invalid header", value: 8 });
    }
    let audio_off = audio_offset as usize;
    let seek_off = seek_offset as usize;
    if audio_off <= HEADER_LEN
        || seek_off < audio_off
        || seek_off.checked_add(4).is_none_or(|end| end > slice.len())
    {
        return Err(Error::InvalidField { what: "invalid header", value: 24 });
    }
    if (frame_count as usize) > (audio_off - HEADER_LEN) / 4 {
        return Err(Error::InvalidField { what: "FVGB frame_count exceeds frame region", value: u64::from(frame_count) });
    }

    let mut frames = Vec::with_capacity((frame_count as usize).min(1024));
    let mut cursor = HEADER_LEN;
    for _ in 0..frame_count {
        if cursor + 4 > audio_off {
            return Err(Error::InvalidField { what: "invalid header", value: cursor as u64 });
        }
        let payload_len = u32_at(slice, cursor)? as usize;
        cursor += 4;
        let next = cursor
            .checked_add(payload_len)
            .ok_or(Error::InvalidField { what: "FVGB frame payload length overflow", value: cursor as u64 })?;
        if next > audio_off {
            return Err(Error::InvalidField { what: "invalid header", value: cursor as u64 });
        }
        frames.push(slice[cursor..next].to_vec());
        cursor = next;
    }
    if cursor != audio_off {
        return Err(Error::InvalidField {
            what: "FVGB frame walk mismatch",
            value: cursor as u64,
        });
    }

    let seek_count = u32_at(slice, seek_off)?;
    if seek_count > MAX_SEEK_ENTRIES {
        return Err(Error::InvalidField { what: "invalid header", value: seek_off as u64 });
    }
    let seek_table_bytes = (seek_count as usize)
        .checked_mul(SEEK_ENTRY_LEN)
        .ok_or(Error::InvalidField { what: "FVGB seek table size overflow", value: seek_off as u64 })?;
    let consumed_end = seek_off
        .checked_add(4)
        .and_then(|v| v.checked_add(seek_table_bytes))
        .ok_or(Error::InvalidField { what: "FVGB total size overflow", value: seek_off as u64 })?;
    if consumed_end > slice.len() {
        return Err(Error::Truncated {
            offset: seek_off,
            needed: consumed_end,
            available: slice.len(),
        });
    }

    let mut seek_entries = Vec::with_capacity(seek_count as usize);
    for i in 0..(seek_count as usize) {
        let pos = seek_off + 4 + i * SEEK_ENTRY_LEN;
        let mut raw = [0u8; SEEK_ENTRY_LEN];
        raw.copy_from_slice(&slice[pos..pos + SEEK_ENTRY_LEN]);
        seek_entries.push(FvgbSeekEntry { raw });
    }

    Ok(FvgbContainer {
        header: FvgbHeader {
            frame_count,
            width,
            height,
            audio_param,
            buf_size,
            audio_offset,
            seek_offset,
        },
        frames,
        audio_data: slice[audio_off..seek_off].to_vec(),
        seek_entries,
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified `FVGB` video containers.
pub fn scan_fvgb(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + HEADER_LEN <= rom.len() {
        if &rom[off..off + 4] == FVGB_MAGIC {
            if let Ok(container) = parse_fvgb(&rom[off..]) {
                let size = container.consumed_end();
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_VIDEO_FVGB,
                    subkind: "video_fvgb",
                    offset: off,
                    size,
                });
                off = align_up_4(off.saturating_add(size));
                continue;
            }
        }
        off += 4;
    }
    out
}

/// Parsed 32-byte SVQ1 GBA video container header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Svq1GbaHeader {
    /// Video frame rate (`1..=30`).
    pub fps: u32,
    /// Video bitstream length in bytes.
    pub video_size: u32,
    /// Frame index of the final keyframe (`< total_frames`).
    pub last_keyframe_idx: u32,
    /// Total frame count.
    pub total_frames: u32,
    /// Number of keyframes in the index tables.
    pub num_keyframes: u32,
    /// Frame height in pixels (always `160`).
    pub height: u32,
    /// Half the audio stream byte length (`audio_bytes = audio_half_bytes * 2`).
    pub audio_half_bytes: u32,
    /// Container flags word.
    pub flags: u32,
}

/// Parsed SVQ1 GBA video container (`video.svq1-gba`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Svq1GbaContainer {
    /// 32-byte header.
    pub header: Svq1GbaHeader,
    /// Per-frame binary timing flags (`0x00` or `0x01`, length `total_frames`).
    pub timing_flags: Vec<u8>,
    /// Alignment padding bytes (`0..3`) between `timing_flags` and `keyframe_offsets`.
    pub timing_padding: Vec<u8>,
    /// Byte offsets into `video_data` for each keyframe (strictly monotonic).
    pub keyframe_offsets: Vec<u32>,
    /// Frame indices for each keyframe (strictly monotonic, ending at `last_keyframe_idx`).
    pub keyframe_indices: Vec<u32>,
    /// Raw SVQ1 video bitstream (`video_size` bytes).
    pub video_data: Vec<u8>,
    /// Alignment padding bytes (`0..3`) between `video_data` and `audio_data`.
    pub video_padding: Vec<u8>,
    /// Raw audio stream bytes (`audio_half_bytes * 2` bytes).
    pub audio_data: Vec<u8>,
    /// Exact consumed byte length of the container.
    pub consumed_end: usize,
}

impl Svq1GbaContainer {
    /// Exact consumed byte length of this container.
    #[must_use]
    pub const fn consumed_end(&self) -> usize {
        self.consumed_end
    }

    /// Serialize this container back into its exact original byte representation.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.consumed_end);
        out.extend_from_slice(&self.header.fps.to_le_bytes());
        out.extend_from_slice(&(self.video_data.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.header.last_keyframe_idx.to_le_bytes());
        out.extend_from_slice(&(self.timing_flags.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.keyframe_offsets.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.header.height.to_le_bytes());
        out.extend_from_slice(&((self.audio_data.len() / 2) as u32).to_le_bytes());
        out.extend_from_slice(&self.header.flags.to_le_bytes());

        out.extend_from_slice(&self.timing_flags);
        out.extend_from_slice(&self.timing_padding);
        for &off in &self.keyframe_offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        for &idx in &self.keyframe_indices {
            out.extend_from_slice(&idx.to_le_bytes());
        }
        out.extend_from_slice(&self.video_data);
        out.extend_from_slice(&self.video_padding);
        out.extend_from_slice(&self.audio_data);
        Ok(out)
    }
}

/// Parse an SVQ1 GBA video container starting at `slice[0]`.
pub fn parse_svq1_gba(slice: &[u8]) -> Result<Svq1GbaContainer> {
    if slice.len() < HEADER_LEN {
        return Err(Error::Truncated {
            offset: 0,
            needed: HEADER_LEN,
            available: slice.len(),
        });
    }

    let fps = u32_at(slice, 0)?;
    let video_size = u32_at(slice, 4)?;
    let last_keyframe_idx = u32_at(slice, 8)?;
    let total_frames = u32_at(slice, 12)?;
    let num_keyframes = u32_at(slice, 16)?;
    let height = u32_at(slice, 20)?;
    let audio_half_bytes = u32_at(slice, 24)?;
    let flags = u32_at(slice, 28)?;

    if !(1..=30).contains(&fps) {
        return Err(Error::InvalidField { what: "invalid header", value: 0 });
    }
    if height != GBA_HEIGHT {
        return Err(Error::InvalidField { what: "invalid header", value: 20 });
    }
    if !(2..=MAX_FRAMES).contains(&total_frames) {
        return Err(Error::InvalidField { what: "invalid header", value: 12 });
    }
    if num_keyframes < 2 || num_keyframes > total_frames {
        return Err(Error::InvalidField { what: "invalid header", value: 16 });
    }
    if last_keyframe_idx >= total_frames {
        return Err(Error::InvalidField { what: "invalid header", value: 8 });
    }
    if video_size < 16 || (video_size as usize) > slice.len() {
        return Err(Error::InvalidField { what: "invalid header", value: 4 });
    }

    let timing_end = HEADER_LEN
        .checked_add(total_frames as usize)
        .ok_or(Error::InvalidField { what: "SVQ1 timing table overflow", value: 12 })?;
    let kf_off_start = align_up_4(timing_end);
    let kf_table_bytes = (num_keyframes as usize)
        .checked_mul(4)
        .ok_or(Error::InvalidField { what: "SVQ1 keyframe table overflow", value: 16 })?;
    let kf_idx_start = kf_off_start
        .checked_add(kf_table_bytes)
        .ok_or(Error::InvalidField { what: "SVQ1 keyframe offset table overflow", value: 16 })?;
    let vid_start = kf_idx_start
        .checked_add(kf_table_bytes)
        .ok_or(Error::InvalidField { what: "SVQ1 keyframe index table overflow", value: 16 })?;
    let vid_end = vid_start
        .checked_add(video_size as usize)
        .ok_or(Error::InvalidField { what: "SVQ1 video extent overflow", value: 4 })?;

    let audio_bytes = (audio_half_bytes as usize)
        .checked_mul(2)
        .ok_or(Error::InvalidField { what: "SVQ1 audio size overflow", value: 24 })?;
    let (audio_start, consumed_end) = if audio_bytes > 0 {
        let a_start = align_up_4(vid_end);
        let end = a_start
            .checked_add(audio_bytes)
            .ok_or(Error::InvalidField { what: "SVQ1 total size overflow", value: 24 })?;
        (a_start, end)
    } else {
        (vid_end, vid_end)
    };

    if consumed_end > slice.len() {
        return Err(Error::Truncated {
            offset: 0,
            needed: consumed_end,
            available: slice.len(),
        });
    }

    // Validate binary timing bytes (0x00 / 0x01).
    let timing_flags = &slice[HEADER_LEN..timing_end];
    if !timing_flags.iter().all(|&b| b <= 1) {
        return Err(Error::InvalidField { what: "SVQ1 timing table contains non-binary flag byte", value: HEADER_LEN as u64 });
    }

    // Validate strictly monotonic keyframe offset table.
    let mut keyframe_offsets = Vec::with_capacity(num_keyframes as usize);
    for i in 0..(num_keyframes as usize) {
        let off_val = u32_at(slice, kf_off_start + i * 4)?;
        if off_val >= video_size {
            return Err(Error::InvalidField { what: "invalid header", value: (kf_off_start + i * 4) as u64 });
        }
        if let Some(&prev) = keyframe_offsets.last() {
            if off_val <= prev {
                return Err(Error::InvalidField { what: "SVQ1 keyframe offset table is not strictly monotonic", value: (kf_off_start + i * 4) as u64 });
            }
        }
        keyframe_offsets.push(off_val);
    }

    // Validate strictly monotonic keyframe index table ending at last_keyframe_idx.
    let mut keyframe_indices = Vec::with_capacity(num_keyframes as usize);
    for i in 0..(num_keyframes as usize) {
        let idx_val = u32_at(slice, kf_idx_start + i * 4)?;
        if idx_val >= total_frames {
            return Err(Error::InvalidField { what: "invalid header", value: (kf_idx_start + i * 4) as u64 });
        }
        if let Some(&prev) = keyframe_indices.last() {
            if idx_val <= prev {
                return Err(Error::InvalidField { what: "SVQ1 keyframe index table is not strictly monotonic", value: (kf_idx_start + i * 4) as u64 });
            }
        }
        keyframe_indices.push(idx_val);
    }
    if keyframe_indices.last().copied() != Some(last_keyframe_idx) {
        return Err(Error::InvalidField { what: "SVQ1 final keyframe index does not match header last_keyframe_idx", value: 8 });
    }

    // Verify SVQ1 22-bit Picture Start Code (00 00 80..00 00 8F) at first keyframe.
    let video_data = &slice[vid_start..vid_end];
    let kf0 = keyframe_offsets[0] as usize;
    if kf0 + 3 > video_data.len()
        || video_data[kf0] != 0x00
        || video_data[kf0 + 1] != 0x00
        || !(0x80..=0x8F).contains(&video_data[kf0 + 2])
    {
        return Err(Error::InvalidField { what: "SVQ1 first keyframe missing 22-bit picture start code (00 00 80..8F)", value: (vid_start + kf0) as u64 });
    }

    Ok(Svq1GbaContainer {
        header: Svq1GbaHeader {
            fps,
            video_size,
            last_keyframe_idx,
            total_frames,
            num_keyframes,
            height,
            audio_half_bytes,
            flags,
        },
        timing_flags: timing_flags.to_vec(),
        timing_padding: slice[timing_end..kf_off_start].to_vec(),
        keyframe_offsets,
        keyframe_indices,
        video_data: video_data.to_vec(),
        video_padding: slice[vid_end..audio_start].to_vec(),
        audio_data: slice[audio_start..consumed_end].to_vec(),
        consumed_end,
    })
}

/// Scan a GBA ROM image for verified SVQ1 GBA video containers.
pub fn scan_svq1_gba(rom: &[u8]) -> Vec<DetectedFormatExtent> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + HEADER_LEN <= rom.len() {
        let fps = u32::from_le_bytes([rom[off], rom[off + 1], rom[off + 2], rom[off + 3]]);
        let height =
            u32::from_le_bytes([rom[off + 20], rom[off + 21], rom[off + 22], rom[off + 23]]);
        if (1..=30).contains(&fps) && height == GBA_HEIGHT {
            if let Ok(container) = parse_svq1_gba(&rom[off..]) {
                let size = container.consumed_end();
                out.push(DetectedFormatExtent {
                    format_id: FORMAT_ID_VIDEO_SVQ1_GBA,
                    subkind: "video_svq1_gba",
                    offset: off,
                    size,
                });
                off = align_up_4(off.saturating_add(size));
                continue;
            }
        }
        off += 4;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_fvgb() -> Vec<u8> {
        let frames = vec![vec![0x11u8; 12], vec![0x22u8; 20], vec![0x33u8; 8]];
        let audio = vec![0x7Fu8; 32];
        let seek = vec![FvgbSeekEntry { raw: [0x5Au8; 16] }];
        let audio_off = (HEADER_LEN + (4 + 12) + (4 + 20) + (4 + 8)) as u32;
        let seek_off = audio_off + audio.len() as u32;
        let container = FvgbContainer {
            header: FvgbHeader {
                frame_count: frames.len() as u32,
                width: GBA_WIDTH,
                height: GBA_HEIGHT,
                audio_param: 0x2AB6,
                buf_size: 0x4000,
                audio_offset: audio_off,
                seek_offset: seek_off,
            },
            frames,
            audio_data: audio,
            seek_entries: seek,
            consumed_end: seek_off as usize + 4 + SEEK_ENTRY_LEN,
        };
        container.to_bytes().expect("pack synthetic fvgb")
    }

    fn build_synthetic_svq1() -> Vec<u8> {
        let timing = vec![1, 0, 1, 1, 0, 1];
        let timing_pad = vec![0, 0];
        let kf_offsets = vec![16, 48];
        let kf_indices = vec![0, 4];
        let mut video = vec![0u8; 65];
        video[16..19].copy_from_slice(&[0x00, 0x00, 0x80]);
        video[48..51].copy_from_slice(&[0x00, 0x00, 0x84]);
        let video_pad = vec![0, 0, 0];
        let audio = vec![0x80u8; 40];
        let container = Svq1GbaContainer {
            header: Svq1GbaHeader {
                fps: 8,
                video_size: video.len() as u32,
                last_keyframe_idx: 4,
                total_frames: timing.len() as u32,
                num_keyframes: kf_offsets.len() as u32,
                height: GBA_HEIGHT,
                audio_half_bytes: (audio.len() / 2) as u32,
                flags: 0x4000_807F,
            },
            timing_flags: timing,
            timing_padding: timing_pad,
            keyframe_offsets: kf_offsets,
            keyframe_indices: kf_indices,
            video_data: video,
            video_padding: video_pad,
            audio_data: audio,
            consumed_end: HEADER_LEN + 8 + 8 + 8 + 68 + 40,
        };
        container.to_bytes().expect("pack synthetic svq1")
    }

    #[test]
    fn roundtrips_fvgb_and_svq1_containers() {
        let fvgb_raw = build_synthetic_fvgb();
        let fvgb = parse_fvgb(&fvgb_raw).expect("parse fvgb");
        assert_eq!(fvgb.frames.len(), 3);
        assert_eq!(fvgb.seek_entries.len(), 1);
        assert_eq!(fvgb.consumed_end(), fvgb_raw.len());
        assert_eq!(fvgb.to_bytes().expect("repack fvgb"), fvgb_raw);

        let svq1_raw = build_synthetic_svq1();
        let svq1 = parse_svq1_gba(&svq1_raw).expect("parse svq1");
        assert_eq!(svq1.header.fps, 8);
        assert_eq!(svq1.keyframe_offsets, vec![16, 48]);
        assert_eq!(svq1.consumed_end(), svq1_raw.len());
        assert_eq!(svq1.to_bytes().expect("repack svq1"), svq1_raw);
    }

    #[test]
    fn rejects_invalid_and_truncated_video_containers() {
        assert!(parse_fvgb(&[]).is_err());
        let mut bad_fvgb = build_synthetic_fvgb();
        assert!(parse_fvgb(&bad_fvgb[..bad_fvgb.len() - 1]).is_err());
        // Corrupt audio_offset so frame walk does not land cleanly
        bad_fvgb[24] = bad_fvgb[24].wrapping_add(1);
        assert!(parse_fvgb(&bad_fvgb).is_err());

        assert!(parse_svq1_gba(&[]).is_err());
        let mut bad_svq1 = build_synthetic_svq1();
        assert!(parse_svq1_gba(&bad_svq1[..bad_svq1.len() - 1]).is_err());
        // Corrupt timing byte to 2
        bad_svq1[HEADER_LEN] = 2;
        assert!(parse_svq1_gba(&bad_svq1).is_err());
    }

    #[test]
    fn rejects_untrusted_40byte_fvgb_with_huge_frame_count() {
        // 40-byte untrusted input claiming MAX_FRAMES frames inside a 4-byte frame region
        // must fail cleanly before attempting any large allocation.
        let mut crafted = Vec::with_capacity(40);
        crafted.extend_from_slice(FVGB_MAGIC);
        crafted.extend_from_slice(&MAX_FRAMES.to_le_bytes()); // frame_count
        crafted.extend_from_slice(&GBA_WIDTH.to_le_bytes()); // width
        crafted.extend_from_slice(&GBA_HEIGHT.to_le_bytes()); // height
        crafted.extend_from_slice(&0u32.to_le_bytes()); // audio_param
        crafted.extend_from_slice(&0u32.to_le_bytes()); // buf_size
        crafted.extend_from_slice(&(36u32).to_le_bytes()); // audio_offset (only 4 bytes after header)
        crafted.extend_from_slice(&(36u32).to_le_bytes()); // seek_offset
        crafted.extend_from_slice(&0u32.to_le_bytes()); // 4 bytes payload
        crafted.extend_from_slice(&0u32.to_le_bytes()); // 4 bytes seek_count
        assert_eq!(crafted.len(), 40);
        assert!(parse_fvgb(&crafted).is_err());
    }
}
