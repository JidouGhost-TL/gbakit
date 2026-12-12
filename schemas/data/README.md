# Flagship GBA RPG `gba.data.schema` Packs (`formatkit.schema/1`)

This directory contains retail-ROM-verified `formatkit.schema/1` (`gba.data.schema`) declarative data-table schemas for 5 flagship Game Boy Advance RPGs (12 tables total).

Every schema enforces outer ROM identity guards (`exact_size`, 4-byte game code at `0xAC`, and 1-byte revision at `0xBC`), uses `coverage: "sparse"` for bit-exact conservation of all untouched ROM bytes and unclaimed padding, and has been verified end-to-end against its retail ROM via `gbakit schema verify`, `gbakit schema decode --csv`, `gbakit schema patch --csv` (0-byte no-op diff), and targeted single-field mutation round-trips.

## Catalog

| Game | Code (Rev) | Schema File | Schema ID | ROM Offset | Stride | Rows | Table Bytes | Fields |
|---|---|---|---|---|---:|---:|---:|---:|
| Pokémon Emerald | `BPEE` (v0) | [`bpee_battle_moves.schema.json`](bpee_battle_moves.schema.json) | `gba.bpee.battle_moves` | `0x31C898` | 12 B | 355 | 4,260 B | 9 |
| Pokémon Emerald | `BPEE` (v0) | [`bpee_species_info.schema.json`](bpee_species_info.schema.json) | `gba.bpee.species_info` | `0x3203CC` | 28 B | 412 | 11,536 B | 23 |
| Pokémon Emerald | `BPEE` (v0) | [`bpee_items.schema.json`](bpee_items.schema.json) | `gba.bpee.items` | `0x5839A0` | 44 B | 377 | 16,588 B | 13 |
| Pokémon FireRed | `BPRE` (v1) | [`bpre_battle_moves.schema.json`](bpre_battle_moves.schema.json) | `gba.bpre.battle_moves` | `0x250C74` | 12 B | 355 | 4,260 B | 9 |
| Pokémon FireRed | `BPRE` (v1) | [`bpre_species_info.schema.json`](bpre_species_info.schema.json) | `gba.bpre.species_info` | `0x2547F4` | 28 B | 412 | 11,536 B | 23 |
| Pokémon FireRed | `BPRE` (v1) | [`bpre_items.schema.json`](bpre_items.schema.json) | `gba.bpre.items` | `0x3DB098` | 44 B | 375 | 16,500 B | 13 |
| Fire Emblem | `AE7E` (v0) | [`ae7e_items.schema.json`](ae7e_items.schema.json) | `gba.ae7e.items` | `0xBE222C` | 36 B | 159 | 5,724 B | 20 |
| Fire Emblem | `AE7E` (v0) | [`ae7e_classes.schema.json`](ae7e_classes.schema.json) | `gba.ae7e.classes` | `0xBE015C` | 84 B | 100 | 8,400 B | 40 |
| Golden Sun | `AGSE` (v0) | [`agse_items.schema.json`](agse_items.schema.json) | `gba.agse.items` | `0x07B6A8` | 44 B | 269 | 11,836 B | 10 |
| Golden Sun | `AGSE` (v0) | [`agse_abilities.schema.json`](agse_abilities.schema.json) | `gba.agse.abilities` | `0x07EE58` | 16 B | 519 | 8,304 B | 9 |
| Final Fantasy Tactics Advance | `AFXE` (v0) | [`afxe_items.schema.json`](afxe_items.schema.json) | `gba.afxe.items` | `0x51D180` | 32 B | 376 | 12,032 B | 16 |
| Final Fantasy Tactics Advance | `AFXE` (v0) | [`afxe_abilities.schema.json`](afxe_abilities.schema.json) | `gba.afxe.abilities` | `0x55187C` | 28 B | 347 | 9,716 B | 10 |

## Usage

```bash
# Verify a retail ROM against a schema (guards, bounds, coverage)
gbakit schema verify rom.gba --schema schemas/data/bpee_battle_moves.schema.json

# Decode all rows to RFC-4180 CSV
gbakit schema decode rom.gba --schema schemas/data/bpee_battle_moves.schema.json --csv moves.csv

# Patch from an edited CSV with bit-exact conservation of all untouched bytes
gbakit schema patch rom.gba --schema schemas/data/bpee_battle_moves.schema.json --csv moves.csv -o rom_patched.gba

# Patch a single field directly via --set
gbakit schema patch rom.gba --schema schemas/data/bpee_battle_moves.schema.json --set rows[1].power=65 -o rom_patched.gba
```
