//! Standard GBA `m4a` (MusicPlayer2000 / "Sappy") sound engine parsing,
//! track bytecode decompilation, MIDI File Format 1 export, and DirectSound sample extraction.

use formatkit_core::{Error, Reader, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub use ::m4a::{
    decode_dpcm_block, decode_dpcm_into, decode_dpcm_vec, detect_mixer_variant, dpcm_encoded_len,
    midi_key_to_freq, M4aMixerVariant, M4aSample, M4aSampleView, CLOCK_TABLE, DPCM_BLOCK_BYTES,
    DPCM_BLOCK_SAMPLES, DPCM_DELTA_TABLE, M4A_RATE_TABLE, VOICE_ENTRY_SIZE, WAVE_DATA_HEADER_SIZE,
};

use crate::{encode_wav_i16_mono, extract_pcm_i8, WaveDataHeader};

/// Size of a single GBA `m4a` song table entry in bytes.
pub const SONG_TABLE_ENTRY_SIZE: usize = 8;

/// Maximum number of tracks permitted in a GBA `m4a` song header.
pub const MAX_TRACKS: u8 = 16;

/// Start of the GBA Wait State 0 ROM bus window.
pub const ROM_BUS_START: u32 = 0x0800_0000;

/// Exclusive end of the GBA Wait State 0 ROM bus window (32 MiB).
pub const ROM_BUS_END: u32 = 0x0A00_0000;

/// Standard MIDI PPQN (pulses / ticks per quarter note) matching M4A timing (24 ticks = quarter note).
pub const PPQN: u16 = 24;

/// Human-readable label for a detected [`M4aMixerVariant`].
pub const fn m4a_mixer_variant_name(variant: M4aMixerVariant) -> &'static str {
    match variant {
        M4aMixerVariant::Standard => "Standard (SDK v2 Stereo)",
        M4aMixerVariant::PokemonGen3 => "Pokemon Gen 3 (SDK v2 Stereo + 4-bit DPCM)",
        M4aMixerVariant::Mono => "Mono (SDK v2 Mono)",
        M4aMixerVariant::EarlyV1Stereo => "Early SDK v1 Stereo",
        M4aMixerVariant::EarlyV1Mono => "Early SDK v1 Mono",
        M4aMixerVariant::MetroidRd1 => "Nintendo R&D1 32-bit Stereo (Metroid)",
    }
}

/// Returns true if `ptr` falls within the GBA ROM bus window (`0x0800_0000..0x0A00_0000`).
pub fn is_rom_bus_ptr(ptr: u32) -> bool {
    (ROM_BUS_START..ROM_BUS_END).contains(&ptr)
}

/// Convert a 32-bit GBA ROM bus address (`0x08xxxxxx`) into a file offset within `rom_len`.
pub fn rom_ptr_to_offset(ptr: u32, rom_len: usize) -> Option<usize> {
    rom_ptr_to_offset_at(ptr, ROM_BUS_START, rom_len)
}

/// Convert a 32-bit GBA ROM bus address relative to `base_bus_addr` into a file offset within `rom_len`.
pub fn rom_ptr_to_offset_at(ptr: u32, base_bus_addr: u32, rom_len: usize) -> Option<usize> {
    if ptr < base_bus_addr || ptr >= ROM_BUS_END {
        return None;
    }
    let off = (ptr - base_bus_addr) as usize;
    if off < rom_len {
        Some(off)
    } else {
        None
    }
}

/// Convert a file offset into a 32-bit GBA ROM bus address.
pub fn offset_to_rom_ptr(offset: usize) -> u32 {
    u32::try_from(offset).map_or(u32::MAX, |off| ROM_BUS_START.saturating_add(off))
}

/// Convert a file offset into a 32-bit GBA ROM bus address relative to `base_bus_addr`.
pub fn offset_to_rom_ptr_at(offset: usize, base_bus_addr: u32) -> u32 {
    u32::try_from(offset).map_or(u32::MAX, |off| base_bus_addr.saturating_add(off))
}

/// Instrument / voice type in a GBA `m4a` voicegroup entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VoiceKind {
    DirectSound,
    DirectSoundFixed,
    DirectSoundAlt,
    Square1,
    Square2,
    ProgrammableWave,
    Noise,
    Keysplit,
    Drumkit,
    Unknown(u8),
}

impl VoiceKind {
    /// Decode a raw GBA `m4a` voice type byte.
    pub const fn from_raw(raw: u8) -> Self {
        match raw {
            0x00 => Self::DirectSound,
            0x08 => Self::DirectSoundFixed,
            0x10 => Self::DirectSoundAlt,
            0x01 | 0x09 => Self::Square1,
            0x02 | 0x0A => Self::Square2,
            0x03 | 0x0B => Self::ProgrammableWave,
            0x04 | 0x0C => Self::Noise,
            0x40 => Self::Keysplit,
            0x80 => Self::Drumkit,
            other => Self::Unknown(other),
        }
    }

    /// Convert back to canonical raw type byte.
    pub const fn to_raw(&self) -> u8 {
        match self {
            Self::DirectSound => 0x00,
            Self::DirectSoundFixed => 0x08,
            Self::DirectSoundAlt => 0x10,
            Self::Square1 => 0x01,
            Self::Square2 => 0x02,
            Self::ProgrammableWave => 0x03,
            Self::Noise => 0x04,
            Self::Keysplit => 0x40,
            Self::Drumkit => 0x80,
            Self::Unknown(raw) => *raw,
        }
    }

    /// True if this instrument uses 8-bit DirectSound PCM sample data.
    pub const fn is_directsound(&self) -> bool {
        matches!(
            self,
            Self::DirectSound | Self::DirectSoundFixed | Self::DirectSoundAlt
        )
    }
}

impl From<u8> for VoiceKind {
    fn from(raw: u8) -> Self {
        Self::from_raw(raw)
    }
}

/// A 12-byte GBA `m4a` instrument / voicegroup entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceEntry {
    pub kind: VoiceKind,
    pub base_key: u8,
    pub length: u8,
    pub pan_or_sweep: u8,
    pub data_ptr: u32,
    pub attack: u8,
    pub decay: u8,
    pub sustain: u8,
    pub release: u8,
}

/// Parse a single 12-byte GBA `m4a` voice entry at `offset` via [`::m4a::M4aVoice`].
pub fn parse_voice_entry(bytes: &[u8], offset: usize) -> Result<VoiceEntry> {
    let end = offset
        .checked_add(VOICE_ENTRY_SIZE)
        .ok_or(Error::InvalidField {
            what: "m4a_voice_entry_offset",
            value: offset as u64,
        })?;
    if end > bytes.len() {
        return Err(Error::Truncated {
            offset,
            needed: VOICE_ENTRY_SIZE,
            available: bytes.len().saturating_sub(offset),
        });
    }
    let v = ::m4a::M4aVoice::parse(&bytes[offset..end]).map_err(|_| Error::Truncated {
        offset,
        needed: VOICE_ENTRY_SIZE,
        available: bytes.len().saturating_sub(offset),
    })?;
    Ok(VoiceEntry {
        kind: VoiceKind::from_raw(v.kind.to_raw()),
        base_key: v.base_key,
        length: v.length,
        pan_or_sweep: v.pan_or_sweep,
        data_ptr: v.data_ptr,
        attack: v.attack,
        decay: v.decay,
        sustain: v.sustain,
        release: v.release,
    })
}

/// Parse `count` consecutive 12-byte GBA `m4a` voice entries starting at `offset`.
pub fn parse_voicegroup(bytes: &[u8], offset: usize, count: usize) -> Result<Vec<VoiceEntry>> {
    let total = count
        .checked_mul(VOICE_ENTRY_SIZE)
        .ok_or(Error::InvalidField {
            what: "m4a_voicegroup_count",
            value: count as u64,
        })?;
    let end = offset.checked_add(total).ok_or(Error::InvalidField {
        what: "m4a_voicegroup_offset",
        value: offset as u64,
    })?;
    if end > bytes.len() {
        return Err(Error::Truncated {
            offset,
            needed: total,
            available: bytes.len().saturating_sub(offset),
        });
    }
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        entries.push(parse_voice_entry(bytes, offset + i * VOICE_ENTRY_SIZE)?);
    }
    Ok(entries)
}

/// Parsed GBA `m4a` song header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongHeader {
    pub track_count: u8,
    pub block_count: u8,
    pub priority: u8,
    pub reverb: u8,
    pub voicegroup_ptr: u32,
    pub track_ptrs: Vec<u32>,
}

/// Parse a GBA `m4a` song header at `offset` via [`::m4a::SongHeaderView`].
pub fn parse_song_header(bytes: &[u8], offset: usize) -> Result<SongHeader> {
    let slice = bytes.get(offset..).ok_or(Error::Truncated {
        offset,
        needed: 8,
        available: 0,
    })?;
    let view = ::m4a::SongHeaderView::parse(slice).map_err(|e| match e {
        ::m4a::Error::UnexpectedEof => Error::Truncated {
            offset,
            needed: 8,
            available: slice.len(),
        },
        _ => Error::InvalidField {
            what: "m4a_track_count",
            value: slice.first().copied().unwrap_or(0) as u64,
        },
    })?;

    if view.track_count > 0 && !is_rom_bus_ptr(view.voicegroup_ptr) {
        return Err(Error::InvalidField {
            what: "m4a_voicegroup_ptr",
            value: view.voicegroup_ptr as u64,
        });
    }

    let mut track_ptrs = Vec::with_capacity(view.track_count as usize);
    for idx in 0..view.track_count as usize {
        let ptr = view.track_ptr(idx).ok_or(Error::Truncated {
            offset: offset + 8 + idx * 4,
            needed: 4,
            available: slice.len().saturating_sub(8 + idx * 4),
        })?;
        if !is_rom_bus_ptr(ptr) {
            return Err(Error::InvalidField {
                what: "m4a_track_ptr",
                value: ptr as u64,
            });
        }
        track_ptrs.push(ptr);
    }

    Ok(SongHeader {
        track_count: view.track_count,
        block_count: view.block_count,
        priority: view.priority,
        reverb: view.reverb,
        voicegroup_ptr: view.voicegroup_ptr,
        track_ptrs,
    })
}

/// An 8-byte entry in a GBA `m4a` song table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongTableEntry {
    pub header_ptr: u32,
    pub player_group: u16,
    pub player_group_copy: u16,
}

/// Parse `count` consecutive 8-byte GBA `m4a` song table entries starting at `offset`.
pub fn parse_song_table(bytes: &[u8], offset: usize, count: usize) -> Result<Vec<SongTableEntry>> {
    let total = count
        .checked_mul(SONG_TABLE_ENTRY_SIZE)
        .ok_or(Error::InvalidField {
            what: "m4a_song_table_count",
            value: count as u64,
        })?;
    let end = offset.checked_add(total).ok_or(Error::InvalidField {
        what: "m4a_song_table_offset",
        value: offset as u64,
    })?;
    if end > bytes.len() {
        return Err(Error::Truncated {
            offset,
            needed: total,
            available: bytes.len().saturating_sub(offset),
        });
    }

    let mut r = Reader::new(&bytes[offset..end]);
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let header_ptr = r.u32_le()?;
        let player_group = r.u16_le()?;
        let player_group_copy = r.u16_le()?;
        entries.push(SongTableEntry {
            header_ptr,
            player_group,
            player_group_copy,
        });
    }
    Ok(entries)
}

/// Decoded GBA `m4a` track bytecode event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum M4aEvent {
    /// `0x80..=0xB0`: Wait for the decoded number of ticks.
    Wait(u8),
    /// `0xB1`: End of track.
    Fine,
    /// `0xB2`: Unconditional jump to target ROM bus address.
    Goto(u32),
    /// `0xB3`: Call pattern subroutine at target ROM bus address.
    Patt(u32),
    /// `0xB4`: End of pattern subroutine.
    Pend,
    /// `0xB5`: Repeat loop (`count` iterations jumping to `target`).
    Rept { count: u8, target: u32 },
    /// `0xB9`: Memory access command (`op`, `address`, `data`).
    MemAcc { op: u8, address: u8, data: u8 },
    /// `0xBA`: Track priority.
    Prio(u8),
    /// `0xBB`: Song tempo (BPM = value * 2).
    Tempo(u8),
    /// `0xBC`: Signed key shift (transpose in semitones).
    Keysh(i8),
    /// `0xBD`: Instrument / voice selection.
    Voice(u8),
    /// `0xBE`: Track volume (0..=127).
    Vol(u8),
    /// `0xBF`: Track pan (0..=127, center 64).
    Pan(u8),
    /// `0xC0`: Pitch bend (0..=127, center 64).
    Bend(u8),
    /// `0xC1`: Pitch bend range (semitones).
    Bendr(u8),
    /// `0xC2`: LFO speed.
    Lfos(u8),
    /// `0xC3`: LFO delay.
    Lfodl(u8),
    /// `0xC4`: Modulation depth.
    Mod(u8),
    /// `0xC5`: Modulation type.
    Modt(u8),
    /// `0xC8`: Fine tune (0..=127, center 64).
    Tune(u8),
    /// `0xCD`: Extended sound command.
    Xcmd { sub_cmd: u8, args: Vec<u8> },
    /// `0xCE`: End of tied note (optional key byte).
    Eot(Option<u8>),
    /// `0xCF`: Tied note on (`key`, `velocity`).
    Tie { key: u8, velocity: u8 },
    /// `0xD0..=0xFF`: Note event with decoded tick `length`, `key`, and `velocity`.
    Note { length: u8, key: u8, velocity: u8 },
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8> {
    if *pos >= bytes.len() {
        return Err(Error::Truncated {
            offset: *pos,
            needed: 1,
            available: 0,
        });
    }
    let b = bytes[*pos];
    *pos += 1;
    Ok(b)
}

fn read_u32_le(bytes: &[u8], pos: &mut usize) -> Result<u32> {
    let end = pos.checked_add(4).ok_or(Error::InvalidField {
        what: "m4a_track_offset",
        value: *pos as u64,
    })?;
    if end > bytes.len() {
        return Err(Error::Truncated {
            offset: *pos,
            needed: 4,
            available: bytes.len().saturating_sub(*pos),
        });
    }
    let val = u32::from_le_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos = end;
    Ok(val)
}

fn decode_single_param(cmd: u8, param: u8) -> Option<M4aEvent> {
    match cmd {
        0xBA => Some(M4aEvent::Prio(param)),
        0xBB => Some(M4aEvent::Tempo(param)),
        0xBC => Some(M4aEvent::Keysh(param as i8)),
        0xBD => Some(M4aEvent::Voice(param)),
        0xBE => Some(M4aEvent::Vol(param)),
        0xBF => Some(M4aEvent::Pan(param)),
        0xC0 => Some(M4aEvent::Bend(param)),
        0xC1 => Some(M4aEvent::Bendr(param)),
        0xC2 => Some(M4aEvent::Lfos(param)),
        0xC3 => Some(M4aEvent::Lfodl(param)),
        0xC4 => Some(M4aEvent::Mod(param)),
        0xC5 => Some(M4aEvent::Modt(param)),
        0xC8 => Some(M4aEvent::Tune(param)),
        _ => None,
    }
}

