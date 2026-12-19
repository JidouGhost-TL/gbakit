//! Fan-translation `.tbl` charmap parser, decoder, longest-match encoder, and built-in presets.

#![deny(unsafe_code)]

use std::collections::HashMap;

use formatkit_core::text::{
    decode_utf16_le, encode_utf16_le, is_shift_jis_lead, is_shift_jis_trail,
};
use formatkit_core::{Error, Result};
use formatkit_layout::{
    parse_hex_bytes as fk_parse_hex_bytes, Charmap as FkCharmap, CharmapEntry,
};
use serde::{Deserialize, Serialize};

/// Metadata describing a built-in charmap preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuiltinCharmapInfo {
    /// Canonical preset identifier passed to [`Charmap::builtin`].
    pub name: &'static str,
    /// Human-readable description of the encoding.
    pub description: &'static str,
    /// Default string terminator byte(s) in hex, if defined.
    pub default_terminator_hex: &'static str,
}

/// Built-in charmap presets available via [`Charmap::builtin`].
pub const BUILTIN_CHARMAPS: &[BuiltinCharmapInfo] = &[
    BuiltinCharmapInfo {
        name: "ascii",
        description: "Standard printable ASCII (0x20..=0x7E, 0x0A=\\n, 0x00={END})",
        default_terminator_hex: "00",
    },
    BuiltinCharmapInfo {
        name: "pokemon-gen3-en",
        description: "Pokemon Ruby/Sapphire/FireRed/LeafGreen/Emerald English table (0xFF={END})",
        default_terminator_hex: "FF",
    },
    BuiltinCharmapInfo {
        name: "shift-jis",
        description: "Shift-JIS (ASCII, half-width Katakana, JIS X 0208 Hiragana/Katakana/full-width, 0x00={END})",
        default_terminator_hex: "00",
    },
    BuiltinCharmapInfo {
        name: "capcom-megaman-en",
        description: "Capcom Mega Man Zero / Battle Network English table (0x00=' ', 0x01='0', 0x0B='A', 0x25='a', 0xFF={END})",
        default_terminator_hex: "FF",
    },
    BuiltinCharmapInfo {
        name: "breath-of-fire-en",
        description: "Capcom Breath of Fire 1/2 English table (0x02=' ', 0x2A='A', 0x48='a', 0x00={END})",
        default_terminator_hex: "00",
    },
    BuiltinCharmapInfo {
        name: "tactics-ogre-en",
        description: "Tactics Ogre: The Knight of Lodis English table (0x00='A', 0x1A='a', 0x89=' ', 0xFF={END})",
        default_terminator_hex: "FF",
    },
    BuiltinCharmapInfo {
        name: "metroid-fusion-en",
        description: "Metroid Fusion 16-bit LE English table (0x0040=' ', 0x0081='A', 0x00C1='a', 0xFF00={END})",
        default_terminator_hex: "00FF",
    },
    BuiltinCharmapInfo {
        name: "utf16-le",
        description: "Standard UTF-16LE null-terminated Unicode (full BMP decode/encode, 0x0000={END})",
        default_terminator_hex: "0000",
    },
];

/// A bidirectional byte-sequence <-> UTF-8 text mapping table (`.tbl`),
/// backed by [`formatkit_layout::Charmap`].
#[derive(Debug, Clone)]
pub struct Charmap {
    name: String,
    description: String,
    inner: FkCharmap,
    single_byte_entry: [Option<usize>; 256],
    multibyte_entry: HashMap<Vec<u8>, usize>,
    has_multibyte_prefix: [bool; 256],
    max_byte_len: usize,
    default_terminator: Option<Vec<u8>>,
    shift_jis_fallback: bool,
    utf16_le: bool,
}

