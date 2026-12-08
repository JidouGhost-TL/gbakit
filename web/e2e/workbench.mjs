import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WEB_DIR = path.resolve(__dirname, "..");
const DIST_DIR = path.join(WEB_DIR, "dist");

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "application/javascript; charset=utf-8",
  ".mjs": "application/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
};

function findChromiumExecutable() {
  if (process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH) {
    return process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;
  }
  const candidates = [
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return undefined;
}

function startStaticServer(rootDir) {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const reqUrl = new URL(req.url || "/", "http://127.0.0.1");
      let relPath = decodeURIComponent(reqUrl.pathname);
      if (relPath === "/") relPath = "/index.html";
      const filePath = path.resolve(rootDir, "." + relPath);
      if (!filePath.startsWith(rootDir) || !fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
        res.writeHead(404);
        res.end("Not found");
        return;
      }
      const ext = path.extname(filePath).toLowerCase();
      res.writeHead(200, { "Content-Type": MIME_TYPES[ext] || "application/octet-stream" });
      fs.createReadStream(filePath).pipe(res);
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({ server, port: addr.port, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

/**
 * Encode raw bytes as a valid GBA BIOS LZ77 (0x10) stream using back-references
 * when a repeating pattern is present, ensuring high compression ratio.
 */
function encodeBiosLz77(raw) {
  const out = [
    0x10,
    raw.length & 0xff,
    (raw.length >> 8) & 0xff,
    (raw.length >> 16) & 0xff,
  ];
  let pos = 0;
  while (pos < raw.length) {
    const flagIndex = out.length;
    out.push(0);
    let flags = 0;
    for (let bit = 0; bit < 8 && pos < raw.length; bit++) {
      let bestLen = 0;
      let bestDist = 0;
      const maxDist = Math.min(pos, 4096);
      const maxLen = Math.min(18, raw.length - pos);
      if (maxLen >= 3) {
        for (let dist = 1; dist <= maxDist; dist++) {
          let len = 0;
          while (len < maxLen && raw[pos - dist + len] === raw[pos + len]) {
            len++;
          }
          if (len > bestLen) {
            bestLen = len;
            bestDist = dist;
            if (bestLen === maxLen) break;
          }
        }
      }
      if (bestLen >= 3) {
        flags |= 0x80 >> bit;
        const disp = bestDist - 1;
        out.push((((bestLen - 3) & 0x0f) << 4) | ((disp >> 8) & 0x0f));
        out.push(disp & 0xff);
        pos += bestLen;
      } else {
        out.push(raw[pos]);
        pos++;
      }
    }
    out[flagIndex] = flags;
  }
  return Uint8Array.from(out);
}

/**
 * Purely synthetic 1 MiB GBA ROM fixture with ZERO copyrighted bytes:
 * - Valid GBA header (title="GBAKIT E2E", game_code="BTEE", valid complement checksum)
 * - Embedded SRAM_V113 SDK tag
 * - 16-entry Wait State 0 pointer table at 0x2000
 * - BIOS LZ77-compressed 4bpp tile sheet (32 tiles = 1024 B) at 0x4000
 * - 2-bank BGR555 palette (32 colors = 64 B) at 0x4800
 */
function buildSyntheticGbaRom() {
  const size = 0x100000; // 1 MiB
  const rom = new Uint8Array(size);
  rom.fill(0xff);

  // Entry branch opcode
  rom[0] = 0x2e;
  rom[1] = 0x00;
  rom[2] = 0x00;
  rom[3] = 0xea;

  // Header metadata
  const title = "GBAKIT E2E  ";
  for (let i = 0; i < 12; i++) rom[0xa0 + i] = title.charCodeAt(i);
  const code = "BTEE";
  for (let i = 0; i < 4; i++) rom[0xac + i] = code.charCodeAt(i);
  rom[0xb0] = "0".charCodeAt(0);
  rom[0xb1] = "1".charCodeAt(0);
  rom[0xb2] = 0x96; // fixed value
  rom[0xb3] = 0x00;
  rom[0xb4] = 0x00;
  for (let i = 0xb5; i <= 0xbb; i++) rom[i] = 0x00;
  rom[0xbc] = 0x00; // software version

  // Header complement checksum over 0xA0..0xBD
  let sum = 0;
  for (let i = 0xa0; i < 0xbd; i++) {
    sum = (sum - rom[i]) & 0xff;
  }
  rom[0xbd] = (sum - 0x19) & 0xff;
  rom[0xbe] = 0x00;
  rom[0xbf] = 0x00;

  // SDK save tag
  const tag = "SRAM_V113\0\0";
  for (let i = 0; i < tag.length; i++) rom[0x100 + i] = tag.charCodeAt(i);

  // 16-entry Wait State 0 pointer table at 0x2000
  const dv = new DataView(rom.buffer);
  for (let i = 0; i < 16; i++) {
    dv.setUint32(0x2000 + i * 4, 0x08008000 + i * 0x40, true);
  }

  // 64-row x 16-byte structured record table at 0x3000 (1024 B: high overall entropy ~3.8, low column entropy ~0.4)
  for (let r = 0; r < 64; r++) {
    const off = 0x3000 + r * 16;
    rom[off + 0] = r + 1;
    rom[off + 1] = 0x10;
    rom[off + 2] = 0x20 + (r & 3);
    rom[off + 3] = 0x30;
    rom[off + 4] = 0x40;
    rom[off + 5] = 0x50 + (r & 1);
    rom[off + 6] = 0x60;
    rom[off + 7] = 0x70;
    rom[off + 8] = 0x80 + (r & 3);
    rom[off + 9] = 0x90;
    rom[off + 10] = 0xa0;
    rom[off + 11] = 0xb0;
    rom[off + 12] = 0xc0 + (r & 1);
    rom[off + 13] = 0xd0;
    rom[off + 14] = 0xe0;
    rom[off + 15] = 0xf0;
  }

  // 32 synthetic 4bpp tiles (8x4 striped grid = 1024 bytes) with smooth tile coherence
  // so BIOS LZ77 compresses well and enrich_asset_map classifies it as gfx.gba-tiles-4bpp.
  const rawTiles = new Uint8Array(32 * 32);
  for (let ty = 0; ty < 4; ty++) {
    for (let tx = 0; tx < 8; tx++) {
      const tileIdx = ty * 8 + tx;
      for (let py = 0; py < 8; py++) {
        const color = ((ty * 2 + (py < 4 ? 1 : 2) + (tx % 2)) % 14) + 1;
        const packed = (color << 4) | color;
        for (let bx = 0; bx < 4; bx++) {
          rawTiles[tileIdx * 32 + py * 4 + bx] = packed;
        }
      }
    }
  }
  const lzTiles = encodeBiosLz77(rawTiles);
  rom.set(lzTiles, 0x4000);
  // Pointer to 0x4000 at 0x200
  dv.setUint32(0x200, 0x08004000, true);

  // 256-color (16 sub-palettes = 512 bytes) BGR555 palette compressed with BIOS LZ77 at 0x4800
  const rawPal = new Uint8Array(512);
  const palDv = new DataView(rawPal.buffer);
  for (let i = 0; i < 256; i++) {
    const r = Math.min(31, (i % 64) >> 1);
    const g = Math.min(31, (63 - (i % 64)) >> 1);
    const b = Math.min(31, 16 + ((i >> 4) & 0x0f));
    const bgr555 = r | (g << 5) | (b << 10);
    palDv.setUint16(i * 2, bgr555, true);
  }
  const lzPal = encodeBiosLz77(rawPal);
  rom.set(lzPal, 0x4800);
  dv.setUint32(0x204, 0x08004800, true);

  return rom;
}

async function readDownloadBytes(download) {
  const tmpPath = await download.path();
  assert.ok(tmpPath, "download path should exist");
  return new Uint8Array(fs.readFileSync(tmpPath));
}

async function runSyntheticSuite(page, tmpDir) {
  const romBytes = buildSyntheticGbaRom();
  const romPath = path.join(tmpDir, "synthetic_e2e.gba");
  fs.writeFileSync(romPath, romBytes);

  // -------------------------------------------------------------------------
  // TAB 1: ROM Inspector & Tools
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romPath);
  await page.locator('[data-testid="rom-title"]').waitFor({ state: "visible" });
  const titleText = (await page.locator('[data-testid="rom-title"]').textContent()).trim();
  const codeText = (await page.locator('[data-testid="rom-game-code"]').textContent()).trim();
  const checksumText = (await page.locator('[data-testid="header-checksum-badge"]').textContent()).trim();
  assert.equal(titleText, "GBAKIT E2E", "ROM title mismatch");
  assert.equal(codeText, "BTEE", "ROM game code mismatch");
  assert.match(checksumText, /VALID/, "Header checksum should be VALID");

  // ROM Expander: 1 MiB -> Next Pow2 (2 MiB) + load back into workbench
  await page.locator('[data-testid="expand-size-select"]').selectOption("0");
  await page.locator('[data-testid="expand-fill-select"]').selectOption("255");
  const [expandDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="expand-rom-btn"]').click(),
  ]);
  const expandedBytes = await readDownloadBytes(expandDl);
  assert.equal(expandedBytes.length, 0x200000, "Expanded ROM should be 2 MiB");
  const statusRomText = await page.locator('[data-testid="status-rom"]').textContent();
  assert.match(statusRomText, /2\.00 MiB/, "Status bar should reflect loaded 2 MiB expanded ROM");
  console.log("  [OK] Tab 1: ROM Inspect + Expand (1 MiB -> 2 MiB)");

  // -------------------------------------------------------------------------
  // TAB 2: Asset Browser & Previewer (Strict gametl Section 7)
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="scan-assets-btn"]').click();

  // Assert NO "Compressed" tab exists among semantic domain tabs
  const domainLabels = await page
    .locator('[data-testid="asset-domain-tabs"] .pill-btn span:first-child')
    .allTextContents();
  assert.ok(!domainLabels.some((l) => /compressed/i.test(l)), `Forbidden "Compressed" tab found: ${domainLabels.join(", ")}`);
  assert.deepEqual(domainLabels, [
    "All",
    "Images / Tiles",
    "Tilemaps",
    "Palettes",
    "Audio",
    "Text",
    "Tables",
    "Other",
  ]);

  // Switch to Images / Tiles and verify canvas renders non-blank pixels
  await page.locator('[data-testid="asset-domain-images"]').click();
  const imageRows = page.locator('#asset-table-body tr[data-asset-id]');
  const imageCount = await imageRows.count();
  assert.ok(imageCount >= 1, `Expected >= 1 image/tile entry, got ${imageCount}`);
  await imageRows.first().click();

  // Verify non-blank canvas render
  const canvasStats = await page.evaluate(() => {
    const c = document.getElementById("asset-preview-canvas");
    const ctx = c.getContext("2d");
    const data = ctx.getImageData(0, 0, c.width, c.height).data;
    let nonZeroAlpha = 0;
    for (let i = 3; i < data.length; i += 4) {
      if (data[i] > 0) nonZeroAlpha++;
    }
    return { width: c.width, height: c.height, nonZeroAlpha };
  });
  assert.ok(canvasStats.width >= 8 && canvasStats.height >= 8, `Canvas too small: ${JSON.stringify(canvasStats)}`);
  assert.ok(canvasStats.nonZeroAlpha > 0, "Canvas should render non-blank pixels");

  // Exercise Sub-Palette slicer if > 1 sub-palette exists
  const subPalOptions = await page.locator('[data-testid="subpalette-select"] option').count();
  if (subPalOptions > 1) {
    await page.locator('[data-testid="subpalette-select"]').selectOption("1");
  }

  // Exercise live Tiles/Row override -> 4 tiles/row => width = 32px
  await page.locator('[data-testid="tiles-per-row-select"]').selectOption("4");
  const updatedWidth = await page.evaluate(() => document.getElementById("asset-preview-canvas").width);
  assert.equal(updatedWidth, 32, "Tiles/Row=4 should yield 32px canvas width");

  // Exercise Extract download
  const [extractDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="asset-extract-btn"]').click(),
  ]);
  const extractedBytes = await readDownloadBytes(extractDl);
  assert.ok(extractedBytes.length > 0, "Extracted asset bytes should be non-empty");
  console.log(`  [OK] Tab 2: Asset Browser (${imageCount} image entries, canvas ${canvasStats.width}x${canvasStats.height} -> width=${updatedWidth}px, extracted ${extractedBytes.length} B)`);

  // -------------------------------------------------------------------------
  // TAB 3: Save Editor (1,451 Built-In Definitions + formatkit-schema)
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-saves"]').click();
  const defCountText = (await page.locator('[data-testid="save-def-count"]').textContent()).replace(/,/g, "");
  assert.equal(Number(defCountText), 1451, `Expected 1451 save definitions, got ${defCountText}`);

  // Search for AHRE and select it
  await page.locator('[data-testid="save-search-input"]').fill("AHRE");
  await page.locator('[data-testid="save-def-select"]').selectOption("AHRE");

  // Export formatkit.schema/1 JSON
  const [schemaDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-export-schema-btn"]').click(),
  ]);
  const schemaBytes = await readDownloadBytes(schemaDl);
  const schemaStr = Buffer.from(schemaBytes).toString("utf8");
  const schemaDoc = JSON.parse(schemaStr);
  assert.ok(
    schemaStr.includes("formatkit.schema/1"),
    `Exported save schema must reference formatkit.schema/1, got keys: ${Object.keys(schemaDoc).join(", ")}`,
  );

  // Create synthetic 512-byte AHRE save (magic signature from schema + counter_u16_at_0e = 1)
  const savSize = 512;
  const syntheticSav = new Uint8Array(savSize);
  const ahreMagic = Buffer.from("Q00ABGPH", "ascii");
  syntheticSav.set(ahreMagic, 0);
  syntheticSav[0x0e] = 1;
  const savPath = path.join(tmpDir, "synthetic_ahre.sav");
  fs.writeFileSync(savPath, syntheticSav);

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(savPath);
  await page.locator('[data-testid="save-fix-checksums-btn"]').click();
  const validBadge1 = (await page.locator('[data-testid="save-valid-badge"]').textContent()).trim();
  assert.equal(validBadge1, "VALID", "Save should be VALID after Fix Checksums");

  // Edit counter_u16_at_0e (valid range 1..=256) and apply edits
  const counterInput = page.locator('[data-testid="save-field-counter_u16_at_0e"]');
  await counterInput.fill("42");
  const [savDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-apply-btn"]').click(),
  ]);
  const patchedSavBytes = await readDownloadBytes(savDl);
  assert.equal(patchedSavBytes.length, savSize, "Patched save size should match");
  const validBadge2 = (await page.locator('[data-testid="save-valid-badge"]').textContent()).trim();
  assert.equal(validBadge2, "VALID", "Patched save should re-verify as VALID");
  console.log(`  [OK] Tab 3: Save Editor (1,451 defs, AHRE decode + edit + patch + re-verify + schema export)`);

  // -------------------------------------------------------------------------
  // TAB 4: Data Tables & Schema CSV Editor
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-kind"]').selectOption("all");
  await page.locator('[data-testid="table-min-entries"]').fill("8");
  await page.locator('[data-testid="table-scan-btn"]').click();

  const exportBtns = page.locator("#tables-list-body .table-export-btn");
  const tableCount = await exportBtns.count();
  assert.ok(tableCount >= 1, `Expected >= 1 discovered table, got ${tableCount}`);

  // Prefer a record table if discovered so CSV has multi-row records; otherwise pointer table
  const recBtn = page.locator('#tables-list-body .table-export-btn[data-kind="record"]');
  if ((await recBtn.count()) > 0) {
    await recBtn.first().click();
  } else {
    await exportBtns.first().click();
  }

  const tableSchemaText = await page.locator('[data-testid="table-schema-textarea"]').inputValue();
  assert.ok(tableSchemaText.includes("formatkit.schema/1"), "Table schema should contain formatkit.schema/1");

  await page.locator('[data-testid="table-decode-csv-btn"]').click();
  const csvText = await page.locator('[data-testid="table-csv-textarea"]').inputValue();
  assert.ok(csvText.trim().split(/\r?\n/).length >= 2, `Decoded CSV should have header + data, got: ${csvText}`);

  const [csvPatchDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="table-patch-csv-btn"]').click(),
  ]);
  const csvPatchedRom = await readDownloadBytes(csvPatchDl);
  assert.equal(csvPatchedRom.length, 0x200000, "CSV-patched ROM should match loaded 2 MiB ROM length");
  console.log(`  [OK] Tab 4: Data Tables (${tableCount} table(s), schema export + CSV decode + CSV patch)`);

  // -------------------------------------------------------------------------
  // TAB 5: Patcher (IPS Create + Apply Round-Trip)
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-patcher"]').click();
  const origMini = new Uint8Array(4096).fill(0x11);
  const modMini = new Uint8Array(origMini);
  modMini[0x100] = 0xaa;
  modMini[0x101] = 0xbb;
  modMini[0x200] = 0xcc;
  const origMiniPath = path.join(tmpDir, "orig.gba");
  const modMiniPath = path.join(tmpDir, "mod.gba");
  fs.writeFileSync(origMiniPath, origMini);
  fs.writeFileSync(modMiniPath, modMini);

  await page.locator('[data-testid="patch-create-orig-input"]').setInputFiles(origMiniPath);
  await page.locator('[data-testid="patch-create-mod-input"]').setInputFiles(modMiniPath);
  await page.locator('[data-testid="patch-create-format"]').selectOption("ips");
  const [ipsDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="patch-create-btn"]').click(),
  ]);
  const ipsBytes = await readDownloadBytes(ipsDl);
  assert.equal(Buffer.from(ipsBytes.slice(0, 5)).toString("ascii"), "PATCH", "IPS patch should start with PATCH");

  const ipsPath = path.join(tmpDir, "roundtrip.ips");
  fs.writeFileSync(ipsPath, ipsBytes);

  await page.locator('[data-testid="patch-apply-orig-input"]').setInputFiles(origMiniPath);
  await page.locator('[data-testid="patch-apply-patch-input"]').setInputFiles(ipsPath);
  const [appliedDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="patch-apply-btn"]').click(),
  ]);
  const appliedBytes = await readDownloadBytes(appliedDl);
  assert.deepEqual(appliedBytes, modMini, "Applied IPS patch output must match Modified ROM byte-for-byte");
  console.log(`  [OK] Tab 5: Patcher (IPS create ${ipsBytes.length} B + apply byte-exact round-trip)`);
}