/// Parse up to `max_events` GBA `m4a` track bytecode events starting at `offset`.
pub fn parse_track_events(
    bytes: &[u8],
    offset: usize,
    max_events: usize,
) -> Result<(Vec<M4aEvent>, usize)> {
    if offset > bytes.len() {
        return Err(Error::Truncated {
            offset,
            needed: 1,
            available: 0,
        });
    }

    let mut pos = offset;
    let mut events = Vec::new();
    let mut running_cmd: Option<u8> = None;
    let mut last_key: u8 = 0;
    let mut last_velocity: u8 = 0;

    while pos < bytes.len() && events.len() < max_events {
        let byte = read_u8(bytes, &mut pos)?;

        if byte < 0x80 {
            let cmd = running_cmd.ok_or(Error::InvalidField {
                what: "m4a_running_status",
                value: byte as u64,
            })?;
            let event = match cmd {
                0xBA..=0xC5 | 0xC8 => {
                    decode_single_param(cmd, byte).ok_or(Error::InvalidField {
                        what: "m4a_running_status",
                        value: cmd as u64,
                    })?
                }
                0xCD => {
                    let sub_cmd = byte;
                    let count = if sub_cmd == 0x08 { 3 } else { 1 };
                    let mut args = Vec::with_capacity(count);
                    for _ in 0..count {
                        if pos < bytes.len() && bytes[pos] < 0x80 {
                            args.push(read_u8(bytes, &mut pos)?);
                        }
                    }
                    M4aEvent::Xcmd { sub_cmd, args }
                }
                0xCE => {
                    last_key = byte;
                    M4aEvent::Eot(Some(byte))
                }
                0xCF => {
                    last_key = byte;
                    if pos < bytes.len() && bytes[pos] < 0x80 {
                        last_velocity = read_u8(bytes, &mut pos)?;
                    }
                    M4aEvent::Tie {
                        key: last_key,
                        velocity: last_velocity,
                    }
                }
                0xD0..=0xFF => {
                    let mut length = CLOCK_TABLE[(cmd - 0xCF) as usize];
                    last_key = byte;
                    if pos < bytes.len() && bytes[pos] < 0x80 {
                        last_velocity = read_u8(bytes, &mut pos)?;
                        if pos < bytes.len() && bytes[pos] <= 3 {
                            let extra = read_u8(bytes, &mut pos)?;
                            length = length.saturating_add(extra);
                        }
                    }
                    M4aEvent::Note {
                        length,
                        key: last_key,
                        velocity: last_velocity,
                    }
                }
                other => {
                    return Err(Error::InvalidField {
                        what: "m4a_running_status",
                        value: other as u64,
                    });
                }
            };
            events.push(event);
            continue;
        }

        let event = match byte {
            0x80..=0xB0 => M4aEvent::Wait(CLOCK_TABLE[(byte - 0x80) as usize]),
            0xB1 => {
                events.push(M4aEvent::Fine);
                break;
            }
            0xB2 => M4aEvent::Goto(read_u32_le(bytes, &mut pos)?),
            0xB3 => M4aEvent::Patt(read_u32_le(bytes, &mut pos)?),
            0xB4 => M4aEvent::Pend,
            0xB5 => {
                let count = read_u8(bytes, &mut pos)?;
                let target = read_u32_le(bytes, &mut pos)?;
                M4aEvent::Rept { count, target }
            }
            0xB9 => {
                let op = read_u8(bytes, &mut pos)?;
                let address = read_u8(bytes, &mut pos)?;
                let data = read_u8(bytes, &mut pos)?;
                M4aEvent::MemAcc { op, address, data }
            }
            0xBA..=0xC5 | 0xC8 => {
                running_cmd = Some(byte);
                let param = read_u8(bytes, &mut pos)?;
                decode_single_param(byte, param).ok_or(Error::InvalidField {
                    what: "m4a_opcode",
                    value: byte as u64,
                })?
            }
            0xCD => {
                running_cmd = Some(byte);
                let sub_cmd = read_u8(bytes, &mut pos)?;
                let count = if sub_cmd == 0x08 { 3 } else { 1 };
                let mut args = Vec::with_capacity(count);
                for _ in 0..count {
                    if pos < bytes.len() && bytes[pos] < 0x80 {
                        args.push(read_u8(bytes, &mut pos)?);
                    }
                }
                M4aEvent::Xcmd { sub_cmd, args }
            }
            0xCE => {
                running_cmd = Some(byte);
                let key = if pos < bytes.len() && bytes[pos] < 0x80 {
                    let k = read_u8(bytes, &mut pos)?;
                    last_key = k;
                    Some(k)
                } else {
                    None
                };
                M4aEvent::Eot(key)
            }
            0xCF => {
                running_cmd = Some(byte);
                if pos < bytes.len() && bytes[pos] < 0x80 {
                    last_key = read_u8(bytes, &mut pos)?;
                    if pos < bytes.len() && bytes[pos] < 0x80 {
                        last_velocity = read_u8(bytes, &mut pos)?;
                    }
                }
                M4aEvent::Tie {
                    key: last_key,
                    velocity: last_velocity,
                }
            }
            0xD0..=0xFF => {
                running_cmd = Some(byte);
                let mut length = CLOCK_TABLE[(byte - 0xCF) as usize];
                if pos < bytes.len() && bytes[pos] < 0x80 {
                    last_key = read_u8(bytes, &mut pos)?;
                    if pos < bytes.len() && bytes[pos] < 0x80 {
                        last_velocity = read_u8(bytes, &mut pos)?;
                        if pos < bytes.len() && bytes[pos] <= 3 {
                            let extra = read_u8(bytes, &mut pos)?;
                            length = length.saturating_add(extra);
                        }
                    }
                }
                M4aEvent::Note {
                    length,
                    key: last_key,
                    velocity: last_velocity,
                }
            }
            other => {
                return Err(Error::InvalidField {
                    what: "m4a_opcode",
                    value: other as u64,
                });
            }
        };

        events.push(event);
    }

    Ok((events, pos - offset))
}

/// A timed MIDI event ready for delta-time encoding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiEventKind {
    NoteOn {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        key: u8,
    },
    ProgramChange {
        channel: u8,
        program: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    PitchBend {
        channel: u8,
        value: u16,
    },
    SetTempo {
        bpm: u32,
    },
}

/// A timed MIDI event with absolute playback tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedMidiEvent {
    pub tick: u64,
    pub event: MidiEventKind,
}

/// Decompile a single GBA `m4a` track channel into timed MIDI events.
///
/// Follows pattern subroutines (`0xB3` Patt / `0xB4` Pend), expands repeat loops (`0xB5` Rept),
/// handles running status and keyshift transpositions, and terminates cleanly on `0xB1` Fine
/// or backwards loop `0xB2` Goto.
pub fn decompile_track_to_midi_events(
    rom: &[u8],
    track_ptr: u32,
    channel: u8,
    max_ticks: u64,
) -> Result<Vec<TimedMidiEvent>> {
    let start_offset = rom_ptr_to_offset(track_ptr, rom.len()).ok_or(Error::InvalidField {
        what: "m4a_track_ptr",
        value: track_ptr as u64,
    })?;

    let mut pos = start_offset;
    let mut events = Vec::new();
    let mut tick: u64 = 0;
    let mut running_cmd: Option<u8> = None;
    let mut last_key: u8 = 60;
    let mut last_vel: u8 = 100;
    let mut keysh: i8 = 0;
    let mut call_stack: Vec<usize> = Vec::new();
    let mut visited_gotos: HashSet<u32> = HashSet::new();
    let mut active_ties: HashSet<u8> = HashSet::new();
    let mut steps = 0;
    const MAX_STEPS: usize = 50_000;

    while pos < rom.len() && tick < max_ticks && steps < MAX_STEPS {
        steps += 1;
        let byte = rom[pos];
        pos += 1;

        if byte < 0x80 {
            // Running status operand
            let cmd = match running_cmd {
                Some(c) => c,
                None => break,
            };

            match cmd {
                0xD0..=0xFF => {
                    let mut length = CLOCK_TABLE[(cmd - 0xCF) as usize];
                    last_key = byte;
                    if pos < rom.len() && rom[pos] < 0x80 {
                        last_vel = rom[pos];
                        pos += 1;
                        if pos < rom.len() && rom[pos] <= 3 {
                            length = length.saturating_add(rom[pos]);
                            pos += 1;
                        }
                    }
                    let k = (last_key as i16 + keysh as i16).clamp(0, 127) as u8;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::NoteOn {
                            channel,
                            key: k,
                            velocity: last_vel,
                        },
                    });
                    events.push(TimedMidiEvent {
                        tick: tick.saturating_add(length as u64),
                        event: MidiEventKind::NoteOff { channel, key: k },
                    });
                }
                0xBD => {
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ProgramChange {
                            channel,
                            program: byte & 0x7F,
                        },
                    });
                }
                0xBE => {
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 7,
                            value: byte & 0x7F,
                        },
                    });
                }
                0xBF => {
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 10,
                            value: byte & 0x7F,
                        },
                    });
                }
                0xC0 => {
                    let val14 = ((byte & 0x7F) as u16) << 7;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::PitchBend {
                            channel,
                            value: val14,
                        },
                    });
                }
                0xC4 => {
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 1,
                            value: byte & 0x7F,
                        },
                    });
                }
                _ => {}
            }
            continue;
        }

        // Opcode >= 0x80
        match byte {
            0x80..=0xB0 => {
                tick = tick.saturating_add(CLOCK_TABLE[(byte - 0x80) as usize] as u64);
            }
            0xB1 => {
                // Fine - End of track
                break;
            }
            0xB2 => {
                // Goto
                if pos + 4 > rom.len() {
                    break;
                }
                let target =
                    u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                if visited_gotos.contains(&target)
                    || target <= (start_offset as u32 + ROM_BUS_START)
                {
                    // Loop point reached: stop linear track export
                    break;
                }
                visited_gotos.insert(target);
                if let Some(target_off) = rom_ptr_to_offset(target, rom.len()) {
                    pos = target_off;
                } else {
                    break;
                }
            }
            0xB3 => {
                // Patt - Subroutine call
                if pos + 4 > rom.len() {
                    break;
                }
                let target =
                    u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                pos += 4;
                if call_stack.len() < 8 {
                    if let Some(target_off) = rom_ptr_to_offset(target, rom.len()) {
                        call_stack.push(pos);
                        pos = target_off;
                    }
                }
            }
            0xB4 => {
                // Pend - Return from subroutine
                if let Some(ret_pos) = call_stack.pop() {
                    pos = ret_pos;
                } else {
                    break;
                }
            }
            0xB5 => {
                // Rept - Repeat loop
                if pos + 5 > rom.len() {
                    break;
                }
                let _count = rom[pos];
                pos += 1;
                let target =
                    u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                pos += 4;
                if call_stack.len() < 8 {
                    if let Some(target_off) = rom_ptr_to_offset(target, rom.len()) {
                        call_stack.push(pos);
                        pos = target_off;
                    }
                }
            }
            0xB9 => {
                // MemAcc
                pos = pos.saturating_add(3);
            }
            0xBA => {
                // Prio
                if pos < rom.len() {
                    pos += 1;
                }
            }
            0xBB => {
                // Tempo
                if pos < rom.len() {
                    let tempo = rom[pos];
                    pos += 1;
                    let bpm = (tempo as u32).saturating_mul(2).max(1);
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::SetTempo { bpm },
                    });
                }
            }
            0xBC => {
                // Keysh
                if pos < rom.len() {
                    keysh = rom[pos] as i8;
                    pos += 1;
                }
            }
            0xBD => {
                // Voice
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let v = rom[pos] & 0x7F;
                    pos += 1;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ProgramChange {
                            channel,
                            program: v,
                        },
                    });
                }
            }
            0xBE => {
                // Vol
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let vol = rom[pos] & 0x7F;
                    pos += 1;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 7,
                            value: vol,
                        },
                    });
                }
            }
            0xBF => {
                // Pan
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let pan = rom[pos] & 0x7F;
                    pos += 1;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 10,
                            value: pan,
                        },
                    });
                }
            }
            0xC0 => {
                // Bend
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let bend = rom[pos] & 0x7F;
                    pos += 1;
                    let val14 = (bend as u16) << 7;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::PitchBend {
                            channel,
                            value: val14,
                        },
                    });
                }
            }
            0xC1..=0xC3 | 0xC5 | 0xC8 => {
                running_cmd = Some(byte);
                if pos < rom.len() {
                    pos += 1;
                }
            }
            0xC4 => {
                // Mod
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let m = rom[pos] & 0x7F;
                    pos += 1;
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::ControlChange {
                            channel,
                            controller: 1,
                            value: m,
                        },
                    });
                }
            }
            0xCD => {
                running_cmd = Some(byte);
                if pos < rom.len() {
                    let sub = rom[pos];
                    pos += 1;
                    let arg_count = if sub == 0x08 { 3 } else { 1 };
                    for _ in 0..arg_count {
                        if pos < rom.len() && rom[pos] < 0x80 {
                            pos += 1;
                        }
                    }
                }
            }
            0xCE => {
                // Eot
                running_cmd = Some(byte);
                let opt_key = if pos < rom.len() && rom[pos] < 0x80 {
                    let k = rom[pos];
                    pos += 1;
                    Some(k)
                } else {
                    None
                };
                if let Some(k) = opt_key {
                    let nk = (k as i16 + keysh as i16).clamp(0, 127) as u8;
                    active_ties.remove(&nk);
                    events.push(TimedMidiEvent {
                        tick,
                        event: MidiEventKind::NoteOff { channel, key: nk },
                    });
                } else {
                    for &nk in &active_ties {
                        events.push(TimedMidiEvent {
                            tick,
                            event: MidiEventKind::NoteOff { channel, key: nk },
                        });
                    }
                    active_ties.clear();
                }
            }
            0xCF => {
                // Tie
                running_cmd = Some(byte);
                if pos < rom.len() && rom[pos] < 0x80 {
                    last_key = rom[pos];
                    pos += 1;
                    if pos < rom.len() && rom[pos] < 0x80 {
                        last_vel = rom[pos];
                        pos += 1;
                    }
                }
                let nk = (last_key as i16 + keysh as i16).clamp(0, 127) as u8;
                active_ties.insert(nk);
                events.push(TimedMidiEvent {
                    tick,
                    event: MidiEventKind::NoteOn {
                        channel,
                        key: nk,
                        velocity: last_vel,
                    },
                });
            }
            0xD0..=0xFF => {
                // Note
                running_cmd = Some(byte);
                let mut length = CLOCK_TABLE[(byte - 0xCF) as usize];
                if pos < rom.len() && rom[pos] < 0x80 {
                    last_key = rom[pos];
                    pos += 1;
                    if pos < rom.len() && rom[pos] < 0x80 {
                        last_vel = rom[pos];
                        pos += 1;
                        if pos < rom.len() && rom[pos] <= 3 {
                            length = length.saturating_add(rom[pos]);
                            pos += 1;
                        }
                    }
                }
                let nk = (last_key as i16 + keysh as i16).clamp(0, 127) as u8;
                events.push(TimedMidiEvent {
                    tick,
                    event: MidiEventKind::NoteOn {
                        channel,
                        key: nk,
                        velocity: last_vel,
                    },
                });
                events.push(TimedMidiEvent {
                    tick: tick.saturating_add(length as u64),
                    event: MidiEventKind::NoteOff { channel, key: nk },
                });
            }
            _ => {
                // Unknown opcode: advance safely
                break;
            }
        }
    }

    // Flush any pending tied notes
    for &nk in &active_ties {
        events.push(TimedMidiEvent {
            tick,
            event: MidiEventKind::NoteOff { channel, key: nk },
        });
    }

    // Sort events by tick, with priority: SetTempo (0) -> CC (1) -> PC (2) -> PitchBend (3) -> NoteOff (4) -> NoteOn (5)
    events.sort_by(|a, b| {
        if a.tick != b.tick {
            a.tick.cmp(&b.tick)
        } else {
            fn priority(kind: &MidiEventKind) -> u8 {
                match kind {
                    MidiEventKind::SetTempo { .. } => 0,
                    MidiEventKind::ControlChange { .. } => 1,
                    MidiEventKind::ProgramChange { .. } => 2,
                    MidiEventKind::PitchBend { .. } => 3,
                    MidiEventKind::NoteOff { .. } => 4,
                    MidiEventKind::NoteOn { .. } => 5,
                }
            }
            priority(&a.event).cmp(&priority(&b.event))
        }
    });

    Ok(events)
}

/// Encode an unsigned 32-bit integer as a Standard MIDI variable-length quantity (VLQ).
pub fn write_vlq(out: &mut Vec<u8>, val: u32) {
    let _ = formatkit_audio::smf::write_smf_vlq(out, val & formatkit_audio::smf::SMF_MAX_VLQ);
}

fn bpm_to_micros_per_quarter(bpm: u32) -> u32 {
    (60_000_000u64 / u64::from(bpm).max(1)).clamp(1, 0x00FF_FFFF) as u32
}

/// Convert a parsed GBA `m4a` `SongHeader` and its track bytecode into Standard MIDI File Format 1 (`.mid`).
pub fn export_song_to_midi(
    rom: &[u8],
    song_header: &SongHeader,
    song_name: Option<&str>,
) -> Result<Vec<u8>> {
    use formatkit_audio::smf::{
        write_smf, SmfDivision, SmfEvent, SmfFormat, SmfTrack, SmfWriteOptions,
    };

    let track_count = song_header.track_count as usize;
    let mut decompiled_tracks: Vec<Vec<TimedMidiEvent>> = Vec::with_capacity(track_count);
    let mut initial_bpm: Option<u32> = None;

    for (t, &tr_ptr) in song_header.track_ptrs.iter().enumerate() {
        let channel = (t % 16) as u8;
        let events =
            decompile_track_to_midi_events(rom, tr_ptr, channel, 100_000).unwrap_or_default();
        if initial_bpm.is_none() {
            initial_bpm = events.iter().find_map(|ev| match ev.event {
                MidiEventKind::SetTempo { bpm } => Some(bpm),
                _ => None,
            });
        }
        decompiled_tracks.push(events);
    }

    // Track 0: Conductor Track (Sequence name, Time Signature 4/4, Initial Tempo)
    let mut conductor = SmfTrack::new();
    conductor.push(0, SmfEvent::track_name(song_name.unwrap_or("M4A Sound")));
    conductor.push(
        0,
        SmfEvent::TimeSignature {
            numerator: 4,
            denominator_log2: 2,
            clocks_per_click: 24,
            thirty_seconds_per_quarter: 8,
        },
    );
    conductor.push(
        0,
        SmfEvent::Tempo {
            micros_per_quarter: bpm_to_micros_per_quarter(initial_bpm.unwrap_or(120)),
        },
    );

    let mut tracks = Vec::with_capacity(decompiled_tracks.len() + 1);
    tracks.push(conductor);

    // Tracks 1..N: Musical Tracks
    for (t, events) in decompiled_tracks.into_iter().enumerate() {
        let mut track = SmfTrack::new();
        track.push_ranked(0, 0, SmfEvent::track_name(format!("Track {t}")));

        for ev in events {
            let smf_ev = match ev.event {
                MidiEventKind::NoteOn {
                    channel,
                    key,
                    velocity,
                } => SmfEvent::NoteOn {
                    channel: channel & 0x0F,
                    key: key & 0x7F,
                    velocity: velocity & 0x7F,
                },
                MidiEventKind::NoteOff { channel, key } => SmfEvent::NoteOff {
                    channel: channel & 0x0F,
                    key: key & 0x7F,
                    velocity: 0x40,
                },
                MidiEventKind::ProgramChange { channel, program } => SmfEvent::ProgramChange {
                    channel: channel & 0x0F,
                    program: program & 0x7F,
                },
                MidiEventKind::ControlChange {
                    channel,
                    controller,
                    value,
                } => SmfEvent::ControlChange {
                    channel: channel & 0x0F,
                    controller: controller & 0x7F,
                    value: value & 0x7F,
                },
                MidiEventKind::PitchBend { channel, value } => SmfEvent::PitchBend {
                    channel: channel & 0x0F,
                    value: value & 0x3FFF,
                },
                MidiEventKind::SetTempo { bpm } => SmfEvent::Tempo {
                    micros_per_quarter: bpm_to_micros_per_quarter(bpm),
                },
            };
            track.push_ranked(ev.tick, 1, smf_ev);
        }

        tracks.push(track);
    }

    write_smf(
        SmfFormat::MultiTrack,
        SmfDivision::TicksPerQuarter(PPQN),
        &tracks,
        &SmfWriteOptions::default(),
    )
}