impl Charmap {
    /// Create an empty charmap with the given name and description.
    #[must_use]
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self::from_entries(name, description, Vec::new(), false, false)
            .expect("empty charmap is always valid")
    }

    fn from_entries(
        name: impl Into<String>,
        description: impl Into<String>,
        entries: Vec<CharmapEntry>,
        shift_jis_fallback: bool,
        utf16_le: bool,
    ) -> Result<Self> {
        let mut default_terminator = None;
        for entry in &entries {
            if entry.text == "{END}" && default_terminator.is_none() {
                default_terminator = Some(entry.bytes.clone());
            }
        }
        let inner = FkCharmap::new(entries, Vec::new())?;
        let mut cm = Self {
            name: name.into(),
            description: description.into(),
            inner,
            single_byte_entry: [None; 256],
            multibyte_entry: HashMap::new(),
            has_multibyte_prefix: [false; 256],
            max_byte_len: 0,
            default_terminator,
            shift_jis_fallback,
            utf16_le,
        };
        cm.rebuild_byte_index();
        Ok(cm)
    }

    fn rebuild_byte_index(&mut self) {
        self.single_byte_entry = [None; 256];
        self.multibyte_entry.clear();
        self.has_multibyte_prefix = [false; 256];
        self.max_byte_len = 0;
        for (idx, entry) in self.inner.entries().iter().enumerate() {
            self.max_byte_len = self.max_byte_len.max(entry.bytes.len());
            if entry.bytes.len() == 1 {
                self.single_byte_entry[entry.bytes[0] as usize] = Some(idx);
            } else if !entry.bytes.is_empty() {
                self.has_multibyte_prefix[entry.bytes[0] as usize] = true;
                self.multibyte_entry.insert(entry.bytes.clone(), idx);
            }
        }
    }

    /// Name of this charmap.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Description of this charmap.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Number of byte-sequence -> text mappings in this charmap.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.entries().len()
    }

    /// Returns `true` if this charmap has no mappings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.entries().is_empty()
    }

    /// Default string terminator byte sequence, if defined (e.g. `[0x00]` or `[0xFF]`).
    #[must_use]
    pub fn default_terminator(&self) -> Option<&[u8]> {
        self.default_terminator.as_deref()
    }

    /// Explicitly set the default terminator byte sequence.
    pub fn set_default_terminator(&mut self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.default_terminator = Some(bytes);
        }
    }

    /// Insert a byte-sequence <-> text mapping.
    ///
    /// If `text == "{END}"` and no default terminator has been set yet, `bytes` becomes
    /// the default terminator.
    pub fn insert(&mut self, bytes: Vec<u8>, text: String) {
        if bytes.is_empty() || text.is_empty() {
            return;
        }
        if text == "{END}" && self.default_terminator.is_none() {
            self.default_terminator = Some(bytes.clone());
        }
        let mut entries: Vec<CharmapEntry> = self
            .inner
            .entries()
            .iter()
            .filter(|e| e.bytes != bytes)
            .cloned()
            .collect();
        entries.push(CharmapEntry::new(bytes, text));
        if let Ok(rebuilt) = FkCharmap::new(entries, Vec::new()) {
            self.inner = rebuilt;
            self.rebuild_byte_index();
        }
    }

    /// Load a built-in charmap by name (`ascii`, `pokemon-gen3-en`, `shift-jis`,
    /// `capcom-megaman-en`, `breath-of-fire-en`, `tactics-ogre-en`, `metroid-fusion-en`,
    /// `utf16-le`, or `ascii-offset:<delta>` such as `ascii-offset:-0x20` or `ascii-offset:0x80`).
    pub fn builtin(name: &str) -> Result<Self> {
        let lower = name.trim().to_ascii_lowercase();
        match lower.as_str() {
            "ascii" => Ok(Self::ascii()),
            "pokemon-gen3-en" | "poke-gen3-en" | "gen3-en" => Ok(Self::pokemon_gen3_en()),
            "shift-jis" | "shift_jis" | "sjis" => Ok(Self::shift_jis()),
            "capcom-megaman-en" | "megaman-en" | "mmz-en" => Ok(Self::capcom_megaman_en()),
            "breath-of-fire-en" | "bof-en" => Ok(Self::breath_of_fire_en()),
            "tactics-ogre-en" | "to-en" => Ok(Self::tactics_ogre_en()),
            "metroid-fusion-en" | "metroid-en" => Ok(Self::metroid_fusion_en()),
            "utf16-le" | "utf-16le" | "utf16le" => Ok(Self::utf16_le()),
            _ => {
                if let Some(rest) = lower.strip_prefix("ascii-offset:") {
                    let delta = parse_signed_offset(rest)?;
                    return Ok(Self::ascii_offset(delta, 0x00));
                }
                Err(Error::Unsupported(format!(
                    "unknown built-in charmap {name:?}; expected one of: ascii, pokemon-gen3-en, shift-jis, capcom-megaman-en, breath-of-fire-en, tactics-ogre-en, metroid-fusion-en, utf16-le, or ascii-offset:<delta>"
                )))
            }
        }
    }

    /// Built-in standard ASCII charmap (`0x20..=0x7E`, `0x0A` = `\n`, `0x00` = `{END}`).
    #[must_use]
    pub fn ascii() -> Self {
        let mut entries = Vec::with_capacity(97);
        entries.push(CharmapEntry::new(vec![0x00], "{END}"));
        entries.push(CharmapEntry::new(vec![0x0A], "\n"));
        for b in 0x20u8..=0x7Eu8 {
            entries.push(CharmapEntry::new(vec![b], (b as char).to_string()));
        }
        Self::from_entries(
            "ascii",
            "Standard printable ASCII (0x20..=0x7E, 0x0A=\\n, 0x00={END})",
            entries,
            false,
            false,
        )
        .expect("builtin ascii charmap is valid")
    }

    /// Build a custom ASCII-offset charmap where printable ASCII bytes (`0x20..=0x7E`) are
    /// shifted by `delta` (e.g. `-0x20` maps `' '` -> `0x00`, `'A'` -> `0x21`).
    ///
    /// Characters whose shifted byte falls outside `0x00..=0xFF` or collides with `terminator`
    /// are skipped.
    #[must_use]
    pub fn ascii_offset(delta: i16, terminator: u8) -> Self {
        let mut entries = Vec::with_capacity(97);
        let mut has_0a = terminator == 0x0A;
        entries.push(CharmapEntry::new(vec![terminator], "{END}"));
        for b in 0x20u8..=0x7Eu8 {
            let shifted = i16::from(b) + delta;
            if (0..=0xFF).contains(&shifted) {
                let sb = shifted as u8;
                if sb != terminator {
                    if sb == 0x0A {
                        has_0a = true;
                    }
                    entries.push(CharmapEntry::new(vec![sb], (b as char).to_string()));
                }
            }
        }
        if !has_0a {
            entries.push(CharmapEntry::new(vec![0x0A], "\n"));
        }
        Self::from_entries(
            format!("ascii-offset:{delta}"),
            format!("Printable ASCII shifted by {delta} (terminator 0x{terminator:02X})"),
            entries,
            false,
            false,
        )
        .expect("builtin ascii-offset charmap is valid")
    }

    /// Built-in Pokemon Gen 3 (Ruby/Sapphire/FireRed/LeafGreen/Emerald) English charmap.
    #[must_use]
    pub fn pokemon_gen3_en() -> Self {
        let mut entries = Vec::with_capacity(90);
        entries.push(CharmapEntry::new(vec![0x00], " "));
        entries.push(CharmapEntry::new(vec![0x1B], "é"));
        for (i, ch) in ('0'..='9').enumerate() {
            entries.push(CharmapEntry::new(vec![0xA1 + i as u8], ch.to_string()));
        }
        for (b, s) in [
            (0xAB, "!"),
            (0xAC, "?"),
            (0xAD, "."),
            (0xAE, "-"),
            (0xB0, "…"),
            (0xB1, "“"),
            (0xB2, "”"),
            (0xB3, "‘"),
            (0xB4, "’"),
            (0xB5, "♂"),
            (0xB6, "♀"),
            (0xB7, "¥"),
            (0xB8, ","),
            (0xB9, "×"),
            (0xBA, "/"),
        ] {
            entries.push(CharmapEntry::new(vec![b], s));
        }
        for (i, ch) in ('A'..='Z').enumerate() {
            entries.push(CharmapEntry::new(vec![0xBB + i as u8], ch.to_string()));
        }
        for (i, ch) in ('a'..='z').enumerate() {
            entries.push(CharmapEntry::new(vec![0xD5 + i as u8], ch.to_string()));
        }
        for (b, s) in [
            (0xF0, ":"),
            (0xFA, "{SCROLL}"),
            (0xFB, "{PAGE}"),
            (0xFC, "{CTRL}"),
            (0xFD, "{VAR}"),
            (0xFE, "\n"),
            (0xFF, "{END}"),
        ] {
            entries.push(CharmapEntry::new(vec![b], s));
        }
        Self::from_entries(
            "pokemon-gen3-en",
            "Pokemon Ruby/Sapphire/FireRed/LeafGreen/Emerald English table (0xFF={END})",
            entries,
            false,
            false,
        )
        .expect("builtin pokemon-gen3-en charmap is valid")
    }

    /// Built-in Shift-JIS charmap covering ASCII, half-width Katakana, common JIS X 0208
    /// punctuation/full-width alphanumerics/Hiragana/Katakana (`0x8140..=0x8396`), with
    /// 2-byte `<$XXXX>` fallback for rarer kanji.
    #[must_use]
    pub fn shift_jis() -> Self {
        let mut entries = Vec::with_capacity(420);
        entries.push(CharmapEntry::new(vec![0x00], "{END}"));
        entries.push(CharmapEntry::new(vec![0x0A], "\n"));

        // Printable ASCII
        for b in 0x20u8..=0x7Eu8 {
            entries.push(CharmapEntry::new(vec![b], (b as char).to_string()));
        }

        // Half-width Katakana (0xA1..=0xDF -> U+FF61..=U+FF9F)
        for b in 0xA1u8..=0xDFu8 {
            if let Some(ch) = char::from_u32(0xFF61 + u32::from(b - 0xA1)) {
                entries.push(CharmapEntry::new(vec![b], ch.to_string()));
            }
        }

        // Common 2-byte JIS X 0208 punctuation & symbols (0x8140..=0x81AB)
        const PUNCT: &[(u16, char)] = &[
            (0x8140, '　'),
            (0x8141, '、'),
            (0x8142, '。'),
            (0x8143, '，'),
            (0x8144, '．'),
            (0x8145, '・'),
            (0x8146, '：'),
            (0x8147, '；'),
            (0x8148, '？'),
            (0x8149, '！'),
            (0x815B, 'ー'),
            (0x815C, '―'),
            (0x815E, '／'),
            (0x8160, '〜'),
            (0x8163, '…'),
            (0x8164, '‥'),
            (0x8165, '‘'),
            (0x8166, '’'),
            (0x8167, '“'),
            (0x8168, '”'),
            (0x8169, '（'),
            (0x816A, '）'),
            (0x816D, '［'),
            (0x816E, '］'),
            (0x816F, '｛'),
            (0x8170, '｝'),
            (0x8175, '「'),
            (0x8176, '」'),
            (0x8177, '『'),
            (0x8178, '』'),
            (0x8179, '【'),
            (0x817A, '】'),
            (0x817B, '＋'),
            (0x817C, '－'),
            (0x8181, '＝'),
            (0x818F, '￥'),
            (0x8193, '％'),
            (0x8194, '＃'),
            (0x8195, '＆'),
            (0x8196, '＊'),
            (0x8197, '＠'),
            (0x8199, '☆'),
            (0x819A, '★'),
            (0x81A8, '→'),
            (0x81A9, '←'),
            (0x81AA, '↑'),
            (0x81AB, '↓'),
        ];
        for &(code, ch) in PUNCT {
            entries.push(CharmapEntry::new(
                code.to_be_bytes().to_vec(),
                ch.to_string(),
            ));
        }

        // Full-width digits 0-9 (0x824F..=0x8258 -> U+FF10..=U+FF19)
        for i in 0u8..10 {
            if let Some(ch) = char::from_u32(0xFF10 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x82, 0x4F + i], ch.to_string()));
            }
        }
        // Full-width uppercase A-Z (0x8260..=0x8279 -> U+FF21..=U+FF3A)
        for i in 0u8..26 {
            if let Some(ch) = char::from_u32(0xFF21 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x82, 0x60 + i], ch.to_string()));
            }
        }
        // Full-width lowercase a-z (0x8281..=0x829A -> U+FF41..=U+FF5A)
        for i in 0u8..26 {
            if let Some(ch) = char::from_u32(0xFF41 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x82, 0x81 + i], ch.to_string()));
            }
        }
        // Hiragana ぁ..=ん (0x829F..=0x82F1 -> U+3041..=U+3093)
        for i in 0u8..=0x52 {
            if let Some(ch) = char::from_u32(0x3041 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x82, 0x9F + i], ch.to_string()));
            }
        }
        // Katakana ァ..=ミ (0x8340..=0x837E -> U+30A1..=U+30DF)
        for i in 0u8..=0x3E {
            if let Some(ch) = char::from_u32(0x30A1 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x83, 0x40 + i], ch.to_string()));
            }
        }
        // Katakana ム..=ヶ (0x8380..=0x8396 -> U+30E0..=U+30F6)
        for i in 0u8..=0x16 {
            if let Some(ch) = char::from_u32(0x30E0 + u32::from(i)) {
                entries.push(CharmapEntry::new(vec![0x83, 0x80 + i], ch.to_string()));
            }
        }

        Self::from_entries(
            "shift-jis",
            "Shift-JIS (ASCII, half-width Katakana, JIS X 0208 Hiragana/Katakana/full-width, 0x00={END})",
            entries,
            true,
            false,
        )
        .expect("builtin shift-jis charmap is valid")
    }

    /// Built-in Capcom Mega Man Zero / Battle Network English charmap.
    ///
    /// Verified on retail *Mega Man Zero* (`AZCE`) and *Mega Man Zero 2* (`A62E`):
    /// `' '=0x00`, `'0'..='9'=0x01..=0x0A`, `'A'..='Z'=0x0B..=0x24`,
    /// `'a'..='z'=0x25..=0x3E`, `'!'=0xE5`, `'.'=0xE9`, `'\''=0xEB`, `','=0xEC`,
    /// `'\n'=0xFC`, `{END}=0xFF`.
    #[must_use]
    pub fn capcom_megaman_en() -> Self {
        let mut entries = Vec::with_capacity(72);
        entries.push(CharmapEntry::new(vec![0x00], " "));
        for (i, ch) in ('0'..='9').enumerate() {
            entries.push(CharmapEntry::new(vec![0x01 + i as u8], ch.to_string()));
        }
        for (i, ch) in ('A'..='Z').enumerate() {
            entries.push(CharmapEntry::new(vec![0x0B + i as u8], ch.to_string()));
        }
        for (i, ch) in ('a'..='z').enumerate() {
            entries.push(CharmapEntry::new(vec![0x25 + i as u8], ch.to_string()));
        }
        for (b, s) in [
            (0xE5, "!"),
            (0xE6, "?"),
            (0xE9, "."),
            (0xEB, "'"),
            (0xEC, ","),
            (0xFC, "\n"),
            (0xFF, "{END}"),
        ] {
            entries.push(CharmapEntry::new(vec![b], s));
        }
        Self::from_entries(
            "capcom-megaman-en",
            "Capcom Mega Man Zero / Battle Network English table (0x00=' ', 0x01='0', 0x0B='A', 0x25='a', 0xFF={END})",
            entries,
            false,
            false,
        )
        .expect("builtin capcom-megaman-en charmap is valid")
    }

    /// Built-in Capcom *Breath of Fire* 1/2 English charmap.
    ///
    /// Verified on retail *Breath of Fire* (`ABFE`) and *Breath of Fire II* (`AB2E`):
    /// `{END}=0x00`, `' '=0x02`, `'\n'=0x03`, `'0'..='9'=0x20..=0x29`,
    /// `'A'..='Z'=0x2A..=0x43`, `'.'=0x45`, `'a'..='z'=0x48..=0x61`, `','=0x63`.
    #[must_use]
    pub fn breath_of_fire_en() -> Self {
        let mut entries = Vec::with_capacity(68);
        entries.push(CharmapEntry::new(vec![0x00], "{END}"));
        entries.push(CharmapEntry::new(vec![0x02], " "));
        entries.push(CharmapEntry::new(vec![0x03], "\n"));
        for (i, ch) in ('0'..='9').enumerate() {
            entries.push(CharmapEntry::new(vec![0x20 + i as u8], ch.to_string()));
        }
        for (i, ch) in ('A'..='Z').enumerate() {
            entries.push(CharmapEntry::new(vec![0x2A + i as u8], ch.to_string()));
        }
        entries.push(CharmapEntry::new(vec![0x45], "."));
        for (i, ch) in ('a'..='z').enumerate() {
            entries.push(CharmapEntry::new(vec![0x48 + i as u8], ch.to_string()));
        }
        entries.push(CharmapEntry::new(vec![0x63], ","));
        Self::from_entries(
            "breath-of-fire-en",
            "Capcom Breath of Fire 1/2 English table (0x02=' ', 0x2A='A', 0x48='a', 0x00={END})",
            entries,
            false,
            false,
        )
        .expect("builtin breath-of-fire-en charmap is valid")
    }

    /// Built-in *Tactics Ogre: The Knight of Lodis* English charmap.
    ///
    /// Verified on retail *Tactics Ogre: The Knight of Lodis* (`ATOE`):
    /// `'A'..='Z'=0x00..=0x19`, `'a'..='z'=0x1A..=0x33`, `'0'..='9'=0x34..=0x3D`,
    /// `' '=0x89`, `{END}=0xFF`.
    #[must_use]
    pub fn tactics_ogre_en() -> Self {
        let mut entries = Vec::with_capacity(64);
        for (i, ch) in ('A'..='Z').enumerate() {
            entries.push(CharmapEntry::new(vec![i as u8], ch.to_string()));
        }
        for (i, ch) in ('a'..='z').enumerate() {
            entries.push(CharmapEntry::new(vec![0x1A + i as u8], ch.to_string()));
        }
        for (i, ch) in ('0'..='9').enumerate() {
            entries.push(CharmapEntry::new(vec![0x34 + i as u8], ch.to_string()));
        }
        entries.push(CharmapEntry::new(vec![0x89], " "));
        entries.push(CharmapEntry::new(vec![0xFF], "{END}"));
        Self::from_entries(
            "tactics-ogre-en",
            "Tactics Ogre: The Knight of Lodis English table (0x00='A', 0x1A='a', 0x89=' ', 0xFF={END})",
            entries,
            false,
            false,
        )
        .expect("builtin tactics-ogre-en charmap is valid")
    }

    /// Built-in *Metroid Fusion* 16-bit little-endian English charmap.
    ///
    /// Verified on retail *Metroid Fusion* (`AMTE`):
    /// `' '=0x0040`, `'!'=0x0041`, `'\''=0x0047`, `','=0x004C`, `'-'=0x004D`, `'.'=0x004E`,
    /// `'0'..='9'=0x0050..=0x0059`, `':'=0x005A`, `'?'=0x005F`,
    /// `'A'..='Z'=0x0081..=0x009A`, `'a'..='z'=0x00C1..=0x00DA`,
    /// `{PAGE}=0xFD00`, `'\n'=0xFE00`, `{END}=0xFF00`.
    #[must_use]
    pub fn metroid_fusion_en() -> Self {
        let mut entries = Vec::with_capacity(75);
        for (code, s) in [
            (0x0040u16, " "),
            (0x0041, "!"),
            (0x0047, "'"),
            (0x004C, ","),
            (0x004D, "-"),
            (0x004E, "."),
        ] {
            entries.push(CharmapEntry::new(code.to_le_bytes().to_vec(), s));
        }
        for (i, ch) in ('0'..='9').enumerate() {
            entries.push(CharmapEntry::new(
                (0x0050u16 + i as u16).to_le_bytes().to_vec(),
                ch.to_string(),
            ));
        }
        entries.push(CharmapEntry::new(0x005Au16.to_le_bytes().to_vec(), ":"));
        entries.push(CharmapEntry::new(0x005Fu16.to_le_bytes().to_vec(), "?"));
        for (i, ch) in ('A'..='Z').enumerate() {
            entries.push(CharmapEntry::new(
                (0x0081u16 + i as u16).to_le_bytes().to_vec(),
                ch.to_string(),
            ));
        }
        for (i, ch) in ('a'..='z').enumerate() {
            entries.push(CharmapEntry::new(
                (0x00C1u16 + i as u16).to_le_bytes().to_vec(),
                ch.to_string(),
            ));
        }
        entries.push(CharmapEntry::new(
            0xFD00u16.to_le_bytes().to_vec(),
            "{PAGE}",
        ));
        entries.push(CharmapEntry::new(0xFE00u16.to_le_bytes().to_vec(), "\n"));
        entries.push(CharmapEntry::new(
            0xFF00u16.to_le_bytes().to_vec(),
            "{END}",
        ));
        Self::from_entries(
            "metroid-fusion-en",
            "Metroid Fusion 16-bit LE English table (0x0040=' ', 0x0081='A', 0x00C1='a', 0xFF00={END})",
            entries,
            false,
            false,
        )
        .expect("builtin metroid-fusion-en charmap is valid")
    }

    /// Built-in standard UTF-16LE null-terminated Unicode charmap (`0x0000` = `{END}`).
    ///
    /// Supports full BMP (and surrogate-pair) UTF-16LE decoding and encoding, as used by
    /// *Gunstar Super Heroes* (`BHGE`) and other 16-bit localized GBA titles.
    #[must_use]
    pub fn utf16_le() -> Self {
        Self::from_entries(
            "utf16-le",
            "Standard UTF-16LE null-terminated Unicode (full BMP decode/encode, 0x0000={END})",
            vec![CharmapEntry::new(vec![0x00, 0x00], "{END}")],
            false,
            true,
        )
        .expect("builtin utf16-le charmap is valid")
    }

    /// Parse a standard fan-translation `.tbl` file (`HEX=TEXT`, multi-byte sequences,
    /// `#` and `//` comments, blank lines, `\n`/`\r`/`\t`/`\\` escapes).
    pub fn parse_tbl(name: impl Into<String>, input: &str) -> Result<Self> {
        let name = name.into();
        let input = input.strip_prefix('\u{FEFF}').unwrap_or(input);
        let mut entries: Vec<CharmapEntry> = Vec::new();
        let mut key_positions: HashMap<Vec<u8>, usize> = HashMap::new();

        for (line_idx, raw_line) in input.lines().enumerate() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            let Some((hex_part, val_part)) = line.split_once('=') else {
                return Err(Error::Malformed(format!(
                    ".tbl line {}: expected HEX=TEXT entry",
                    line_idx + 1
                )));
            };
            let hex_clean = hex_part.trim();
            let hex_clean = hex_clean
                .strip_prefix("0x")
                .or_else(|| hex_clean.strip_prefix("0X"))
                .unwrap_or(hex_clean);
            let bytes = fk_parse_hex_bytes(hex_clean).map_err(|e| {
                Error::Malformed(format!(".tbl line {}: {e}", line_idx + 1))
            })?;
            let text = unescape_tbl_value(val_part);
            if text.is_empty() {
                return Err(Error::Malformed(format!(
                    ".tbl line {}: empty mapped text after '='",
                    line_idx + 1
                )));
            }
            if let Some(&pos) = key_positions.get(&bytes) {
                entries[pos].text = text;
            } else {
                key_positions.insert(bytes.clone(), entries.len());
                entries.push(CharmapEntry::new(bytes, text));
            }
        }

        if entries.is_empty() {
            return Err(Error::Malformed(
                ".tbl file contains no valid HEX=TEXT entries".into(),
            ));
        }

        let desc = format!("Custom .tbl charmap ({name})");
        Self::from_entries(name, desc, entries, false, false)
    }

    /// Check if `bytes` starts with this charmap's string terminator, returning its byte length.
    #[must_use]
    pub fn terminator_len_at(&self, bytes: &[u8]) -> Option<usize> {
        if let Some(term) = &self.default_terminator {
            if bytes.starts_with(term) {
                return Some(term.len());
            }
        }
        None
    }

    /// Decode a single token from the start of `bytes`, returning `(decoded_text, bytes_consumed, is_mapped)`.
    #[must_use]
    pub fn decode_next(&self, bytes: &[u8]) -> Option<(String, usize, bool)> {
        if bytes.is_empty() {
            return None;
        }
        let b0 = bytes[0] as usize;
        let entries = self.inner.entries();
        if self.max_byte_len > 1 && self.has_multibyte_prefix[b0] {
            let max_try = self.max_byte_len.min(bytes.len());
            for len in (2..=max_try).rev() {
                if let Some(&idx) = self.multibyte_entry.get(&bytes[..len]) {
                    return Some((entries[idx].text.clone(), len, true));
                }
            }
        }
        if let Some(idx) = self.single_byte_entry[b0] {
            return Some((entries[idx].text.clone(), 1, true));
        }
        if self.utf16_le {
            if bytes.len() >= 2 {
                let code = u16::from_le_bytes([bytes[0], bytes[1]]);
                if code == 0x0000 {
                    return Some(("{END}".to_string(), 2, true));
                }
                if (0xD800..=0xDBFF).contains(&code) && bytes.len() >= 4 {
                    if let Ok(s) = decode_utf16_le(&bytes[..4]) {
                        return Some((s, 4, true));
                    }
                }
                if let Ok(s) = decode_utf16_le(&bytes[..2]) {
                    return Some((s, 2, true));
                }
                return Some((format!("<${:02X}{:02X}>", bytes[0], bytes[1]), 2, false));
            }
            return Some((format!("<${:02X}>", bytes[0]), 1, false));
        }
        if self.shift_jis_fallback
            && bytes.len() >= 2
            && is_shift_jis_lead(bytes[0])
            && is_shift_jis_trail(bytes[1])
        {
            return Some((format!("<${:02X}{:02X}>", bytes[0], bytes[1]), 2, false));
        }
        Some((format!("<${:02X}>", bytes[0]), 1, false))
    }

    /// Decode a byte slice into a UTF-8 string using longest-match greedy decoding.
    ///
    /// Unmapped bytes are emitted as `<$XX>` (or `<$XXXX>` for unmapped 2-byte Shift-JIS kanji).
    #[must_use]
    pub fn decode(&self, bytes: &[u8]) -> String {
        if !self.utf16_le && !self.shift_jis_fallback {
            if let Ok(text) = self.inner.decode_text(bytes) {
                return text;
            }
        }
        let mut out = String::new();
        let mut pos = 0usize;
        while pos < bytes.len() {
            if let Some((tok, consumed, _)) = self.decode_next(&bytes[pos..]) {
                out.push_str(&tok);
                pos += consumed;
            } else {
                break;
            }
        }
        out
    }

    /// Encode a UTF-8 string back into ROM bytes using longest-match greedy encoding.
    ///
    /// Supports raw hex escapes of the form `<$XX>` or `<$XXXX>` (any even number of hex digits).
    pub fn encode(&self, text: &str) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(if self.utf16_le {
            text.len() * 2
        } else {
            text.len()
        });
        let mut pos = 0usize;

        while pos < text.len() {
            let rest = &text[pos..];

            // Raw hex escape: <$XX> or <$XXXX> ...
            if let Some(after_prefix) = rest.strip_prefix("<$") {
                if let Some(close_idx) = after_prefix.find('>') {
                    let hex_str = &after_prefix[..close_idx];
                    if !hex_str.is_empty()
                        && hex_str.len().is_multiple_of(2)
                        && hex_str.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        for chunk in hex_str.as_bytes().chunks(32) {
                            let chunk_str = std::str::from_utf8(chunk)
                                .map_err(|_| Error::Malformed(format!("invalid hex {hex_str:?}")))?;
                            out.extend_from_slice(&fk_parse_hex_bytes(chunk_str)?);
                        }
                        pos += 2 + close_idx + 1;
                        continue;
                    }
                }
            }

            // Find the next valid `<$...>` hex escape boundary so we can batch-encode the prefix.
            let seg_end = next_hex_escape_offset(rest).unwrap_or(rest.len());
            let segment = &rest[..seg_end];
            if self.utf16_le {
                encode_utf16_le_segment(segment, &mut out);
            } else {
                let encoded = self.inner.encode_without_terminator(segment).map_err(|e| {
                    Error::Malformed(format!(
                        "encode failed in charmap '{}' at byte offset {pos}: {e}",
                        self.name
                    ))
                })?;
                out.extend_from_slice(&encoded);
            }
            pos += seg_end;
        }

        Ok(out)
    }
}

