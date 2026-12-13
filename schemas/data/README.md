# Flagship GBA `gba.data.schema` Packs (`formatkit.schema/1`)

This directory contains retail-ROM-verified `formatkit.schema/1` (`gba.data.schema`) declarative data-table schemas for 22 flagship Game Boy Advance titles (49 tables total).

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
| Pokémon LeafGreen | `BPGE` (v1) | [`bpge_battle_moves.schema.json`](bpge_battle_moves.schema.json) | `gba.bpge.battle_moves` | `0x250C50` | 12 B | 355 | 4,260 B | 9 |
| Pokémon LeafGreen | `BPGE` (v1) | [`bpge_species_info.schema.json`](bpge_species_info.schema.json) | `gba.bpge.species_info` | `0x2547D0` | 28 B | 412 | 11,536 B | 23 |
| Pokémon LeafGreen | `BPGE` (v1) | [`bpge_items.schema.json`](bpge_items.schema.json) | `gba.bpge.items` | `0x3DAED4` | 44 B | 375 | 16,500 B | 13 |
| Pokémon Ruby | `AXVE` (v2) | [`axve_battle_moves.schema.json`](axve_battle_moves.schema.json) | `gba.axve.battle_moves` | `0x1FB144` | 12 B | 355 | 4,260 B | 9 |
| Pokémon Ruby | `AXVE` (v2) | [`axve_species_info.schema.json`](axve_species_info.schema.json) | `gba.axve.species_info` | `0x1FEC30` | 28 B | 412 | 11,536 B | 23 |
| Pokémon Ruby | `AXVE` (v2) | [`axve_items.schema.json`](axve_items.schema.json) | `gba.axve.items` | `0x3C5580` | 44 B | 349 | 15,356 B | 13 |
| Pokémon Sapphire | `AXPE` (v2) | [`axpe_battle_moves.schema.json`](axpe_battle_moves.schema.json) | `gba.axpe.battle_moves` | `0x1FB0D4` | 12 B | 355 | 4,260 B | 9 |
| Pokémon Sapphire | `AXPE` (v2) | [`axpe_species_info.schema.json`](axpe_species_info.schema.json) | `gba.axpe.species_info` | `0x1FEBC0` | 28 B | 412 | 11,536 B | 23 |
| Pokémon Sapphire | `AXPE` (v2) | [`axpe_items.schema.json`](axpe_items.schema.json) | `gba.axpe.items` | `0x3C55DC` | 44 B | 349 | 15,356 B | 13 |
| Fire Emblem | `AE7E` (v0) | [`ae7e_items.schema.json`](ae7e_items.schema.json) | `gba.ae7e.items` | `0xBE222C` | 36 B | 159 | 5,724 B | 20 |
| Fire Emblem | `AE7E` (v0) | [`ae7e_classes.schema.json`](ae7e_classes.schema.json) | `gba.ae7e.classes` | `0xBE015C` | 84 B | 100 | 8,400 B | 40 |
| Fire Emblem: The Sacred Stones | `BE8E` (v0) | [`be8e_items.schema.json`](be8e_items.schema.json) | `gba.be8e.items` | `0x809B10` | 36 B | 206 | 7,416 B | 20 |
| Fire Emblem: The Sacred Stones | `BE8E` (v0) | [`be8e_classes.schema.json`](be8e_classes.schema.json) | `gba.be8e.classes` | `0x807110` | 84 B | 128 | 10,752 B | 40 |
| Golden Sun | `AGSE` (v0) | [`agse_items.schema.json`](agse_items.schema.json) | `gba.agse.items` | `0x07B6A8` | 44 B | 269 | 11,836 B | 10 |
| Golden Sun | `AGSE` (v0) | [`agse_abilities.schema.json`](agse_abilities.schema.json) | `gba.agse.abilities` | `0x07EE58` | 16 B | 519 | 8,304 B | 9 |
| Golden Sun: The Lost Age | `AGFE` (v0) | [`agfe_items.schema.json`](agfe_items.schema.json) | `gba.agfe.items` | `0x0B2364` | 44 B | 461 | 20,284 B | 10 |
| Golden Sun: The Lost Age | `AGFE` (v0) | [`agfe_abilities.schema.json`](agfe_abilities.schema.json) | `gba.agfe.abilities` | `0x0B7C14` | 12 B | 734 | 8,808 B | 9 |
| Final Fantasy Tactics Advance | `AFXE` (v0) | [`afxe_items.schema.json`](afxe_items.schema.json) | `gba.afxe.items` | `0x51D180` | 32 B | 376 | 12,032 B | 16 |
| Final Fantasy Tactics Advance | `AFXE` (v0) | [`afxe_abilities.schema.json`](afxe_abilities.schema.json) | `gba.afxe.abilities` | `0x55187C` | 28 B | 347 | 9,716 B | 10 |
| Mother 3 | `A3UJ` (v0) | [`a3uj_enemies.schema.json`](a3uj_enemies.schema.json) | `gba.a3uj.enemies` | `0x0D0D28` | 144 B | 256 | 36,864 B | 10 |
| Mother 3 | `A3UJ` (v0) | [`a3uj_psi.schema.json`](a3uj_psi.schema.json) | `gba.a3uj.psi` | `0x0E1908` | 56 B | 100 | 5,600 B | 7 |
| Mother 3 | `A3UJ` (v0) | [`a3uj_items.schema.json`](a3uj_items.schema.json) | `gba.a3uj.items` | `0x0E5108` | 108 B | 256 | 27,648 B | 8 |
| Metroid Fusion | `AMTE` (v0) | [`amte_sprite_stats.schema.json`](amte_sprite_stats.schema.json) | `gba.amte.sprite_stats` | `0x2E4D4C` | 14 B | 207 | 2,898 B | 7 |
| Metroid Fusion | `AMTE` (v0) | [`amte_secondary_sprite_stats.schema.json`](amte_secondary_sprite_stats.schema.json) | `gba.amte.secondary_sprite_stats` | `0x2E589E` | 8 B | 131 | 1,048 B | 4 |
| Metroid: Zero Mission | `BMXE` (v0) | [`bmxe_sprite_stats.schema.json`](bmxe_sprite_stats.schema.json) | `gba.bmxe.sprite_stats` | `0x2B0D68` | 18 B | 206 | 3,708 B | 9 |
| Metroid: Zero Mission | `BMXE` (v0) | [`bmxe_secondary_sprite_stats.schema.json`](bmxe_secondary_sprite_stats.schema.json) | `gba.bmxe.secondary_sprite_stats` | `0x2B1BE4` | 18 B | 77 | 1,386 B | 9 |
| Castlevania: Aria of Sorrow | `A2CE` (v0) | [`a2ce_enemies.schema.json`](a2ce_enemies.schema.json) | `gba.a2ce.enemies` | `0x0E9644` | 36 B | 113 | 4,068 B | 13 |
| Castlevania: Aria of Sorrow | `A2CE` (v0) | [`a2ce_items.schema.json`](a2ce_items.schema.json) | `gba.a2ce.items` | `0x505B3C` | 16 B | 32 | 512 B | 6 |
| Castlevania: Aria of Sorrow | `A2CE` (v0) | [`a2ce_weapons.schema.json`](a2ce_weapons.schema.json) | `gba.a2ce.weapons` | `0x505D3C` | 28 B | 59 | 1,652 B | 10 |
| Castlevania: Aria of Sorrow | `A2CE` (v0) | [`a2ce_armor.schema.json`](a2ce_armor.schema.json) | `gba.a2ce.armor` | `0x5063B0` | 20 B | 45 | 900 B | 10 |
| Castlevania: Harmony of Dissonance | `ACHE` (v0) | [`ache_items.schema.json`](ache_items.schema.json) | `gba.ache.items` | `0x4B24A4` | 12 B | 37 | 444 B | 4 |
| Castlevania: Harmony of Dissonance | `ACHE` (v0) | [`ache_equipment.schema.json`](ache_equipment.schema.json) | `gba.ache.equipment` | `0x4B2660` | 12 B | 128 | 1,536 B | 9 |
| Castlevania: Circle of the Moon | `AAME` (v0) | [`aame_enemies.schema.json`](aame_enemies.schema.json) | `gba.aame.enemies` | `0x0CB2B8` | 20 B | 142 | 2,840 B | 10 |
| The Legend of Zelda: The Minish Cap | `BZME` (v0) | [`bzme_items.schema.json`](bzme_items.schema.json) | `gba.bzme.items` | `0x0FD5B4` | 8 B | 118 | 944 B | 6 |
| The Legend of Zelda: The Minish Cap | `BZME` (v0) | [`bzme_kinstone_fusions.schema.json`](bzme_kinstone_fusions.schema.json) | `gba.bzme.kinstone_fusions` | `0x0FE320` | 20 B | 102 | 2,040 B | 11 |
| The Legend of Zelda: The Minish Cap | `BZME` (v0) | [`bzme_shop_items.schema.json`](bzme_shop_items.schema.json) | `gba.bzme.shop_items` | `0x0CC954` | 12 B | 9 | 108 B | 6 |
| Advance Wars | `AWRE` (v1) | [`awre_units.schema.json`](awre_units.schema.json) | `gba.awre.units` | `0x283058` | 112 B | 25 | 2,800 B | 10 |
| Advance Wars 2: Black Hole Rising | `AW2E` (v0) | [`aw2e_units.schema.json`](aw2e_units.schema.json) | `gba.aw2e.units` | `0x5D5ABC` | 92 B | 25 | 2,300 B | 12 |
| Mario & Luigi: Superstar Saga | `A88E` (v0) | [`a88e_enemies.schema.json`](a88e_enemies.schema.json) | `gba.a88e.enemies` | `0x500A98` | 44 B | 189 | 8,316 B | 11 |
| Mario & Luigi: Superstar Saga | `A88E` (v0) | [`a88e_badges.schema.json`](a88e_badges.schema.json) | `gba.a88e.badges` | `0x3BD844` | 20 B | 44 | 880 B | 6 |
| Mario & Luigi: Superstar Saga | `A88E` (v0) | [`a88e_gear.schema.json`](a88e_gear.schema.json) | `gba.a88e.gear` | `0x3BE67C` | 20 B | 46 | 920 B | 7 |
| Mega Man Battle Network 3 White | `A6BE` (v0) | [`a6be_battle_chips.schema.json`](a6be_battle_chips.schema.json) | `gba.a6be.battle_chips` | `0x011510` | 32 B | 385 | 12,320 B | 12 |
| Mega Man Battle Network 6: Cybeast Gregar | `BR5E` (v0) | [`br5e_battle_chips.schema.json`](br5e_battle_chips.schema.json) | `gba.br5e.battle_chips` | `0x021DA8` | 44 B | 411 | 18,084 B | 10 |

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