/// Comprehensive scan result for GBA Nintendo `m4a` sound engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct M4aEngineScan {
    pub song_table_offset: usize,
    pub song_table_address: u32,
    pub song_count: usize,
    pub playable_song_count: usize,
    pub max_tracks: u8,
    pub voicegroup_count: usize,
    pub directsound_sample_count: usize,
    pub voicegroups: Vec<u32>,
    pub sample_pointers: Vec<u32>,
    /// Detected ARM7TDMI `SoundMainRAM` mixer variant name (via `m4a::detect_mixer_variant`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mixer_variant: Option<String>,
}

/// Returns true if `ptr` falls within GBA EWRAM (`0x0200_0000..0x0204_0000`)
/// or IWRAM (`0x0300_0000..0x0300_8000`).
fn is_gba_ram_ptr(ptr: u32) -> bool {
    (0x0200_0000..0x0204_0000).contains(&ptr) || (0x0300_0000..0x0300_8000).contains(&ptr)
}

/// Returns true if `rom` contains the M4A `SoundMain` magic (`"Smsh"` at a 4-byte
/// aligned offset) or the canonical 49-byte M4A `CLOCK_TABLE`.
fn has_m4a_engine_marker(rom: &[u8]) -> bool {
    has_aligned_smsh(rom) || has_clock_table(rom)
}

fn has_aligned_smsh(rom: &[u8]) -> bool {
    rom.as_chunks::<4>().0.iter().any(|c| c == b"Smsh")
}

fn has_clock_table(rom: &[u8]) -> bool {
    rom.windows(CLOCK_TABLE.len()).any(|w| w == CLOCK_TABLE)
}

/// Returns true if `rom` contains the canonical Thumb `m4aSongNumStart` prologue:
/// `00 b5 00 04 ?? 4? ?? 4? 40 0b 40 18`
/// (`push {lr}; lsl r0, r0, #16; ldr r?, [pc, #imm]; ldr r?, [pc, #imm]; lsr r0, r0, #13; add r0, r0, r1`).
fn has_m4a_song_num_start_prologue(rom: &[u8]) -> bool {
    if rom.len() < 12 {
        return false;
    }
    let limit = rom.len() - 12;
    let mut i = 0usize;
    while i <= limit {
        if rom[i] == 0x00
            && rom[i + 1] == 0xB5
            && rom[i + 2] == 0x00
            && rom[i + 3] == 0x04
            && (rom[i + 5] & 0xF0) == 0x40
            && (rom[i + 7] & 0xF0) == 0x40
            && rom[i + 8] == 0x40
            && rom[i + 9] == 0x0B
            && rom[i + 10] == 0x40
            && rom[i + 11] == 0x18
        {
            return true;
        }
        i += 2;
    }
    false
}

/// Returns true if `rom` links the standard Nintendo M4A SDK via dynamic `MPlayStart`
/// dispatch (empty static `gSongTable`), verified by requiring all three canonical markers:
/// 1. Exact 49-byte `m4a::CLOCK_TABLE`
/// 2. 4-byte-aligned `b"Smsh"` (`SoundMainRAM` magic)
/// 3. Exact Thumb `m4aSongNumStart` prologue
#[must_use]
pub fn has_m4a_dynamic_driver(rom: &[u8]) -> bool {
    has_aligned_smsh(rom) && has_clock_table(rom) && has_m4a_song_num_start_prologue(rom)
}

/// Minimum contiguous `WaveDataHeader` chain length required to accept a sample bank.
const MIN_WAVEDATA_CHAIN_LEN: usize = 8;

/// Maximum `WaveDataHeader::size` accepted by the contiguous chain scanner (2 MiB).
const MAX_WAVEDATA_CHAIN_SIZE: usize = 2 * 1024 * 1024;

/// Exact encoded byte length of a Nintendo M4A/Pokemon Gen 3 4-bit quadratic DPCM sample
/// when the final partial 64-sample block is truncated to `1 + rem / 2` bytes (instead of
/// padding the last block to a full 33 bytes).
#[must_use]
pub const fn dpcm_exact_encoded_len(sample_count: usize) -> usize {
    let full_blocks = sample_count / DPCM_BLOCK_SAMPLES;
    let rem = sample_count % DPCM_BLOCK_SAMPLES;
    let tail = if rem == 0 { 0 } else { 1 + rem / 2 };
    full_blocks * DPCM_BLOCK_BYTES + tail
}

/// Validate a 16-byte M4A `WaveDataHeader` at `off` and return `(exact_payload_len, alt_payload_len)`.
/// For DPCM (`wave_type == 1`), `exact_payload_len` uses exact partial-block truncation (Pokemon Gen 3
/// `aif2pcm` cries) and `alt_payload_len` is `Some(dpcm_encoded_len)` when different.
fn validate_wavedata_chain_header(rom: &[u8], off: usize) -> Option<(usize, Option<usize>)> {
    if off + 16 > rom.len() {
        return None;
    }
    let wave_type = u16::from_le_bytes([rom[off], rom[off + 1]]);
    let stat = rom[off + 2];
    let flags = rom[off + 3];
    let freq = u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
    let loop_start = u32::from_le_bytes([rom[off + 8], rom[off + 9], rom[off + 10], rom[off + 11]]);
    let size = u32::from_le_bytes([rom[off + 12], rom[off + 13], rom[off + 14], rom[off + 15]]);

    if !matches!(wave_type, 0 | 1) || stat != 0 || !matches!(flags, 0x00 | 0x40 | 0xC0) {
        return None;
    }
    if !(4_000 * 1024..=48_000 * 1024).contains(&freq) {
        return None;
    }
    let size_usize = size as usize;
    if !(16..=MAX_WAVEDATA_CHAIN_SIZE).contains(&size_usize) || loop_start > size {
        return None;
    }
    let (payload_len, alt_len) = if wave_type == 1 {
        let exact = dpcm_exact_encoded_len(size_usize);
        let padded = dpcm_encoded_len(size_usize);
        (exact, (padded != exact).then_some(padded))
    } else {
        (size_usize, None)
    };
    if off.checked_add(16)?.checked_add(payload_len)? > rom.len() {
        return None;
    }
    Some((payload_len, alt_len))
}

/// Scan a GBA ROM (or sub-ROM at `base_bus_addr`) for 4-byte-aligned contiguous chains
/// of 16-byte M4A `WaveDataHeader` entries (`>= 8` chained headers).
///
/// Returns deduplicated GBA ROM bus pointers (`base_bus_addr + offset`) to each
/// discovered `WaveDataHeader`.
#[must_use]
pub fn scan_m4a_wavedata_chains(rom: &[u8], base_bus_addr: u32) -> Vec<u32> {
    let rlen = rom.len();
    if rlen < 32 {
        return Vec::new();
    }

    let mut visited = HashSet::new();
    let mut ptrs = Vec::new();
    let mut off = 0usize;

    while off + 32 <= rlen {
        if visited.contains(&off) {
            off += 4;
            continue;
        }
        let Some((first_plen, first_alt)) = validate_wavedata_chain_header(rom, off) else {
            off += 4;
            continue;
        };

        let mut chain = vec![off];
        let mut cur = off;
        let mut cplen = first_plen;
        let mut calt = first_alt;
        loop {
            let mut next_hit = None;
            for plen_try in [Some(cplen), calt].into_iter().flatten() {
                if let Some(end_off) = cur.checked_add(16).and_then(|v| v.checked_add(plen_try)) {
                    let n1 = (end_off + 3) & !3;
                    let n2 = (end_off + 4) & !3;
                    let cands = if n2 != n1 { [n1, n2] } else { [n1, n1] };
                    for &cand in &cands {
                        if cand > cur && !visited.contains(&cand) {
                            if let Some((p2, a2)) = validate_wavedata_chain_header(rom, cand) {
                                next_hit = Some((cand, p2, a2));
                                break;
                            }
                        }
                        if n2 == n1 {
                            break;
                        }
                    }
                    if next_hit.is_some() {
                        break;
                    }
                }
            }
            if let Some((nxt, nxt_plen, nxt_alt)) = next_hit {
                chain.push(nxt);
                cur = nxt;
                cplen = nxt_plen;
                calt = nxt_alt;
            } else {
                break;
            }
        }

        if chain.len() >= MIN_WAVEDATA_CHAIN_LEN {
            for c_off in chain {
                visited.insert(c_off);
                ptrs.push(offset_to_rom_ptr_at(c_off, base_bus_addr));
            }
            let end_advance = (cur + 16 + cplen + 3) & !3;
            off = end_advance.max(off + 4);
        } else {
            off += 4;
        }
    }

    ptrs
}

/// Fallback M4A engine scan for titles that link the Nintendo M4A SDK with an empty static
/// `gSongTable` and dispatch songs/SFX dynamically via `MPlayStart()`.
#[must_use]
pub fn scan_m4a_dynamic_engine(rom: &[u8]) -> Option<M4aEngineScan> {
    if !has_m4a_dynamic_driver(rom) {
        return None;
    }
    let sample_pointers = scan_m4a_wavedata_chains(rom, ROM_BUS_START);
    let directsound_sample_count = sample_pointers.len();
    let mixer_variant = detect_mixer_variant(rom).map(|v| m4a_mixer_variant_name(v).to_string());
    Some(M4aEngineScan {
        song_table_offset: 0,
        song_table_address: 0,
        song_count: 0,
        playable_song_count: 0,
        max_tracks: 0,
        voicegroup_count: 0,
        directsound_sample_count,
        voicegroups: Vec::new(),
        sample_pointers,
        mixer_variant,
    })
}

/// Validate if an offset points to a valid `SongHeader`.
fn validate_song_header_fast(
    rom: &[u8],
    offset: usize,
    allow_ram_vg: bool,
    base_bus_addr: u32,
) -> Option<(u8, u32)> {
    if offset + 8 > rom.len() {
        return None;
    }
    let tracks = rom[offset];
    let vg_ptr = u32::from_le_bytes([
        rom[offset + 4],
        rom[offset + 5],
        rom[offset + 6],
        rom[offset + 7],
    ]);
    if tracks == 0 {
        return Some((0, vg_ptr));
    }
    if tracks > MAX_TRACKS {
        return None;
    }
    let vg_is_rom = rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom.len()).is_some();
    if !vg_is_rom && !(allow_ram_vg && is_gba_ram_ptr(vg_ptr) && (vg_ptr & 3) == 0) {
        return None;
    }
    if offset + 8 + (tracks as usize) * 4 > rom.len() {
        return None;
    }
    for t in 0..tracks as usize {
        let tp = u32::from_le_bytes([
            rom[offset + 8 + t * 4],
            rom[offset + 9 + t * 4],
            rom[offset + 10 + t * 4],
            rom[offset + 11 + t * 4],
        ]);
        let to = rom_ptr_to_offset_at(tp, base_bus_addr, rom.len())?;
        if rom[to] < 0x80 {
            return None;
        }
    }
    // Verify voicegroup starting entry when voicegroup resides in ROM
    if vg_is_rom {
        if let Some(vg_off) = rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom.len()) {
            if vg_off + 12 <= rom.len() {
                let kind = rom[vg_off];
                if !matches!(
                    kind,
                    0x00 | 0x08
                        | 0x10
                        | 0x01
                        | 0x02
                        | 0x03
                        | 0x04
                        | 0x09
                        | 0x0A
                        | 0x0B
                        | 0x0C
                        | 0x40
                        | 0x80
                ) {
                    return None;
                }
            }
        }
    }
    Some((tracks, vg_ptr))
}

/// Measure `(total_songs, playable_songs)` for a candidate song table at `offset`.
fn measure_song_table(
    rom: &[u8],
    offset: usize,
    allow_ram_vg: bool,
    base_bus_addr: u32,
) -> (usize, usize) {
    let rom_len = rom.len();
    let mut curr = offset;
    let mut total_songs = 0usize;
    let mut playable_songs = 0usize;

    while curr + 8 <= rom_len {
        let hdr_ptr = u32::from_le_bytes([rom[curr], rom[curr + 1], rom[curr + 2], rom[curr + 3]]);
        let Some(hdr_off) = rom_ptr_to_offset_at(hdr_ptr, base_bus_addr, rom_len) else {
            break;
        };
        let Some((tracks, _)) =
            validate_song_header_fast(rom, hdr_off, allow_ram_vg, base_bus_addr)
        else {
            break;
        };
        total_songs += 1;
        if tracks > 0 {
            playable_songs += 1;
        }
        curr += 8;
    }

    (total_songs, playable_songs)
}

/// Validate a literal-pool ROM pointer as a candidate M4A song table and record it if playable.
fn push_code_table_candidate(
    rom: &[u8],
    ptr: u32,
    allow_ram_vg_fallback: bool,
    base_bus_addr: u32,
    seen: &mut HashSet<usize>,
    out: &mut Vec<(usize, usize, usize, bool)>,
) {
    let rom_len = rom.len();
    let Some(off) = rom_ptr_to_offset_at(ptr, base_bus_addr, rom_len) else {
        return;
    };
    if (off & 3) != 0 || off + 8 > rom_len || !seen.insert(off) {
        return;
    }

    let (total, playable) = measure_song_table(rom, off, false, base_bus_addr);
    if playable >= 1 {
        out.push((off, total, playable, false));
        return;
    }

    if allow_ram_vg_fallback {
        let (total_ram, playable_ram) = measure_song_table(rom, off, true, base_bus_addr);
        if playable_ram >= 1 {
            out.push((off, total_ram, playable_ram, true));
        }
    }
}

/// Decode any Thumb `LDR r0..r7, [pc, #imm8*4]` instructions in `rom[start..end]` and evaluate
/// their resolved literal-pool pointers as candidate song tables.
fn collect_thumb_pc_rel_candidates(
    rom: &[u8],
    start: usize,
    end: usize,
    allow_ram_vg_fallback: bool,
    base_bus_addr: u32,
    seen: &mut HashSet<usize>,
    out: &mut Vec<(usize, usize, usize, bool)>,
) {
    let rom_len = rom.len();
    let limit = min(end, rom_len.saturating_sub(2));
    for pc in (start..limit).step_by(2) {
        let insn = u16::from_le_bytes([rom[pc], rom[pc + 1]]);
        if (insn & 0xF800) == 0x4800 {
            let imm = ((insn & 0x00FF) as usize) * 4;
            let lit = ((pc + 4) & !3) + imm;
            if lit + 4 <= rom_len {
                let ptr = u32::from_le_bytes([rom[lit], rom[lit + 1], rom[lit + 2], rom[lit + 3]]);
                push_code_table_candidate(
                    rom,
                    ptr,
                    allow_ram_vg_fallback,
                    base_bus_addr,
                    seen,
                    out,
                );
            }
        }
    }
}

/// Scan a GBA ROM image for the Nintendo `m4a` / Sappy sound engine, locating the
/// master `SongTable`, referenced voicegroups, track counts, and DirectSound sample headers.
pub fn scan_m4a_engine(rom: &[u8]) -> Option<M4aEngineScan> {
    scan_m4a_engine_with_base(rom, ROM_BUS_START)
}

