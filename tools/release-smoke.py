#!/usr/bin/env python3
"""Exercise a compiled gbakit CLI binary with 100% synthetic clean-room fixtures."""
import argparse
import csv
import hashlib
import io
import json
import os
import platform
import struct
import subprocess
import sys
import tempfile
from pathlib import Path


def run_cli(binary, *args, expect_ok=True):
    cmd = [str(binary), *(str(a) for a in args)]
    result = subprocess.run(cmd, capture_output=True, text=True)
    if "panicked at" in result.stderr or "RUST_BACKTRACE" in result.stderr:
        raise AssertionError(
            f"CLI panicked on {cmd[1:]}:\nstdout={result.stdout}\nstderr={result.stderr}"
        )
    if (result.returncode == 0) != expect_ok:
        raise AssertionError(
            f"unexpected exit code {result.returncode} (expect_ok={expect_ok}) for {cmd[1:]}:\n"
            f"stdout={result.stdout}\nstderr={result.stderr}"
        )
    return result


def compute_header_complement(header_a0_to_bd):
    total = 0
    for b in header_a0_to_bd:
        total = (total - b) & 0xFF
    return (total - 0x19) & 0xFF


def make_synthetic_rom(size=4096, title=b"SMOKETEST   ", code=b"ASMK"):
    rom = bytearray([0xFF] * size)
    # ARM branch entry at 0x00..0x04
    rom[0:4] = struct.pack("<I", 0xEA00002E)
    # Logo sentinel byte
    rom[0x04] = 0x24
    # Title (12 bytes), Game Code (4 bytes), Maker Code (2 bytes), Fixed Value 0x96
    rom[0xA0:0xAC] = title[:12].ljust(12, b" ")
    rom[0xAC:0xB0] = code[:4]
    rom[0xB0:0xB2] = b"01"
    rom[0xB2] = 0x96
    rom[0xBD] = compute_header_complement(rom[0xA0:0xBD])
    return rom


def make_synthetic_save_def():
    return {
        "id": "synthetic_smoke_save",
        "game_code": "ASMK",
        "title": "Synthetic Smoke Save",
        "media": "eeprom512",
        "size_bytes": 512,
        "magic_signatures": [
            {"offset": 0, "bytes": [0x53, 0x4D, 0x4F, 0x4B], "description": "SMOK magic"}
        ],
        "checksums": [
            {
                "name": "header_sum16",
                "algorithm": "sum16_le",
                "covered_start": 0,
                "covered_end": 62,
                "stored_offset": 62,
            }
        ],
        "fields": [
            {
                "name": "coins",
                "offset": 8,
                "size": 2,
                "type": "u16_le",
                "description": "Synthetic coins counter",
                "constraint": {
                    "kind": "unsigned-range",
                    "minimum": 0,
                    "maximum": 999,
                },
            },
            {
                "name": "stage",
                "offset": 10,
                "size": 1,
                "type": "u8",
                "description": "Synthetic stage index",
                "constraint": {
                    "kind": "unsigned-range",
                    "minimum": 1,
                    "maximum": 16,
                },
            },
        ],
    }


def make_synthetic_save_bytes(coins=120, stage=3):
    buf = bytearray(512)
    buf[0:4] = b"SMOK"
    buf[4:8] = bytes([0xA5, 0x5A, 0xC3, 0x3C])  # untouched sentinel bytes
    buf[8:10] = struct.pack("<H", coins)
    buf[10] = stage
    buf[11] = 0x7E  # untouched sentinel byte
    checksum = sum(buf[0:62]) & 0xFFFF
    buf[62:64] = struct.pack("<H", checksum)
    return bytes(buf)