fn next_hex_escape_offset(s: &str) -> Option<usize> {
    let mut search_from = 0usize;
    while let Some(rel) = s[search_from..].find("<$") {
        let start = search_from + rel;
        let after = &s[start + 2..];
        if let Some(close_idx) = after.find('>') {
            let hex_str = &after[..close_idx];
            if !hex_str.is_empty()
                && hex_str.len().is_multiple_of(2)
                && hex_str.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Some(start);
            }
        }
        search_from = start + 2;
    }
    None
}

fn encode_utf16_le_segment(mut segment: &str, out: &mut Vec<u8>) {
    while let Some(idx) = segment.find("{END}") {
        if idx > 0 {
            out.extend_from_slice(&encode_utf16_le(&segment[..idx]));
        }
        out.extend_from_slice(&[0x00, 0x00]);
        segment = &segment[idx + 5..];
    }
    if !segment.is_empty() {
        out.extend_from_slice(&encode_utf16_le(segment));
    }
}

fn parse_signed_offset(s: &str) -> Result<i16> {
    let s = s.trim();
    let (neg, body) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    let mag: i16 = if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i16::from_str_radix(hex, 16)
            .map_err(|_| Error::Malformed(format!("invalid hex offset {s:?}")))?
    } else {
        body.parse::<i16>()
            .map_err(|_| Error::Malformed(format!("invalid integer offset {s:?}")))?
    };
    Ok(if neg { -mag } else { mag })
}