/// Scan a GBA ROM (or statically re-linked multi-cart sub-ROM mapped at `base_bus_addr`)
/// for the Nintendo `m4a` sound engine.
pub fn scan_m4a_engine_with_base(rom: &[u8], base_bus_addr: u32) -> Option<M4aEngineScan> {
    let rom_len = rom.len();
    if rom_len < 0x1000 {
        return None;
    }

    let has_marker = has_m4a_engine_marker(rom);
    let mut seen_code_offsets = HashSet::new();
    // (offset, total_songs, playable_songs, allow_ram_vg)
    let mut code_candidates: Vec<(usize, usize, usize, bool)> = Vec::new();

    // 1a. Thumb `m4aSongNumStart` / `SelectSong` signature scan:
    //   Variant 1: `LSL r0, r0, #16` (0x0400) followed within 24 bytes by either:
    //     - `LSR r0, r0, #13` (0x0B40) + `ADD r0, r0, r1/r2/r3` (0x1840 / 0x1880 / 0x18C0)
    //     - `LSL r0, r3, #3; ADD r1, r0, r1` (0x00D8, 0x1841)
    //   Variant 2: direct `LSL r0, r0, #3` (0x00C0) + `ADD r0, r0, r1/r2/r3` + `LDRH r?, [r0, #4]`
    for i in (0..rom_len.saturating_sub(48)).step_by(2) {
        let w0 = u16::from_le_bytes([rom[i], rom[i + 1]]);
        if w0 == 0x0400 {
            let window = &rom[i..i + 24];
            let has_sub = window.windows(4).any(|w| {
                let a = u16::from_le_bytes([w[0], w[1]]);
                let b = u16::from_le_bytes([w[2], w[3]]);
                (a == 0x0B40 && (b & 0xFF3F) == 0x1800 && (b & 0x00C0) != 0)
                    || (a == 0x00D8 && b == 0x1841)
            });
            if has_sub {
                // Evaluate decoded Thumb PC-relative loads (handles relocated literal pools up to +1020 bytes)
                collect_thumb_pc_rel_candidates(
                    rom,
                    i,
                    i + 24,
                    has_marker,
                    base_bus_addr,
                    &mut seen_code_offsets,
                    &mut code_candidates,
                );
                // Also scan 4-byte aligned literal pool in the following 80 bytes
                let lit_start = (i + 3) & !3;
                for lit in (lit_start..min(rom_len.saturating_sub(3), i + 80)).step_by(4) {
                    let ptr =
                        u32::from_le_bytes([rom[lit], rom[lit + 1], rom[lit + 2], rom[lit + 3]]);
                    push_code_table_candidate(
                        rom,
                        ptr,
                        has_marker,
                        base_bus_addr,
                        &mut seen_code_offsets,
                        &mut code_candidates,
                    );
                }
            }
        } else if w0 == 0x00C0 {
            let w1 = u16::from_le_bytes([rom[i + 2], rom[i + 3]]);
            if (w1 & 0xFF3F) == 0x1800 && (w1 & 0x00C0) != 0 {
                let tail = &rom[i + 4..min(rom_len, i + 16)];
                let has_ldrh_group = tail
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .any(|&c| (u16::from_le_bytes(c) & 0xFFF8) == 0x8880);
                if has_ldrh_group {
                    let scan_start = i.saturating_sub(12);
                    collect_thumb_pc_rel_candidates(
                        rom,
                        scan_start,
                        i + 16,
                        has_marker,
                        base_bus_addr,
                        &mut seen_code_offsets,
                        &mut code_candidates,
                    );
                }
            }
        }
    }

    // 1b. ARM-mode `m4aSongNumStart` / `SelectSong` signature scan:
    //   `ADD r0, r1/r2/r3, r0, LSL #3` (0xE0810180 / 0xE0820180 / 0xE0830180)
    //   preceded within 32 bytes by ARM PC-relative `LDR r1/r2/r3, [pc, #±imm12]`.
    for i in (0..rom_len.saturating_sub(16)).step_by(4) {
        let insn = u32::from_le_bytes([rom[i], rom[i + 1], rom[i + 2], rom[i + 3]]);
        if matches!(insn, 0xE081_0180 | 0xE082_0180 | 0xE083_0180) {
            let start = i.saturating_sub(32);
            for pc in (start..i).step_by(4) {
                let ldr = u32::from_le_bytes([rom[pc], rom[pc + 1], rom[pc + 2], rom[pc + 3]]);
                let is_pc_ldr = (ldr & 0x0F7F_0000) == 0x051F_0000;
                if is_pc_ldr {
                    let add = (ldr & 0x0080_0000) != 0;
                    let imm = (ldr & 0x0FFF) as usize;
                    let base = pc + 8;
                    let lit = if add {
                        base.checked_add(imm)
                    } else {
                        base.checked_sub(imm)
                    };
                    if let Some(lit_off) = lit {
                        if lit_off + 4 <= rom_len {
                            let ptr = u32::from_le_bytes([
                                rom[lit_off],
                                rom[lit_off + 1],
                                rom[lit_off + 2],
                                rom[lit_off + 3],
                            ]);
                            push_code_table_candidate(
                                rom,
                                ptr,
                                has_marker,
                                base_bus_addr,
                                &mut seen_code_offsets,
                                &mut code_candidates,
                            );
                        }
                    }
                }
            }
        }
    }

    // 2. Structural pointer table scan (fallback when code signature is absent)
    let mut best_choice: Option<(usize, bool)> = None;
    if !code_candidates.is_empty() {
        code_candidates.sort_by_key(|a| std::cmp::Reverse((a.2, a.1)));
        best_choice = code_candidates.first().map(|c| (c.0, c.3));
    }

    let (best_offset, best_allow_ram_vg) = if let Some(choice) = best_choice {
        choice
    } else {
        let confirmed_m4a = has_aligned_smsh(rom) && has_clock_table(rom);
        let min_total = if confirmed_m4a { 2 } else { 8 };
        let min_playable = if confirmed_m4a { 1 } else { 5 };

        let mut candidates: Vec<(usize, usize, usize)> = Vec::new(); // (offset, total_songs, playable_songs)
                                                                     // Scan each 8-byte-entry alignment parity (0 mod 8 and 4 mod 8) in O(N) time,
                                                                     // advancing past failed long runs so crafted pointer tables cannot trigger O(N²) rescans.
        for parity in [0usize, 4usize] {
            let mut i = parity;
            while i < rom_len.saturating_sub(64) {
                let mut curr = i;
                let mut total_songs = 0;
                let mut playable_songs = 0;
                let mut valid_groups = true;

                while curr + 8 <= rom_len {
                    let hdr_ptr = u32::from_le_bytes([
                        rom[curr],
                        rom[curr + 1],
                        rom[curr + 2],
                        rom[curr + 3],
                    ]);
                    if let Some(hdr_off) = rom_ptr_to_offset_at(hdr_ptr, base_bus_addr, rom_len) {
                        if let Some((tracks, _)) =
                            validate_song_header_fast(rom, hdr_off, false, base_bus_addr)
                        {
                            if confirmed_m4a && total_songs < 4 {
                                let g0 = u16::from_le_bytes([rom[curr + 4], rom[curr + 5]]);
                                let g1 = u16::from_le_bytes([rom[curr + 6], rom[curr + 7]]);
                                if g0 != g1 || g0 >= 32 {
                                    valid_groups = false;
                                }
                            }
                            total_songs += 1;
                            if tracks > 0 {
                                playable_songs += 1;
                            }
                            curr += 8;
                            continue;
                        }
                    }
                    break;
                }

                if total_songs >= min_total
                    && playable_songs >= min_playable
                    && (!confirmed_m4a || total_songs >= 8 || valid_groups)
                {
                    candidates.push((i, total_songs, playable_songs));
                    i = curr;
                } else if curr > i && total_songs >= 8 {
                    // Long run failed only due to playable_songs < min_playable;
                    // no suffix of [i, curr) can have more playable songs.
                    i = curr;
                } else {
                    i += 8;
                }
            }
        }

        candidates.sort_by_key(|a| std::cmp::Reverse((a.2, a.1)));
        match candidates.first() {
            Some(c) => (c.0, false),
            None => {
                if has_clock_table(rom) && !has_aligned_smsh(rom) {
                    return scan_m4a_stride4_pointer_vg(rom, base_bus_addr);
                }
                return None;
            }
        }
    };

    // Analyze full song table at best_offset
    let mut curr = best_offset;
    let mut song_count = 0;
    let mut playable_song_count = 0;
    let mut max_tracks: u8 = 0;
    let mut voicegroups_set = HashSet::new();
    let mut voicegroups = Vec::new();

    while curr + 8 <= rom_len {
        let hdr_ptr = u32::from_le_bytes([rom[curr], rom[curr + 1], rom[curr + 2], rom[curr + 3]]);
        let hdr_off = match rom_ptr_to_offset_at(hdr_ptr, base_bus_addr, rom_len) {
            Some(o) => o,
            None => break,
        };
        let (tracks, vg_ptr) =
            match validate_song_header_fast(rom, hdr_off, best_allow_ram_vg, base_bus_addr) {
                Some(res) => res,
                None => break,
            };

        song_count += 1;
        if tracks > 0 {
            playable_song_count += 1;
            max_tracks = max_tracks.max(tracks);
            if rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom_len).is_some()
                && voicegroups_set.insert(vg_ptr)
            {
                voicegroups.push(vg_ptr);
            }
        }
        curr += 8;
    }

    // Collect all DirectSound samples referenced across voicegroups
    let mut sample_pointers_set = HashSet::new();
    let mut sample_pointers = Vec::new();

    for &vg_ptr in &voicegroups {
        let samples = collect_voicegroup_sample_pointers_with_base(rom, vg_ptr, base_bus_addr);
        for s_ptr in samples {
            if sample_pointers_set.insert(s_ptr) {
                sample_pointers.push(s_ptr);
            }
        }
    }

    if sample_pointers.is_empty() && has_clock_table(rom) && !has_aligned_smsh(rom) {
        if let Some(alt) = scan_m4a_stride4_pointer_vg(rom, base_bus_addr) {
            return Some(alt);
        }
    }

    let mixer_variant = detect_mixer_variant(rom).map(|v| m4a_mixer_variant_name(v).to_string());

    Some(M4aEngineScan {
        song_table_offset: best_offset,
        song_table_address: offset_to_rom_ptr_at(best_offset, base_bus_addr),
        song_count,
        playable_song_count,
        max_tracks,
        voicegroup_count: voicegroups.len(),
        directsound_sample_count: sample_pointers.len(),
        voicegroups,
        sample_pointers,
        mixer_variant,
    })
}

fn min(a: usize, b: usize) -> usize {
    if a < b {
        a
    } else {
        b
    }
}

/// Validate a `SongHeader` referenced by a stride-4 pointer-table VG engine.
fn validate_stride4_song_header(
    rom: &[u8],
    offset: usize,
    base_bus_addr: u32,
) -> Option<(u8, u32)> {
    if offset + 8 > rom.len() || (offset & 3) != 0 {
        return None;
    }
    let tracks = rom[offset];
    let vg_ptr = u32::from_le_bytes([
        rom[offset + 4],
        rom[offset + 5],
        rom[offset + 6],
        rom[offset + 7],
    ]);
    if tracks == 0 || tracks > MAX_TRACKS {
        return None;
    }
    let vg_off = rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom.len())?;
    if (vg_off & 3) != 0 || vg_off + 128 * 4 > rom.len() {
        return None;
    }
    if offset + 8 + (tracks as usize) * 4 > rom.len() {
        return None;
    }
    for t in 0..tracks as usize {
        let tp = u32::from_le_bytes([
            rom[offset + 8 + t * 4],
            rom[offset + 9 + t * 4],
            rom[offset + 10 + t * 4],
            rom[offset + 11 + t * 4],
        ]);
        rom_ptr_to_offset_at(tp, base_bus_addr, rom.len())?;
    }
    Some((tracks, vg_ptr))
}

/// Fallback scanner for M4A-derived engines that link `CLOCK_TABLE` without an aligned
/// `"Smsh"` marker, storing songs in a stride-4 `SongHeader*` pointer array whose
/// voicegroups are 128×4-byte pointer tables referencing 24-byte instrument structs
/// (`+0x14` `WaveDataHeader*`, or nested sub-tables at `+0x0C` / `+0x10` when `+0x14 == 0`).
fn scan_m4a_stride4_pointer_vg(rom: &[u8], base_bus_addr: u32) -> Option<M4aEngineScan> {
    let rom_len = rom.len();
    let mut best_off = 0usize;
    let mut best_count = 0usize;

    let mut off = 0usize;
    while off + 32 <= rom_len {
        let mut cur = off;
        let mut count = 0usize;
        while cur + 4 <= rom_len {
            let hdr_ptr = u32::from_le_bytes([rom[cur], rom[cur + 1], rom[cur + 2], rom[cur + 3]]);
            let Some(hdr_off) = rom_ptr_to_offset_at(hdr_ptr, base_bus_addr, rom_len) else {
                break;
            };
            if validate_stride4_song_header(rom, hdr_off, base_bus_addr).is_none() {
                break;
            }
            count += 1;
            cur += 4;
        }
        if count >= 8 && count > best_count {
            best_off = off;
            best_count = count;
        }
        off = if cur > off { cur } else { off + 4 };
    }

    if best_count < 8 {
        return None;
    }

    let mut max_tracks: u8 = 0;
    let mut voicegroups_set = HashSet::new();
    let mut voicegroups = Vec::new();
    for i in 0..best_count {
        let pos = best_off + i * 4;
        let hdr_ptr = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
        if let Some(hdr_off) = rom_ptr_to_offset_at(hdr_ptr, base_bus_addr, rom_len) {
            if let Some((tracks, vg_ptr)) =
                validate_stride4_song_header(rom, hdr_off, base_bus_addr)
            {
                max_tracks = max_tracks.max(tracks);
                if voicegroups_set.insert(vg_ptr) {
                    voicegroups.push(vg_ptr);
                }
            }
        }
    }

    let mut visited_vgs = HashSet::new();
    let mut worklist: Vec<u32> = voicegroups.clone();
    let mut sample_pointers_set = HashSet::new();
    let mut sample_pointers = Vec::new();

    while let Some(vg_ptr) = worklist.pop() {
        if !visited_vgs.insert(vg_ptr) {
            continue;
        }
        let Some(vg_off) = rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom_len) else {
            continue;
        };
        if (vg_off & 3) != 0 || vg_off + 128 * 4 > rom_len {
            continue;
        }
        for i in 0..128 {
            let p_off = vg_off + i * 4;
            let inst_ptr =
                u32::from_le_bytes([rom[p_off], rom[p_off + 1], rom[p_off + 2], rom[p_off + 3]]);
            let Some(inst_off) = rom_ptr_to_offset_at(inst_ptr, base_bus_addr, rom_len) else {
                continue;
            };
            if (inst_off & 3) != 0 || inst_off + 24 > rom_len {
                continue;
            }
            let wave_ptr = u32::from_le_bytes([
                rom[inst_off + 0x14],
                rom[inst_off + 0x15],
                rom[inst_off + 0x16],
                rom[inst_off + 0x17],
            ]);
            if wave_ptr == 0 {
                for sub_disp in [0x0Cusize, 0x10usize] {
                    let sub_ptr = u32::from_le_bytes([
                        rom[inst_off + sub_disp],
                        rom[inst_off + sub_disp + 1],
                        rom[inst_off + sub_disp + 2],
                        rom[inst_off + sub_disp + 3],
                    ]);
                    if rom_ptr_to_offset_at(sub_ptr, base_bus_addr, rom_len).is_some()
                        && (sub_ptr & 3) == 0
                        && !visited_vgs.contains(&sub_ptr)
                    {
                        worklist.push(sub_ptr);
                    }
                }
                continue;
            }
            let Some(wave_off) = rom_ptr_to_offset_at(wave_ptr, base_bus_addr, rom_len) else {
                continue;
            };
            if (wave_off & 3) != 0 || wave_off + 16 > rom_len {
                continue;
            }
            let wave_type = u16::from_le_bytes([rom[wave_off], rom[wave_off + 1]]);
            let stat = rom[wave_off + 2];
            let size = u32::from_le_bytes([
                rom[wave_off + 12],
                rom[wave_off + 13],
                rom[wave_off + 14],
                rom[wave_off + 15],
            ]) as usize;
            if !matches!(wave_type, 0 | 1)
                || stat != 0
                || size == 0
                || size > MAX_WAVEDATA_CHAIN_SIZE
            {
                continue;
            }
            let plen = if wave_type == 1 {
                dpcm_encoded_len(size)
            } else {
                size
            };
            if wave_off
                .checked_add(16)
                .and_then(|v| v.checked_add(plen))
                .is_some_and(|end| end <= rom_len)
                && sample_pointers_set.insert(wave_ptr)
            {
                sample_pointers.push(wave_ptr);
            }
        }
    }

    if sample_pointers.is_empty() {
        return None;
    }

    let mixer_variant = detect_mixer_variant(rom).map(|v| m4a_mixer_variant_name(v).to_string());
    Some(M4aEngineScan {
        song_table_offset: best_off,
        song_table_address: offset_to_rom_ptr_at(best_off, base_bus_addr),
        song_count: best_count,
        playable_song_count: best_count,
        max_tracks,
        voicegroup_count: voicegroups.len(),
        directsound_sample_count: sample_pointers.len(),
        voicegroups,
        sample_pointers,
        mixer_variant,
    })
}

