# `gba-sound`

Multi-engine Game Boy Advance audio scanner, sequence/PCM exporter (MIDI, MOD, S3M, WAV16), SoundFont 2 (`.sf2`) compiler, and ROM sample write-back across 21 standalone `#![no_std]` GBA synth crates.

## Key APIs

- `detect_sound_engines`, `DetectedSoundEngine`, `encode_wav_i16_mono`, `extract_pcm_i8`
- `m4a::scan_m4a_engine_with_base`, `m4a::scan_m4a_wavedata_chains`, `m4a::M4aSampleView`
- Engine soundpool scanners (`scan_gax_soundpool`, `scan_musyx_soundpool`, `scan_krawall_soundpool`, `scan_konami_soundpool`, and 17 additional engines)

## Safety & Dependencies

- `#![forbid(unsafe_code)]`
- Built on pinned `formatkit-core`, `formatkit-audio`, `gba-rom`, and 21 zero-dependency `#![no_std]` GBA audio engine crates.

See the [root README](../../README.md) and [CLI Reference](../../docs/reference/cli-reference.md).
