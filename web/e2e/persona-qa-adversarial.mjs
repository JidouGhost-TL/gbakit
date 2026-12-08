import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DIST_DIR,
  buildSyntheticA6reSave,
  buildSyntheticGbaRom,
  createMonitoredPage,
  launchBrowser,
  startStaticServer,
} from "./helpers.mjs";

export async function runQaAdversarialPersonaSuite(page, tmpDir) {
  // -------------------------------------------------------------------------
  // 1. Adversarial Corrupt Inputs (0-byte ROM, 12-byte garbage ROM, malformed JSON, corrupt save)
  // -------------------------------------------------------------------------
  const zeroRomPath = path.join(tmpDir, "zero.gba");
  const tinyRomPath = path.join(tmpDir, "garbage12.gba");
  fs.writeFileSync(zeroRomPath, new Uint8Array(0));
  fs.writeFileSync(tinyRomPath, Uint8Array.from([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]));

  await page.locator('[data-testid="rom-file-input"]').setInputFiles(zeroRomPath);
  const zeroAlert = page.locator('#inspector-notice [role="alert"]');
  await zeroAlert.waitFor({ state: "visible" });
  assert.equal((await page.locator('[data-testid="status-rom"]').textContent()).trim(), "ROM: none");

  await page.locator('[data-testid="rom-file-input"]').setInputFiles(tinyRomPath);
  const tinyAlert = page.locator('#inspector-notice [role="alert"]');
  await tinyAlert.waitFor({ state: "visible" });
  assert.equal((await page.locator('[data-testid="status-rom"]').textContent()).trim(), "ROM: none");

  // Load valid ROM A so we can test malformed asset-map/mod/schema JSON & corrupt save
  const romABytes = buildSyntheticGbaRom({ title: "ROMA ALPHA  ", gameCode: "BTEE", includeAudio: true });
  const romAPath = path.join(tmpDir, "rom_a.gba");
  fs.writeFileSync(romAPath, romABytes);
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romAPath);
  await page.locator('[data-testid="rom-title"]').waitFor({ state: "visible" });
  assert.equal((await page.locator('[data-testid="rom-title"]').textContent()).trim(), "ROMA ALPHA");

  // Malformed JSON Asset Map in Tab 2
  await page.locator('[data-testid="tab-assets"]').click();
  const badJsonPath = path.join(tmpDir, "malformed.json");
  fs.writeFileSync(badJsonPath, "{ not valid json !!!");
  await page.locator('[data-testid="import-asset-map-input"]').setInputFiles(badJsonPath);
  await page.locator('#asset-notice [role="alert"]').waitFor({ state: "visible" });

  // Corrupt non-blank save in Tab 3 (17 random-ish bytes against AHRE 512B definition)
  await page.locator('[data-testid="tab-saves"]').click();
  await page.locator('[data-testid="save-search-input"]').fill("AHRE");
  await page.locator('[data-testid="save-def-select"]').selectOption("AHRE");
  const corruptSavPath = path.join(tmpDir, "corrupt_17b.sav");
  fs.writeFileSync(corruptSavPath, Uint8Array.from([0x13, 0x37, 0xde, 0xad, 0xbe, 0xef, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]));
  await page.locator('[data-testid="sav-file-input"]').setInputFiles(corruptSavPath);
  // Either rejected with role="alert" OR inspected as INVALID (never a crash or console error)
  await page.locator('#save-notice [role="alert"], [data-testid="save-valid-badge"]').first().waitFor({ state: "visible" });
  const savAlertVisible = await page.locator('#save-notice [role="alert"]').isVisible();
  if (!savAlertVisible) {
    assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "INVALID");
  }

  // Malformed JSON Schema in Tab 4
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-schema-textarea"]').fill("{ broken schema json");
  await page.locator('[data-testid="table-decode-csv-btn"]').click();
  await page.locator('#table-csv-notice [role="alert"]').waitFor({ state: "visible" });

  // Malformed JSON Mod Project in Tab 5
  await page.locator('[data-testid="tab-patcher"]').click();
  await page.locator('[data-testid="mod-import-json-input"]').setInputFiles(badJsonPath);
  await page.locator('#mod-studio-notice [role="alert"]').waitFor({ state: "visible" });
  console.log("  [OK] QA Adversarial: 0-byte ROM, 12-byte garbage ROM, malformed JSON (asset-map/schema/mod), corrupt save handled gracefully");

  // -------------------------------------------------------------------------
  // 2. Cross-ROM State Isolation (Clear ROM + ROM A -> Unrecognized ROM B full reset)
  // -------------------------------------------------------------------------
  // Populate state for ROM A across Assets, Tables, and Audio
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="scan-assets-btn"]').click();
  assert.ok((await page.locator("#asset-table-body tr[data-asset-id]").count()) >= 1);

  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-btn"]').click();
  assert.ok((await page.locator("#tables-list-body .table-export-btn").count()) >= 1);

  await page.locator('[data-testid="tab-audio"]').click();
  assert.equal((await page.locator('[data-testid="audio-track-count"]').textContent()).trim(), "2 tracks");

  // Click Clear ROM -> full UI reset
  await page.locator('[data-testid="clear-rom-btn"]').click();
  assert.equal((await page.locator('[data-testid="status-rom"]').textContent()).trim(), "ROM: none");
  assert.equal((await page.locator('[data-testid="audio-track-count"]').textContent()).trim(), "0 tracks");
  await page.locator('[data-testid="tab-inspector"]').click();
  await page.locator("#inspector-empty").waitFor({ state: "visible" });
  await page.locator('[data-testid="tab-assets"]').click();
  assert.equal(await page.locator("#asset-table-body tr[data-asset-id]").count(), 0);
  await page.locator('[data-testid="tab-tables"]').click();
  assert.equal(await page.locator("#tables-list-body .table-export-btn").count(), 0);

  // Load ROM A again, populate Assets/Tables/Audio, then switch directly to unrecognized ROM B (no M4A)
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romAPath);
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="scan-assets-btn"]').click();
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-btn"]').click();
  await page.locator('[data-testid="tab-audio"]').click();
  assert.equal((await page.locator('[data-testid="audio-track-count"]').textContent()).trim(), "2 tracks");

  const romBBytes = buildSyntheticGbaRom({ title: "UNRECOGNIZED", gameCode: "ZZZZ", includeAudio: false });
  const romBPath = path.join(tmpDir, "rom_b_unrecognized.gba");
  fs.writeFileSync(romBPath, romBBytes);
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romBPath);
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="status-rom"]');
    return el && el.textContent && el.textContent.includes("[ZZZZ]");
  });

  await page.locator('[data-testid="tab-inspector"]').click();
  assert.equal((await page.locator('[data-testid="rom-title"]').textContent()).trim(), "UNRECOGNIZED");
  assert.equal((await page.locator('[data-testid="rom-game-code"]').textContent()).trim(), "ZZZZ");
  // Old ROM A assets, tables, and audio tracks must be completely cleared
  await page.locator('[data-testid="tab-assets"]').click();
  assert.equal(await page.locator("#asset-table-body tr[data-asset-id]").count(), 0);
  await page.locator('[data-testid="tab-tables"]').click();
  assert.equal(await page.locator("#tables-list-body .table-export-btn").count(), 0);
  await page.locator('[data-testid="tab-audio"]').click();
  assert.equal((await page.locator('[data-testid="audio-track-count"]').textContent()).trim(), "0 tracks");
  console.log("  [OK] QA Adversarial: Cross-ROM state isolation (Clear ROM + ROM A -> ROM B full reset)");

  // -------------------------------------------------------------------------
  // 3. Rapid 6-Tab Cycling Stress Test (<50ms intervals)
  // -------------------------------------------------------------------------
  const tabs = ["inspector", "assets", "saves", "tables", "patcher", "audio"];
  for (let round = 0; round < 3; round++) {
    for (const t of tabs) {
      await page.locator(`[data-testid="tab-${t}"]`).click();
      await page.waitForTimeout(20); // <50ms rapid cycling
    }
  }
  await page.locator("#panel-audio.active").waitFor({ state: "visible" });
  console.log("  [OK] QA Adversarial: Rapid 6-tab cycling stress test (18 clicks @ 20ms)");

  // -------------------------------------------------------------------------
  // 4. Mobile 390x844 Viewport Overflow Audit (scrollWidth <= innerWidth on all 6 tabs)
  // -------------------------------------------------------------------------
  // Load rich state (ROM A + assets + valid save + tables) so mobile audit exercises populated UI
  await page.locator('[data-testid="rom-file-input"]').setInputFiles(romAPath);
  await page.locator('[data-testid="tab-assets"]').click();
  await page.locator('[data-testid="scan-assets-btn"]').click();
  await page.locator('[data-testid="tab-saves"]').click();
  await page.locator('[data-testid="save-search-input"]').fill("A6RE");
  await page.locator('[data-testid="save-def-select"]').selectOption("A6RE");
  const validSavPath = path.join(tmpDir, "mobile_a6re.sav");
  fs.writeFileSync(validSavPath, buildSyntheticA6reSave());
  await page.locator('[data-testid="sav-file-input"]').setInputFiles(validSavPath);
  await page.locator('[data-testid="tab-tables"]').click();
  await page.locator('[data-testid="table-scan-btn"]').click();

  await page.setViewportSize({ width: 390, height: 844 });
  for (const t of tabs) {
    await page.locator(`[data-testid="tab-${t}"]`).click();
    const metrics = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }));
    assert.ok(
      metrics.scrollWidth <= metrics.innerWidth,
      `Mobile 390x844 horizontal overflow on tab "${t}": scrollWidth=${metrics.scrollWidth} > innerWidth=${metrics.innerWidth}`,
    );
  }
  console.log("  [OK] QA Adversarial: Mobile 390x844 viewport overflow audit passed across all 6 tabs (scrollWidth <= innerWidth)");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing ${DIST_DIR}/index.html — run npm run build first`);
  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-qa-"));
  const browser = await launchBrowser();
  try {
    const { context, page, assertZeroErrors } = await createMonitoredPage(browser, baseUrl);
    await runQaAdversarialPersonaSuite(page, tmpDir);
    assertZeroErrors("persona-qa-adversarial");
    await context.close();
    console.log("PASS [persona-qa-adversarial]: 0 console errors, 0 page errors, 0 failed HTTP requests, 0 external requests");
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}