/// Iteratively collect unique DirectSound sample ROM pointers referenced by `voicegroup_ptr`.
///
/// Uses an explicit worklist and visited set so cyclic or deeply nested voicegroups
/// can never overflow the call stack.
pub fn collect_voicegroup_sample_pointers(rom: &[u8], voicegroup_ptr: u32) -> Vec<u32> {
    collect_voicegroup_sample_pointers_with_base(rom, voicegroup_ptr, ROM_BUS_START)
}

/// Iteratively collect unique DirectSound sample ROM pointers referenced by `voicegroup_ptr`
/// within a ROM (or statically re-linked multi-cart sub-ROM) mapped at `base_bus_addr`.
pub fn collect_voicegroup_sample_pointers_with_base(
    rom: &[u8],
    voicegroup_ptr: u32,
    base_bus_addr: u32,
) -> Vec<u32> {
    let mut visited = HashSet::new();
    let mut seen_samples = HashSet::new();
    let mut out = Vec::new();
    let mut worklist = vec![voicegroup_ptr];

    while let Some(vg_ptr) = worklist.pop() {
        if !visited.insert(vg_ptr) {
            continue;
        }
        let Some(vg_off) = rom_ptr_to_offset_at(vg_ptr, base_bus_addr, rom.len()) else {
            continue;
        };

        let mut child_vgs = Vec::new();
        for i in 0..128 {
            let entry_off = vg_off + i * VOICE_ENTRY_SIZE;
            if entry_off + VOICE_ENTRY_SIZE > rom.len() {
                break;
            }
            let kind = VoiceKind::from_raw(rom[entry_off]);
            let data_ptr = u32::from_le_bytes([
                rom[entry_off + 4],
                rom[entry_off + 5],
                rom[entry_off + 6],
                rom[entry_off + 7],
            ]);

            let is_directsound_or_dpcm = kind.is_directsound()
                || matches!(kind, VoiceKind::Unknown(raw) if (raw & 0x20) != 0 && (raw & 0x07) == 0);

            if is_directsound_or_dpcm {
                if let Some(wav_off) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, rom.len()) {
                    if let Ok(view) = M4aSampleView::from_wavdata_bytes(&rom[wav_off..]) {
                        let h = view.header;
                        if (h.wave_type == 0 || h.wave_type == 1)
                            && h.stat == 0
                            && (h.flags == 0 || h.flags == 0x40 || h.flags == 0xC0)
                            && seen_samples.insert(data_ptr)
                        {
                            out.push(data_ptr);
                        }
                    }
                }
            } else if matches!(kind, VoiceKind::Keysplit | VoiceKind::Drumkit)
                && rom_ptr_to_offset_at(data_ptr, base_bus_addr, rom.len()).is_some()
                && !visited.contains(&data_ptr)
            {
                child_vgs.push(data_ptr);
            }
        }

        // Push children in reverse order to preserve depth-first traversal order
        for child_ptr in child_vgs.into_iter().rev() {
            worklist.push(child_ptr);
        }
    }

    out
}

/// Extract all DirectSound samples from a voicegroup as clean 16-bit uncompressed WAV files.
///
/// Automatically decodes Pokemon Gen 3 4-bit quadratic DPCM samples (`wave_type != 0`)
/// as well as standard uncompressed 8-bit signed PCM samples.
pub fn extract_voicegroup_samples_wav16(
    rom: &[u8],
    voicegroup_ptr: u32,
) -> Result<Vec<(u32, WaveDataHeader, Vec<u8>)>> {
    let pointers = collect_voicegroup_sample_pointers(rom, voicegroup_ptr);
    let mut results = Vec::with_capacity(pointers.len());

    for ptr in pointers {
        if let Some(off) = rom_ptr_to_offset(ptr, rom.len()) {
            if let Ok((hdr, pcm_i8)) = extract_pcm_i8(&rom[off..], 1_000_000) {
                let rate = hdr.base_sample_rate_hz().max(1);
                if let Ok(wav_bytes) = encode_wav_i16_mono(rate, &pcm_i8) {
                    results.push((ptr, hdr, wav_bytes));
                }
            }
        }
    }

    Ok(results)
}

/// Verified ROM byte extents for M4A/Sappy song headers, bytecode sequence tracks,
/// voicegroups, keysplit tables, and programmable PSG wave RAM buffers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct M4aSongGraphExtents {
    /// `(rom_offset, byte_len)` for each unique valid `SongHeader` (`8 + track_count * 4`).
    pub song_headers: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each unique M4A bytecode track or `PATT` subroutine.
    pub sequences: Vec<(usize, usize)>,
    /// `(rom_offset, byte_len)` for each unique M4A 12-byte-entry voicegroup.
    pub voicegroups: Vec<(usize, usize)>,
    /// `(rom_offset, 128)` for each unique 128-byte Keysplit key-mapping table.
    pub keysplit_tables: Vec<(usize, usize)>,
    /// `(rom_offset, 16)` for each unique 16-byte PSG Wave RAM buffer (`VoiceKind::Wave`).
    pub wave_ram_buffers: Vec<(usize, usize)>,
}

/// Maximum number of M4A bytecode events decoded when measuring one sequence track/subroutine.
const MAX_M4A_SEQUENCE_EVENTS: usize = 65_536;

/// Minimum ROM file offset for M4A data structures (never inside the 192-byte GBA ROM header).
const M4A_MIN_DATA_OFFSET: usize = 0xC0;

/// Returns `true` if `vtype` is a valid Nintendo M4A/Sappy 12-byte `ToneData` voice type byte.
#[inline]
const fn is_valid_m4a_voice_type(vtype: u8) -> bool {
    matches!(
        vtype,
        0x00 | 0x08
            | 0x10
            | 0x18
            | 0x20
            | 0x28
            | 0x30
            | 0x38
            | 0x01
            | 0x02
            | 0x03
            | 0x04
            | 0x09
            | 0x0A
            | 0x0B
            | 0x0C
            | 0x40
            | 0x80
    )
}

/// Result of scanning a single M4A/Sappy sequence track or `PATT` subroutine.
struct ScannedM4aSequence {
    end: usize,
    patts: Vec<usize>,
    gotos: Vec<usize>,
}

/// Measure the exact byte length of a single M4A/Sappy sequence track or `PATT` subroutine
/// starting at `offset`.
///
/// When `stop_on_pend` is `false` (top-level song track or `GOTO` continuation), `0xB4`
/// (`PEND`) is a no-op when `patternLevel == 0` in Nintendo's `mid2agb`/M4A runtime, so
/// scanning continues past inline `PEND` markers (preserving running status) until `0xB1`
/// (`FINE`) or `0xB2` (`GOTO <ptr>` with optional trailing `0xB1`).
/// When `stop_on_pend` is `true` (standalone `0xB3 PATT` subroutine), scanning terminates at
/// `0xB4` (`PEND`), `0xB1` (`FINE`), or `0xB2` (`GOTO <ptr>` with optional trailing `0xB1`).
fn scan_m4a_sequence_extent(
    rom: &[u8],
    offset: usize,
    base_bus_addr: u32,
    stop_on_pend: bool,
) -> Option<ScannedM4aSequence> {
    let n = rom.len();
    if offset < M4A_MIN_DATA_OFFSET || offset >= n {
        return None;
    }
    let mut pos = offset;
    let mut running: Option<u8> = None;
    let mut patts = Vec::new();
    let mut gotos = Vec::new();
    let mut events = 0usize;

    while pos < n && events < MAX_M4A_SEQUENCE_EVENTS {
        let b = rom[pos];
        pos += 1;
        events += 1;

        if b < 0x80 {
            let cmd = running?;
            match cmd {
                0xBA..=0xC5 | 0xC8 => {}
                0xCD => {
                    let cnt = if b == 0x08 { 3 } else { 1 };
                    for _ in 0..cnt {
                        if pos < n && rom[pos] < 0x80 {
                            pos += 1;
                        }
                    }
                }
                0xCE => {}
                0xCF => {
                    if pos < n && rom[pos] < 0x80 {
                        pos += 1;
                    }
                }
                0xD0..=0xFF => {
                    if pos < n && rom[pos] < 0x80 {
                        pos += 1;
                        if pos < n && rom[pos] <= 3 {
                            pos += 1;
                        }
                    }
                }
                _ => return None,
            }
            continue;
        }

        match b {
            0x80..=0xB0 => {}
            0xB1 => {
                return Some(ScannedM4aSequence {
                    end: pos,
                    patts,
                    gotos,
                });
            }
            0xB4 => {
                if stop_on_pend {
                    return Some(ScannedM4aSequence {
                        end: pos,
                        patts,
                        gotos,
                    });
                }
            }
            0xB2 => {
                if pos + 4 > n {
                    return None;
                }
                let ptr = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                let target = rom_ptr_to_offset_at(ptr, base_bus_addr, n)?;
                if target < M4A_MIN_DATA_OFFSET {
                    return None;
                }
                pos += 4;
                // Standard `mid2agb` looping track epilogue: `GOTO <loop_target>; FINE` (`0xB1`).
                if pos < n && rom[pos] == 0xB1 {
                    pos += 1;
                }
                gotos.push(target);
                return Some(ScannedM4aSequence {
                    end: pos,
                    patts,
                    gotos,
                });
            }
            0xB3 => {
                if pos + 4 > n {
                    return None;
                }
                let ptr = u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                let target = rom_ptr_to_offset_at(ptr, base_bus_addr, n)?;
                if target < M4A_MIN_DATA_OFFSET {
                    return None;
                }
                pos += 4;
                patts.push(target);
            }
            0xB5 => {
                if pos + 5 > n {
                    return None;
                }
                let ptr = u32::from_le_bytes([
                    rom[pos + 1],
                    rom[pos + 2],
                    rom[pos + 3],
                    rom[pos + 4],
                ]);
                let target = rom_ptr_to_offset_at(ptr, base_bus_addr, n)?;
                if target < M4A_MIN_DATA_OFFSET {
                    return None;
                }
                pos += 5;
            }
            0xB9 => {
                if pos + 3 > n {
                    return None;
                }
                let op = rom[pos];
                pos += 3;
                if (6..=11).contains(&op) {
                    if pos + 4 > n {
                        return None;
                    }
                    let ptr =
                        u32::from_le_bytes([rom[pos], rom[pos + 1], rom[pos + 2], rom[pos + 3]]);
                    let target = rom_ptr_to_offset_at(ptr, base_bus_addr, n)?;
                    if target < M4A_MIN_DATA_OFFSET {
                        return None;
                    }
                    pos += 4;
                    gotos.push(target);
                }
            }
            0xBA..=0xC5 | 0xC8 => {
                if pos + 1 > n {
                    return None;
                }
                pos += 1;
                running = Some(b);
            }
            0xCD => {
                if pos + 1 > n {
                    return None;
                }
                let sub = rom[pos];
                pos += 1;
                let cnt = if sub == 0x08 { 3 } else { 1 };
                for _ in 0..cnt {
                    if pos < n && rom[pos] < 0x80 {
                        pos += 1;
                    }
                }
                running = Some(0xCD);
            }
            0xCE => {
                if pos < n && rom[pos] < 0x80 {
                    pos += 1;
                }
                running = Some(0xCE);
            }
            0xCF => {
                if pos < n && rom[pos] < 0x80 {
                    pos += 1;
                    if pos < n && rom[pos] < 0x80 {
                        pos += 1;
                    }
                }
                running = Some(0xCF);
            }
            0xD0..=0xFF => {
                if pos < n && rom[pos] < 0x80 {
                    pos += 1;
                    if pos < n && rom[pos] < 0x80 {
                        pos += 1;
                        if pos < n && rom[pos] <= 3 {
                            pos += 1;
                        }
                    }
                }
                running = Some(b);
            }
            _ => return None,
        }
    }

    None
}

/// Measure the exact byte length of a standalone or sandwiched M4A sequence track starting
/// at `offset` (falling through inline `0xB4` `PEND` markers to `0xB1`/`0xB2 [0xB1]`, with
/// fallback to standalone `0xB4` `PEND` subroutine termination).
pub fn scan_m4a_sequence_len(rom: &[u8], offset: usize, base_bus_addr: u32) -> Option<usize> {
    if let Some(scanned) = scan_m4a_sequence_extent(rom, offset, base_bus_addr, false) {
        if scanned.end > offset {
            return Some(scanned.end - offset);
        }
    }
    if let Some(scanned) = scan_m4a_sequence_extent(rom, offset, base_bus_addr, true) {
        if scanned.end > offset {
            return Some(scanned.end - offset);
        }
    }
    None
}

/// Two-phase traversal of M4A song tracks (`stop_on_pend = false`) and `0xB3 PATT`
/// subroutines (`stop_on_pend = true`), following `0xB2 GOTO` jump targets and skipping
/// targets already covered inside an emitted track extent.
fn traverse_m4a_sequences(
    rom: &[u8],
    base_bus_addr: u32,
    mut track_worklist: Vec<usize>,
    out_sequences: &mut Vec<(usize, usize)>,
) {
    let mut seen_trk: HashSet<usize> = HashSet::new();
    let mut seen_patt: HashSet<usize> = HashSet::new();
    let mut patt_worklist: Vec<usize> = Vec::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();

    let is_covered = |off: usize, intervals: &[(usize, usize)]| -> bool {
        intervals.iter().any(|&(s, e)| off >= s && off < e)
    };

    loop {
        let mut progressed = false;

        // Phase 1: top-level tracks and `0xB2 GOTO` targets (fall through inline `0xB4 PEND`).
        while let Some(cur) = track_worklist.pop() {
            if !seen_trk.insert(cur) || is_covered(cur, &covered) {
                continue;
            }
            let scanned = scan_m4a_sequence_extent(rom, cur, base_bus_addr, false)
                .or_else(|| scan_m4a_sequence_extent(rom, cur, base_bus_addr, true));
            if let Some(s) = scanned {
                if s.end > cur {
                    progressed = true;
                    out_sequences.push((cur, s.end - cur));
                    covered.push((cur, s.end));
                }
                for po in s.patts {
                    if !seen_patt.contains(&po) && !is_covered(po, &covered) {
                        patt_worklist.push(po);
                    }
                }
                for go in s.gotos {
                    if !(cur..s.end).contains(&go)
                        && !seen_trk.contains(&go)
                        && !is_covered(go, &covered)
                    {
                        track_worklist.push(go);
                    }
                }
            }
        }

        // Phase 2: out-of-line `0xB3 PATT` subroutines (stop at `0xB4 PEND`).
        while let Some(cur) = patt_worklist.pop() {
            if !seen_patt.insert(cur) || is_covered(cur, &covered) {
                continue;
            }
            if let Some(s) = scan_m4a_sequence_extent(rom, cur, base_bus_addr, true) {
                if s.end > cur {
                    progressed = true;
                    out_sequences.push((cur, s.end - cur));
                    covered.push((cur, s.end));
                }
                for po in s.patts {
                    if !seen_patt.contains(&po) && !is_covered(po, &covered) {
                        patt_worklist.push(po);
                    }
                }
                for go in s.gotos {
                    if !(cur..s.end).contains(&go)
                        && !seen_trk.contains(&go)
                        && !is_covered(go, &covered)
                    {
                        track_worklist.push(go);
                    }
                }
            }
        }

        if track_worklist.is_empty() && patt_worklist.is_empty() {
            break;
        }
        if !progressed {
            break;
        }
    }
}

/// Validate that `slice` is a well-formed M4A `SongHeader` (`8 + track_count * 4` bytes).
pub fn validate_m4a_song_header_slice(slice: &[u8]) -> Result<()> {
    if slice.len() < 12 || !(slice.len() - 8).is_multiple_of(4) {
        return Err(Error::InvalidField {
            what: "m4a_song_header_len",
            value: slice.len() as u64,
        });
    }
    let track_count = slice[0] as usize;
    if !(1..=16).contains(&track_count) || slice.len() != 8 + track_count * 4 {
        return Err(Error::InvalidField {
            what: "m4a_song_header_track_count",
            value: track_count as u64,
        });
    }
    let tone_ptr = u32::from_le_bytes([slice[4], slice[5], slice[6], slice[7]]);
    if !is_rom_bus_ptr(tone_ptr) {
        return Err(Error::InvalidField {
            what: "m4a_song_header_tone_ptr",
            value: tone_ptr as u64,
        });
    }
    for i in 0..track_count {
        let p = u32::from_le_bytes([
            slice[8 + i * 4],
            slice[9 + i * 4],
            slice[10 + i * 4],
            slice[11 + i * 4],
        ]);
        if !is_rom_bus_ptr(p) {
            return Err(Error::InvalidField {
                what: "m4a_song_header_track_ptr",
                value: p as u64,
            });
        }
    }
    Ok(())
}