async function runRetailSuite(page, romPath, savPath, savCode) {
  console.log(`  Retail ROM: ${path.basename(romPath)}`);
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romPath);
  await page.locator('[data-testid="rom-title"]').waitFor({ state: "visible" });
  const title = (await page.locator('[data-testid="rom-title"]').textContent()).trim();
  const code = (await page.locator('[data-testid="rom-game-code"]').textContent()).trim();
  const checksum = (await page.locator('[data-testid="header-checksum-badge"]').textContent()).trim();
  assert.match(checksum, /VALID/, "Retail ROM header checksum should be VALID");
  console.log(`  [OK] Retail Tab 1: ${title} [${code}] (${checksum})`);

  // Tab 2: Asset Map
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="scan-assets-btn"]').click();
  const domainLabels = await page
    .locator('[data-testid="asset-domain-tabs"] .pill-btn span:first-child')
    .allTextContents();
  assert.ok(!domainLabels.some((l) => /compressed/i.test(l)), "Forbidden Compressed tab present");
  await page.locator('[data-testid="asset-domain-images"]').click();
  const imgRows = page.locator("#asset-table-body tr[data-asset-id]");
  const imgCount = await imgRows.count();
  if (imgCount > 0) {
    await imgRows.first().click();
    await page.locator('[data-testid="tiles-per-row-select"]').selectOption("8");
  }
  console.log(`  [OK] Retail Tab 2: Asset Map (${imgCount} visible image/tile rows)`);

  // Tab 3: Save Editor (optional real .sav)
  if (savPath) {
    await page.locator('[data-testid="tab-saves"]').click();
    const targetCode = savCode || code;
    await page.locator('[data-testid="save-search-input"]').fill(targetCode);
    await page.locator('[data-testid="save-def-select"]').selectOption(targetCode);
    await page.locator('[data-testid="sav-file-input"]').setInputFiles(savPath);
    const validBadge = (await page.locator('[data-testid="save-valid-badge"]').textContent()).trim();
    const fieldCount = await page.locator("#save-fields-body tr").count();
    console.log(`  [OK] Retail Tab 3: Save [${targetCode}] (${validBadge}, ${fieldCount} field rows)`);
  }

  // Tab 4: Data Tables
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-kind"]').selectOption("pointer");
  await page.locator('[data-testid="table-scan-btn"]').click();
  const tableBtns = page.locator("#tables-list-body .table-export-btn");
  const tblCount = await tableBtns.count();
  if (tblCount > 0) {
    await tableBtns.first().click();
    await page.locator('[data-testid="table-decode-csv-btn"]').click();
  }
  console.log(`  [OK] Retail Tab 4: Data Tables (${tblCount} pointer tables discovered)`);
}

