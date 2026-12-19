---
name: gbakit-codemod
description: Tool reference for locating free space and ARM/Thumb code hooks with gbakit, assembling ARM7TDMI/Thumb-1 payloads, applying byte-guarded patches with AGB header checksum recomputation, and exporting verified BPS/IPS patches.
---

# gbakit-codemod

## 1. Identify ROM, Fetch Maps & Inspect Free Space

```bash
gbakit info game.gba --json
SHA=$(sha256sum game.gba | awk '{print $1}')

curl -fsSL https://jidoughost-tl.github.io/gbakit/data/rom-index.json -o rom-index.json
SLUG=$(python3 -c 'import json,sys; print(json.load(open("rom-index.json"))[sys.argv[1]]["slug"])' "$SHA")

curl -fsSL "https://jidoughost-tl.github.io/gbakit/data/rom-maps/$SLUG.json" -o rom-map.json
curl -fsSL "https://jidoughost-tl.github.io/gbakit/data/asset-maps/$SLUG.json.gz" | gunzip > asset-map.json
```

- Check `rom-map.json` (`summary.max_free_run_bytes` and `banks`) and `asset-map.json` (`free_space`) for verified unused ROM space before placing new code.
- Never overwrite the 192-byte AGB cartridge header (`0x000000..0x0000BF`) unless intentionally updating the entry branch (`0x00..0x03`) or metadata; if header bytes `0xA0..0xBC` change, recompute the complement checksum byte at `0xBD`.
- If the ROM has insufficient free space, expand cleanly to the next power of 2 (up to 32 MiB):
  ```bash
  gbakit rom expand game.gba --next-pow2 -o work.gba --json
  ```

## 2. Trace ARM/Thumb Code & Pointer Tables

```bash
gbakit analyze trace game.gba --json
gbakit analyze callgraph game.gba --json
gbakit table scan game.gba --kind all --json
```

- GBA ROM is mapped at Wait State 0 `0x08000000` (file offset `0x000000`). Thumb branch targets have bit 0 set (`addr | 1`) in pointer tables and `BX` targets.

## 3. Assemble ARM7TDMI / Thumb-1 Code

Write `hook.s` (Thumb-1 example):

```asm
.syntax unified
.cpu arm7tdmi
.thumb

hook:
    push {r0-r3, lr}
    @ ... Thumb-1 hook body ...
    pop  {r0-r3, pc}
```

Assemble to flat binary and inspect hex bytes:

```bash
arm-none-eabi-as -mcpu=arm7tdmi -mthumb hook.s -o hook.o
arm-none-eabi-objcopy -O binary hook.o hook.bin
python3 -c 'print(" ".join(f"{b:02X}" for b in open("hook.bin","rb").read()))'
```

## 4. Apply Byte-Guarded Code Mods & Recompute Header Checksum

Use `gbakit assets replace-batch` to apply byte-guarded raw hex hunks, external `.ips`/`.bps` patches, and asset replacements atomically with byte-range collision checks and a single `0xBD` header checksum recompute:

```json
{
  "order": "code-mods-first",
  "code_mods": [
    {
      "label": "thumb-hook",
      "offset": "0x012340",
      "expected": "00 B5",
      "bytes": "00 F0 10 F8"
    }
  ],
  "replacements": []
}
```

```bash
gbakit assets replace-batch game.gba asset-map.json --spec codemod.json \
  -o patched.gba --ips codemod.ips --force --json
```

- Each `code_mods` entry accepts either a raw hunk (`offset` as integer or `"0x..."`, `bytes` as hex string or byte array, optional `expected` guard, optional `label`/`name`) or an external patch (`{"label": "...", "patch": "extra.bps"}`).
- Relative `"patch"` / `"input"` paths inside `codemod.json` resolve relative to **`codemod.json`'s parent directory**, not the current working directory.
- Pass `--allow-overlap` only when intentionally overlapping hunks or patching inside the GBA header (`0x00..0xC0`).
- If you patch a ROM externally, verify or repair the 8-bit AGB header complement checksum (`0xBD`) directly with:
  ```bash
  gbakit checksum patched.gba --check --json
  gbakit checksum patched.gba --fix -o patched.gba --force --json
  ```

## 5. Verify Header & Export BPS / IPS Patch

```bash
gbakit info patched.gba --json
gbakit checksum patched.gba --check --json

# Export BPS (supports > 16 MiB ROMs and built-in CRC32 verification) or IPS (< 16 MiB) and round-trip verify:
gbakit patch create game.gba patched.gba -o codemod.bps --format bps --force --json
gbakit patch apply codemod.bps game.gba check.gba --force --json
sha256sum patched.gba check.gba
```

- `patch apply` argument order is `<patch> <input> <new-output>`.
- `patch create` supports `--format bps`, `--format ips` (for edits strictly `< 16 MiB`), and `--format ups`. Both `patch create` and `patch apply` accept `--force` and `--json`.
