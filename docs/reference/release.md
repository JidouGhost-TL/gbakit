# Release and Verification Pipeline

Reference for `gbakit`'s automated CI gates, synthetic CLI smoke suite, Browser Workbench WASM + Playwright E2E verification, and offline release bundle checks.

- **Scripts:** `tools/check-release.py`, `tools/release-smoke.py`, `scripts/release-candidate-consumer.py`, `scripts/public-release-consumer.py`, `scripts/build_public_api.py`, `site/scripts/audit-site.mjs`, `web/scripts/audit-site.mjs`, `web/e2e/run-all.mjs`
- **CI Workflows:** `.github/workflows/ci.yml`, `.github/workflows/release-candidate.yml`, `.github/workflows/native-candidate-consumer.yml`, `.github/workflows/release.yml`, `.github/workflows/public-release-consumer.yml`, `.github/workflows/deploy-pages.yml`

---

## 1. Repository & Pin Integrity Gate (`tools/check-release.py`)

Runs on every CI job (Linux, macOS, Windows) and before cutting a release:

```sh
python3 tools/check-release.py --json
```

### Checks Performed (`schema: "gbakit.check-release.v1"`)

| Check Key | What It Verifies |
| --- | --- |
| `version_and_pins` | `[workspace.package].version` matches all internal `gba-*`/`gbakit` `=X.Y.Z` pins, `capabilities.json`, `CAPABILITIES.md`, and `CHANGELOG.md` (`## [X.Y.Z]`; pass `--allow-unreleased-changelog` during development). Verifies every `formatkit-*` dependency uses an exact `=X.Y.Z` crates.io pin with no `path`/`git` overrides and a valid SHA-256 entry in `Cargo.lock`. |
| `licenses` | Non-empty `LICENSE-MIT` and `LICENSE-APACHE` files exist at the repo root. |
| `no_private_artifacts` | Scans `git ls-files` and fails if any `.gba`, `.sav`, `.srm`, `.agb`, or `.sgm` file is tracked. |
| `privacy_and_credentials` | Scans all tracked UTF-8 files for leaked private host paths and credential markers. |
| `dist_dir` | Optional (`--dist-dir <DIR>`): verifies offline release bundles (see Section 4). |

---

## 2. Synthetic CLI Smoke Suite (`tools/release-smoke.py`)

Exercises a compiled release binary using 100% synthetic, clean-room in-memory ROM and save fixtures (zero retail ROMs required):

```sh
cargo build --release --bin gbakit
python3 tools/release-smoke.py --bin target/release/gbakit --json
```

### Smoke Checks (`schema: "gbakit.release-smoke.v1"`)

1. `version-json` & `capabilities-json`: Verifies `formatkit.build-identity.v1` and `formatkit.capabilities.v1` version/formatkit parity.
2. `unicode-rom-info`, `unicode-rom-expand`, `unicode-patch-roundtrip`, `unicode-save-verify`: Tests paths with spaces and Unicode characters across `info`, `rom expand --next-pow2`, `patch create`/`apply` (BPS), and `save verify`.
3. `directory-output-refusal` & `blank-save-refusal`: Ensures writing `-o` to an existing directory and verifying blank all-`0x00`/all-`0xFF` saves fail safely without touching existing files.
4. `save-fix-roundtrip`, `save-constraint-refusal`, `save-schema-patch-roundtrip`: Verifies checksum repair, `save export-schema`, out-of-range constraint refusal, and `schema patch` round-trip with sentinel byte conservation.
5. `wrong-identity-refusal` & `gba-data-schema-roundtrip`: Verifies `map verify` SHA-256 mismatch rejection, `assets extract`, `assets replace`, and untouched byte preservation.
6. `table-scan-csv-roundtrip`: Verifies `table scan`, `table export-schema`, `schema decode --csv`, and `schema patch --csv`.

---

## 3. Browser Workbench WASM Build, Site Audit, and Playwright E2E

The Offline GBA Browser Workbench (`web/`) compiles `crates/gbakit-wasm` with `wasm-pack` and bundles a static Vite site verified by Playwright:

```sh
# 1. Build slim WebAssembly bindings
rustup target add wasm32-unknown-unknown
wasm-pack build --target web --release crates/gbakit-wasm

# 2. Typecheck and build the web app
npm --prefix web ci
npm --prefix web run build

# 3. Audit built HTML/assets (broken links, unprefixed baseUrl, escaped HTML, JS leaks)
node web/scripts/audit-site.mjs web/dist --base /gbakit --json

# 4. Run multi-persona Playwright E2E suite
npx --prefix web playwright-core install chromium --with-deps
node web/e2e/run-all.mjs
```

`web/e2e/run-all.mjs` runs the full workbench suite (`workbench.mjs`) plus persona suites (`persona-mod-studio.mjs`, `persona-save-editor.mjs`, `persona-qa-adversarial.mjs`).

---

## 4. Offline Release Bundle Verification

Before publishing binaries or archives from a staging directory (`dist/`), generate `SHA256SUMS` covering every file in the directory (except `SHA256SUMS` itself) and validate with `--dist-dir`:

```sh
(cd dist && sha256sum * > SHA256SUMS)
python3 tools/check-release.py --dist-dir dist --json
```

`check-release.py --dist-dir` verifies:
- Zero symlinks or unsafe relative paths (`..`, backslashes, absolute paths).
- Zero forbidden ROM/save artifacts in top-level files or inside `.tar.gz`/`.tgz`/`.zip` archives.
- Zero leaked host paths or credentials in non-archive text files.
- Exact 1:1 SHA-256 parity between `SHA256SUMS` and every file in `dist/`.

## See Also

- [CONTRIBUTING.md](../../CONTRIBUTING.md)
- [CLI Reference](./cli-reference.md)
