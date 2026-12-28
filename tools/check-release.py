#!/usr/bin/env python3
"""Pre-release and CI integrity gate for gbakit repositories and distribution directories."""
import argparse
import hashlib
import json
import re
import subprocess
import sys
import tarfile
import tomllib
import zipfile
from pathlib import Path, PurePosixPath

SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
EXACT_SEMVER_RE = re.compile(r"^=(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$")
FORBIDDEN_ARTIFACT_SUFFIXES = (".gba", ".sav", ".srm", ".agb", ".sgm")
REQUIRED_LICENSES = ("LICENSE-MIT", "LICENSE-APACHE")

# Constructed without contiguous sensitive literals so this script never self-matches.
HOST_PATH_RE = re.compile(
    r"(?:^|[\s\"'`=(])(?:"
    + r"/" + "ho" + "me/"
    + r"|" + r"/" + "m" + "nt/"
    + r"|[A-Za-z]:\\" + "Us" + r"ers\\"
    + r")"
)
CREDENTIAL_RE = re.compile(
    r"BEGIN [A-Z0-9 ]*PRI" + "VATE KEY"
    + r"|(?<![A-Za-z0-9_])(?:gh" + "p_|sk-pr" + "oj-)[A-Za-z0-9_-]{8,}"
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def is_safe_relative(name: str) -> bool:
    if not name or "\\" in name:
        return False
    p = PurePosixPath(name)
    if p.is_absolute():
        return False
    trimmed = name[:-1] if name.endswith("/") else name
    if not trimmed:
        return False
    return all(part not in ("", ".", "..") for part in trimmed.split("/"))


def scan_text_privacy(label: str, raw: bytes, findings: list):
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return
    for lineno, line in enumerate(text.splitlines(), start=1):
        if HOST_PATH_RE.search(line):
            findings.append(f"leaked host path in {label}:{lineno}")
        if CREDENTIAL_RE.search(line):
            findings.append(f"leaked credential marker in {label}:{lineno}")


def check_versions_and_pins(repo: Path, allow_unreleased_changelog: bool):
    errors = []
    cargo_toml_path = repo / "Cargo.toml"
    if not cargo_toml_path.is_file():
        return None, None, ["missing root Cargo.toml"]

    root_toml = tomllib.loads(cargo_toml_path.read_text(encoding="utf-8"))
    ws_version = root_toml.get("workspace", {}).get("package", {}).get("version")
    if not ws_version:
        errors.append("Cargo.toml missing [workspace.package].version")

    ws_deps = root_toml.get("workspace", {}).get("dependencies", {})
    formatkit_versions = {}
    internal_pins = {}

    for dep_name, spec in ws_deps.items():
        if dep_name.startswith("formatkit-"):
            if isinstance(spec, str):
                m = EXACT_SEMVER_RE.match(spec)
                if not m:
                    errors.append(f"Cargo.toml {dep_name} must use exact '=X.Y.Z' pin, got {spec!r}")
                else:
                    formatkit_versions[dep_name] = m.group(1)
            elif isinstance(spec, dict):
                if "path" in spec or "git" in spec:
                    errors.append(f"Cargo.toml {dep_name} must not use path/git override")
                ver = spec.get("version", "")
                m = EXACT_SEMVER_RE.match(ver) if isinstance(ver, str) else None
                if not m:
                    errors.append(f"Cargo.toml {dep_name} must use exact '=X.Y.Z' pin, got {ver!r}")
                else:
                    formatkit_versions[dep_name] = m.group(1)
            else:
                errors.append(f"Cargo.toml {dep_name} has unsupported dependency spec")

        if dep_name == "gbakit" or dep_name.startswith("gba-") or dep_name.startswith("gbakit-"):
            if isinstance(spec, dict) and "path" in spec:
                ver = spec.get("version")
                expected = f"={ws_version}" if ws_version else None
                if expected and ver != expected:
                    errors.append(
                        f"Cargo.toml internal pin {dep_name} has version {ver!r}, expected {expected!r}"
                    )
                internal_pins[dep_name] = ver

    if not formatkit_versions:
        errors.append("Cargo.toml has no formatkit-* dependencies")
    unique_fk = sorted(set(formatkit_versions.values()))
    if len(unique_fk) > 1:
        errors.append(f"inconsistent formatkit-* versions in Cargo.toml: {unique_fk}")
    fk_version = unique_fk[0] if len(unique_fk) == 1 else None

    # Check member Cargo.toml files for any non-workspace formatkit-* path/git/loose pins
    for member in root_toml.get("workspace", {}).get("members", []):
        member_toml_path = repo / member / "Cargo.toml"
        if not member_toml_path.is_file():
            errors.append(f"missing workspace member manifest: {member}/Cargo.toml")
            continue
        member_toml = tomllib.loads(member_toml_path.read_text(encoding="utf-8"))
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            for dep_name, spec in member_toml.get(section, {}).items():
                if not dep_name.startswith("formatkit-"):
                    continue
                if isinstance(spec, dict) and spec.get("workspace") is True:
                    if "path" in spec or "git" in spec:
                        errors.append(f"{member}/Cargo.toml {dep_name} must not use path/git override")
                    continue
                if isinstance(spec, dict) and ("path" in spec or "git" in spec):
                    errors.append(f"{member}/Cargo.toml {dep_name} must not use path/git override")
                ver = spec if isinstance(spec, str) else (spec.get("version") if isinstance(spec, dict) else None)
                m = EXACT_SEMVER_RE.match(ver) if isinstance(ver, str) else None
                if not m or (fk_version and m.group(1) != fk_version):
                    errors.append(
                        f"{member}/Cargo.toml {dep_name} must inherit workspace or pin '={fk_version}', got {spec!r}"
                    )

    # Check Cargo.lock formatkit-* registry entries
    lock_path = repo / "Cargo.lock"
    if lock_path.is_file():
        lock_doc = tomllib.loads(lock_path.read_text(encoding="utf-8"))
        lock_fk = [p for p in lock_doc.get("package", []) if p.get("name", "").startswith("formatkit-")]
        if not lock_fk:
            errors.append("Cargo.lock has no formatkit-* packages")
        for pkg in lock_fk:
            name = pkg["name"]
            if pkg.get("source") != "registry+https://github.com/rust-lang/crates.io-index":
                errors.append(f"Cargo.lock {name} is not from crates.io registry: {pkg.get('source')!r}")
            if not SHA256_RE.match(pkg.get("checksum", "")):
                errors.append(f"Cargo.lock {name} missing valid SHA-256 checksum")
            if fk_version and pkg.get("version") != fk_version:
                errors.append(f"Cargo.lock {name} version {pkg.get('version')!r} != {fk_version!r}")

    # Check capabilities.json
    caps_json_path = repo / "capabilities.json"
    if not caps_json_path.is_file():
        errors.append("missing capabilities.json")
    else:
        caps_doc = json.loads(caps_json_path.read_text(encoding="utf-8"))
        if ws_version and caps_doc.get("version") != ws_version:
            errors.append(
                f"capabilities.json version {caps_doc.get('version')!r} != workspace version {ws_version!r}"
            )
        if fk_version and caps_doc.get("formatkit_version") != fk_version:
            errors.append(
                f"capabilities.json formatkit_version {caps_doc.get('formatkit_version')!r} != {fk_version!r}"
            )

    # Check CAPABILITIES.md
    caps_md_path = repo / "CAPABILITIES.md"
    if not caps_md_path.is_file():
        errors.append("missing CAPABILITIES.md")
    else:
        caps_md = caps_md_path.read_text(encoding="utf-8")
        if ws_version and f"gbakit {ws_version}" not in caps_md:
            errors.append(f"CAPABILITIES.md does not mention 'gbakit {ws_version}'")
        if fk_version and f"FormatKit `{fk_version}`" not in caps_md and f"FormatKit {fk_version}" not in caps_md:
            errors.append(f"CAPABILITIES.md does not mention 'FormatKit {fk_version}'")

    # Check CHANGELOG.md
    changelog_path = repo / "CHANGELOG.md"
    if not changelog_path.is_file():
        errors.append("missing CHANGELOG.md")
    elif ws_version and not allow_unreleased_changelog:
        changelog = changelog_path.read_text(encoding="utf-8")
        if f"## [{ws_version}]" not in changelog:
            errors.append(f"CHANGELOG.md missing section '## [{ws_version}]'")

    return ws_version, fk_version, errors


def check_licenses(repo: Path):
    errors = []
    for name in REQUIRED_LICENSES:
        p = repo / name
        if not p.is_file() or p.stat().st_size == 0:
            errors.append(f"missing or empty license file: {name}")
    return errors


def check_wasm_schema_parity(repo: Path):
    errors = []
    src_dir = repo / "schemas" / "data"
    dst_dir = repo / "crates" / "gbakit-wasm" / "schemas" / "data"
    if not src_dir.is_dir():
        return [f"missing schema directory: {src_dir.relative_to(repo)}"]
    if not dst_dir.is_dir():
        return [f"missing wasm schema directory: {dst_dir.relative_to(repo)}"]

    src_files = {p.name: p for p in sorted(src_dir.glob("*.schema.json")) if p.is_file()}
    dst_files = {p.name: p for p in sorted(dst_dir.glob("*.schema.json")) if p.is_file()}
    if not src_files:
        errors.append("schemas/data has no *.schema.json files")

    missing = sorted(set(src_files) - set(dst_files))
    extra = sorted(set(dst_files) - set(src_files))
    for name in missing:
        errors.append(f"crates/gbakit-wasm/schemas/data missing {name}")
    for name in extra:
        errors.append(f"crates/gbakit-wasm/schemas/data has extra file {name}")

    for name in sorted(set(src_files) & set(dst_files)):
        if src_files[name].read_bytes() != dst_files[name].read_bytes():
            errors.append(
                f"schema drift between schemas/data/{name} and crates/gbakit-wasm/schemas/data/{name}"
            )

    return errors


def list_tracked_files(repo: Path):
    proc = subprocess.run(
        ["git", "-C", str(repo), "ls-files", "-z"],
        capture_output=True,
        check=True,
    )
    return [entry.decode("utf-8") for entry in proc.stdout.split(b"\x00") if entry]


def check_tracked_repo_files(repo: Path):
    artifact_errors = []
    privacy_errors = []
    tracked = list_tracked_files(repo)
    for rel in tracked:
        if rel.lower().endswith(FORBIDDEN_ARTIFACT_SUFFIXES):
            artifact_errors.append(f"forbidden ROM/save artifact tracked in git: {rel}")
        full = repo / rel
        if not full.is_file() or full.is_symlink():
            continue
        scan_text_privacy(rel, full.read_bytes(), privacy_errors)
    return len(tracked), artifact_errors, privacy_errors


def check_dist_dir(dist_dir: Path):
    errors = []
    if not dist_dir.is_dir():
        return [f"dist directory does not exist: {dist_dir}"]

    files = {}
    for path in sorted(dist_dir.rglob("*")):
        if path.is_symlink():
            errors.append(f"symbolic link in dist-dir: {path.relative_to(dist_dir).as_posix()}")
            continue
        if not path.is_file():
            continue
        rel = path.relative_to(dist_dir).as_posix()
        if not is_safe_relative(rel):
            errors.append(f"unsafe relative path in dist-dir: {rel}")
            continue
        if rel.lower().endswith(FORBIDDEN_ARTIFACT_SUFFIXES):
            errors.append(f"forbidden ROM/save artifact in dist-dir: {rel}")
        raw = path.read_bytes()
        files[rel] = sha256_bytes(raw)

        if rel.endswith((".tar.gz", ".tgz")):
            try:
                with tarfile.open(path, "r:gz") as tf:
                    for member in tf.getmembers():
                        if not is_safe_relative(member.name):
                            errors.append(f"unsafe archive path in {rel}: {member.name}")
                        if member.name.lower().endswith(FORBIDDEN_ARTIFACT_SUFFIXES):
                            errors.append(f"forbidden ROM/save artifact in {rel}: {member.name}")
            except tarfile.TarError as exc:
                errors.append(f"invalid tar.gz archive {rel}: {exc}")
        elif rel.endswith(".zip"):
            try:
                with zipfile.ZipFile(path, "r") as zf:
                    for info in zf.infolist():
                        if not is_safe_relative(info.filename):
                            errors.append(f"unsafe zip path in {rel}: {info.filename}")
                        if info.filename.lower().endswith(FORBIDDEN_ARTIFACT_SUFFIXES):
                            errors.append(f"forbidden ROM/save artifact in {rel}: {info.filename}")
            except zipfile.BadZipFile as exc:
                errors.append(f"invalid zip archive {rel}: {exc}")
        else:
            scan_text_privacy(f"dist:{rel}", raw, errors)

    sums_path = dist_dir / "SHA256SUMS"
    if not sums_path.is_file():
        errors.append("missing SHA256SUMS in dist-dir")
    else:
        sums = {}
        for lineno, line in enumerate(sums_path.read_text(encoding="utf-8").splitlines(), start=1):
            if not line.strip():
                continue
            parts = line.split("  ", 1)
            if len(parts) != 2:
                errors.append(f"malformed SHA256SUMS line {lineno}")
                continue
            digest, name = parts
            if not SHA256_RE.match(digest) or not is_safe_relative(name) or name in sums:
                errors.append(f"invalid SHA256SUMS entry at line {lineno}: {name!r}")
                continue
            sums[name] = digest
        expected = {k: v for k, v in files.items() if k != "SHA256SUMS"}
        if sums != expected:
            missing = sorted(set(expected) - set(sums))
            extra = sorted(set(sums) - set(expected))
            mismatched = sorted(k for k in set(sums) & set(expected) if sums[k] != expected[k])
            if missing:
                errors.append(f"SHA256SUMS missing entries: {missing}")
            if extra:
                errors.append(f"SHA256SUMS extra entries: {extra}")
            if mismatched:
                errors.append(f"SHA256SUMS digest mismatch: {mismatched}")

    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, default=Path("."), help="Path to gbakit git repository")
    parser.add_argument("--dist-dir", type=Path, default=None, help="Optional release dist directory to verify")
    parser.add_argument(
        "--allow-unreleased-changelog",
        action="store_true",
        help="Allow workspace version not yet present in CHANGELOG.md",
    )
    parser.add_argument("--json", action="store_true", help="Emit structured JSON report on stdout")
    args = parser.parse_args()

    repo = args.repo.resolve()
    ws_version, fk_version, ver_errors = check_versions_and_pins(repo, args.allow_unreleased_changelog)
    license_errors = check_licenses(repo)
    schema_parity_errors = check_wasm_schema_parity(repo)
    tracked_count, artifact_errors, privacy_errors = check_tracked_repo_files(repo)
    dist_errors = check_dist_dir(args.dist_dir) if args.dist_dir is not None else []

    all_errors = (
        ver_errors
        + license_errors
        + schema_parity_errors
        + artifact_errors
        + privacy_errors
        + dist_errors
    )
    status = "PASS" if not all_errors else "FAIL"

    report = {
        "schema": "gbakit.check-release.v1",
        "status": status,
        "version": ws_version,
        "formatkit_version": fk_version,
        "tracked_files_scanned": tracked_count,
        "checks": {
            "version_and_pins": "PASS" if not ver_errors else "FAIL",
            "licenses": "PASS" if not license_errors else "FAIL",
            "wasm_schema_parity": "PASS" if not schema_parity_errors else "FAIL",
            "no_private_artifacts": "PASS" if not artifact_errors else "FAIL",
            "privacy_and_credentials": "PASS" if not privacy_errors else "FAIL",
            "dist_dir": (
                "SKIPPED" if args.dist_dir is None else ("PASS" if not dist_errors else "FAIL")
            ),
        },
        "errors": all_errors,
    }

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        if status == "PASS":
            print(
                f"PASS: gbakit {ws_version} (formatkit {fk_version}) — "
                f"{tracked_count} tracked files scanned, all release gates passed."
            )
        else:
            print(f"FAIL: {len(all_errors)} release gate error(s):", file=sys.stderr)
            for err in all_errors:
                print(f"  - {err}", file=sys.stderr)

    return 0 if status == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
