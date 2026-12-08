import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  DIST_DIR,
  buildSyntheticA6reSave,
  createMonitoredPage,
  launchBrowser,
  readDownloadBytes,
  startStaticServer,
} from "./helpers.mjs";

export async function runSaveEditorPersonaSuite(page, tmpDir) {
  await page.locator('[data-testid="tab-saves"]').click();

  // Select A6RE (has hex bytes fields, CopyGroup mirrors, sum32_le_words checksums, and 0..=17 range constraints)
  await page.locator('[data-testid="save-search-input"]').fill("A6RE");
  await page.locator('[data-testid="save-def-select"]').selectOption("A6RE");

  const validSav = buildSyntheticA6reSave();
  const validSavPath = path.join(tmpDir, "a6re_valid.sav");
  fs.writeFileSync(validSavPath, validSav);

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(validSavPath);
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");

  // Verify hex bytes field renders as clean hex and 0 fields render as NaN
  const saveTagVal = (await page.locator('[data-testid="save-field-save_tag"]').inputValue()).trim();
  assert.equal(saveTagVal.toUpperCase(), "0A0A0A0A0A0A0A5F", `Unexpected save_tag hex value: ${saveTagVal}`);
  const nanFields = await page.evaluate(() => {
    const inputs = Array.from(document.querySelectorAll("#save-fields-body input.save-field-input"));
    return inputs.filter((el) => el.value === "NaN" || el.value.includes("NaN")).map((el) => el.dataset.fieldName);
  });
  assert.deepEqual(nanFields, [], `Found NaN in save fields: ${nanFields.join(", ")}`);
  console.log("  [OK] Save Persona: A6RE decode + hex bytes field + 0 NaN");

  // -------------------------------------------------------------------------
  // Blank 0x00 and Blank 0xFF Save Anti-Fabrication Refusal (role="alert")
  // -------------------------------------------------------------------------
  const blank00Path = path.join(tmpDir, "blank_00.sav");
  const blankFFPath = path.join(tmpDir, "blank_ff.sav");
  fs.writeFileSync(blank00Path, new Uint8Array(32768).fill(0x00));
  fs.writeFileSync(blankFFPath, new Uint8Array(32768).fill(0xff));

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(blank00Path);
  const alert00 = page.locator('#save-notice [role="alert"]');
  await alert00.waitFor({ state: "visible" });
  assert.match((await alert00.textContent()) || "", /blank/i, "Blank 0x00 refusal should mention blank save");
  // Existing valid save buffer must remain intact
  assert.equal((await page.locator('[data-testid="save-field-save_tag"]').inputValue()).toUpperCase(), "0A0A0A0A0A0A0A5F");
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(blankFFPath);
  const alertFF = page.locator('#save-notice [role="alert"]');
  await alertFF.waitFor({ state: "visible" });
  assert.match((await alertFF.textContent()) || "", /blank/i, "Blank 0xFF refusal should mention blank save");
  assert.equal((await page.locator('[data-testid="save-field-save_tag"]').inputValue()).toUpperCase(), "0A0A0A0A0A0A0A5F");
  console.log("  [OK] Save Persona: Blank 0x00 & 0xFF anti-fabrication refusal (role='alert', buffer preserved)");

  // -------------------------------------------------------------------------
  // Non-Destructive Out-of-Range & Invalid-Hex Edit Refusal (role="alert")
  // -------------------------------------------------------------------------
  let unexpectedDownload = false;
  const dlListener = () => {
    unexpectedDownload = true;
  };
  page.on("download", dlListener);

  // Out-of-range edit on progress_flag_a (constraint 0..=17)
  await page.locator('[data-testid="save-field-progress_flag_a"]').fill("999");
  await page.locator('[data-testid="save-apply-btn"]').click();
  const rangeAlert = page.locator('#save-notice [role="alert"]');
  await rangeAlert.waitFor({ state: "visible" });
  assert.match((await rangeAlert.textContent()) || "", /exceeds maximum|maximum 17|out of range|failed/i);
  assert.equal(unexpectedDownload, false, "Out-of-range edit must NOT trigger a download");

  // Restore progress_flag_a and attempt invalid hex on bytes field save_tag
  await page.locator('[data-testid="save-field-progress_flag_a"]').fill("5");
  await page.locator('[data-testid="save-field-save_tag"]').fill("ZZZZ");
  await page.locator('[data-testid="save-apply-btn"]').click();
  const hexAlert = page.locator('#save-notice [role="alert"]');
  await hexAlert.waitFor({ state: "visible" });
  assert.match((await hexAlert.textContent()) || "", /invalid hex/i);
  assert.equal(unexpectedDownload, false, "Invalid hex edit must NOT trigger a download");
  page.off("download", dlListener);

  // Confirm original in-memory buffer is untouched by running Fix Checksums (re-inspects buffer)
  await page.locator('[data-testid="save-fix-checksums-btn"]').click();
  assert.equal((await page.locator('[data-testid="save-field-progress_flag_a"]').inputValue()).trim(), "5");
  assert.equal((await page.locator('[data-testid="save-field-save_tag"]').inputValue()).toUpperCase(), "0A0A0A0A0A0A0A5F");
  console.log("  [OK] Save Persona: Out-of-range & invalid-hex refusal (role='alert', original buffer untouched)");

  // -------------------------------------------------------------------------
  // CopyGroup Mirror Sync (edit slot 0 -> slot 1 auto-mirrored + checksums signed)
  // -------------------------------------------------------------------------
  await page.locator('[data-testid="save-field-progress_flag_a"]').fill("12");
  await page.locator('[data-testid="save-field-save_tag"]').fill("0B0B0B0B0B0B0B5F");
  const [mirroredDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-apply-btn"]').click(),
  ]);
  const mirroredBytes = await readDownloadBytes(mirroredDl);
  assert.equal(mirroredBytes.length, 32768);
  assert.equal(mirroredBytes[249], 12, "Slot 0 progress_flag_a should be 12");
  assert.equal(mirroredBytes[2861], 12, "CopyGroup mirror slot 1 progress_flag_a_slot1 must sync to 12");
  assert.equal(mirroredBytes[0], 0x0b, "Slot 0 save_tag[0] should be 0x0B");
  assert.equal(mirroredBytes[2612], 0x0b, "CopyGroup mirror slot 1 save_tag_slot1[0] must sync to 0x0B");
  assert.equal((await page.locator('[data-testid="save-field-progress_flag_a_slot1"]').inputValue()).trim(), "12");
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");
  console.log("  [OK] Save Persona: CopyGroup mirror sync (slot 0 -> slot 1 + checksums VALID)");

  // -------------------------------------------------------------------------
  // 1-Bit Flip -> INVALID -> Fix Checksums -> VALID
  // -------------------------------------------------------------------------
  const flipped = new Uint8Array(mirroredBytes);
  flipped[0x20] ^= 0x01; // 1-bit flip inside slot 0 checksummed range (0..2608)
  const flippedPath = path.join(tmpDir, "a6re_flipped.sav");
  fs.writeFileSync(flippedPath, flipped);

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(flippedPath);
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="status-sav"]');
    return el && el.textContent && el.textContent.includes("a6re_flipped.sav");
  });
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "INVALID");
  await page.locator('[data-testid="save-fix-checksums-btn"]').click();
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");
  console.log("  [OK] Save Persona: 1-bit flip -> INVALID -> Fix Checksums -> VALID");

  // -------------------------------------------------------------------------
  // Download -> Clear Save -> Re-Upload Round-Trip
  // -------------------------------------------------------------------------
  const [rtDl] = await Promise.all([
    page.waitForEvent("download"),
    page.locator('[data-testid="save-apply-btn"]').click(),
  ]);
  const rtBytes = await readDownloadBytes(rtDl);
  const rtPath = path.join(tmpDir, "a6re_roundtrip.sav");
  fs.writeFileSync(rtPath, rtBytes);

  await page.locator('[data-testid="save-clear-btn"]').click();
  assert.equal((await page.locator('[data-testid="status-sav"]').textContent()).trim(), "SAV: none");
  assert.equal(await page.locator("#save-fields-body input.save-field-input").count(), 0);

  await page.locator('[data-testid="sav-file-input"]').setInputFiles(rtPath);
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="status-sav"]');
    return el && el.textContent && el.textContent.includes("a6re_roundtrip.sav");
  });
  assert.equal((await page.locator('[data-testid="save-valid-badge"]').textContent()).trim(), "VALID");
  assert.equal((await page.locator('[data-testid="save-field-progress_flag_a"]').inputValue()).trim(), "12");
  assert.equal((await page.locator('[data-testid="save-field-progress_flag_a_slot1"]').inputValue()).trim(), "12");
  console.log("  [OK] Save Persona: Download -> Clear -> Re-upload round-trip verified");
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  assert.ok(fs.existsSync(path.join(DIST_DIR, "index.html")), `Missing ${DIST_DIR}/index.html — run npm run build first`);
  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-save-"));
  const browser = await launchBrowser();
  try {
    const { context, page, assertZeroErrors } = await createMonitoredPage(browser, baseUrl);
    await runSaveEditorPersonaSuite(page, tmpDir);
    assertZeroErrors("persona-save-editor");
    await context.close();
    console.log("PASS [persona-save-editor]: 0 console errors, 0 page errors, 0 failed HTTP requests, 0 external requests");
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}