/// Validate that `slice` decodes cleanly as a complete M4A sequence track or `PATT` subroutine
/// ending at exact byte `slice.len()` with `0xB1` (`FINE`), `0xB2` (`GOTO`), or `0xB4` (`PEND`).
pub fn validate_m4a_sequence_slice(slice: &[u8]) -> Result<()> {
    let n = slice.len();
    if n == 0 {
        return Err(Error::InvalidField {
            what: "m4a_sequence_empty",
            value: 0,
        });
    }
    let mut pos = 0usize;
    let mut running: Option<u8> = None;
    let mut events = 0usize;

    while pos < n && events < MAX_M4A_SEQUENCE_EVENTS {
        let b = slice[pos];
        pos += 1;
        events += 1;

        if b < 0x80 {
            let cmd = running.ok_or(Error::InvalidField {
                what: "m4a_sequence_running_status",
                value: b as u64,
            })?;
            match cmd {
                0xBA..=0xC5 | 0xC8 => {}
                0xCD => {
                    let cnt = if b == 0x08 { 3 } else { 1 };
                    for _ in 0..cnt {
                        if pos < n && slice[pos] < 0x80 {
                            pos += 1;
                        }
                    }
                }
                0xCE => {}
                0xCF => {
                    if pos < n && slice[pos] < 0x80 {
                        pos += 1;
                    }
                }
                0xD0..=0xFF => {
                    if pos < n && slice[pos] < 0x80 {
                        pos += 1;
                        if pos < n && slice[pos] <= 3 {
                            pos += 1;
                        }
                    }
                }
                _ => {
                    return Err(Error::InvalidField {
                        what: "m4a_sequence_running_cmd",
                        value: cmd as u64,
                    });
                }
            }
            continue;
        }

        match b {
            0x80..=0xB0 => {}
            0xB1 => {
                if pos == n {
                    return Ok(());
                }
                return Err(Error::InvalidField {
                    what: "m4a_sequence_trailing_bytes",
                    value: (n - pos) as u64,
                });
            }
            0xB4 => {
                if pos == n {
                    return Ok(());
                }
                // Inline `PEND` inside a top-level track (`patternLevel == 0` is a no-op;
                // execution and running status continue to the next opcode/operand).
            }
            0xB2 => {
                let valid_tail = pos + 4 == n || (pos + 5 == n && slice[pos + 4] == 0xB1);
                if !valid_tail {
                    return Err(Error::InvalidField {
                        what: "m4a_sequence_goto_len",
                        value: (n - pos) as u64,
                    });
                }
                let ptr = u32::from_le_bytes([
                    slice[pos],
                    slice[pos + 1],
                    slice[pos + 2],
                    slice[pos + 3],
                ]);
                if !is_rom_bus_ptr(ptr) {
                    return Err(Error::InvalidField {
                        what: "m4a_sequence_goto_ptr",
                        value: ptr as u64,
                    });
                }
                return Ok(());
            }
            0xB3 => {
                if pos + 4 > n {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 4,
                        available: n - pos,
                    });
                }
                let ptr = u32::from_le_bytes([
                    slice[pos],
                    slice[pos + 1],
                    slice[pos + 2],
                    slice[pos + 3],
                ]);
                if !is_rom_bus_ptr(ptr) {
                    return Err(Error::InvalidField {
                        what: "m4a_sequence_patt_ptr",
                        value: ptr as u64,
                    });
                }
                pos += 4;
            }
            0xB5 => {
                if pos + 5 > n {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 5,
                        available: n - pos,
                    });
                }
                let ptr = u32::from_le_bytes([
                    slice[pos + 1],
                    slice[pos + 2],
                    slice[pos + 3],
                    slice[pos + 4],
                ]);
                if !is_rom_bus_ptr(ptr) {
                    return Err(Error::InvalidField {
                        what: "m4a_sequence_rept_ptr",
                        value: ptr as u64,
                    });
                }
                pos += 5;
            }
            0xB9 => {
                if pos + 3 > n {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 3,
                        available: n - pos,
                    });
                }
                let op = slice[pos];
                pos += 3;
                if (6..=11).contains(&op) {
                    if pos + 4 > n {
                        return Err(Error::Truncated {
                            offset: pos,
                            needed: 4,
                            available: n - pos,
                        });
                    }
                    let ptr = u32::from_le_bytes([
                        slice[pos],
                        slice[pos + 1],
                        slice[pos + 2],
                        slice[pos + 3],
                    ]);
                    if !is_rom_bus_ptr(ptr) {
                        return Err(Error::InvalidField {
                            what: "m4a_sequence_memacc_ptr",
                            value: ptr as u64,
                        });
                    }
                    pos += 4;
                }
            }
            0xBA..=0xC5 | 0xC8 => {
                if pos + 1 > n {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                pos += 1;
                running = Some(b);
            }
            0xCD => {
                if pos + 1 > n {
                    return Err(Error::Truncated {
                        offset: pos,
                        needed: 1,
                        available: 0,
                    });
                }
                let sub = slice[pos];
                pos += 1;
                let cnt = if sub == 0x08 { 3 } else { 1 };
                for _ in 0..cnt {
                    if pos < n && slice[pos] < 0x80 {
                        pos += 1;
                    }
                }
                running = Some(0xCD);
            }
            0xCE => {
                if pos < n && slice[pos] < 0x80 {
                    pos += 1;
                }
                running = Some(0xCE);
            }
            0xCF => {
                if pos < n && slice[pos] < 0x80 {
                    pos += 1;
                    if pos < n && slice[pos] < 0x80 {
                        pos += 1;
                    }
                }
                running = Some(0xCF);
            }
            0xD0..=0xFF => {
                if pos < n && slice[pos] < 0x80 {
                    pos += 1;
                    if pos < n && slice[pos] < 0x80 {
                        pos += 1;
                        if pos < n && slice[pos] <= 3 {
                            pos += 1;
                        }
                    }
                }
                running = Some(b);
            }
            other => {
                return Err(Error::InvalidField {
                    what: "m4a_sequence_opcode",
                    value: other as u64,
                });
            }
        }
    }

    Err(Error::InvalidField {
        what: "m4a_sequence_unterminated",
        value: n as u64,
    })
}

/// Validate that `slice` is a non-empty M4A voicegroup (1..=128 contiguous 12-byte `ToneData` entries).
pub fn validate_m4a_voicegroup_slice(slice: &[u8]) -> Result<()> {
    if slice.is_empty() || !slice.len().is_multiple_of(VOICE_ENTRY_SIZE) || slice.len() > 128 * VOICE_ENTRY_SIZE {
        return Err(Error::InvalidField {
            what: "m4a_voicegroup_len",
            value: slice.len() as u64,
        });
    }
    for (idx, chunk) in slice.as_chunks::<VOICE_ENTRY_SIZE>().0.iter().enumerate() {
        if !is_valid_m4a_voice_type(chunk[0]) {
            return Err(Error::InvalidField {
                what: "m4a_voicegroup_entry_type",
                value: ((idx as u64) << 8) | (chunk[0] as u64),
            });
        }
    }
    Ok(())
}

/// Validate a 128-byte M4A Keysplit key-mapping table (all entries `< 128`).
pub fn validate_m4a_keysplit_table_slice(slice: &[u8]) -> Result<()> {
    if slice.len() != 128 || !slice.iter().all(|&b| b < 128) {
        return Err(Error::InvalidField {
            what: "m4a_keysplit_table",
            value: slice.len() as u64,
        });
    }
    Ok(())
}

/// Walk the verified M4A song table in `scan` and collect exact ROM extents for all reachable
/// song headers, bytecode sequence tracks + `PATT` subroutines, voicegroups (including recursive
/// `Keysplit` / `Drumkit` sub-voicegroups), 128-byte keysplit tables, and 16-byte PSG wave RAM buffers.
pub fn collect_m4a_song_extents(
    rom: &[u8],
    base_bus_addr: u32,
    scan: &M4aEngineScan,
) -> M4aSongGraphExtents {
    let mut out = M4aSongGraphExtents::default();
    let n = rom.len();
    if scan.song_count == 0 || scan.song_table_offset >= n {
        if !scan.sample_pointers.is_empty() {
            return collect_m4a_wavedata_anchored_extents(
                rom,
                base_bus_addr,
                &scan.sample_pointers,
            );
        }
        return out;
    }

    // Detect stride-4 vs standard stride-8 song table.
    let stride = if scan.song_count >= 2 && scan.song_table_offset + 8 <= n {
        let p1 = u32::from_le_bytes([
            rom[scan.song_table_offset + 4],
            rom[scan.song_table_offset + 5],
            rom[scan.song_table_offset + 6],
            rom[scan.song_table_offset + 7],
        ]);
        if rom_ptr_to_offset_at(p1, base_bus_addr, n).is_some() {
            4usize
        } else {
            8usize
        }
    } else {
        8usize
    };

    let mut seen_hdr = HashSet::new();
    let mut vg_worklist: Vec<usize> = Vec::new();
    let mut seen_vg_queued = HashSet::new();
    let mut stop_offsets = HashSet::new();
    stop_offsets.insert(scan.song_table_offset);

    for &sp in &scan.sample_pointers {
        if let Some(off) = rom_ptr_to_offset_at(sp, base_bus_addr, n) {
            stop_offsets.insert(off);
        }
    }
    for &vp in &scan.voicegroups {
        if let Some(off) = rom_ptr_to_offset_at(vp, base_bus_addr, n) {
            if off >= M4A_MIN_DATA_OFFSET && seen_vg_queued.insert(off) {
                vg_worklist.push(off);
                stop_offsets.insert(off);
            }
        }
    }

    let mut track_worklist: Vec<usize> = Vec::new();
    for i in 0..scan.song_count {
        let eoff = scan.song_table_offset.saturating_add(i * stride);
        if eoff + 4 > n {
            break;
        }
        let hptr = u32::from_le_bytes([rom[eoff], rom[eoff + 1], rom[eoff + 2], rom[eoff + 3]]);
        let Some(hoff) = rom_ptr_to_offset_at(hptr, base_bus_addr, n) else {
            continue;
        };
        if hoff < M4A_MIN_DATA_OFFSET || !seen_hdr.insert(hoff) || hoff + 8 > n {
            continue;
        }
        let trk_cnt = rom[hoff] as usize;
        if !(1..=16).contains(&trk_cnt) {
            continue;
        }
        let hsz = 8 + trk_cnt * 4;
        if hoff + hsz > n {
            continue;
        }
        let tptr = u32::from_le_bytes([
            rom[hoff + 4],
            rom[hoff + 5],
            rom[hoff + 6],
            rom[hoff + 7],
        ]);
        let Some(vg_off) = rom_ptr_to_offset_at(tptr, base_bus_addr, n) else {
            continue;
        };
        if vg_off < M4A_MIN_DATA_OFFSET {
            continue;
        }
        let mut trk_offs = Vec::with_capacity(trk_cnt);
        let mut all_tracks_ok = true;
        for t in 0..trk_cnt {
            let p = u32::from_le_bytes([
                rom[hoff + 8 + t * 4],
                rom[hoff + 9 + t * 4],
                rom[hoff + 10 + t * 4],
                rom[hoff + 11 + t * 4],
            ]);
            if let Some(toff) = rom_ptr_to_offset_at(p, base_bus_addr, n) {
                if toff >= M4A_MIN_DATA_OFFSET {
                    trk_offs.push(toff);
                    continue;
                }
            }
            all_tracks_ok = false;
            break;
        }
        if !all_tracks_ok {
            continue;
        }

        stop_offsets.insert(hoff);
        out.song_headers.push((hoff, hsz));
        if seen_vg_queued.insert(vg_off) {
            vg_worklist.push(vg_off);
            stop_offsets.insert(vg_off);
        }
        for toff in trk_offs {
            stop_offsets.insert(toff);
            track_worklist.push(toff);
        }
    }

    // Traverse all sequence tracks, GOTO targets, and PATT subroutines.
    traverse_m4a_sequences(rom, base_bus_addr, track_worklist, &mut out.sequences);

    // Traverse all root and child voicegroups, plus Keysplit tables and PSG Wave RAM buffers.
    let mut visited_vg = HashSet::new();
    let mut seen_ks = HashSet::new();
    let mut seen_wave = HashSet::new();

    while let Some(voff) = vg_worklist.pop() {
        if !visited_vg.insert(voff) {
            continue;
        }
        let mut valid_entries = 0usize;
        for idx in 0..128usize {
            let eo = voff + idx * VOICE_ENTRY_SIZE;
            if eo + VOICE_ENTRY_SIZE > n {
                break;
            }
            if idx > 0 && stop_offsets.contains(&eo) {
                break;
            }
            let vtype = rom[eo];
            if !is_valid_m4a_voice_type(vtype) {
                break;
            }
            let data_ptr = u32::from_le_bytes([rom[eo + 4], rom[eo + 5], rom[eo + 6], rom[eo + 7]]);
            match vtype {
                // DirectSound / DPCM
                0x00 | 0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
                    if data_ptr != 0
                        && rom_ptr_to_offset_at(data_ptr, base_bus_addr, n).is_none()
                    {
                        break;
                    }
                }
                // Programmable Wave RAM (16 bytes)
                0x03 | 0x0B => {
                    if data_ptr != 0 {
                        let Some(woff) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                            break;
                        };
                        if woff >= M4A_MIN_DATA_OFFSET
                            && woff + 16 <= n
                            && seen_wave.insert(woff)
                        {
                            out.wave_ram_buffers.push((woff, 16));
                        }
                    }
                }
                // Keysplit: child voicegroup + 128-byte keysplit table
                0x40 => {
                    let ks_ptr =
                        u32::from_le_bytes([rom[eo + 8], rom[eo + 9], rom[eo + 10], rom[eo + 11]]);
                    let Some(child_off) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                        break;
                    };
                    let Some(ks_off) = rom_ptr_to_offset_at(ks_ptr, base_bus_addr, n) else {
                        break;
                    };
                    if child_off >= M4A_MIN_DATA_OFFSET && seen_vg_queued.insert(child_off) {
                        vg_worklist.push(child_off);
                        stop_offsets.insert(child_off);
                    }
                    if ks_off >= M4A_MIN_DATA_OFFSET
                        && ks_off + 128 <= n
                        && rom[ks_off..ks_off + 128].iter().all(|&b| b < 128)
                        && seen_ks.insert(ks_off)
                    {
                        out.keysplit_tables.push((ks_off, 128));
                        stop_offsets.insert(ks_off);
                    }
                }
                // Drumkit: child voicegroup
                0x80 => {
                    let Some(child_off) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                        break;
                    };
                    if child_off >= M4A_MIN_DATA_OFFSET && seen_vg_queued.insert(child_off) {
                        vg_worklist.push(child_off);
                        stop_offsets.insert(child_off);
                    }
                }
                // PSG Square1 / Square2 / Noise
                _ => {}
            }
            valid_entries = idx + 1;
        }
        if valid_entries > 0 {
            out.voicegroups.push((voff, valid_entries * VOICE_ENTRY_SIZE));
        }
    }

    out.song_headers.sort_unstable();
    out.sequences.sort_unstable();
    out.voicegroups.sort_unstable();
    out.keysplit_tables.sort_unstable();
    out.wave_ram_buffers.sort_unstable();
    out
}

