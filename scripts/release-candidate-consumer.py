#!/usr/bin/env python3
"""Zero-trust native consumer harness for gbakit release candidates.

Downloaded anonymously by .github/workflows/native-candidate-consumer.yml with
SHA-256 verification and zero repository checkout. Exercises the exact
packaged RC binary in an isolated directory using synthetic clean-room fixtures.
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

TARGET_ARCHIVE_SUFFIX = {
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


def build_synthetic_rom(size: int = 0x10000) -> bytes:
    """Build a minimal valid GBA ROM header with exact 0xBD complement checksum."""
    buf = bytearray(size)
    # ARM branch at 0x00: b 0xC0 -> 0xEA00002E
    struct.pack_into("<I", buf, 0x00, 0xEA00002E)
    # Title (12 bytes at 0xA0), Game code (4 bytes at 0xAC), Maker (2 bytes at 0xB0)
    buf[0xA0:0xAC] = b"GBAKITSMOKE\x00"
    buf[0xAC:0xB0] = b"BGBE"
    buf[0xB0:0xB2] = b"01"
    buf[0xB2] = 0x96  # Fixed value
    chk = 0
    for b in buf[0xA0:0xBD]:
        chk = (chk - b) & 0xFF
    buf[0xBD] = (chk - 0x19) & 0xFF
    return bytes(buf)


def parse_sha256sums(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            raise ValueError(f"Malformed SHA256SUMS line: {line!r}")
        digest, name = parts[0].lower(), parts[1].lstrip("*").strip()
        out[name] = digest
    return out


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

    # 1. Version JSON identity
    res = run_cli(exe, ["--version", "--json"], sandbox)
    ver = json.loads(res.stdout)
    if ver.get("schema") != "formatkit.build-identity.v1" or ver.get("tool") != "gbakit":
        raise RuntimeError(f"Unexpected build identity: {ver}")
    version_str = str(ver["version"])
    checks.append("version-json")

    # 2. Capabilities manifest
    res = run_cli(exe, ["capabilities", "--json"], sandbox)
    cap = json.loads(res.stdout)
    if cap.get("schema") != "formatkit.capabilities.v1" or cap.get("version") != version_str:
        raise RuntimeError("Capabilities schema or version mismatch")
    checks.append("capabilities-json")

    # 3. Codec registry
    res = run_cli(exe, ["compress", "list", "--json"], sandbox)
    codecs = json.loads(res.stdout)
    if int(codecs.get("count", 0)) < 85:
        raise RuntimeError(f"Unexpectedly low codec count: {codecs.get('count')}")
    checks.append("compress-list-json")

    # 4. Synthetic ROM info & checksum check
    rom = sandbox / "synthetic smoke.gba"
    rom.write_bytes(build_synthetic_rom())
    res = run_cli(exe, ["info", str(rom), "--json"], sandbox)
    info = json.loads(res.stdout)
    if info.get("game_code") != "BGBE":
        raise RuntimeError(f"Unexpected game_code in info: {info}")
    checks.append("rom-info-json")

    run_cli(exe, ["checksum", str(rom), "--check", "--json"], sandbox)
    checks.append("rom-checksum-check")

    # 5. ROM expand + BPS patch round-trip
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
        raise RuntimeError("BPS patch round-trip digest mismatch")
    checks.append("bps-patch-roundtrip")

    # 6. Blank save refusal
    blank_sav = sandbox / "blank.sav"
    blank_sav.write_bytes(bytes([0xFF] * 32768))
    run_cli(exe, ["save", "verify", "aanj", str(blank_sav)], sandbox, expect_rc=1)
    checks.append("blank-save-refusal")

    return version_str, checks


class _StripAuthRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        new_req = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new_req is not None:
            new_req.remove_header("Authorization")
            new_req.unredirected_hdrs.pop("Authorization", None)
        return new_req


def cmd_fetch(args: argparse.Namespace) -> int:
    token = os.environ.get("GBAKIT_CANDIDATE_TOKEN", "").strip()
    if not token:
        raise SystemExit("GBAKIT_CANDIDATE_TOKEN is required to download candidate artifact")
    url = f"https://api.github.com/repos/{args.repo}/actions/artifacts/{args.artifact_id}/zip"
    req = urllib.request.Request(
        url,
        headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json",
            "User-Agent": "gbakit-pinned-candidate-consumer",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    out = Path(args.packet)
    out.parent.mkdir(parents=True, exist_ok=True)
    opener = urllib.request.build_opener(_StripAuthRedirectHandler)
    with opener.open(req, timeout=120) as resp, out.open("wb") as f:
        shutil.copyfileobj(resp, f)
    print(json.dumps({"packet": str(out), "bytes": out.stat().st_size, "sha256": sha256_file(out)}))
    return 0


def cmd_replay(args: argparse.Namespace) -> int:
    if args.target not in TARGET_ARCHIVE_SUFFIX:
        raise SystemExit(f"Unsupported target: {args.target}")
    triple, ext, exe_name = TARGET_ARCHIVE_SUFFIX[args.target]
    packet = Path(args.packet)
    work = Path(args.work)
    unpacked = work / "packet"
    if unpacked.exists():
        shutil.rmtree(unpacked)
    unpacked.mkdir(parents=True, exist_ok=True)

    with zipfile.ZipFile(packet, "r") as zf:
        zf.extractall(unpacked)

    sums_path = unpacked / "SHA256SUMS"
    if not sums_path.is_file():
        raise SystemExit("Candidate packet missing SHA256SUMS")
    sums = parse_sha256sums(sums_path)

    matches = [p for p in unpacked.iterdir() if p.is_file() and triple in p.name and p.name.endswith(ext)]
    if len(matches) != 1:
        raise SystemExit(f"Expected 1 archive for {triple} ({ext}), found: {[m.name for m in matches]}")
    archive = matches[0]
    archive_sha = sha256_file(archive)
    expected_sha = sums.get(archive.name)
    if expected_sha != archive_sha:
        raise SystemExit(f"Archive SHA-256 mismatch for {archive.name}: expected={expected_sha} actual={archive_sha}")

    exe = extract_archive(archive, work / "bin", exe_name)
    exe_sha = sha256_file(exe)
    manifest_path = unpacked / "candidate-manifest.json"
    if manifest_path.is_file():
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        for entry in manifest.get("archives", []):
            if entry.get("name") == archive.name:
                expected_exe_sha = entry.get("executable_sha256")
                if expected_exe_sha and expected_exe_sha.lower() != exe_sha:
                    raise SystemExit(
                        f"Executable SHA-256 mismatch for {archive.name}: "
                        f"expected={expected_exe_sha} actual={exe_sha}"
                    )
                break
    version_str, checks = exercise_binary(exe, work)

    receipt: dict[str, Any] = {
        "schema": "gbakit.candidate-consumer-receipt.v1",
        "status": "native-execution-pass",
        "target": args.target,
        "triple": triple,
        "version": version_str,
        "archive_name": archive.name,
        "archive_sha256": archive_sha,
        "executable_sha256": exe_sha,
        "checks": checks,
        "host": {
            "system": platform.system(),
            "machine": platform.machine(),
            "pointer_bits": struct.calcsize("P") * 8,
        },
    }
    (work / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(receipt, indent=2))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="gbakit zero-trust RC consumer")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_fetch = sub.add_parser("fetch")
    p_fetch.add_argument("--repo", required=True)
    p_fetch.add_argument("--artifact-id", required=True)
    p_fetch.add_argument("--packet", required=True)
    p_fetch.set_defaults(func=cmd_fetch)

    p_replay = sub.add_parser("replay")
    p_replay.add_argument("--packet", required=True)
    p_replay.add_argument("--target", required=True)
    p_replay.add_argument("--work", required=True)
    p_replay.set_defaults(func=cmd_replay)

    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