def run_smoke(binary: Path):
    if not binary.is_file():
        raise FileNotFoundError(f"gbakit binary not found: {binary}")

    checks = []
    with tempfile.TemporaryDirectory(prefix="gbakit-release-smoke-") as tmp_str:
        work = Path(tmp_str)

        # 1. --version --json + capabilities --json schema sanity
        ver_out = run_cli(binary, "--version", "--json").stdout
        ver_doc = json.loads(ver_out)
        assert ver_doc["schema"] == "formatkit.build-identity.v1", ver_doc
        assert ver_doc["tool"] == "gbakit", ver_doc
        assert ver_doc.get("version"), ver_doc
        assert ver_doc.get("formatkit_version"), ver_doc
        checks.append("version-json")

        caps_out = run_cli(binary, "capabilities", "--json").stdout
        caps_doc = json.loads(caps_out)
        assert caps_doc["schema"] == "formatkit.capabilities.v1", caps_doc
        assert caps_doc["tool"] == "gbakit", caps_doc
        assert caps_doc["version"] == ver_doc["version"], (caps_doc["version"], ver_doc["version"])
        assert caps_doc["formatkit_version"] == ver_doc["formatkit_version"]
        assert isinstance(caps_doc.get("formats"), list) and len(caps_doc["formats"]) > 0
        checks.append("capabilities-json")

        # 2. Unicode & space filenames across info, rom expand, patch create/apply, save verify
        rom_bytes = bytes(make_synthetic_rom(4096))
        unicode_rom = work / "sample cart 測試.gba"
        unicode_rom.write_bytes(rom_bytes)

        info_doc = json.loads(run_cli(binary, "info", unicode_rom, "--json").stdout)
        assert info_doc["game_code"] == "ASMK", info_doc
        assert info_doc["valid_header"] is True, info_doc
        assert info_doc["header_checksum"] == info_doc["computed_checksum"], info_doc
        checks.append("unicode-rom-info")

        expanded_rom = work / "expanded cart 測試.gba"
        exp_doc = json.loads(
            run_cli(binary, "rom", "expand", unicode_rom, "--next-pow2", "-o", expanded_rom, "--json").stdout
        )
        assert exp_doc["original_size"] == 4096 and exp_doc["expanded_size"] == 1048576, exp_doc
        expanded_bytes = expanded_rom.read_bytes()
        assert len(expanded_bytes) == 1048576 and expanded_bytes[:4096] == rom_bytes
        checks.append("unicode-rom-expand")

        modified_rom = work / "modified cart 測試.gba"
        mod_buf = bytearray(rom_bytes)
        mod_buf[0x300:0x308] = b"PATCHED!"
        modified_rom.write_bytes(bytes(mod_buf))

        patch_file = work / "delta 測試.bps"
        patched_rom = work / "patched cart 測試.gba"
        run_cli(binary, "patch", "create", unicode_rom, modified_rom, "-o", patch_file)
        run_cli(binary, "patch", "apply", patch_file, unicode_rom, patched_rom)
        assert patched_rom.read_bytes() == bytes(mod_buf)
        assert unicode_rom.read_bytes() == rom_bytes
        checks.append("unicode-patch-roundtrip")

        save_def_path = work / "synthetic_save_def.json"
        save_def_path.write_text(json.dumps(make_synthetic_save_def(), indent=2), encoding="utf-8")
        unicode_save = work / "sample save 測試.sav"
        valid_save_bytes = make_synthetic_save_bytes(coins=120, stage=3)
        unicode_save.write_bytes(valid_save_bytes)

        ver_save_doc = json.loads(run_cli(binary, "save", "verify", save_def_path, unicode_save).stdout)
        assert ver_save_doc["valid"] is True, ver_save_doc
        checks.append("unicode-save-verify")

        # 3. Directory-output refusal & wrong-identity / blank 0x00 / 0xFF save refusal
        out_dir = work / "existing_dir"
        out_dir.mkdir()
        sentinel_file = out_dir / "keep.txt"
        sentinel_file.write_text("untouched", encoding="utf-8")

        run_cli(binary, "rom", "expand", unicode_rom, "--next-pow2", "-o", out_dir, expect_ok=False)
        run_cli(binary, "save", "fix", save_def_path, unicode_save, "-o", out_dir, expect_ok=False)
        assert sentinel_file.read_text(encoding="utf-8") == "untouched"
        checks.append("directory-output-refusal")

        blank_00 = work / "blank_00.sav"
        blank_ff = work / "blank_ff.sav"
        blank_00.write_bytes(bytes([0x00] * 512))
        blank_ff.write_bytes(bytes([0xFF] * 512))
        run_cli(binary, "save", "verify", save_def_path, blank_00, expect_ok=False)
        run_cli(binary, "save", "verify", save_def_path, blank_ff, expect_ok=False)
        checks.append("blank-save-refusal")

        # 4. Save repair, export-schema, constraint refusal, and valid edit round-trip
        damaged_save = work / "damaged.sav"
        dmg_buf = bytearray(valid_save_bytes)
        dmg_buf[62] ^= 0xFF
        damaged_save.write_bytes(bytes(dmg_buf))
        run_cli(binary, "save", "verify", save_def_path, damaged_save, expect_ok=False)

        repaired_save = work / "repaired.sav"
        run_cli(binary, "save", "fix", save_def_path, damaged_save, "-o", repaired_save)
        rep_ver = json.loads(run_cli(binary, "save", "verify", save_def_path, repaired_save).stdout)
        assert rep_ver["valid"] is True, rep_ver
        assert repaired_save.read_bytes() == valid_save_bytes
        checks.append("save-fix-roundtrip")

        save_schema_path = work / "synthetic_save.schema.json"
        exp_schema_doc = json.loads(
            run_cli(binary, "save", "export-schema", save_def_path, "-o", save_schema_path, "--json").stdout
        )
        assert exp_schema_doc["ok"] is True and exp_schema_doc["schema_version"] == "formatkit.schema/1"
        run_cli(binary, "schema", "verify", unicode_save, "--schema", save_schema_path, "--json")

        # Directory-output refusal on schema patch
        run_cli(
            binary, "schema", "patch", unicode_save, "--schema", save_schema_path,
            "--set", "coins=42", "-o", out_dir, expect_ok=False,
        )

        # Out-of-range constraint refusal leaves original untouched and does not create output
        refused_save = work / "refused_save.sav"
        run_cli(
            binary, "schema", "patch", unicode_save, "--schema", save_schema_path,
            "--set", "coins=9999", "-o", refused_save, expect_ok=False,
        )
        assert not refused_save.exists()
        assert unicode_save.read_bytes() == valid_save_bytes
        checks.append("save-constraint-refusal")

        # Valid edit round-trip with checksum re-signing & untouched sentinel byte conservation
        edited_save = work / "edited_save.sav"
        run_cli(
            binary, "schema", "patch", unicode_save, "--schema", save_schema_path,
            "--set", "coins=42", "-o", edited_save, "--json",
        )
        edited_bytes = edited_save.read_bytes()
        assert struct.unpack_from("<H", edited_bytes, 8)[0] == 42
        assert edited_bytes[4:8] == bytes([0xA5, 0x5A, 0xC3, 0x3C])
        assert edited_bytes[11] == 0x7E
        assert unicode_save.read_bytes() == valid_save_bytes
        edited_ver = json.loads(run_cli(binary, "save", "verify", save_def_path, edited_save).stdout)
        assert edited_ver["valid"] is True, edited_ver
        run_cli(binary, "schema", "verify", edited_save, "--schema", save_schema_path, "--json")
        checks.append("save-schema-patch-roundtrip")

        # 5. gba.data.schema end-to-end: map verify -> assets extract -> assets replace -> map verify
        ds_rom = make_synthetic_rom(4096, title=b"DATASCHEMA  ", code=b"ADSE")
        table_off = 0x0200
        raw_table = bytes([
            1, 0xAA, 10, 0, 100, 0,
            2, 0xBB, 25, 0, 250, 0,
            3, 0xCC, 40, 0, 244, 1,
        ])
        ds_rom[table_off : table_off + len(raw_table)] = raw_table
        ds_rom_bytes = bytes(ds_rom)
        ds_rom_path = work / "data_schema.gba"
        ds_rom_path.write_bytes(ds_rom_bytes)

        item_schema = {
            "schema_version": "formatkit.schema/1",
            "id": "synthetic.smoke.items",
            "endian": "little",
            "coverage": "sparse",
            "body": {
                "kind": "record_table",
                "stride": 6,
                "count": {"kind": "fixed", "count": 3},
                "fields": [
                    {"name": "id", "offset": 0, "field_type": {"kind": "u8"}, "bounds": {"min": 1, "max": 100}},
                    {"name": "atk", "offset": 2, "field_type": {"kind": "u16"}, "bounds": {"min": 0, "max": 999}},
                    {"name": "cost", "offset": 4, "field_type": {"kind": "u16"}},
                ],
            },
        }
        asset_map = {
            "schema": "formatkit.asset-map.v1",
            "schema_version": 1,
            "kit": "gbakit",
            "media": {
                "kind": "flat-rom",
                "fingerprint": {"rom_sha256": hashlib.sha256(ds_rom_bytes).hexdigest()},
                "total_bytes": len(ds_rom_bytes),
            },
            "entries": [
                {
                    "id": "items",
                    "offset": table_off,
                    "size": len(raw_table),
                    "status": "mapped",
                    "format_id": "gba.data.schema",
                    "mapping": {
                        "kind": "exe-indexed",
                        "params": {"schema": item_schema},
                    },
                }
            ],
        }
        map_path = work / "data_schema_map.json"
        map_path.write_text(json.dumps(asset_map, indent=2), encoding="utf-8")

        mv_doc = json.loads(run_cli(binary, "map", "verify", ds_rom_path, map_path, "--json").stdout)
        assert mv_doc["valid"] is True and mv_doc["entries_decoded"] == 1, mv_doc

        # Wrong-identity refusal: verify modified ROM against original asset map
        run_cli(binary, "map", "verify", modified_rom, map_path, "--json", expect_ok=False)
        checks.append("wrong-identity-refusal")

        extracted_items = work / "items.json"
        run_cli(
            binary, "assets", "extract", ds_rom_path,
            "--asset-map", map_path, "--id", "items", "-o", extracted_items, "--json",
        )
        extracted_doc = json.loads(extracted_items.read_text(encoding="utf-8"))
        assert extracted_doc["schema_id"] == "synthetic.smoke.items"
        assert extracted_doc["value"]["rows"][0]["atk"] == 10

        edits_path = work / "items_edits.json"
        edits_path.write_text(
            json.dumps([
                {"path": "rows[0].atk", "value": 123},
                {"path": "rows[2].cost", "value": 888},
            ]),
            encoding="utf-8",
        )

        # Directory-output refusal on assets replace even with --force
        run_cli(
            binary, "assets", "replace", ds_rom_path,
            "--asset-map", map_path, "--id", "items", "--input", edits_path,
            "-o", out_dir, "--force", expect_ok=False,
        )

        ds_rom_patched = work / "data_schema_patched.gba"
        run_cli(
            binary, "assets", "replace", ds_rom_path,
            "--asset-map", map_path, "--id", "items", "--input", edits_path,
            "-o", ds_rom_patched, "--json",
        )
        patched_ds_bytes = ds_rom_patched.read_bytes()
        # Untouched sentinel bytes conserved
        assert patched_ds_bytes[table_off + 1] == 0xAA
        assert patched_ds_bytes[table_off + 7] == 0xBB
        assert patched_ds_bytes[table_off + 13] == 0xCC
        # Edited fields updated
        assert struct.unpack_from("<H", patched_ds_bytes, table_off + 2)[0] == 123
        assert struct.unpack_from("<H", patched_ds_bytes, table_off + 16)[0] == 888

        asset_map["media"]["fingerprint"]["rom_sha256"] = hashlib.sha256(patched_ds_bytes).hexdigest()
        patched_map_path = work / "data_schema_map_patched.json"
        patched_map_path.write_text(json.dumps(asset_map, indent=2), encoding="utf-8")
        mv_after = json.loads(
            run_cli(binary, "map", "verify", ds_rom_patched, patched_map_path, "--json").stdout
        )
        assert mv_after["valid"] is True and mv_after["entries_decoded"] == 1, mv_after
        checks.append("gba-data-schema-roundtrip")

        # 6. table scan + table export-schema + schema decode --csv + schema patch --csv
        tbl_rom = make_synthetic_rom(0x2000, title=b"TABLESMOKE  ", code=b"ATBL")
        ptrs = [
            0x08001000, 0x08001020, 0x00000000, 0x08001040, 0x08001060,
            0x08001080, 0x080010A0, 0x080010C0, 0x080010E0, 0x08001100,
        ]
        for idx, ptr in enumerate(ptrs):
            struct.pack_into("<I", tbl_rom, 0x200 + idx * 4, ptr)
        for i in range(32):
            row = 0x400 + i * 16
            struct.pack_into("<H", tbl_rom, row, 100 + i * 17)
            tbl_rom[row + 2] = (20 + (i * 7) % 100) & 0xFF
            tbl_rom[row + 3] = (10 + (i * 11) % 80) & 0xFF
            struct.pack_into("<I", tbl_rom, row + 4, 0x08001200 + i * 32)
            tbl_rom[row + 8] = i % 4
            tbl_rom[row + 9] = 0x01 if i % 2 == 0 else 0x03
            struct.pack_into("<H", tbl_rom, row + 10, 50 + i * 25)
            struct.pack_into("<I", tbl_rom, row + 12, i * 3)

        tbl_rom_bytes = bytes(tbl_rom)
        tbl_rom_path = work / "table_smoke.gba"
        tbl_rom_path.write_bytes(tbl_rom_bytes)

        scan_doc = json.loads(run_cli(binary, "table", "scan", tbl_rom_path, "--json").stdout)
        assert scan_doc["ok"] is True
        assert scan_doc["total_pointer_tables"] == 1
        assert scan_doc["total_record_tables"] == 1
        assert scan_doc["record_tables"][0]["offset"] == "0x00000400"
        assert scan_doc["record_tables"][0]["stride"] == 16
        assert scan_doc["record_tables"][0]["count"] == 32

        rec_schema_path = work / "records.schema.json"
        run_cli(
            binary, "table", "export-schema", tbl_rom_path,
            "--offset", "0x400", "--count", "32", "--stride", "16", "--kind", "record",
            "-o", rec_schema_path, "--json",
        )

        csv_path = work / "records.csv"
        run_cli(
            binary, "schema", "decode", tbl_rom_path,
            "--schema", rec_schema_path, "--csv", csv_path, "--json",
        )
        rows = list(csv.reader(io.StringIO(csv_path.read_text(encoding="utf-8"))))
        assert len(rows) == 33, f"expected header + 32 rows, got {len(rows)}"
        header = rows[0]
        # Edit first data row's first numeric column after row index
        edit_col = 1
        original_val = int(rows[1][edit_col])
        new_val = original_val + 7
        rows[1][edit_col] = str(new_val)

        edited_csv_path = work / "records_edited.csv"
        buf_io = io.StringIO()
        writer = csv.writer(buf_io, lineterminator="\n")
        writer.writerows(rows)
        edited_csv_path.write_text(buf_io.getvalue(), encoding="utf-8")

        csv_patched_rom = work / "table_smoke_patched.gba"
        run_cli(
            binary, "schema", "patch", tbl_rom_path,
            "--schema", rec_schema_path, "--csv", edited_csv_path,
            "-o", csv_patched_rom, "--json",
        )

        redecoded_csv = work / "records_redecoded.csv"
        run_cli(
            binary, "schema", "decode", csv_patched_rom,
            "--schema", rec_schema_path, "--csv", redecoded_csv, "--json",
        )
        rows_after = list(csv.reader(io.StringIO(redecoded_csv.read_text(encoding="utf-8"))))
        assert rows_after[0] == header
        assert int(rows_after[1][edit_col]) == new_val
        assert rows_after[2:] == rows[2:]
        patched_tbl_bytes = csv_patched_rom.read_bytes()
        assert patched_tbl_bytes[:0x400] == tbl_rom_bytes[:0x400]
        assert patched_tbl_bytes[0x400 + 16 :] == tbl_rom_bytes[0x400 + 16 :]
        checks.append("table-scan-csv-roundtrip")

    return {
        "schema": "gbakit.release-smoke.v1",
        "status": "PASS",
        "binary": str(binary),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "version": ver_doc["version"],
        "formatkit_version": ver_doc["formatkit_version"],
        "checks": checks,
        "platform": {
            "system": platform.system(),
            "machine": platform.machine(),
            "release": platform.release(),
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    default_bin = Path("target/release/gbakit" + (".exe" if os.name == "nt" else ""))
    parser.add_argument(
        "--bin",
        dest="binary",
        type=Path,
        default=default_bin,
        help="Path to the compiled gbakit CLI binary (default: target/release/gbakit)",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit structured JSON summary on stdout",
    )
    args = parser.parse_args()
    try:
        report = run_smoke(args.binary)
    except Exception as exc:
        if args.json:
            print(json.dumps({"schema": "gbakit.release-smoke.v1", "status": "FAIL", "error": str(exc)}, indent=2))
        else:
            print(f"FAIL: {exc}", file=sys.stderr)
        return 1

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(
            f"PASS: gbakit {report['version']} (formatkit {report['formatkit_version']}) "
            f"— {len(report['checks'])} smoke checks passed: {', '.join(report['checks'])}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