/// Backward WaveData-anchored M4A song-graph recovery for ROMs that contain verified M4A
/// `WaveData` sample chains (`scan_m4a_wavedata_chains`) without a standard static `gSongTable`
/// (e.g. dynamic `MPlayStart` dispatchers or custom song tables).
///
/// Walks strictly backward from verified `sample_pointers`:
/// 1. Locates 12-byte DirectSound `VoiceGroup` entries referencing `sample_pointers`.
/// 2. Clusters nearby voicegroup entries and builds candidate 4-byte-aligned voicegroup starts.
/// 3. Locates 4-byte-aligned M4A `SongHeader`s pointing to those voicegroups whose tracks parse
///    cleanly via [`scan_m4a_sequence_extent`] (`0xB1` FINE-terminated).
/// 4. Traverses all reachable tracks, `PATT` subroutines, voicegroups, keysplit tables, and
///    16-byte PSG wave RAM buffers.
pub fn collect_m4a_wavedata_anchored_extents(
    rom: &[u8],
    base_bus_addr: u32,
    sample_pointers: &[u32],
) -> M4aSongGraphExtents {
    let mut out = M4aSongGraphExtents::default();
    let n = rom.len();
    if sample_pointers.is_empty() || n < M4A_MIN_DATA_OFFSET + 16 {
        return out;
    }

    let mut wave_set: HashSet<u32> = HashSet::with_capacity(sample_pointers.len());
    let mut stop_offsets: HashSet<usize> = HashSet::with_capacity(sample_pointers.len());
    for &sp in sample_pointers {
        if let Some(off) = rom_ptr_to_offset_at(sp, base_bus_addr, n) {
            wave_set.insert(sp);
            stop_offsets.insert(off);
        }
    }
    if wave_set.is_empty() {
        return out;
    }

    // 1. Locate 12-byte DirectSound voicegroup entries referencing verified WaveData pointers.
    let mut vg_hits: Vec<usize> = Vec::new();
    let mut off = (M4A_MIN_DATA_OFFSET + 3) & !3;
    while off + VOICE_ENTRY_SIZE <= n {
        let data_ptr =
            u32::from_le_bytes([rom[off + 4], rom[off + 5], rom[off + 6], rom[off + 7]]);
        if wave_set.contains(&data_ptr)
            && matches!(
                rom[off],
                0x00 | 0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38
            )
            && rom[off + 1] <= 127
        {
            vg_hits.push(off);
        }
        off += 4;
    }
    if vg_hits.is_empty() {
        return out;
    }

    // 2. Cluster nearby voicegroup hits and enumerate candidate 4-byte-aligned voicegroup starts.
    let mut clusters: Vec<(usize, usize)> = Vec::new();
    for h in vg_hits {
        if let Some(last) = clusters.last_mut() {
            if h.saturating_sub(last.1) <= VOICE_ENTRY_SIZE * 16 {
                last.1 = h + VOICE_ENTRY_SIZE;
                continue;
            }
        }
        clusters.push((h, h + VOICE_ENTRY_SIZE));
    }

    let mut candidate_vg_ptrs: HashSet<u32> = HashSet::new();
    for &(c0, _c1) in &clusters {
        for k in 0..128usize {
            let Some(start) = c0.checked_sub(k * VOICE_ENTRY_SIZE) else {
                break;
            };
            if start < M4A_MIN_DATA_OFFSET {
                break;
            }
            if let Ok(start_u32) = u32::try_from(start) {
                if let Some(bus_ptr) = base_bus_addr.checked_add(start_u32) {
                    candidate_vg_ptrs.insert(bus_ptr);
                }
            }
        }
    }
    if candidate_vg_ptrs.is_empty() {
        return out;
    }

    // 3. Scan for 4-byte-aligned SongHeaders pointing to candidate voicegroups whose tracks
    //    parse cleanly via `scan_m4a_sequence_extent`.
    let mut seen_hdr: HashSet<usize> = HashSet::new();
    let mut vg_worklist: Vec<usize> = Vec::new();
    let mut seen_vg_queued: HashSet<usize> = HashSet::new();
    let mut track_worklist: Vec<usize> = Vec::new();

    let mut sh_off = (M4A_MIN_DATA_OFFSET + 3) & !3;
    while sh_off + 12 <= n {
        let tptr = u32::from_le_bytes([
            rom[sh_off + 4],
            rom[sh_off + 5],
            rom[sh_off + 6],
            rom[sh_off + 7],
        ]);
        if candidate_vg_ptrs.contains(&tptr) {
            let trk_cnt = rom[sh_off] as usize;
            let blk_cnt = rom[sh_off + 1];
            let hsz = 8 + trk_cnt * 4;
            if (1..=16).contains(&trk_cnt)
                && blk_cnt <= 4
                && sh_off + hsz <= n
                && !seen_hdr.contains(&sh_off)
            {
                if let Some(vg_off) = rom_ptr_to_offset_at(tptr, base_bus_addr, n) {
                    let mut trk_offs = Vec::with_capacity(trk_cnt);
                    let mut all_tracks_ok = true;
                    let mut any_track_valid_seq = false;
                    for t in 0..trk_cnt {
                        let p = u32::from_le_bytes([
                            rom[sh_off + 8 + t * 4],
                            rom[sh_off + 9 + t * 4],
                            rom[sh_off + 10 + t * 4],
                            rom[sh_off + 11 + t * 4],
                        ]);
                        if let Some(toff) = rom_ptr_to_offset_at(p, base_bus_addr, n) {
                            if toff >= M4A_MIN_DATA_OFFSET && rom[toff] >= 0x80 {
                                if !any_track_valid_seq
                                    && scan_m4a_sequence_len(rom, toff, base_bus_addr).is_some()
                                {
                                    any_track_valid_seq = true;
                                }
                                trk_offs.push(toff);
                                continue;
                            }
                        }
                        all_tracks_ok = false;
                        break;
                    }
                    if all_tracks_ok && any_track_valid_seq && seen_hdr.insert(sh_off) {
                        stop_offsets.insert(sh_off);
                        out.song_headers.push((sh_off, hsz));
                        if seen_vg_queued.insert(vg_off) {
                            vg_worklist.push(vg_off);
                            stop_offsets.insert(vg_off);
                        }
                        for toff in trk_offs {
                            stop_offsets.insert(toff);
                            track_worklist.push(toff);
                        }
                        sh_off += hsz;
                        continue;
                    }
                }
            }
        }
        sh_off += 4;
    }

    if out.song_headers.is_empty() {
        return out;
    }

    // 4. Traverse all sequence tracks, GOTO targets, and PATT subroutines.
    traverse_m4a_sequences(rom, base_bus_addr, track_worklist, &mut out.sequences);

    // 5. Traverse all root and child voicegroups, plus Keysplit tables and PSG Wave RAM buffers.
    let mut visited_vg = HashSet::new();
    let mut seen_ks = HashSet::new();
    let mut seen_wave = HashSet::new();

    while let Some(voff) = vg_worklist.pop() {
        if !visited_vg.insert(voff) {
            continue;
        }
        let mut valid_entries = 0usize;
        for idx in 0..128usize {
            let eo = voff + idx * VOICE_ENTRY_SIZE;
            if eo + VOICE_ENTRY_SIZE > n {
                break;
            }
            if idx > 0 && stop_offsets.contains(&eo) {
                break;
            }
            let vtype = rom[eo];
            if !is_valid_m4a_voice_type(vtype) {
                break;
            }
            let data_ptr = u32::from_le_bytes([rom[eo + 4], rom[eo + 5], rom[eo + 6], rom[eo + 7]]);
            match vtype {
                0x00 | 0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 => {
                    if data_ptr != 0
                        && rom_ptr_to_offset_at(data_ptr, base_bus_addr, n).is_none()
                    {
                        break;
                    }
                }
                0x03 | 0x0B => {
                    if data_ptr != 0 {
                        let Some(woff) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                            break;
                        };
                        if woff >= M4A_MIN_DATA_OFFSET
                            && woff + 16 <= n
                            && seen_wave.insert(woff)
                        {
                            out.wave_ram_buffers.push((woff, 16));
                        }
                    }
                }
                0x40 => {
                    let ks_ptr =
                        u32::from_le_bytes([rom[eo + 8], rom[eo + 9], rom[eo + 10], rom[eo + 11]]);
                    let Some(child_off) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                        break;
                    };
                    let Some(ks_off) = rom_ptr_to_offset_at(ks_ptr, base_bus_addr, n) else {
                        break;
                    };
                    if child_off >= M4A_MIN_DATA_OFFSET && seen_vg_queued.insert(child_off) {
                        vg_worklist.push(child_off);
                        stop_offsets.insert(child_off);
                    }
                    if ks_off >= M4A_MIN_DATA_OFFSET
                        && ks_off + 128 <= n
                        && rom[ks_off..ks_off + 128].iter().all(|&b| b < 128)
                        && seen_ks.insert(ks_off)
                    {
                        out.keysplit_tables.push((ks_off, 128));
                        stop_offsets.insert(ks_off);
                    }
                }
                0x80 => {
                    let Some(child_off) = rom_ptr_to_offset_at(data_ptr, base_bus_addr, n) else {
                        break;
                    };
                    if child_off >= M4A_MIN_DATA_OFFSET && seen_vg_queued.insert(child_off) {
                        vg_worklist.push(child_off);
                        stop_offsets.insert(child_off);
                    }
                }
                _ => {}
            }
            valid_entries = idx + 1;
        }
        if valid_entries > 0 {
            out.voicegroups.push((voff, valid_entries * VOICE_ENTRY_SIZE));
        }
    }

    out.song_headers.sort_unstable();
    out.sequences.sort_unstable();
    out.voicegroups.sort_unstable();
    out.keysplit_tables.sort_unstable();
    out.wave_ram_buffers.sort_unstable();
    out
}

#[cfg(test)]
mod m4a_variant_tests {
    use super::*;

    /// Build a minimal synthetic GBA ROM containing a valid M4A voicegroup,
    /// DirectSound sample, track bytecode, song header, and 1-entry song table.
    fn build_minimal_m4a_rom(
        song_table_off: usize,
        voicegroup_ptr: u32,
        include_smsh: bool,
    ) -> Vec<u8> {
        let mut rom = vec![0u8; 0x4000];

        if include_smsh {
            rom[0x1000..0x1004].copy_from_slice(b"Smsh");
        }

        // DirectSound sample header at 0x2400 (16-byte WaveDataHeader + 32 bytes PCM)
        let sample_off = 0x2400usize;
        rom[sample_off..sample_off + 2].copy_from_slice(&0u16.to_le_bytes()); // type = 0
        rom[sample_off + 2..sample_off + 4].copy_from_slice(&0u16.to_le_bytes()); // stat = 0
        rom[sample_off + 4..sample_off + 8].copy_from_slice(&(13379u32 * 1024).to_le_bytes());
        rom[sample_off + 8..sample_off + 12].copy_from_slice(&0u32.to_le_bytes()); // loop
        rom[sample_off + 12..sample_off + 16].copy_from_slice(&32u32.to_le_bytes()); // size

        // Voicegroup at 0x2200 (if ROM-resident)
        let vg_off = 0x2200usize;
        rom[vg_off] = 0x00; // DirectSound
        rom[vg_off + 1] = 60; // base_key
        rom[vg_off + 4..vg_off + 8].copy_from_slice(&offset_to_rom_ptr(sample_off).to_le_bytes());
        rom[vg_off + 8..vg_off + 12].copy_from_slice(&[0xFF, 0x00, 0xFF, 0x00]);

        // Track bytecode at 0x2100: Tempo(60), Voice(0), Note(60, 100), Fine
        let track_off = 0x2100usize;
        rom[track_off..track_off + 8].copy_from_slice(&[0xBB, 60, 0xBD, 0, 0xD0, 60, 100, 0xB1]);

        // SongHeader at 0x2000: 1 track
        let hdr_off = 0x2000usize;
        rom[hdr_off] = 1; // track_count
        rom[hdr_off + 4..hdr_off + 8].copy_from_slice(&voicegroup_ptr.to_le_bytes());
        rom[hdr_off + 8..hdr_off + 12].copy_from_slice(&offset_to_rom_ptr(track_off).to_le_bytes());

        // SongTable at song_table_off: 1 playable entry
        rom[song_table_off..song_table_off + 4]
            .copy_from_slice(&offset_to_rom_ptr(hdr_off).to_le_bytes());
        rom[song_table_off + 4..song_table_off + 6].copy_from_slice(&0u16.to_le_bytes());
        rom[song_table_off + 6..song_table_off + 8].copy_from_slice(&0u16.to_le_bytes());

        rom
    }

