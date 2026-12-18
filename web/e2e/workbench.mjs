import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DIST_DIR,
  applyIpsPatch,
  assertSentinelsUntouched,
  buildCuratedAssetMapDoc,
  buildSyntheticGbaRom,
  buildWorkbenchV2AssetMapDoc,
  createMonitoredPage,
  launchBrowser,
  parseWavPcm16,
  readDownloadBytes,
  startStaticServer,
} from "./helpers.mjs";

export async function runWorkbenchSuite(page, tmpDir) {
  const romBytes = buildSyntheticGbaRom({ includeAudio: true });
  const romPath = path.join(tmpDir, "synthetic_workbench.gba");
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

  // Confirm dynamic registered format count (>= 102) in status bar
  const statusVerText = (await page.locator('[data-testid="status-version"]').textContent()).trim();
  const fmtMatch = statusVerText.match(/(\d+)\s+formats/);
  assert.ok(fmtMatch, `Expected dynamic format count in status-version, got "${statusVerText}"`);
  assert.ok(Number(fmtMatch[1]) >= 102, `Expected >= 102 registered formats, got ${fmtMatch[1]}`);

  // Confirm LAZY Audio discovery: ZERO audio discovery before visiting Tab 6!
  const preAudioCount = (await page.locator('[data-testid="audio-track-count"]').textContent()).trim();
  assert.equal(preAudioCount, "0 tracks", "Audio discovery must NOT run before Tab 6 visit");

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
  console.log("  [OK] Tab 1: ROM Inspect + Lazy Audio Pre-Check + Expand (1 MiB -> 2 MiB)");

  // -------------------------------------------------------------------------
  // TAB 2: Asset Browser, 1-Click IPS Diff, Composite Tilemap & gba.data.schema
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
    "Schema",
    "Other",
  ]);

  // Switch to Images / Tiles and verify canvas renders non-blank pixels
  await page.locator('[data-testid="asset-domain-images"]').click();
  const imageRows = page.locator("#asset-table-body tr[data-asset-id]");
  const imageCount = await imageRows.count();
  assert.ok(imageCount >= 1, `Expected >= 1 image/tile entry, got ${imageCount}`);
  await imageRows.first().click();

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

  // Exercise Sub-Palette slicer & live Tiles/Row preset (4 -> 32px) + custom input (6 -> 48px)
  const subPalOptions = await page.locator('[data-testid="subpalette-select"] option').count();
  if (subPalOptions > 1) {
    await page.locator('[data-testid="subpalette-select"]').selectOption("1");
  }
  await page.locator('[data-testid="tiles-per-row-select"]').selectOption("4");
  const updatedWidth = await page.evaluate(() => document.getElementById("asset-preview-canvas").width);
  assert.equal(updatedWidth, 32, "Tiles/Row=4 should yield 32px canvas width");

  await page.locator('[data-testid="tiles-per-row-custom"]').fill("6");
  const customWidth = await page.evaluate(() => document.getElementById("asset-preview-canvas").width);
  assert.equal(customWidth, 48, "Custom Tiles/Row=6 should yield 48px canvas width");
  const selectAfterCustom = await page.locator('[data-testid="tiles-per-row-select"]').inputValue();
  assert.equal(selectAfterCustom, "custom", "Non-preset custom Tiles/Row should sync select to custom");

  // Exercise Extract download
  const [extractDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="asset-extract-btn"]').click(),
  ]);
  const extractedBytes = await readDownloadBytes(extractDl);
  assert.ok(extractedBytes.length > 0, "Extracted asset bytes should be non-empty");

  // Import curated Asset Map JSON (compressed tileset, raw tileset, tilemap, palette, gba.data.schema)
  const curatedMapPath = path.join(tmpDir, "curated.asset-map.json");
  fs.writeFileSync(curatedMapPath, JSON.stringify(buildCuratedAssetMapDoc(), null, 2));
  await page.locator('[data-testid="import-asset-map-input"]').setInputFiles(curatedMapPath);

  // Verify semantic inner-domain classification (params.inner_format) + outer compression badge
  // AND verify Sub-Palette #0..#15 slicer changes rendered RGBA pixels live!
  await page.locator('[data-testid="asset-domain-images"]').click();
  const lzTileRow = page.locator('#asset-table-body tr[data-asset-id="tiles_lz_4000"]');
  await lzTileRow.waitFor({ state: "visible" });
  const codecBadgeText = (await lzTileRow.locator(".badge-codec").textContent()).trim();
  assert.equal(codecBadgeText, "compress.bios-lz77", "Compressed image row must show outer codec badge");
  await lzTileRow.click();
  const curatedSubPalCount = await page.locator('[data-testid="subpalette-select"] option').count();
  assert.equal(curatedSubPalCount, 16, "512-byte BGR555 palette should expose 16 sub-palettes (#0..#15)");
  const getCanvasPixelChecksum = () =>
    page.evaluate(() => {
      const c = document.getElementById("asset-preview-canvas");
      const data = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
      let sum = 0;
      for (let i = 0; i < data.length; i++) sum = (sum + data[i] * ((i % 7) + 1)) >>> 0;
      return { width: c.width, height: c.height, sum };
    });
  await page.locator('[data-testid="subpalette-select"]').selectOption("0");
  const pal0Snap = await getCanvasPixelChecksum();
  await page.locator('[data-testid="subpalette-select"]').selectOption("1");
  const pal1Snap = await getCanvasPixelChecksum();
  assert.notEqual(
    pal0Snap.sum,
    pal1Snap.sum,
    "Switching sub-palette #0 -> #1 must update rendered canvas RGBA pixels",
  );
  await page.locator('[data-testid="tiles-per-row-custom"]').fill("5");
  const customCuratedW = await page.evaluate(() => document.getElementById("asset-preview-canvas").width);
  assert.equal(customCuratedW, 40, "Custom Tiles/Row=5 should yield 40px canvas width");

  await page.locator('[data-testid="asset-domain-tilemaps"]').click();

  // Composite Tilemap <canvas> non-blank render
  await page.locator('#asset-table-body tr[data-asset-id="tilemap_7200"]').click();
  await page.locator('[data-testid="tilemap-composite-controls"]').waitFor({ state: "visible" });
  await page.locator('[data-testid="tilemap-tileset-select"]').selectOption("tiles_raw_7000");
  await page.locator('[data-testid="tilemap-width-select"]').selectOption("16");
  await page.locator('[data-testid="tilemap-render-composite-btn"]').click();
  const compositeStats = await page.evaluate(() => {
    const c = document.getElementById("asset-preview-canvas");
    const ctx = c.getContext("2d");
    const data = ctx.getImageData(0, 0, c.width, c.height).data;
    let nonZeroAlpha = 0;
    for (let i = 3; i < data.length; i += 4) {
      if (data[i] > 0) nonZeroAlpha++;
    }
    return { width: c.width, height: c.height, nonZeroAlpha };
  });
  assert.ok(compositeStats.width >= 16 && compositeStats.height >= 8, `Composite canvas too small: ${JSON.stringify(compositeStats)}`);
  assert.ok(compositeStats.nonZeroAlpha > 0, "Composite tilemap canvas should render non-blank pixels");

  // 1-Click replace_asset_and_diff IPS download + Node-side IPS apply verifying untouched sentinel bytes
  await page.locator('[data-testid="asset-domain-images"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="tiles_raw_7000"]').click();
  const replacementTiles = new Uint8Array(128).fill(0x77);
  const replacementPath = path.join(tmpDir, "rep_tiles_128.bin");
  fs.writeFileSync(replacementPath, replacementTiles);
  await page.locator('[data-testid="asset-replace-input"]').setInputFiles(replacementPath);
  await page.locator('[data-testid="asset-patch-format"]').selectOption("ips");
  const [diffIpsDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="asset-replace-diff-btn"]').click(),
  ]);
  const diffIpsBytes = await readDownloadBytes(diffIpsDl);
  const appliedFromIps = applyIpsPatch(expandedBytes, diffIpsBytes);
  assert.deepEqual(
    appliedFromIps.slice(0x7000, 0x7000 + 128),
    replacementTiles,
    "1-click IPS patch should update target asset bytes at 0x7000",
  );
  assertSentinelsUntouched(appliedFromIps, "1-click replace_asset_and_diff IPS");

  // gba.data.schema inline edit + unclaimed padding & sentinel conservation
  await page.locator('[data-testid="asset-domain-schema"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="schema_items_7400"]').click();
  await page.locator('[data-testid="schema-editor-panel"]').waitFor({ state: "visible" });
  const decodedSchemaVal = JSON.parse(await page.locator('[data-testid="schema-editor-textarea"]').inputValue());
  assert.equal(decodedSchemaVal.schema_id, "gba.e2e.items");
  assert.equal(decodedSchemaVal.value.rows[0].atk, 10);
  decodedSchemaVal.value.rows[0].atk = 77;
  await page.locator('[data-testid="schema-editor-textarea"]').fill(JSON.stringify(decodedSchemaVal, null, 2));
  const [schemaPatchDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="schema-patch-btn"]').click(),
  ]);
  const schemaPatchedRom = await readDownloadBytes(schemaPatchDl);
  assert.equal(schemaPatchedRom[0x7400 + 2], 77, "Schema inline edit should write rows[0].atk=77");
  assert.equal(schemaPatchedRom[0x7400 + 1], 0xaa, "Unclaimed padding byte 0xAA must be conserved");
  assert.equal(schemaPatchedRom[0x7400 + 7], 0xbb, "Unclaimed padding byte 0xBB must be conserved");
  assert.equal(schemaPatchedRom[0x7400 + 13], 0xcc, "Unclaimed padding byte 0xCC must be conserved");
  assertSentinelsUntouched(schemaPatchedRom, "gba.data.schema inline patch");
  console.log("  [OK] Tab 2: Asset Browser + Composite Tilemap + 1-Click IPS Diff + gba.data.schema Inline Edit");

  // -------------------------------------------------------------------------
  // TAB 2 (Workbench v2): Inline Audio Preview + Wave-8/9 Studio Archive & Text Inspector
  // -------------------------------------------------------------------------
  const v2MapPath = path.join(tmpDir, "workbench_v2.asset-map.json");
  fs.writeFileSync(v2MapPath, JSON.stringify(buildWorkbenchV2AssetMapDoc(), null, 2));
  await page.locator('[data-testid="import-asset-map-input"]').setInputFiles(v2MapPath);

  // 1. Inline Audio Preview (happy path: audio.mobius-sfx-pcm)
  await page.locator('[data-testid="asset-domain-audio"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="mobius_sfx_a000"]').click();
  await page.locator('[data-testid="asset-audio-panel"]').waitFor({ state: "visible" });
  const audioMeta = (await page.locator('[data-testid="asset-audio-meta"]').textContent()).trim();
  assert.match(audioMeta, /11025 Hz/, `Expected 11025 Hz in audio meta, got "${audioMeta}"`);
  const audioSrc = await page.locator('[data-testid="asset-audio-player"]').getAttribute("src");
  assert.ok(audioSrc && audioSrc.startsWith("blob:"), `Expected blob: URL for audio player, got "${audioSrc}"`);
  await page.locator('[data-testid="asset-audio-play-btn"]').click();
  await page.locator('[data-testid="asset-audio-stop-btn"]').click();
  const [wavDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="asset-audio-download-btn"]').click(),
  ]);
  const assetWavBytes = await readDownloadBytes(wavDl);
  const parsedWav = parseWavPcm16(assetWavBytes);
  assert.equal(parsedWav.sampleRate, 11025, "Downloaded WAV sample rate mismatch");
  assert.ok(parsedWav.nonZeroSamples > 0, "Downloaded WAV should contain non-zero PCM samples");

  // 2. Inline Audio Preview (adversarial edge case: 0-byte audio -> graceful error, 0 console errors)
  await page.locator('#asset-table-body tr[data-asset-id="corrupt_audio_empty"]').click();
  const audioErrNotice = (await page.locator('[data-testid="asset-audio-notice"]').textContent()).trim();
  assert.match(audioErrNotice, /failed|greater than 0/i, `Expected error notice for 0-byte audio, got "${audioErrNotice}"`);

  // 3. Studio Archive Explorer (studio.brownie-offset-bank happy path + corrupt edge case)
  await page.locator('[data-testid="asset-domain-other"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="brownie_bank_a400"]').click();
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const brownieSummary = (await page.locator('[data-testid="asset-archive-summary"]').textContent()).trim();
  assert.match(brownieSummary, /3\/4 non-empty slots/, `Unexpected brownie summary: "${brownieSummary}"`);
  const brownieRows = await page.locator("#asset-archive-tbody tr").count();
  assert.equal(brownieRows, 3, `Expected 3 brownie sub-entries, got ${brownieRows}`);

  // Corrupt brownie bank -> graceful error notice
  await page.locator('#asset-table-body tr[data-asset-id="corrupt_brownie_c010"]').click();
  const archiveErrNotice = (await page.locator('[data-testid="asset-archive-notice"]').textContent()).trim();
  assert.match(archiveErrNotice, /failed/i, `Expected error notice for corrupt brownie bank, got "${archiveErrNotice}"`);

  // 4. ROM Pointer Table Inspector
  await page.locator('[data-testid="asset-domain-tables"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="ptr_table_a600"]').click();
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const ptrSummary = (await page.locator('[data-testid="asset-archive-summary"]').textContent()).trim();
  assert.match(ptrSummary, /4 entries/, `Unexpected pointer table summary: "${ptrSummary}"`);

  // 5. ASCII & Shift-JIS Text Table Inspector
  await page.locator('[data-testid="asset-domain-text"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="text_ascii_a800"]').click();
  const asciiTableText = await page.locator("#asset-archive-tbody").textContent();
  assert.ok(asciiTableText.includes("START GAME") && asciiTableText.includes("CREDITS"), "ASCII table should decode strings");

  await page.locator('#asset-table-body tr[data-asset-id="text_sjis_aa00"]').click();
  const sjisTableText = await page.locator("#asset-archive-tbody").textContent();
  assert.ok(sjisTableText.includes("テスト") && sjisTableText.includes("スタート"), `Shift-JIS table should decode Japanese strings, got "${sjisTableText}"`);

  // 6. Mobius LZ Tileset Inspector + Visual RGBA Canvas Preview
  await page.locator('[data-testid="asset-domain-images"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="mobius_tileset_b000"]').click();
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const mobiusCanvasStats = await page.evaluate(() => {
    const c = document.getElementById("asset-preview-canvas");
    const ctx = c.getContext("2d");
    const data = ctx.getImageData(0, 0, c.width, c.height).data;
    let nonZeroAlpha = 0;
    for (let i = 3; i < data.length; i += 4) {
      if (data[i] > 0) nonZeroAlpha++;
    }
    return { width: c.width, height: c.height, nonZeroAlpha };
  });
  assert.ok(mobiusCanvasStats.width >= 8 && mobiusCanvasStats.height >= 8 && mobiusCanvasStats.nonZeroAlpha > 0, `Mobius LZ tileset should render non-blank canvas: ${JSON.stringify(mobiusCanvasStats)}`);

  // 7. Wave-10/11 Previews: audio.fullfat-sample-bank (WAV + sample bank table)
  await page.locator('[data-testid="asset-domain-audio"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="fullfat_bank_dc00"]').click();
  await page.locator('[data-testid="asset-audio-panel"]').waitFor({ state: "visible" });
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const ffAudioMeta = (await page.locator('[data-testid="asset-audio-meta"]').textContent()).trim();
  assert.match(ffAudioMeta, /fullfat-oki-adpcm-xor-ec/, `Expected FullFat OKI ADPCM encoding, got "${ffAudioMeta}"`);
  assert.match(ffAudioMeta, /11025 Hz/, `Expected 11025 Hz for FullFat audio, got "${ffAudioMeta}"`);
  const ffRows = await page.locator("#asset-archive-tbody tr").count();
  assert.equal(ffRows, 2, `Expected 2 FullFat samples in archive inspector, got ${ffRows}`);

  // 8. Wave-10/11 Previews: studio.halfbrick-hbpak & studio.torus-dpak
  await page.locator('[data-testid="asset-domain-other"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="hbpak_d000"]').click();
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const hbSummary = (await page.locator('[data-testid="asset-archive-summary"]').textContent()).trim();
  assert.match(hbSummary, /2 files/, `Unexpected HBPak summary: "${hbSummary}"`);
  const hbBody = await page.locator("#asset-archive-tbody").textContent();
  assert.ok(hbBody.includes("actors\\hero.set") && hbBody.includes("levels\\stage1.map"), `HBPak should list named files, got "${hbBody}"`);

  await page.locator('#asset-table-body tr[data-asset-id="torus_dpak_d400"]').click();
  const dpakSummary = (await page.locator('[data-testid="asset-archive-summary"]').textContent()).trim();
  assert.match(dpakSummary, /2 sections/, `Unexpected DPAK summary: "${dpakSummary}"`);
  const dpakBody = await page.locator("#asset-archive-tbody").textContent();
  assert.ok(dpakBody.includes("MUSC Audio"), `DPAK should classify MUSC section, got "${dpakBody}"`);

  // 9. Wave-10/11 Previews: gfx.jpeg-jfif (with Digital Eclipse 0xFF1A normalization metadata)
  await page.locator('[data-testid="asset-domain-images"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="jpeg_jfif_d800"]').click();
  await page.locator('[data-testid="asset-archive-panel"]').waitFor({ state: "visible" });
  const jpgSummary = (await page.locator('[data-testid="asset-archive-summary"]').textContent()).trim();
  assert.match(jpgSummary, /24x16px/, `Unexpected JPEG summary: "${jpgSummary}"`);
  assert.match(jpgSummary, /0xFF1A/, `Expected DE 0xFF1A variant note in JPEG summary: "${jpgSummary}"`);

  console.log("  [OK] Tab 2 (v2.1): Inline Audio + Wave-8/9/10/11 Studio Archive/Text/Tileset/JPEG/FullFat Previews");

  // -------------------------------------------------------------------------
  // TAB 3: Save Editor (1,451 Built-In Definitions + formatkit-schema)
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-saves"]').click();
  const defCountText = (await page.locator('[data-testid="save-def-count"]').textContent()).replace(/,/g, "");
  assert.equal(Number(defCountText), 1451, `Expected 1451 save definitions, got ${defCountText}`);

  await page.locator('[data-testid="save-search-input"]').fill("AHRE");
  await page.locator('[data-testid="save-def-select"]').selectOption("AHRE");

  const [schemaDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-export-schema-btn"]').click(),
  ]);
  const schemaStr = Buffer.from(await readDownloadBytes(schemaDl)).toString("utf8");
  assert.ok(schemaStr.includes("formatkit.schema/1"), "Exported save schema must reference formatkit.schema/1");

  const syntheticSav = new Uint8Array(512);
  syntheticSav.set(Buffer.from("Q00ABGPH", "ascii"), 0);
  syntheticSav[0x0e] = 1;
  const savPath = path.join(tmpDir, "synthetic_ahre.sav");
  fs.writeFileSync(savPath, syntheticSav);

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(savPath);
  await page.locator('[data-testid="save-fix-checksums-btn"]').click();
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");

  await page.locator('[data-testid="save-field-counter_u16_at_0e"]').fill("42");
  const [savDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-apply-btn"]').click(),
  ]);
  assert.equal((await readDownloadBytes(savDl)).length, 512);
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");
  console.log("  [OK] Tab 3: Save Editor (1,451 defs, AHRE decode + edit + patch + schema export)");

  // -------------------------------------------------------------------------
  // TAB 4: Data Tables + Hex+ASCII jumpToOffset + Schema CSV Patch
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-kind"]').selectOption("all");
  await page.locator('[data-testid="table-min-entries"]').fill("8");
  await page.locator('[data-testid="table-scan-btn"]').click();

  const exportBtns = page.locator("#tables-list-body .table-export-btn");
  const tableCount = await exportBtns.count();
  assert.ok(tableCount >= 1, `Expected >= 1 discovered table, got ${tableCount}`);

  // Test Hex+ASCII jumpToOffset from Data Tables
  const firstJumpBtn = page.locator('[data-testid="table-jump-offset"]').first();
  const jumpExpectedOffset = Number(await firstJumpBtn.getAttribute("data-jump-offset"));
  await firstJumpBtn.click();
  // Should switch to Tab 2 (assets) and populate Hex+ASCII Inspector at that offset
  await page.locator("#panel-assets.active").waitFor({ state: "visible" });
  const hexJumpVal = (await page.locator('[data-testid="hex-jump-input"]').inputValue()).trim();
  const alignedExpected = jumpExpectedOffset & ~0x0f;
  assert.equal(parseInt(hexJumpVal, 16), alignedExpected, `Hex jump input mismatch: ${hexJumpVal} vs 0x${alignedExpected.toString(16)}`);
  const hexViewText = await page.locator('[data-testid="hex-inspector-view"]').textContent();
  assert.ok(hexViewText.includes(`0x${alignedExpected.toString(16).toUpperCase().padStart(8, "0")}`), "Hex view should display jumped offset row");

  // Return to Tab 4 for schema export + CSV decode + CSV patch
  await page.locator('[data-testid="tab-tables"]').click();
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
  assert.ok(csvText.trim().split(/\r?\n/).length >= 2, "Decoded CSV should have header + data");

  const [csvPatchDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="table-patch-csv-btn"]').click(),
  ]);
  assert.equal((await readDownloadBytes(csvPatchDl)).length, 0x200000);
  // Bundled Flagship gba.data.schema Quick-Load (49 packs)
  const bundledSchemaCount = await page.locator('[data-testid="bundled-schema-select"] option').count();
  assert.equal(bundledSchemaCount, 49, `Expected 49 bundled flagship schemas, got ${bundledSchemaCount}`);
  await page.locator('[data-testid="bundled-schema-select"]').selectOption("gba.bpee.battle_moves");
  await page.locator('[data-testid="bundled-schema-load-btn"]').click();
  const bundledLoadedText = await page.locator('[data-testid="table-schema-textarea"]').inputValue();
  const bundledParsed = JSON.parse(bundledLoadedText);
  assert.equal(bundledParsed.schema_version, "formatkit.schema/1", "Loaded bundled schema must be formatkit.schema/1");
  assert.equal(bundledParsed.id, "gba.bpee.battle_moves", "Loaded bundled schema ID mismatch");
  console.log(`  [OK] Tab 4: Data Tables (${tableCount} table(s), jumpToOffset -> 0x${alignedExpected.toString(16)}, CSV patch, ${bundledSchemaCount} bundled flagship schemas)`);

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
  assert.equal(Buffer.from(ipsBytes.slice(0, 5)).toString("ascii"), "PATCH");

  const ipsPath = path.join(tmpDir, "roundtrip.ips");
  fs.writeFileSync(ipsPath, ipsBytes);
  await page.locator('[data-testid="patch-apply-orig-input"]').setInputFiles(origMiniPath);
  await page.locator('[data-testid="patch-apply-patch-input"]').setInputFiles(ipsPath);
  const [appliedDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="patch-apply-btn"]').click(),
  ]);
  assert.deepEqual(await readDownloadBytes(appliedDl), modMini);
  console.log(`  [OK] Tab 5: Patcher (IPS create ${ipsBytes.length} B + apply byte-exact round-trip)`);

  // -------------------------------------------------------------------------
  // TAB 6: Lazy Audio Discovery, WAV RIFF/PCM Non-Silence & Mute Silence, Blob Persistence
  // -------------------------------------------------------------------------
  // Confirm still 0 tracks right before visiting Tab 6
  assert.equal((await page.locator('[data-testid="audio-track-count"]').textContent()).trim(), "0 tracks");
  await page.locator('[data-testid="tab-audio"]').click();

  // Lazy discovery should now have found the 2 synthetic M4A tracks
  const postAudioCount = (await page.locator('[data-testid="audio-track-count"]').textContent()).trim();
  assert.equal(postAudioCount, "2 tracks", `Expected 2 M4A tracks on Tab 6 visit, got: ${postAudioCount}`);

  // Render Track #0 (2s) unmuted -> verify RIFF/PCM WAV non-silence
  await page.locator('[data-testid="audio-duration-select"]').selectOption("2");
  await page.locator('[data-testid="audio-render-btn"]').click();
  const blobUrl1 = await page.locator('[data-testid="audio-bgm-player"]').getAttribute("src");
  assert.ok(blobUrl1 && blobUrl1.startsWith("blob:"), `Expected blob: URL on <audio>, got ${blobUrl1}`);

  const [unmutedWavDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="audio-download-wav-btn"]').click(),
  ]);
  const unmutedStats = parseWavPcm16(await readDownloadBytes(unmutedWavDl));
  assert.ok(unmutedStats.nonZeroSamples > 0, `Unmuted WAV must be non-silent: ${JSON.stringify(unmutedStats)}`);

  // Mute Channel 0 -> re-render -> verify RIFF/PCM WAV silence
  await page.locator('[data-testid="audio-mute-ch-0"]').click();
  await page.locator('[data-testid="audio-render-btn"]').click();
  const [mutedWavDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="audio-download-wav-btn"]').click(),
  ]);
  const mutedStats = parseWavPcm16(await readDownloadBytes(mutedWavDl));
  assert.equal(mutedStats.nonZeroSamples, 0, `Muted WAV must be silent, got ${mutedStats.nonZeroSamples} non-zero samples`);

  // Reset mixer, re-render, and verify <audio> blob URL persists across tab switches
  await page.locator('[data-testid="audio-reset-mixer-btn"]').click();
  await page.locator('[data-testid="audio-render-btn"]').click();
  const persistedBlobUrl = await page.locator('[data-testid="audio-bgm-player"]').getAttribute("src");
  assert.ok(persistedBlobUrl && persistedBlobUrl.startsWith("blob:"), "Expected active blob URL");

  await page.locator('[data-testid="tab-inspector"]').click();
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="tab-audio"]').click();
  const afterSwitchBlobUrl = await page.locator('[data-testid="audio-bgm-player"]').getAttribute("src");
  assert.equal(afterSwitchBlobUrl, persistedBlobUrl, "<audio> blob URL must persist across tab switches");
  console.log(`  [OK] Tab 6: Audio (lazy discovery -> 2 tracks, WAV non-silent=${unmutedStats.nonZeroSamples} samples, muted=0, blob persisted)`);
}