async function main() {
  assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing ${DIST_DIR}/index.html — run npm run build first`);

  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-"));
  const consoleErrors = [];
  const pageErrors = [];
  const failedRequests = [];
  const externalRequests = [];

  const executablePath = findChromiumExecutable();
  const browser = await chromium.launch({
    headless: true,
    executablePath,
    args: ["--no-sandbox", "--disable-gpu"],
  });

  try {
    const context = await browser.newContext({ acceptDownloads: true });
    const page = await context.newPage();

    page.on("console", (msg) => {
      if (msg.type() === "error") consoleErrors.push(msg.text());
    });
    page.on("pageerror", (err) => {
      pageErrors.push(String(err));
    });
    page.on("requestfailed", (req) => {
      failedRequests.push(`${req.method()} ${req.url()} (${req.failure()?.errorText || "failed"})`);
    });
    page.on("response", (res) => {
      if (res.status() >= 400) {
        failedRequests.push(`HTTP ${res.status()} ${res.url()}`);
      }
      const url = res.url();
      if (!url.startsWith(baseUrl) && !url.startsWith("blob:") && !url.startsWith("data:")) {
        externalRequests.push(url);
      }
    });

    await page.goto(baseUrl, { waitUntil: "networkidle" });
    await page.waitForFunction(() => {
      const el = document.querySelector('[data-testid="status-version"]');
      return el && el.textContent && el.textContent.startsWith("gbakit v");
    });

    const versionText = await page.locator('[data-testid="status-version"]').textContent();
    console.log(`Gbakit Workbench E2E started (${versionText})`);

    if (process.env.GBAKIT_E2E_ROM) {
      await runRetailSuite(
        page,
        process.env.GBAKIT_E2E_ROM,
        process.env.GBAKIT_E2E_SAV || "",
        process.env.GBAKIT_E2E_SAV_CODE || "",
      );
    } else {
      await runSyntheticSuite(page, tmpDir);
    }

    assert.deepEqual(consoleErrors, [], `Console errors: ${consoleErrors.join(" | ")}`);
    assert.deepEqual(pageErrors, [], `Page errors: ${pageErrors.join(" | ")}`);
    assert.deepEqual(failedRequests, [], `Failed HTTP requests: ${failedRequests.join(" | ")}`);
    assert.deepEqual(externalRequests, [], `External CDN/network requests forbidden: ${externalRequests.join(" | ")}`);

    console.log("PASS: 0 console errors, 0 page errors, 0 failed HTTP requests, 0 external requests!");
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error("E2E FAILED:", err);
  process.exit(1);
});
