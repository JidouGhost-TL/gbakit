#!/usr/bin/env python3
"""Zero-trust public release consumer harness for gbakit.

Downloaded anonymously by .github/workflows/public-release-consumer.yml with
permissions: {} and zero repository checkout. Independently downloads published
release archives and SHA256SUMS over anonymous HTTPS, verifies archive and
executable SHA-256 digests, and executes isolated E2E CLI checks.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import struct
import subprocess
import sys
import tarfile
import urllib.request
import zipfile
from pathlib import Path
from typing import Any

TARGET_SPEC = {
    "linux-x86_64": ("x86_64-unknown-linux-gnu", ".tar.gz", "gbakit"),
    "windows-x86_64": ("x86_64-pc-windows-msvc", ".zip", "gbakit.exe"),
    "macos-arm64": ("aarch64-apple-darwin", ".tar.gz", "gbakit"),
    "macos-x86_64": ("x86_64-apple-darwin", ".tar.gz", "gbakit"),
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def download_anonymous(url: str, dest: Path) -> None:
    req = urllib.request.Request(url, headers={"User-Agent": "gbakit-public-release-consumer"})
    dest.parent.mkdir(parents=True, exist_ok=True)
    with urllib.request.urlopen(req, timeout=120) as resp, dest.open("wb") as f:
        shutil.copyfileobj(resp, f)


def parse_sha256sums(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            raise ValueError(f"Malformed SHA256SUMS line: {line!r}")
        out[parts[1].lstrip("*").strip()] = parts[0].lower()
    return out


def build_synthetic_rom(size: int = 0x10000) -> bytes:
    buf = bytearray(size)
    struct.pack_into("<I", buf, 0x00, 0xEA00002E)
    buf[0xA0:0xAC] = b"GBAKITPUBQA\x00"
    buf[0xAC:0xB0] = b"BGBE"
    buf[0xB0:0xB2] = b"01"
    buf[0xB2] = 0x96
    chk = 0
    for b in buf[0xA0:0xBD]:
        chk = (chk - b) & 0xFF
    buf[0xBD] = (chk - 0x19) & 0xFF
    return bytes(buf)


def extract_archive(archive: Path, dest: Path, exe_name: str) -> Path:
    dest.mkdir(parents=True, exist_ok=True)
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive, "r") as zf:
            for member in zf.infolist():
                if ".." in Path(member.filename).parts or Path(member.filename).is_absolute():
                    raise ValueError(f"Unsafe zip member: {member.filename}")
            zf.extractall(dest)
    else:
        with tarfile.open(archive, "r:gz") as tf:
            for member in tf.getmembers():
                if ".." in Path(member.name).parts or Path(member.name).is_absolute():
                    raise ValueError(f"Unsafe tar member: {member.name}")
            tf.extractall(dest)
    matches = list(dest.rglob(exe_name))
    if not matches:
        raise FileNotFoundError(f"Executable {exe_name} not found inside {archive.name}")
    exe = matches[0]
    if os.name != "nt":
        exe.chmod(exe.stat().st_mode | 0o111)
    return exe


def run_cli(exe: Path, args: list[str], cwd: Path, expect_rc: int = 0) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        [str(exe), *args],
        cwd=str(cwd),
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    if proc.returncode != expect_rc:
        raise RuntimeError(
            f"Command failed (rc={proc.returncode}, expected={expect_rc}): "
            f"{exe.name} {' '.join(args)}\nSTDOUT: {proc.stdout}\nSTDERR: {proc.stderr}"
        )
    return proc


def exercise_binary(exe: Path, work: Path) -> tuple[str, list[str]]:
    checks: list[str] = []
    sandbox = work / "smoke"
    sandbox.mkdir(parents=True, exist_ok=True)

    res = run_cli(exe, ["--version", "--json"], sandbox)
    ver = json.loads(res.stdout)
    if ver.get("schema") != "formatkit.build-identity.v1" or ver.get("tool") != "gbakit":
        raise RuntimeError(f"Unexpected build identity: {ver}")
    version_str = str(ver["version"])
    checks.append("version-json")

    res = run_cli(exe, ["capabilities", "--json"], sandbox)
    cap = json.loads(res.stdout)
    if cap.get("schema") != "formatkit.capabilities.v1" or cap.get("version") != version_str:
        raise RuntimeError("Capabilities schema or version mismatch")
    checks.append("capabilities-json")

    res = run_cli(exe, ["compress", "list", "--json"], sandbox)
    codecs = json.loads(res.stdout)
    if int(codecs.get("count", 0)) < 85:
        raise RuntimeError(f"Unexpectedly low codec count: {codecs.get('count')}")
    checks.append("compress-list-json")

    rom = sandbox / "public consumer.gba"
    rom.write_bytes(build_synthetic_rom())
    res = run_cli(exe, ["info", str(rom), "--json"], sandbox)
    if json.loads(res.stdout).get("game_code") != "BGBE":
        raise RuntimeError("ROM info game_code mismatch")
    checks.append("rom-info-json")

    run_cli(exe, ["checksum", str(rom), "--check", "--json"], sandbox)
    checks.append("rom-checksum-check")

    expanded = sandbox / "expanded.gba"
    run_cli(exe, ["rom", "expand", str(rom), "--next-pow2", "-o", str(expanded), "--force", "--json"], sandbox)
    if expanded.stat().st_size != 0x100000:
        raise RuntimeError(f"Unexpected expanded ROM size: {expanded.stat().st_size}")
    checks.append("rom-expand-next-pow2")

    bps = sandbox / "delta.bps"
    rebuilt = sandbox / "rebuilt.gba"
    run_cli(exe, ["patch", "create", str(rom), str(expanded), "-o", str(bps), "--format", "bps", "--force", "--json"], sandbox)
    run_cli(exe, ["patch", "apply", str(bps), str(rom), str(rebuilt), "--force", "--json"], sandbox)
    if sha256_file(expanded) != sha256_file(rebuilt):
        raise RuntimeError("BPS round-trip digest mismatch")
    checks.append("bps-patch-roundtrip")

    blank_sav = sandbox / "blank.sav"
    blank_sav.write_bytes(bytes([0xFF] * 32768))
    run_cli(exe, ["save", "verify", "aanj", str(blank_sav)], sandbox, expect_rc=1)
    checks.append("blank-save-refusal")

    return version_str, checks


def cmd_replay(args: argparse.Namespace) -> int:
    if args.target not in TARGET_SPEC:
        raise SystemExit(f"Unsupported target: {args.target}")
    triple, ext, exe_name = TARGET_SPEC[args.target]
    work = Path(args.work)
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    tag = args.tag
    version_no_v = tag.lstrip("v")
    archive_name = f"gbakit-{tag}-{triple}{ext}"
    base_url = f"https://github.com/{args.repo}/releases/download/{tag}"

    sums_path = work / "SHA256SUMS"
    archive_path = work / archive_name
    download_anonymous(f"{base_url}/SHA256SUMS", sums_path)
    download_anonymous(f"{base_url}/{archive_name}", archive_path)

    sums = parse_sha256sums(sums_path)
    archive_sha = sha256_file(archive_path)
    expected_sha = sums.get(archive_name)
    if expected_sha != archive_sha:
        raise SystemExit(f"SHA256SUMS mismatch for {archive_name}: expected={expected_sha} actual={archive_sha}")

    exe = extract_archive(archive_path, work / "bin", exe_name)
    exe_sha = sha256_file(exe)
    version_str, checks = exercise_binary(exe, work)
    if version_str != version_no_v:
        raise SystemExit(f"Binary version {version_str!r} != tag version {version_no_v!r}")

    receipt: dict[str, Any] = {
        "schema": "gbakit.public-consumer-receipt.v1",
        "status": "native-execution-pass",
        "acquisition": "anonymous-https",
        "repo": args.repo,
        "tag": tag,
        "target": args.target,
        "triple": triple,
        "version": version_str,
        "archive_name": archive_name,
        "archive_sha256": archive_sha,
        "executable_path": str(exe.relative_to(work)),
        "executable_sha256": exe_sha,
        "checks": checks,
        "host": {
            "system": platform.system(),
            "machine": platform.machine(),
            "pointer_bits": struct.calcsize("P") * 8,
        },
    }
    (work / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    work = Path(args.work)
    receipt = json.loads((work / "receipt.json").read_text(encoding="utf-8"))
    if receipt.get("target") != args.target:
        raise SystemExit("Receipt target mismatch")
    archive_path = work / receipt["archive_name"]
    exe_path = work / receipt["executable_path"]
    if sha256_file(archive_path) != receipt["archive_sha256"]:
        raise SystemExit("Archive digest changed after replay")
    if sha256_file(exe_path) != receipt["executable_sha256"]:
        raise SystemExit("Executable digest changed after replay")
    print(json.dumps(receipt, indent=2))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="gbakit zero-trust public release consumer")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_replay = sub.add_parser("replay")
    p_replay.add_argument("--repo", required=True)
    p_replay.add_argument("--tag", required=True)
    p_replay.add_argument("--target", required=True)
    p_replay.add_argument("--work", required=True)
    p_replay.set_defaults(func=cmd_replay)

    p_verify = sub.add_parser("verify")
    p_verify.add_argument("--target", required=True)
    p_verify.add_argument("--work", required=True)
    p_verify.set_defaults(func=cmd_verify)

    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
