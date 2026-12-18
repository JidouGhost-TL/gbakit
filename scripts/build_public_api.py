#!/usr/bin/env python3
"""
Build the clean-room Public JSON API and structured Game Vitals cards for gbakit:
  - <out_dir>/data/rom-index.json
  - <out_dir>/data/rom-maps/<slug>.json
  - <out_dir>/data/asset-maps/<slug>.json.gz
  - <out_dir>/data/game-vitals/<slug>.json      (optional --emit-vitals)
  - <vitals_html_dir>/<slug>.vitals.html        (optional --vitals-html-dir)

Reads:
  - <carto_dir>/atlas/ROM_ATLAS.tsv
  - <carto_dir>/maps/*.rom-map.json
  - <asset_maps_dir>/*.asset-map.json.gz
  - corpus-index.json (via --corpus-index <path> or --repo <git-repo> origin/gh-pages)

Zero raw ROM bytes, zero local workstation paths, zero PII.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import gzip
import html
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

DEFAULT_BASE_URL = "https://jidoughost-tl.github.io/gbakit"


def load_corpus_index(corpus_index_path: Path | None, repo_path: Path | None) -> dict[str, dict[str, Any]]:
    if corpus_index_path is not None:
        rows = json.loads(corpus_index_path.read_text(encoding="utf-8"))
    elif repo_path is not None:
        raw = subprocess.check_output(
            ["git", "-C", str(repo_path), "show", "origin/gh-pages:assets/corpus-index.json"]
        )
        rows = json.loads(raw)
    else:
        return {}

    out: dict[str, dict[str, Any]] = {}
    for r in rows:
        slug = r[0]
        game_code = r[2] or ""
        save_media = r[4] or None
        has_builtin_save = bool(r[7])
        out[slug] = {
            "title": r[1],
            "game_code": game_code,
            "family": r[3] or "",
            "save_media": save_media,
            "save_def_id": game_code.lower() if (has_builtin_save and len(game_code) == 4) else None,
        }
    return out


def extract_vitals(
    slug: str,
    corpus_meta: dict[str, Any],
    rm: dict[str, Any],
    am: dict[str, Any],
    base_url: str,
) -> dict[str, Any]:
    """Derive a structured Game Vitals object (wiki-standard.md §3) from clean-room maps."""
    entries = am.get("entries", [])
    codecs: set[str] = set()
    fonts = 0
    text_entries = 0
    schema_entries = 0
    audio_engines: set[str] = set()
    text_encodings: set[str] = set()

    for ent in entries:
        fmt = str(ent.get("format_id") or "")
        if fmt.startswith("compress."):
            codecs.add(fmt)
        params = ent.get("params") or {}
        if isinstance(params, dict):
            if params.get("codec"):
                codecs.add(str(params["codec"]))
            if params.get("encoding"):
                text_encodings.add(str(params["encoding"]))
            if params.get("charmap"):
                text_encodings.add(str(params["charmap"]))
        if "font" in fmt:
            fonts += 1
        if "text" in fmt or "string" in fmt:
            text_entries += 1
        if fmt == "gba.data.schema" or ent.get("kind") == "schema":
            schema_entries += 1
        if fmt.startswith("gba.audio.") or fmt.startswith("audio."):
            audio_engines.add(fmt)

    summary = rm.get("summary", {})
    pct = summary.get("pct", {})
    rom_size = int(rm["rom"]["size"])
    publisher = (rm.get("metadata") or {}).get("publisher") or "unknown"

    return {
        "schema": "gbakit.game-vitals.v1",
        "slug": slug,
        "title": corpus_meta["title"],
        "game_code": corpus_meta["game_code"],
        "publisher": publisher,
        "rom_size_bytes": rom_size,
        "rom_size_mib": round(rom_size / (1024 * 1024), 2),
        "save_media": corpus_meta["save_media"],
        "save_def_id": corpus_meta["save_def_id"],
        "save_schema_status": "verified-builtin" if corpus_meta["save_def_id"] else "unmapped",
        "asset_count": int(am.get("media", {}).get("file_count", len(entries))),
        "font_count": fonts,
        "text_entry_count": text_entries,
        "text_encodings": sorted(text_encodings),
        "schema_table_count": schema_entries,
        "compression_codecs": sorted(codecs),
        "audio_formats": sorted(audio_engines),
        "coverage_pct": {
            "accounted": float(summary.get("accounted_pct", 0.0)),
            "code_static": float(pct.get("code_static", 0.0)),
            "asset_typed": float(pct.get("asset_typed", 0.0)),
            "asset_opaque": float(pct.get("asset_opaque", 0.0)),
            "padding_free": float(pct.get("padding_free", 0.0)),
            "dark_matter": float(pct.get("dark_matter", 0.0)),
        },
        "headroom_tier": summary.get("headroom_tier", "unknown"),
        "max_free_run_bytes": int(summary.get("max_free_run_bytes", 0)),
        "workbench_url": f"{base_url}/workbench/?slug={slug}",
        "rom_map_url": f"{base_url}/data/rom-maps/{slug}.json",
        "asset_map_url": f"{base_url}/data/asset-maps/{slug}.json.gz",
    }


def render_vitals_card_html(v: dict[str, Any]) -> str:
    """Render a compact, accessible Game Vitals HTML card (tbody-wrapped per wiki-standard.md §7)."""
    esc = html.escape
    codecs_str = ", ".join(v["compression_codecs"][:6]) if v["compression_codecs"] else "None detected"
    enc_str = ", ".join(v["text_encodings"][:4]) if v["text_encodings"] else "Unverified"
    save_str = (
        f"{v['save_media'] or 'Unknown'} (<code>{esc(v['save_def_id'])}</code>)"
        if v["save_def_id"]
        else f"{v['save_media'] or 'None / Unmapped'}"
    )
    cov = v["coverage_pct"]
    return (
        '<section class="game-vitals-card" aria-label="Game Vitals">\n'
        f'  <h2>Game Vitals &mdash; {esc(v["title"])}</h2>\n'
        '  <table>\n'
        '    <tbody>\n'
        f'      <tr><th>Game Code</th><td><code>{esc(v["game_code"] or "N/A")}</code></td>'
        f'<th>ROM Size</th><td>{v["rom_size_mib"]:.2f} MiB ({v["rom_size_bytes"]:,} B)</td></tr>\n'
        f'      <tr><th>Publisher</th><td>{esc(v["publisher"])}</td>'
        f'<th>Save Schema</th><td>{save_str}</td></tr>\n'
        f'      <tr><th>Assets / Fonts / Tables</th><td>{v["asset_count"]:,} assets &middot; {v["font_count"]} fonts &middot; {v["schema_table_count"]} schemas</td>'
        f'<th>Text Encoding</th><td>{esc(enc_str)}</td></tr>\n'
        f'      <tr><th>Compression Codecs</th><td><code>{esc(codecs_str)}</code></td>'
        f'<th>ROM Coverage</th><td>{cov["accounted"]:.1f}% accounted ({cov["asset_typed"]:.1f}% typed, {cov["dark_matter"]:.1f}% dark)</td></tr>\n'
        '    </tbody>\n'
        '  </table>\n'
        f'  <p class="vitals-links">'
        f'<a href="{esc(v["workbench_url"])}">Open in Browser Workbench</a> &middot; '
        f'<a href="{esc(v["rom_map_url"])}">ROM Map JSON</a> &middot; '
        f'<a href="{esc(v["asset_map_url"])}">Asset Map JSON.gz</a>'
        '</p>\n'
        '</section>\n'
    )


def process_one(args: tuple[Any, ...]) -> dict[str, Any]:
    (
        slug,
        corpus_meta,
        rom_maps_src,
        asset_maps_src,
        rom_maps_out,
        asset_maps_out,
        vitals_json_out,
        vitals_html_out,
        base_url,
    ) = args

    rm_src = rom_maps_src / f"{slug}.rom-map.json"
    am_src = asset_maps_src / f"{slug}.asset-map.json.gz"

    if not rm_src.is_file():
        raise FileNotFoundError(f"Missing rom-map: {rm_src}")
    if not am_src.is_file():
        raise FileNotFoundError(f"Missing asset-map: {am_src}")

    rm = json.loads(rm_src.read_text(encoding="utf-8"))
    sha256 = str(rm["rom"]["sha256"]).lower()
    if len(sha256) != 64:
        raise ValueError(f"Invalid SHA-256 for {slug}: {sha256!r}")

    gz_size = am_src.stat().st_size
    with gzip.open(am_src, "rb") as gz:
        am_bytes = gz.read()
    uncomp_size = len(am_bytes)
    am = json.loads(am_bytes)

    am_sha = (am.get("media", {}).get("fingerprint", {}).get("rom_sha256") or "").lower()
    if am_sha and am_sha != sha256:
        raise ValueError(f"SHA mismatch for {slug}: rom-map={sha256} asset-map={am_sha}")

    asset_count = int(am.get("media", {}).get("file_count", len(am.get("entries", []))))

    # Emit clean-room rom-map JSON (omits raw SVG row_cells grid)
    clean_rm = {
        "schema": rm.get("schema", "gametl.rom-map.v1"),
        "title_key": slug,
        "title": corpus_meta["title"],
        "game_code": corpus_meta["game_code"],
        "metadata": rm.get("metadata", {}),
        "rom": rm.get("rom", {}),
        "provenance": rm.get("provenance", {}),
        "summary": rm.get("summary", {}),
        "asset_kinds": rm.get("asset_kinds", {}),
        "banks": rm.get("banks", []),
        "top_dark_islands": rm.get("top_dark_islands", []),
        "top_hot_cdl_regions": rm.get("top_hot_cdl_regions", []),
        "top_code_miss_regions": rm.get("top_code_miss_regions", []),
    }
    rm_dst = rom_maps_out / f"{slug}.json"
    rm_dst.write_text(json.dumps(clean_rm, separators=(",", ":"), ensure_ascii=False), encoding="utf-8")

    am_dst = asset_maps_out / f"{slug}.json.gz"
    shutil.copy2(am_src, am_dst)

    if vitals_json_out is not None or vitals_html_out is not None:
        vitals = extract_vitals(slug, corpus_meta, rm, am, base_url)
        if vitals_json_out is not None:
            (vitals_json_out / f"{slug}.json").write_text(
                json.dumps(vitals, separators=(",", ":"), ensure_ascii=False) + "\n",
                encoding="utf-8",
            )
        if vitals_html_out is not None:
            (vitals_html_out / f"{slug}.vitals.html").write_text(
                render_vitals_card_html(vitals),
                encoding="utf-8",
            )

    summary = rm.get("summary", {})
    pct = summary.get("pct", {})
    publisher = (rm.get("metadata") or {}).get("publisher") or "unknown"

    index_entry = {
        "slug": slug,
        "title": corpus_meta["title"],
        "game_code": corpus_meta["game_code"],
        "publisher": publisher,
        "rom_size": int(rm["rom"]["size"]),
        "save_media": corpus_meta["save_media"],
        "save_def_id": corpus_meta["save_def_id"],
        "asset_count": asset_count,
        "accounted_pct": float(summary.get("accounted_pct", 0.0)),
        "asset_typed_pct": float(pct.get("asset_typed", 0.0)),
        "dark_matter_pct": float(pct.get("dark_matter", 0.0)),
        "rom_map_url": f"{base_url}/data/rom-maps/{slug}.json",
        "asset_map_url": f"{base_url}/data/asset-maps/{slug}.json.gz",
    }

    return {
        "sha256": sha256,
        "entry": index_entry,
        "rm_size": rm_dst.stat().st_size,
        "am_gz_size": gz_size,
        "am_uncomp_size": uncomp_size,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Build gbakit Public JSON API and Game Vitals cards")
    parser.add_argument("--carto-dir", type=Path, required=True, help="ROM cartography output directory (atlas/ROM_ATLAS.tsv + maps/)")
    parser.add_argument("--asset-maps-dir", type=Path, required=True, help="Directory of *.asset-map.json.gz files")
    parser.add_argument("--out-dir", type=Path, required=True, help="Output base directory (writes data/rom-index.json, data/rom-maps/, data/asset-maps/)")
    parser.add_argument("--corpus-index", type=Path, default=None, help="Path to corpus-index.json")
    parser.add_argument("--repo", type=Path, default=None, help="Git repo to read origin/gh-pages:assets/corpus-index.json from")
    parser.add_argument("--base-url", default=DEFAULT_BASE_URL, help="Public site base URL")
    parser.add_argument("--emit-vitals", action="store_true", help="Emit data/game-vitals/<slug>.json alongside API")
    parser.add_argument("--vitals-html-dir", type=Path, default=None, help="Emit rendered <slug>.vitals.html Game Vitals cards")
    parser.add_argument("--limit", type=int, default=0, help="Optional limit on number of titles (for smoke runs)")
    args = parser.parse_args()

    atlas_tsv = args.carto_dir / "atlas" / "ROM_ATLAS.tsv"
    rom_maps_src = args.carto_dir / "maps"
    data_out = args.out_dir / "data"
    rom_maps_out = data_out / "rom-maps"
    asset_maps_out = data_out / "asset-maps"
    rom_maps_out.mkdir(parents=True, exist_ok=True)
    asset_maps_out.mkdir(parents=True, exist_ok=True)

    vitals_json_out = (data_out / "game-vitals") if args.emit_vitals else None
    if vitals_json_out is not None:
        vitals_json_out.mkdir(parents=True, exist_ok=True)
    if args.vitals_html_dir is not None:
        args.vitals_html_dir.mkdir(parents=True, exist_ok=True)

    corpus = load_corpus_index(args.corpus_index, args.repo)
    with atlas_tsv.open("r", encoding="utf-8") as f:
        atlas_rows = list(csv.DictReader(f, delimiter="\t"))
    if args.limit > 0:
        atlas_rows = atlas_rows[: args.limit]

    tasks = []
    for row in atlas_rows:
        slug = row["title_key"].strip()
        meta = corpus.get(
            slug,
            {
                "title": slug,
                "game_code": slug.split("-")[0][:4],
                "family": "",
                "save_media": None,
                "save_def_id": None,
            },
        )
        tasks.append(
            (
                slug,
                meta,
                rom_maps_src,
                args.asset_maps_dir,
                rom_maps_out,
                asset_maps_out,
                vitals_json_out,
                args.vitals_html_dir,
                args.base_url.rstrip("/"),
            )
        )

    rom_index: dict[str, dict[str, Any]] = {}
    total_rm = 0
    total_am_gz = 0
    total_am_uncomp = 0

    workers = min(os.cpu_count() or 4, 12)
    with concurrent.futures.ProcessPoolExecutor(max_workers=workers) as ex:
        for res in ex.map(process_one, tasks, chunksize=16):
            sha = res["sha256"]
            if sha in rom_index:
                raise ValueError(f"Duplicate SHA-256: {sha}")
            rom_index[sha] = res["entry"]
            total_rm += res["rm_size"]
            total_am_gz += res["am_gz_size"]
            total_am_uncomp += res["am_uncomp_size"]

    sorted_index = {k: rom_index[k] for k in sorted(rom_index)}
    index_path = data_out / "rom-index.json"
    index_path.write_text(
        json.dumps(sorted_index, separators=(",", ":"), ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    index_size = index_path.stat().st_size

    stats = {
        "canonical_roms": len(sorted_index),
        "rom_index_bytes": index_size,
        "rom_index_kib": round(index_size / 1024, 2),
        "rom_maps_bytes": total_rm,
        "rom_maps_mib": round(total_rm / (1024 * 1024), 2),
        "asset_maps_gz_bytes": total_am_gz,
        "asset_maps_gz_mib": round(total_am_gz / (1024 * 1024), 2),
        "asset_maps_uncompressed_bytes": total_am_uncomp,
        "asset_maps_uncompressed_mib": round(total_am_uncomp / (1024 * 1024), 2),
        "vitals_emitted": bool(args.emit_vitals),
        "vitals_html_emitted": args.vitals_html_dir is not None,
    }
    print(json.dumps(stats, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