fn unescape_tbl_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    let mut chars = val.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tbl_handles_comments_multibyte_and_escapes() {
        let tbl = "\
# Pokemon-style custom table
// Another comment

20= 
BB=A
BC=B
FE=\\n
FF={END}
FC01={COLOR:01}
FC02={COLOR:02}
";
        let cm = Charmap::parse_tbl("custom", tbl).unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0xFF][..]));

        let bytes = [0xFC, 0x01, 0xBB, 0x20, 0xBC, 0xFE, 0xFC, 0x02, 0x99, 0xFF];
        let decoded = cm.decode(&bytes);
        assert_eq!(decoded, "{COLOR:01}A B\n{COLOR:02}<$99>{END}");

        let reencoded = cm.encode(&decoded).unwrap();
        assert_eq!(reencoded, bytes);
    }

    #[test]
    fn pokemon_gen3_en_roundtrip() {
        let cm = Charmap::builtin("pokemon-gen3-en").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0xFF][..]));

        let text = "Hello, Trainer! “Pikachu” Lv.50♂/♀…\n{SCROLL}{PAGE}{CTRL}{VAR}{END}";
        let encoded = cm.encode(text).unwrap();
        assert_eq!(encoded[0], 0xBB + (b'H' - b'A'));
        assert_eq!(*encoded.last().unwrap(), 0xFF);

        let decoded = cm.decode(&encoded);
        assert_eq!(decoded, text);
    }

    #[test]
    fn ascii_and_ascii_offset_roundtrip() {
        let ascii = Charmap::builtin("ascii").unwrap();
        let bytes = ascii.encode("GBA Text 123!\n{END}").unwrap();
        assert_eq!(bytes, b"GBA Text 123!\n\0");
        assert_eq!(ascii.decode(&bytes), "GBA Text 123!\n{END}");

        let shifted = Charmap::builtin("ascii-offset:-0x20").unwrap();
        let enc = shifted.encode("ABC").unwrap();
        assert_eq!(enc, vec![0x21, 0x22, 0x23]);
        assert_eq!(shifted.decode(&enc), "ABC");
    }

    #[test]
    fn shift_jis_roundtrip_and_kanji_fallback() {
        let sjis = Charmap::builtin("shift-jis").unwrap();
        assert_eq!(sjis.default_terminator(), Some(&[0x00][..]));

        let text = "GBAゲーム「テスト」ｱｲｳ！Ａ１\n<$93FA><$967B>{END}";
        let encoded = sjis.encode(text).unwrap();
        let decoded = sjis.decode(&encoded);
        assert_eq!(decoded, text);
    }

    #[test]
    fn unmapped_char_returns_error() {
        let ascii = Charmap::ascii();
        assert!(ascii.encode("Hello 🌟").is_err());
    }

    #[test]
    fn capcom_megaman_en_roundtrip() {
        let cm = Charmap::builtin("capcom-megaman-en").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0xFF][..]));
        let text = "Thank you,\nZero! 09{END}";
        let enc = cm.encode(text).unwrap();
        assert_eq!(enc[0], 0x0B + (b'T' - b'A'));
        assert_eq!(*enc.last().unwrap(), 0xFF);
        assert_eq!(cm.decode(&enc), text);
    }

    #[test]
    fn breath_of_fire_en_roundtrip() {
        let cm = Charmap::builtin("breath-of-fire-en").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0x00][..]));
        let text = "Dark Dragon King,\nvowed 123.{END}";
        let enc = cm.encode(text).unwrap();
        assert_eq!(enc[0], 0x2A + (b'D' - b'A'));
        assert_eq!(enc[1], 0x48); // 'a'
        assert_eq!(*enc.last().unwrap(), 0x00);
        assert_eq!(cm.decode(&enc), text);
    }

    #[test]
    fn tactics_ogre_en_roundtrip() {
        let cm = Charmap::builtin("tactics-ogre-en").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0xFF][..]));
        let text = "Alphonse Knight 42{END}";
        let enc = cm.encode(text).unwrap();
        assert_eq!(enc[0], 0x00); // 'A'
        assert_eq!(enc[8], 0x89); // ' '
        assert_eq!(*enc.last().unwrap(), 0xFF);
        assert_eq!(cm.decode(&enc), text);
    }

    #[test]
    fn metroid_fusion_en_roundtrip() {
        let cm = Charmap::builtin("metroid-fusion-en").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0x00, 0xFF][..]));
        let text = "Samus, Sector 1!\nStop.{PAGE}{END}";
        let enc = cm.encode(text).unwrap();
        assert_eq!(&enc[0..2], &0x0093u16.to_le_bytes()); // 'S'
        assert_eq!(&enc[enc.len() - 2..], &0xFF00u16.to_le_bytes());
        assert_eq!(cm.decode(&enc), text);
    }

    #[test]
    fn utf16_le_full_bmp_roundtrip() {
        let cm = Charmap::builtin("utf16-le").unwrap();
        assert_eq!(cm.default_terminator(), Some(&[0x00, 0x00][..]));
        let text = "Gunstar Super Heroes! 日本語 Café ★{END}";
        let enc = cm.encode(text).unwrap();
        // 'G' = 0x0047 LE
        assert_eq!(&enc[0..2], &[0x47, 0x00]);
        // {END} = 0x0000
        assert_eq!(&enc[enc.len() - 2..], &[0x00, 0x00]);
        assert_eq!(cm.decode(&enc), text);
    }

    #[test]
    fn parse_tbl_strips_utf8_bom() {
        let tbl = "\u{FEFF}41=A\n42=B\n00={END}\n";
        let cm = Charmap::parse_tbl("bom-test", tbl).unwrap();
        assert_eq!(cm.decode(&[0x41, 0x42, 0x00]), "AB{END}");
        assert_eq!(cm.encode("AB{END}").unwrap(), vec![0x41, 0x42, 0x00]);
    }
}