export async function runRetailSuite(page, romPath, savPath, savCode) {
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
    // Assert 0 NaN values across all decoded fields
    const nanCount = await page.evaluate(() => {
      const inputs = Array.from(document.querySelectorAll("#save-fields-body input.save-field-input"));
      return inputs.filter((el) => el.value === "NaN").length;
    });
    assert.equal(nanCount, 0, "Retail save fields must have 0 NaN values");
    console.log(`  [OK] Retail Tab 3: Save [${targetCode}] (${validBadge}, ${fieldCount} field rows, 0 NaN)`);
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

  // Tab 6: Lazy Audio Discovery
  await page.locator('[data-testid="tab-audio"]').click();
  const audioTracks = (await page.locator('[data-testid="audio-track-count"]').textContent()).trim();
  console.log(`  [OK] Retail Tab 6: Audio (${audioTracks})`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing ${DIST_DIR}/index.html — run npm run build first`);
  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-wb-"));
  const browser = await launchBrowser();
  try {
    const { context, page, assertZeroErrors } = await createMonitoredPage(browser, baseUrl);
    if (process.env.GBAKIT_E2E_ROM) {
      await runRetailSuite(page, process.env.GBAKIT_E2E_ROM, process.env.GBAKIT_E2E_SAV || "", process.env.GBAKIT_E2E_SAV_CODE || "");
    } else {
      await runWorkbenchSuite(page, tmpDir);
    }
    assertZeroErrors("workbench");
    await context.close();
    console.log("PASS [workbench]: 0 console errors, 0 page errors, 0 failed HTTP requests, 0 external requests");
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}
