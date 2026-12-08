import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  DIST_DIR,
  createMonitoredPage,
  launchBrowser,
  startStaticServer,
} from "./helpers.mjs";
import { runWorkbenchSuite, runRetailSuite } from "./workbench.mjs";
import { runSaveEditorPersonaSuite } from "./persona-save-editor.mjs";
import { runModStudioPersonaSuite } from "./persona-mod-studio.mjs";
import { runQaAdversarialPersonaSuite } from "./persona-qa-adversarial.mjs";

async function main() {
  assert.ok(
    fs.existsSync(path.join(DIST_DIR, "index.html")),
    `Missing ${DIST_DIR}/index.html — run "npm --prefix web run build" first`,
  );

  const { server, baseUrl } = await startStaticServer(DIST_DIR);
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "gbakit-e2e-all-"));
  const browser = await launchBrowser();

  const suites = [
    { name: "workbench", fn: (page, dir) => runWorkbenchSuite(page, dir) },
    { name: "persona-save-editor", fn: (page, dir) => runSaveEditorPersonaSuite(page, dir) },
    { name: "persona-mod-studio", fn: (page, dir) => runModStudioPersonaSuite(page, dir) },
    { name: "persona-qa-adversarial", fn: (page, dir) => runQaAdversarialPersonaSuite(page, dir) },
  ];

  if (process.env.GBAKIT_E2E_ROM) {
    suites.push({
      name: "retail-fixture",
      fn: (page) =>
        runRetailSuite(
          page,
          process.env.GBAKIT_E2E_ROM,
          process.env.GBAKIT_E2E_SAV || "",
          process.env.GBAKIT_E2E_SAV_CODE || "",
        ),
    });
  }

  const results = [];
  const tStart = Date.now();

  try {
    for (const suite of suites) {
      const suiteDir = path.join(tmpDir, suite.name);
      fs.mkdirSync(suiteDir, { recursive: true });
      const sStart = Date.now();
      console.log(`\n=== Suite: ${suite.name} ===`);
      const { context, page, assertZeroErrors } = await createMonitoredPage(browser, baseUrl);
      try {
        await suite.fn(page, suiteDir);
        assertZeroErrors(suite.name);
        const ms = Date.now() - sStart;
        results.push({ name: suite.name, status: "PASS", ms });
        console.log(`PASS [${suite.name}] (${ms} ms) — 0 console, 0 page, 0 HTTP, 0 external errors`);
      } finally {
        await context.close();
      }
    }

    const totalMs = Date.now() - tStart;
    console.log(`\n=== ALL ${results.length} E2E SUITES PASSED (${totalMs} ms) ===`);
    for (const r of results) {
      console.log(`  - ${r.name}: ${r.status} (${r.ms} ms)`);
    }
  } finally {
    await browser.close();
    server.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main().catch((err) => {
  console.error("\nE2E SUITE FAILED:", err);
  process.exit(1);
});