    #[test]
    fn detects_thumb_m4a_song_num_start_at_halfword_aligned_offset() {
        let song_table_off = 0x1800;
        let mut rom = build_minimal_m4a_rom(song_table_off, offset_to_rom_ptr(0x2200), true);

        // Place `push {lr}` at 0x0400 (4-byte aligned), so `lsl r0, r0, #16` (0x0400)
        // sits at 0x0402 (4k + 2) while its literal pool is 4-byte aligned at 0x0428.
        let func = 0x0400usize;
        let code: [u16; 7] = [
            0xB500, // push {lr}
            0x0400, // lsl r0, r0, #16        @ 0x0402
            0x4A08, // ldr r2, [pc, #32]      @ 0x0404 -> 0x0428
            0x4908, // ldr r1, [pc, #32]      @ 0x0406 -> 0x0428
            0x0B40, // lsr r0, r0, #13        @ 0x0408
            0x1840, // add r0, r0, r1         @ 0x040A
            0x4770, // bx lr                  @ 0x040C
        ];
        for (idx, insn) in code.iter().enumerate() {
            let pos = func + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        rom[0x0428..0x042C].copy_from_slice(&offset_to_rom_ptr(song_table_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should detect 4k+2 aligned m4aSongNumStart");
        assert_eq!(scan.song_table_offset, song_table_off);
        assert_eq!(scan.song_count, 1);
        assert_eq!(scan.playable_song_count, 1);
        assert_eq!(scan.voicegroup_count, 1);
        assert_eq!(scan.directsound_sample_count, 1);
    }

    #[test]
    fn detects_thumb_register_variant_with_relocated_literal_pool() {
        let song_table_off = 0x1900;
        let mut rom = build_minimal_m4a_rom(song_table_off, offset_to_rom_ptr(0x2200), false);

        // `LSL r0, #16; LDR r3, [pc, #160]; LSR r0, #13; ADD r0, r0, r3`
        // Literal pool is +164 bytes away (beyond the 80-byte inline scan window).
        let pc_start = 0x0500usize;
        let code: [u16; 4] = [
            0x0400, // lsl r0, r0, #16        @ 0x0500
            0x4B28, // ldr r3, [pc, #160]     @ 0x0502 -> ((0x0506) & !3) + 160 = 0x05A4
            0x0B40, // lsr r0, r0, #13        @ 0x0504
            0x18C0, // add r0, r0, r3         @ 0x0506
        ];
        for (idx, insn) in code.iter().enumerate() {
            let pos = pc_start + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        let lit = ((0x0502 + 4) & !3) + 0x28 * 4;
        rom[lit..lit + 4].copy_from_slice(&offset_to_rom_ptr(song_table_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should detect register-variant relocated pool");
        assert_eq!(scan.song_table_offset, song_table_off);
        assert_eq!(scan.playable_song_count, 1);
    }

    #[test]
    fn detects_thumb_direct_lsl3_variant() {
        let song_table_off = 0x1A00;
        let mut rom = build_minimal_m4a_rom(song_table_off, offset_to_rom_ptr(0x2200), false);

        // `LDR r1, [pc, #16]; LSL r0, r0, #3; ADD r0, r0, r1; LDRH r2, [r0, #4]`
        let pc_start = 0x0600usize;
        let code: [u16; 4] = [
            0x4904, // ldr r1, [pc, #16]      @ 0x0600 -> 0x0614
            0x00C0, // lsl r0, r0, #3         @ 0x0602
            0x1840, // add r0, r0, r1         @ 0x0604
            0x8882, // ldrh r2, [r0, #4]      @ 0x0606
        ];
        for (idx, insn) in code.iter().enumerate() {
            let pos = pc_start + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        rom[0x0614..0x0618].copy_from_slice(&offset_to_rom_ptr(song_table_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should detect direct LSL #3 Thumb variant");
        assert_eq!(scan.song_table_offset, song_table_off);
        assert_eq!(scan.playable_song_count, 1);
    }

    #[test]
    fn detects_arm_mode_select_song_variant() {
        let song_table_off = 0x1B00;
        let mut rom = build_minimal_m4a_rom(song_table_off, offset_to_rom_ptr(0x2200), false);

        // ARM mode at 0x0700:
        //   0x0700: LDR r1, [pc, #8]          (0xE59F1008) -> 0x0700 + 8 + 8 = 0x0710
        //   0x0704: ADD r0, r1, r0, LSL #3    (0xE0810180)
        //   0x0708: BX lr                     (0xE12FFF1E)
        //   0x0710: .word song_table_ptr
        rom[0x0700..0x0704].copy_from_slice(&0xE59F_1008u32.to_le_bytes());
        rom[0x0704..0x0708].copy_from_slice(&0xE081_0180u32.to_le_bytes());
        rom[0x0708..0x070C].copy_from_slice(&0xE12F_FF1Eu32.to_le_bytes());
        rom[0x0710..0x0714].copy_from_slice(&offset_to_rom_ptr(song_table_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should detect ARM-mode SelectSong");
        assert_eq!(scan.song_table_offset, song_table_off);
        assert_eq!(scan.playable_song_count, 1);
    }

    #[test]
    fn detects_ewram_dynamic_voicegroup_when_m4a_marker_present() {
        let song_table_off = 0x1C00;
        // Voicegroup resides in EWRAM (0x0200_0000), as used by dynamic-bank M4A builds.
        let mut rom = build_minimal_m4a_rom(song_table_off, 0x0200_0000, true);

        let func = 0x0800usize;
        let code: [u16; 6] = [
            0xB500, // push {lr}
            0x0400, // lsl r0, r0, #16
            0x4A06, // ldr r2, [pc, #24]
            0x4906, // ldr r1, [pc, #24]
            0x0B40, // lsr r0, r0, #13
            0x1840, // add r0, r0, r1
        ];
        for (idx, insn) in code.iter().enumerate() {
            let pos = func + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        let lit = ((0x0806 + 4) & !3) + 6 * 4;
        rom[lit..lit + 4].copy_from_slice(&offset_to_rom_ptr(song_table_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should detect EWRAM-voicegroup M4A build");
        assert_eq!(scan.song_table_offset, song_table_off);
        assert_eq!(scan.playable_song_count, 1);
        assert_eq!(scan.voicegroup_count, 0);
    }

    #[test]
    fn rejects_zero_playable_decoy_and_picks_real_song_table() {
        let decoy_off = 0x1400;
        let real_off = 0x1800;
        let mut rom = build_minimal_m4a_rom(real_off, offset_to_rom_ptr(0x2200), true);

        // Decoy table at 0x1400 pointing to a zero-track dummy header at 0x1500
        rom[decoy_off..decoy_off + 4].copy_from_slice(&offset_to_rom_ptr(0x1500).to_le_bytes());

        // Earlier code site referencing the decoy table (0 playable songs)
        let decoy_code: [u16; 5] = [0x0400, 0x4902, 0x0B40, 0x1840, 0x4770];
        for (idx, insn) in decoy_code.iter().enumerate() {
            let pos = 0x0200 + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        rom[0x020C..0x0210].copy_from_slice(&offset_to_rom_ptr(decoy_off).to_le_bytes());

        // Real code site referencing the playable song table
        for (idx, insn) in decoy_code.iter().enumerate() {
            let pos = 0x0300 + idx * 2;
            rom[pos..pos + 2].copy_from_slice(&insn.to_le_bytes());
        }
        rom[0x030C..0x0310].copy_from_slice(&offset_to_rom_ptr(real_off).to_le_bytes());

        let scan = scan_m4a_engine(&rom).expect("should skip 0-playable decoy");
        assert_eq!(scan.song_table_offset, real_off);
        assert_eq!(scan.playable_song_count, 1);
    }

    #[test]
    fn zero_false_positives_on_non_m4a_rom() {
        let mut rom = vec![0xAAu8; 0x4000];
        rom[0x100..0x110].copy_from_slice(b"GAX Sound Engine");
        assert!(scan_m4a_engine(&rom).is_none());
    }

    #[test]
    fn iterative_voicegroup_traversal_handles_deep_chain_and_cycles() {
        // Build a chain of 512 nested Keysplit voicegroups + a cycle back to root + a valid sample at the end.
        let chain_len = 512usize;
        let vg_stride = 16usize; // 12-byte entry + 4-byte padding
        let sample_off = 0x4000usize;
        let mut rom = vec![0xFFu8; sample_off + 64];

        // Place a valid 16-sample PCM8 WaveData header at sample_off
        rom[sample_off..sample_off + 2].copy_from_slice(&0u16.to_le_bytes()); // wave_type = 0
        rom[sample_off + 2] = 0; // stat
        rom[sample_off + 3] = 0; // flags
        rom[sample_off + 4..sample_off + 8].copy_from_slice(&(13_379u32 * 1024).to_le_bytes());
        rom[sample_off + 8..sample_off + 12].copy_from_slice(&0u32.to_le_bytes()); // loop_start
        rom[sample_off + 12..sample_off + 16].copy_from_slice(&16u32.to_le_bytes()); // size
        rom[sample_off + 16..sample_off + 32].fill(0x10);

        let root_off = 0x0100usize;
        for idx in 0..chain_len {
            let off = root_off + idx * vg_stride;
            if idx + 1 < chain_len {
                let next_ptr = offset_to_rom_ptr(root_off + (idx + 1) * vg_stride);
                rom[off] = VoiceKind::Keysplit.to_raw();
                rom[off + 4..off + 8].copy_from_slice(&next_ptr.to_le_bytes());
            } else {
                // Terminal voicegroup: entry 0 points to sample, entry 1 cycles back to root
                let sample_ptr = offset_to_rom_ptr(sample_off);
                rom[off] = VoiceKind::DirectSound.to_raw();
                rom[off + 4..off + 8].copy_from_slice(&sample_ptr.to_le_bytes());
                let root_ptr = offset_to_rom_ptr(root_off);
                rom[off + VOICE_ENTRY_SIZE] = VoiceKind::Drumkit.to_raw();
                rom[off + VOICE_ENTRY_SIZE + 4..off + VOICE_ENTRY_SIZE + 8]
                    .copy_from_slice(&root_ptr.to_le_bytes());
            }
        }

        let ptrs = collect_voicegroup_sample_pointers(&rom, offset_to_rom_ptr(root_off));
        assert_eq!(ptrs, vec![offset_to_rom_ptr(sample_off)]);
    }

    #[test]
    fn scans_contiguous_m4a_wavedata_chains() {
        let mut rom = vec![0u8; 0x2000];
        let mut off = 0x0200usize;
        let mut expected = Vec::new();
        for i in 0..10usize {
            expected.push(offset_to_rom_ptr(off));
            let len: u32 = 32 + (i as u32) * 4;
            rom[off..off + 2].copy_from_slice(&0u16.to_le_bytes()); // wave_type = 0
            rom[off + 2] = 0; // stat
            rom[off + 3] = if i % 2 == 0 { 0x00 } else { 0x40 }; // flags
            rom[off + 4..off + 8].copy_from_slice(&(13_379u32 * 1024).to_le_bytes());
            rom[off + 8..off + 12].copy_from_slice(&0u32.to_le_bytes());
            rom[off + 12..off + 16].copy_from_slice(&len.to_le_bytes());
            // Chain with 1-byte guard on odd indices
            let guard = i % 2;
            off = (off + 16 + len as usize + guard + 3) & !3;
        }
        let found = scan_m4a_wavedata_chains(&rom, ROM_BUS_START);
        assert_eq!(found, expected);
    }

    #[test]
    fn scans_stride4_song_table_with_pointer_table_vg() {
        let mut rom = vec![0u8; 0x4000];
        // Place M4A CLOCK_TABLE without "Smsh"
        rom[0x0100..0x0100 + ::m4a::CLOCK_TABLE.len()].copy_from_slice(&::m4a::CLOCK_TABLE);

        // Place a valid 16B WaveDataHeader + 32B PCM at 0x2000
        let wave_off = 0x2000usize;
        rom[wave_off + 4..wave_off + 8].copy_from_slice(&(13_379u32 * 1024).to_le_bytes());
        rom[wave_off + 12..wave_off + 16].copy_from_slice(&32u32.to_le_bytes());

        // Place a 24B instrument struct at 0x1800 with +0x14 pointing to wave_off
        let inst_off = 0x1800usize;
        rom[inst_off + 0x14..inst_off + 0x18]
            .copy_from_slice(&offset_to_rom_ptr(wave_off).to_le_bytes());

        // Place a 128x4B pointer-table VG at 0x1000 pointing entry 0 to inst_off
        let vg_off = 0x1000usize;
        rom[vg_off..vg_off + 4].copy_from_slice(&offset_to_rom_ptr(inst_off).to_le_bytes());

        // Place a SongHeader at 0x0800 (1 track, vg_ptr = vg_off, track0 = 0x0900)
        let sh_off = 0x0800usize;
        rom[sh_off] = 1;
        rom[sh_off + 4..sh_off + 8].copy_from_slice(&offset_to_rom_ptr(vg_off).to_le_bytes());
        rom[sh_off + 8..sh_off + 12].copy_from_slice(&offset_to_rom_ptr(0x0900).to_le_bytes());
        rom[0x0900] = 0xB1; // Fine

        // Place 8 stride-4 SongHeader* pointers at 0x0400
        for i in 0..8usize {
            let p_off = 0x0400 + i * 4;
            rom[p_off..p_off + 4].copy_from_slice(&offset_to_rom_ptr(sh_off).to_le_bytes());
        }

        let scan = scan_m4a_engine(&rom).expect("should detect stride-4 pointer-table VG engine");
        assert_eq!(scan.song_table_offset, 0x0400);
        assert_eq!(scan.song_count, 8);
        assert_eq!(scan.sample_pointers, vec![offset_to_rom_ptr(wave_off)]);
    }

    #[test]
    fn collects_and_validates_m4a_song_graph_extents() {
        let mut rom = vec![0u8; 0x4000];
        // M4A markers
        rom[0x0100..0x0104].copy_from_slice(b"Smsh");
        rom[0x0120..0x0120 + ::m4a::CLOCK_TABLE.len()].copy_from_slice(&::m4a::CLOCK_TABLE);

        // 16-byte Wave RAM buffer at 0x2200
        let wave_ram_off = 0x2200usize;
        rom[wave_ram_off..wave_ram_off + 16].fill(0x55);

        // 128-byte Keysplit table at 0x2300
        let ks_off = 0x2300usize;
        for i in 0..128 {
            rom[ks_off + i] = (i % 4) as u8;
        }

        // Child voicegroup at 0x2400 (1 PSG Square1 entry)
        let child_vg_off = 0x2400usize;
        rom[child_vg_off] = 0x01; // Square1
        rom[child_vg_off + 1] = 60;

        // DirectSound WaveData at 0x2500
        let wave_off = 0x2500usize;
        rom[wave_off + 4..wave_off + 8].copy_from_slice(&(13_379u32 * 1024).to_le_bytes());
        rom[wave_off + 12..wave_off + 16].copy_from_slice(&32u32.to_le_bytes());

        // Root voicegroup at 0x1000: DirectSound + Wave + Keysplit (3 * 12 = 36 bytes)
        let vg_off = 0x1000usize;
        rom[vg_off] = 0x00; // DirectSound
        rom[vg_off + 4..vg_off + 8].copy_from_slice(&offset_to_rom_ptr(wave_off).to_le_bytes());
        rom[vg_off + 12] = 0x03; // PSG Wave
        rom[vg_off + 16..vg_off + 20]
            .copy_from_slice(&offset_to_rom_ptr(wave_ram_off).to_le_bytes());
        rom[vg_off + 24] = 0x40; // Keysplit
        rom[vg_off + 28..vg_off + 32]
            .copy_from_slice(&offset_to_rom_ptr(child_vg_off).to_le_bytes());
        rom[vg_off + 32..vg_off + 36].copy_from_slice(&offset_to_rom_ptr(ks_off).to_le_bytes());
        rom[vg_off + 36] = 0xFF; // Sentinel terminates VG walk

        // PATT subroutine at 0x0980: Wait(24), Note(C4, v100), PEND
        let patt_off = 0x0980usize;
        rom[patt_off..patt_off + 5].copy_from_slice(&[0x98, 0xD8, 0x3C, 0x64, 0xB4]);

        // Main track at 0x0900: Tempo(120), PATT(patt_off), FINE
        let trk_off = 0x0900usize;
        rom[trk_off] = 0xBB;
        rom[trk_off + 1] = 60;
        rom[trk_off + 2] = 0xB3;
        rom[trk_off + 3..trk_off + 7].copy_from_slice(&offset_to_rom_ptr(patt_off).to_le_bytes());
        rom[trk_off + 7] = 0xB1; // FINE

        // SongHeader at 0x0800 (1 track)
        let sh_off = 0x0800usize;
        rom[sh_off] = 1;
        rom[sh_off + 4..sh_off + 8].copy_from_slice(&offset_to_rom_ptr(vg_off).to_le_bytes());
        rom[sh_off + 8..sh_off + 12].copy_from_slice(&offset_to_rom_ptr(trk_off).to_le_bytes());

        // Stride-8 song table at 0x0400 (2 entries)
        let tbl_off = 0x0400usize;
        for i in 0..2usize {
            let e = tbl_off + i * 8;
            rom[e..e + 4].copy_from_slice(&offset_to_rom_ptr(sh_off).to_le_bytes());
        }

        let scan = M4aEngineScan {
            song_table_offset: tbl_off,
            song_table_address: offset_to_rom_ptr(tbl_off),
            song_count: 2,
            playable_song_count: 2,
            max_tracks: 1,
            voicegroup_count: 1,
            directsound_sample_count: 1,
            voicegroups: vec![offset_to_rom_ptr(vg_off)],
            sample_pointers: vec![offset_to_rom_ptr(wave_off)],
            mixer_variant: None,
        };

        let graph = collect_m4a_song_extents(&rom, ROM_BUS_START, &scan);
        assert_eq!(graph.song_headers, vec![(sh_off, 12)]);
        assert_eq!(graph.sequences, vec![(trk_off, 8), (patt_off, 5)]);
        assert_eq!(graph.keysplit_tables, vec![(ks_off, 128)]);
        assert_eq!(graph.wave_ram_buffers, vec![(wave_ram_off, 16)]);
        assert!(graph.voicegroups.contains(&(vg_off, 36)));

        assert!(validate_m4a_song_header_slice(&rom[sh_off..sh_off + 12]).is_ok());
        assert!(validate_m4a_sequence_slice(&rom[trk_off..trk_off + 8]).is_ok());
        assert!(validate_m4a_sequence_slice(&rom[patt_off..patt_off + 5]).is_ok());
        assert!(validate_m4a_voicegroup_slice(&rom[vg_off..vg_off + 36]).is_ok());
        assert!(validate_m4a_keysplit_table_slice(&rom[ks_off..ks_off + 128]).is_ok());
    }

    #[test]
    fn wavedata_anchored_fallback_recovers_song_graph_without_song_table() {
        let mut rom = vec![0u8; 0x3000];
        let wave_off = 0x1000usize;
        rom[wave_off + 4..wave_off + 8].copy_from_slice(&16_777_216u32.to_le_bytes());
        rom[wave_off + 12..wave_off + 16].copy_from_slice(&32u32.to_le_bytes());

        // Voicegroup at 0x0A00: entry 0 = DirectSound referencing wave_off
        let vg_off = 0x0A00usize;
        rom[vg_off] = 0x00;
        rom[vg_off + 1] = 60;
        rom[vg_off + 4..vg_off + 8].copy_from_slice(&offset_to_rom_ptr(wave_off).to_le_bytes());
        rom[vg_off + 12] = 0xFF;

        // Track at 0x0900: Tempo(120), Wait(24), FINE
        let trk_off = 0x0900usize;
        rom[trk_off..trk_off + 4].copy_from_slice(&[0xBB, 60, 0x98, 0xB1]);

        // SongHeader at 0x0800 (1 track), with NO gSongTable anywhere in the ROM
        let sh_off = 0x0800usize;
        rom[sh_off] = 1;
        rom[sh_off + 4..sh_off + 8].copy_from_slice(&offset_to_rom_ptr(vg_off).to_le_bytes());
        rom[sh_off + 8..sh_off + 12].copy_from_slice(&offset_to_rom_ptr(trk_off).to_le_bytes());

        let scan = M4aEngineScan {
            song_table_offset: 0,
            song_table_address: 0,
            song_count: 0,
            playable_song_count: 0,
            max_tracks: 0,
            voicegroup_count: 0,
            directsound_sample_count: 1,
            voicegroups: Vec::new(),
            sample_pointers: vec![offset_to_rom_ptr(wave_off)],
            mixer_variant: None,
        };

        let graph = collect_m4a_song_extents(&rom, ROM_BUS_START, &scan);
        assert_eq!(graph.song_headers, vec![(sh_off, 12)]);
        assert_eq!(graph.sequences, vec![(trk_off, 4)]);
        assert_eq!(graph.voicegroups, vec![(vg_off, 12)]);
    }

    #[test]
    fn m4a_inline_pend_fallthrough_and_goto_fine_epilogue() {
        let mut rom = vec![0u8; 0x2000];
        let st_off = 0x0400usize;
        let sh_off = 0x0500usize;
        let vg_off = 0x0600usize;
        let trk_off = 0x0700usize;

        // Voicegroup with 1 PSG Square1 entry
        rom[vg_off] = 0x01;
        rom[vg_off + 12] = 0xFF;

        // SongTable[0] -> SongHeader
        rom[st_off..st_off + 4].copy_from_slice(&offset_to_rom_ptr(sh_off).to_le_bytes());

        // SongHeader: 1 track -> trk_off, voicegroup -> vg_off
        rom[sh_off] = 1;
        rom[sh_off + 4..sh_off + 8].copy_from_slice(&offset_to_rom_ptr(vg_off).to_le_bytes());
        rom[sh_off + 8..sh_off + 12].copy_from_slice(&offset_to_rom_ptr(trk_off).to_le_bytes());

        // Top-level mid2agb track with inline PATT/PEND fallthrough + running status across PEND
        // + PATT call back to inline label + GOTO <loop>; FINE epilogue:
        //   0x0700: D4 3C 7F 8C   (Note, key=60, vel=127, Wait)
        //   0x0704: B4            (inline PEND — no-op at patternLevel == 0!)
        //   0x0705: 3E 8C         (running status D4 note key=62, Wait)
        //   0x0707: B3 <0x08000700> (PATT call to inline pattern)
        //   0x070C: B2 <0x08000700> (GOTO loop start)
        //   0x0711: B1            (FINE epilogue)
        let loop_ptr = offset_to_rom_ptr(trk_off).to_le_bytes();
        let mut track_bytes = vec![0xD4, 0x3C, 0x7F, 0x8C, 0xB4, 0x3E, 0x8C, 0xB3];
        track_bytes.extend_from_slice(&loop_ptr);
        track_bytes.push(0xB2);
        track_bytes.extend_from_slice(&loop_ptr);
        track_bytes.push(0xB1);
        let trk_len = track_bytes.len();
        rom[trk_off..trk_off + trk_len].copy_from_slice(&track_bytes);

        let scan = M4aEngineScan {
            song_table_offset: st_off,
            song_table_address: offset_to_rom_ptr(st_off),
            song_count: 1,
            playable_song_count: 1,
            max_tracks: 1,
            voicegroup_count: 1,
            directsound_sample_count: 0,
            voicegroups: vec![offset_to_rom_ptr(vg_off)],
            sample_pointers: Vec::new(),
            mixer_variant: None,
        };

        let graph = collect_m4a_song_extents(&rom, ROM_BUS_START, &scan);
        assert_eq!(graph.sequences, vec![(trk_off, trk_len)]);
        assert!(validate_m4a_sequence_slice(&rom[trk_off..trk_off + trk_len]).is_ok());
    }
}
