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
  createMonitoredPage,
  launchBrowser,
  readDownloadBytes,
  startStaticServer,
  waitForWasmReady,
} from "./helpers.mjs";

export async function runModStudioPersonaSuite(page, tmpDir) {
  const romBytes = buildSyntheticGbaRom({ includeAudio: false });
  const romPath = path.join(tmpDir, "mod_studio.gba");
  fs.writeFileSync(romPath, romBytes);

  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romPath);
  await page.locator('[data-testid="rom-title"]').waitFor({ state: "visible" });

  // Import curated Asset Map JSON containing tiles_raw_7000 & schema_items_7400
  await page.locator('[data-testid="tab-assets"]').click();
  const curatedMapPath = path.join(tmpDir, "mod_curated.asset-map.json");
  fs.writeFileSync(curatedMapPath, JSON.stringify(buildCuratedAssetMapDoc(), null, 2));
  await page.locator('[data-testid="import-asset-map-input"]').setInputFiles(curatedMapPath);

  // -------------------------------------------------------------------------
  // Queue Mod #1: asset-bytes replacement for tiles_raw_7000
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="asset-domain-images"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="tiles_raw_7000"]').click();
  const tileReplacement = new Uint8Array(128);
  for (let i = 0; i < 128; i++) tileReplacement[i] = (0x30 + (i & 0x0f)) & 0xff;
  const tileRepPath = path.join(tmpDir, "tile_rep.bin");
  fs.writeFileSync(tileRepPath, tileReplacement);
  await page.locator('[data-testid="asset-replace-input"]').setInputFiles(tileRepPath);
  await page.locator('[data-testid="asset-queue-mod-btn"]').click();

  // -------------------------------------------------------------------------
  // Queue Mod #2: schema-json edit for schema_items_7400
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="asset-domain-tables"]').click();
  await page.locator('#asset-table-body tr[data-asset-id="schema_items_7400"]').click();
  await page.locator('[data-testid="schema-editor-panel"]').waitFor({ state: "visible" });
  const schemaDoc = JSON.parse(await page.locator('[data-testid="schema-editor-textarea"]').inputValue());
  schemaDoc.value.rows[0].atk = 123;
  schemaDoc.value.rows[2].cost = 888;
  await page.locator('[data-testid="schema-editor-textarea"]').fill(JSON.stringify(schemaDoc, null, 2));
  await page.locator('[data-testid="schema-queue-mod-btn"]').click();

  // Verify 2 queued mods in Tab 5 (Patcher & Mod Studio)
  await page.locator('[data-testid="tab-patcher"]').click();
  assert.equal((await page.locator('[data-testid="mod-studio-count"]').textContent()).trim(), "2 queued");
  assert.equal(await page.locator("#mod-studio-body tr[data-mod-id]").count(), 2);
  console.log("  [OK] Mod Studio: Queued 2 mods (asset-bytes + schema-json)");

  // -------------------------------------------------------------------------
  // IndexedDB Persistence Across page.reload()
  // -------------------------------------------------------------------------
  // Give IndexedDB transaction a beat to settle before reload
  await page.waitForTimeout(150);
  await page.reload({ waitUntil: "networkidle" });
  await waitForWasmReady(page);
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romPath);
  await page.locator('[data-testid="rom-title"]').waitFor({ state: "visible" });
  await page.locator('[data-testid="tab-patcher"]').click();
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="mod-studio-count"]');
    return el && el.textContent && el.textContent.trim() === "2 queued";
  });
  assert.equal(await page.locator("#mod-studio-body tr[data-mod-id]").count(), 2);
  console.log("  [OK] Mod Studio: IndexedDB persistence verified across page.reload()");

  // -------------------------------------------------------------------------
  // .gbakit-mod.json Export & Import
  // -------------------------------------------------------------------------
  const [exportDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="mod-export-json-btn"]').click(),
  ]);
  const exportedJsonStr = Buffer.from(await readDownloadBytes(exportDl)).toString("utf8");
  const exportedDoc = JSON.parse(exportedJsonStr);
  assert.equal(exportedDoc.schema, "gbakit.mod-project/1");
  assert.equal(exportedDoc.entries.length, 2);

  const exportPath = path.join(tmpDir, "exported.gbakit-mod.json");
  fs.writeFileSync(exportPath, exportedJsonStr);

  // Clear Queue -> 0 queued -> Import exported .gbakit-mod.json -> 2 queued
  await page.locator('[data-testid="mod-clear-btn"]').click();
  assert.equal((await page.locator('[data-testid="mod-studio-count"]').textContent()).trim(), "0 queued");

  await page.locator('[data-testid="mod-import-json-input"]').setInputFiles(exportPath);
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="mod-studio-count"]');
    return el && el.textContent && el.textContent.trim() === "2 queued";
  });
  console.log("  [OK] Mod Studio: .gbakit-mod.json export -> clear -> import verified");

  // -------------------------------------------------------------------------
  // Duplicate Entry ID Rejection (role="alert")
  // -------------------------------------------------------------------------
  const dupDoc = {
    ...exportedDoc,
    entries: [exportedDoc.entries[0], { ...exportedDoc.entries[0] }],
  };
  const dupPath = path.join(tmpDir, "dup.gbakit-mod.json");
  fs.writeFileSync(dupPath, JSON.stringify(dupDoc, null, 2));
  await page.locator('[data-testid="mod-import-json-input"]').setInputFiles(dupPath);
  const dupAlert = page.locator('#mod-studio-notice [role="alert"]');
  await dupAlert.waitFor({ state: "visible" });
  assert.match((await dupAlert.textContent()) || "", /duplicate entry id/i);
  assert.equal((await page.locator('[data-testid="mod-studio-count"]').textContent()).trim(), "2 queued");
  console.log("  [OK] Mod Studio: Duplicate entry ID rejected with role='alert'");

  // -------------------------------------------------------------------------
  // ROM SHA-256 Mismatch Rejection (role="alert")
  // -------------------------------------------------------------------------
  const mismatchDoc = {
    ...exportedDoc,
    romSha256: "0".repeat(64),
  };
  const mismatchPath = path.join(tmpDir, "mismatch.gbakit-mod.json");
  fs.writeFileSync(mismatchPath, JSON.stringify(mismatchDoc, null, 2));
  await page.locator('[data-testid="mod-import-json-input"]').setInputFiles(mismatchPath);
  const mismatchAlert = page.locator('#mod-studio-notice [role="alert"]');
  await mismatchAlert.waitFor({ state: "visible" });
  assert.match((await mismatchAlert.textContent()) || "", /sha-256 mismatch/i);
  assert.equal((await page.locator('[data-testid="mod-studio-count"]').textContent()).trim(), "2 queued");
  console.log("  [OK] Mod Studio: ROM SHA-256 mismatch rejected with role='alert'");

  // -------------------------------------------------------------------------
  // Combined .ips & .bps Build + Node-Side IPS Apply Verifying Sentinel Bytes
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="mod-build-format"]').selectOption("ips");
  const [combinedIpsDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="mod-build-patch-btn"]').click(),
  ]);
  const combinedIpsBytes = await readDownloadBytes(combinedIpsDl);
  const appliedCombined = applyIpsPatch(romBytes, combinedIpsBytes);

  assert.deepEqual(
    appliedCombined.slice(0x7000, 0x7000 + 128),
    tileReplacement,
    "Combined IPS must apply asset-bytes replacement at 0x7000",
  );
  const dv = new DataView(appliedCombined.buffer, appliedCombined.byteOffset, appliedCombined.byteLength);
  assert.equal(dv.getUint16(0x7400 + 2, true), 123, "Combined IPS must apply rows[0].atk=123");
  assert.equal(dv.getUint16(0x7400 + 16, true), 888, "Combined IPS must apply rows[2].cost=888");
  // Unclaimed schema padding bytes conserved
  assert.equal(appliedCombined[0x7400 + 1], 0xaa);
  assert.equal(appliedCombined[0x7400 + 7], 0xbb);
  assert.equal(appliedCombined[0x7400 + 13], 0xcc);
  // Untouched sentinel bytes conserved
  assertSentinelsUntouched(appliedCombined, "Combined Mod Studio IPS");

  // Also build combined .bps and verify BPS1 header
  await page.locator('[data-testid="mod-build-format"]').selectOption("bps");
  const [combinedBpsDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="mod-build-patch-btn"]').click(),
  ]);
  const combinedBpsBytes = await readDownloadBytes(combinedBpsDl);
  assert.equal(Buffer.from(combinedBpsBytes.slice(0, 4)).toString("ascii"), "BPS1", "Combined BPS must start with BPS1");
  console.log(`  [OK] Mod Studio: Combined IPS (${combinedIpsBytes.length} B) + BPS (${combinedBpsBytes.length} B) verified with untouched sentinels`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing ${DIST_DIR}/index.html — run npm run build first`);
  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-mod-"));
  const browser = await launchBrowser();
  try {
    const { context, page, assertZeroErrors } = await createMonitoredPage(browser, baseUrl);
    await runModStudioPersonaSuite(page, tmpDir);
    assertZeroErrors("persona-mod-studio");
    await context.close();
    console.log("PASS [persona-mod-studio]: 0 console errors, 0 page errors, 0 failed HTTP requests, 0 external requests");
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}
