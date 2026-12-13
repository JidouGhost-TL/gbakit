import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
export const WEB_DIR = path.resolve(__dirname, "..");
export const DIST_DIR = path.join(WEB_DIR, "dist");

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

export function findChromiumExecutable() {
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

export function startStaticServer(rootDir = DIST_DIR) {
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

export async function launchBrowser() {
  const executablePath = findChromiumExecutable();
  return chromium.launch({
    headless: true,
    executablePath,
    args: ["--no-sandbox", "--disable-gpu"],
  });
}

/**
 * Create an isolated BrowserContext + Page with strict zero-error telemetry.
 */
export async function createMonitoredPage(browser, baseUrl, viewport = { width: 1280, height: 800 }) {
  const consoleErrors = [];
  const pageErrors = [];
  const failedRequests = [];
  const externalRequests = [];

  const context = await browser.newContext({ acceptDownloads: true, viewport });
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
  await waitForWasmReady(page);

  const assertZeroErrors = (suiteName) => {
    assert.deepEqual(consoleErrors, [], `[${suiteName}] Console errors: ${consoleErrors.join(" | ")}`);
    assert.deepEqual(pageErrors, [], `[${suiteName}] Page errors: ${pageErrors.join(" | ")}`);
    assert.deepEqual(failedRequests, [], `[${suiteName}] Failed HTTP requests: ${failedRequests.join(" | ")}`);
    assert.deepEqual(
      externalRequests,
      [],
      `[${suiteName}] External CDN/network requests forbidden: ${externalRequests.join(" | ")}`,
    );
  };

  return { context, page, assertZeroErrors };
}

export async function waitForWasmReady(page) {
  await page.waitForFunction(() => {
    const el = document.querySelector('[data-testid="status-version"]');
    return el && el.textContent && el.textContent.startsWith("gbakit v");
  });
}

export async function readDownloadBytes(download) {
  const tmpPath = await download.path();
  assert.ok(tmpPath, "download path should exist");
  return new Uint8Array(fs.readFileSync(tmpPath));
}

/**
 * Encode raw bytes as a valid GBA BIOS LZ77 (0x10) stream.
 */
export function encodeBiosLz77(raw) {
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
 * Sentinel ranges written into every synthetic GBA ROM so IPS/BPS patch tests
 * can assert that untouched regions are 100% byte-conserved.
 */
export const SENTINEL_RANGES = [
  { offset: 0x000180, length: 32, fill: 0x5a },
  { offset: 0x006000, length: 64, fill: 0xa5 },
  { offset: 0x00f000, length: 64, fill: 0x3c },
];

export function assertSentinelsUntouched(romBytes, label = "ROM") {
  for (const s of SENTINEL_RANGES) {
    for (let i = 0; i < s.length; i++) {
      assert.equal(
        romBytes[s.offset + i],
        s.fill,
        `${label} sentinel corrupted at 0x${(s.offset + i).toString(16)} (expected 0x${s.fill.toString(16)}, got 0x${romBytes[s.offset + i].toString(16)})`,
      );
    }
  }
}

/**
 * Purely synthetic 1 MiB GBA ROM fixture with ZERO copyrighted bytes:
 * - Valid GBA header (default title="GBAKIT E2E", game_code="BTEE", valid complement checksum)
 * - Embedded SRAM_V113 SDK tag
 * - Sentinel ranges at 0x180, 0x6000, 0xF000
 * - 16-entry Wait State 0 pointer table at 0x2000
 * - 64-row x 16-byte structured record table at 0x3000
 * - BIOS LZ77-compressed 4bpp tile sheet (32 tiles = 1024 B) at 0x4000
 * - BIOS LZ77-compressed 256-color BGR555 palette (512 B) at 0x4800
 * - Raw 4bpp tileset (4 tiles = 128 B) at 0x7000
 * - Raw 2x2 GBA screenblock tilemap (8 B) at 0x7200
 * - Raw 3x6-byte gba.data.schema record table (18 B, unclaimed padding 0xAA/0xBB/0xCC) at 0x7400
 * - Optional synthetic M4A song table (2 songs) + DirectSound WaveData at 0x9000..0x9600
 */
export function buildSyntheticGbaRom(opts = {}) {
  const {
    title = "GBAKIT E2E  ",
    gameCode = "BTEE",
    includeAudio = true,
    size = 0x100000,
  } = opts;

  const rom = new Uint8Array(size);
  rom.fill(0xff);

  // Entry branch opcode
  rom[0] = 0x2e;
  rom[1] = 0x00;
  rom[2] = 0x00;
  rom[3] = 0xea;

  // Header metadata
  const paddedTitle = title.padEnd(12, " ").slice(0, 12);
  for (let i = 0; i < 12; i++) rom[0xa0 + i] = paddedTitle.charCodeAt(i);
  const paddedCode = gameCode.padEnd(4, "X").slice(0, 4);
  for (let i = 0; i < 4; i++) rom[0xac + i] = paddedCode.charCodeAt(i);
  rom[0xb0] = "0".charCodeAt(0);
  rom[0xb1] = "1".charCodeAt(0);
  rom[0xb2] = 0x96;
  rom[0xb3] = 0x00;
  rom[0xb4] = 0x00;
  for (let i = 0xb5; i <= 0xbb; i++) rom[i] = 0x00;
  rom[0xbc] = 0x00;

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

  // Sentinel ranges
  for (const s of SENTINEL_RANGES) {
    rom.fill(s.fill, s.offset, s.offset + s.length);
  }

  const dv = new DataView(rom.buffer);

  // 16-entry Wait State 0 pointer table at 0x2000
  for (let i = 0; i < 16; i++) {
    dv.setUint32(0x2000 + i * 4, 0x08008000 + i * 0x40, true);
  }

  // 64-row x 16-byte structured record table at 0x3000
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

  // 32 synthetic 4bpp tiles (1024 B) compressed with BIOS LZ77 at 0x4000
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
  dv.setUint32(0x200, 0x08004000, true);

  // 256-color (16 sub-palettes = 512 B) BGR555 palette compressed with BIOS LZ77 at 0x4800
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

  // Raw 4-tile 4bpp tileset (128 B) at 0x7000
  for (let t = 0; t < 4; t++) {
    const color = t + 1;
    const packed = (color << 4) | color;
    rom.fill(packed, 0x7000 + t * 32, 0x7000 + (t + 1) * 32);
  }
  // Raw 2x2 GBA screenblock tilemap (8 B) at 0x7200 referencing tiles 0..3 with flip/bank bits
  dv.setUint16(0x7200, 0x0000, true);
  dv.setUint16(0x7202, 0x0401, true); // tile 1 + H-flip
  dv.setUint16(0x7204, 0x0802, true); // tile 2 + V-flip
  dv.setUint16(0x7206, 0x1003, true); // tile 3 + pal bank 1

  // Raw 3x6-byte gba.data.schema record table at 0x7400 (with unclaimed padding 0xAA, 0xBB, 0xCC)
  rom.set(
    [
      1, 0xaa, 10, 0, 100, 0,
      2, 0xbb, 25, 0, 250, 0,
      3, 0xcc, 40, 0, 244, 1,
    ],
    0x7400,
  );

  // Synthetic M4A Sound Engine at 0x9000..0x9600
  if (includeAudio) {
    // DirectSound WaveData at 0x9100
    rom.set(
      [
        0x00, 0x00, // type 0
        0x00, 0x40, // looped
        0x00, 0x40, 0x00, 0x00, // freq
        0x00, 0x00, 0x00, 0x00, // loop_start
        0x20, 0x00, 0x00, 0x00, // size 32
      ],
      0x9100,
    );
    for (let b = 0; b < 32; b++) {
      rom[0x9110 + b] = b < 16 ? 64 : 192; // +64 / -64 signed i8
    }

    // Voicegroup at 0x9200 pointing to 0x08009100
    rom[0x9200] = 0x00; // DirectSound
    rom[0x9201] = 60;
    dv.setUint32(0x9204, 0x08009100, true);
    rom.set([255, 0, 255, 0], 0x9208);

    // 2 M4A songs in song table at 0x9500
    for (let s = 0; s < 2; s++) {
      const trOff = 0x9400 + s * 32;
      const trPtr = 0x08009400 + s * 32;
      // Tempo 120 (0xBB 60), NoteOn key 60 vel 100 dur 24 (0xE7 60 100), Fine (0xB1)
      rom.set([0xbb, 60, 0xe7, 60, 100, 0xb1], trOff);

      const hdrOff = 0x9300 + s * 16;
      const hdrPtr = 0x08009300 + s * 16;
      rom.set([1, 0, 10, 0], hdrOff); // 1 track
      dv.setUint32(hdrOff + 4, 0x08009200, true); // voicegroup ptr
      dv.setUint32(hdrOff + 8, trPtr, true); // track 0 ptr

      const entryOff = 0x9500 + s * 8;
      dv.setUint32(entryOff, hdrPtr, true);
      dv.setUint16(entryOff + 4, s, true);
      dv.setUint16(entryOff + 6, s, true);
    }

    // Thumb m4aSongNumStart signature at 0x9000 with literal pool at 0x9028
    rom.set(
      [
        0x00, 0x04, // LSL r0, r0, #16
        0x07, 0x4a, // LDR r2, [pc, #28]
        0x08, 0x49, // LDR r1, [pc, #32]
        0x40, 0x0b, // LSR r0, r0, #13
        0x40, 0x18, // ADD r0, r0, r1
        0x83, 0x88, // LDRH r3, [r0, #4]
      ],
      0x9000,
    );
    dv.setUint32(0x9028, 0x08009500, true);
  }

  // Workbench v2 Wave-8/9 synthetic fixtures at 0xA000..0xC200
  // 1. audio.mobius-sfx-pcm at 0xA000 (12B header + 256 signed PCM samples @ 11025 Hz)
  dv.setUint32(0xa000, 12, true);
  dv.setUint32(0xa004, 256, true);
  dv.setUint32(0xa008, 11025, true);
  for (let i = 0; i < 256; i++) {
    rom[0xa00c + i] = Math.round(Math.sin(i * 0.25) * 100) & 0xff;
  }

  // 2. studio.brownie-offset-bank at 0xA400 (4 slots, 3 non-empty, total 96 B)
  dv.setUint32(0xa400, 4, true);
  dv.setUint32(0xa404, 24, true);
  dv.setUint32(0xa408, 0, true); // empty slot
  dv.setUint32(0xa40c, 56, true);
  dv.setUint32(0xa410, 72, true);
  dv.setUint32(0xa414, 96, true); // sentinel end_offset
  rom.fill(0x42, 0xa418, 0xa460);

  // 3. rom.pointer-table at 0xA600 (4 valid ROM pointers = 16 B)
  for (let i = 0; i < 4; i++) {
    dv.setUint32(0xa600 + i * 4, 0x0800a400 + i * 16, true);
  }

  // 4. text.ascii-table at 0xA800 (52 B)
  const asciiPool = Buffer.from("START GAME\0CONTINUE\0OPTIONS MENU\0SOUND TEST\0CREDITS\0", "ascii");
  rom.set(asciiPool, 0xa800);

  // 5. text.sjis-table at 0xAA00 (23 B: テスト, ゲーム, スタート)
  rom.set(
    [
      0x83, 0x65, 0x83, 0x58, 0x83, 0x67, 0x00,
      0x83, 0x51, 0x81, 0x5b, 0x83, 0x80, 0x00,
      0x83, 0x58, 0x83, 0x5e, 0x81, 0x5b, 0x83, 0x67, 0x00,
    ],
    0xaa00,
  );

  // 6. studio.mobius-lz-tileset at 0xB000 (512B RGB555 palette + 64 tiles)
  for (let c = 0; c < 256; c++) {
    const bgr555 = (c & 0x1f) | (((c >> 3) & 0x1f) << 5);
    dv.setUint16(0xb000 + c * 2, bgr555, true);
  }
  const numTiles = 65; // tile 0 implicit + 64 tiles
  const tblOff = 0xb200;
  dv.setUint16(tblOff, numTiles, true);
  rom[tblOff + 2] = 0x00;
  const tblBytes = numTiles * 3;
  let poolPos = 0;
  for (let t = 1; t < numTiles; t++) {
    const rel = tblBytes + poolPos;
    let entry;
    if (t % 4 === 0) {
      entry = rel | 0x800000;
      rom.fill(t & 0xff, tblOff + rel, tblOff + rel + 64);
      poolPos += 64;
    } else {
      entry = rel;
      rom.set([0x00, t & 0xff, 0xff, 0xfc], tblOff + rel);
      poolPos += 4;
    }
    const eoff = tblOff + t * 3;
    rom[eoff] = entry & 0xff;
    rom[eoff + 1] = (entry >> 8) & 0xff;
    rom[eoff + 2] = (entry >> 16) & 0xff;
  }

  // -------------------------------------------------------------------------
  // Wave-10/11 synthetic fixtures (0xD000..0xDD00)
  // -------------------------------------------------------------------------
  // 7. studio.halfbrick-hbpak at 0xD000 (unhashed 0x80 stride, 2 named files)
  {
    const hbOff = 0xd000;
    const dirOff = 0x80;
    const stride = 0x80;
    const f0Name = "actors\\hero.set";
    const f1Name = "levels\\stage1.map";
    const f0Data = Buffer.from("HERO_DATA_1234", "ascii"); // 14 B
    const f1Data = Buffer.from("STAGE1_MAP_5678", "ascii"); // 15 B
    const dirEnd = dirOff + 2 * stride; // 0x180
    const arcSize = dirEnd + f0Data.length + f1Data.length; // 0x19D
    rom.fill(0, hbOff, hbOff + arcSize);
    rom.set(Buffer.from("HBPakFileV10\r\n\x1a\n", "binary"), hbOff);
    dv.setUint32(hbOff + 0x10, arcSize, true);
    dv.setUint16(hbOff + 0x14, dirOff, true);
    dv.setUint16(hbOff + 0x16, 2, true);
    rom.set(Buffer.from("c:\\build\\e2e.pak", "ascii"), hbOff + 0x18);
    // Entry 0
    const e0 = hbOff + dirOff;
    rom.set(Buffer.from(f0Name, "ascii"), e0);
    dv.setUint32(e0 + 0x78, f0Data.length, true);
    dv.setUint32(e0 + 0x7c, dirEnd, true);
    // Entry 1
    const e1 = hbOff + dirOff + stride;
    rom.set(Buffer.from(f1Name, "ascii"), e1);
    dv.setUint32(e1 + 0x78, f1Data.length, true);
    dv.setUint32(e1 + 0x7c, dirEnd + f0Data.length, true);
    // Payloads
    rom.set(f0Data, hbOff + dirEnd);
    rom.set(f1Data, hbOff + dirEnd + f0Data.length);
  }

  // 8. studio.torus-dpak at 0xD400 (2 sections: MUSC + typed 0x42, total 84 B)
  {
    const dOff = 0xd400;
    const s0Rel = 16 + 2 * 16; // 48
    const s0Pay = Buffer.from("MUSC\x01\x00\x00\x00\x10\x00\x00\x00\xaa\xbb\xcc\xdd", "binary"); // 16 B
    const s1Rel = s0Rel + s0Pay.length; // 64
    const s1Pay = Buffer.from("TEST_SECTION_DATA_01", "ascii"); // 20 B
    rom.set(Buffer.from("DPAK", "ascii"), dOff);
    dv.setUint16(dOff + 4, 2, true);
    rom.set(Buffer.from("Torus\0", "binary"), dOff + 6);
    dv.setUint32(dOff + 12, 0, true);
    // Entry 0
    dv.setUint32(dOff + 16, 1, true);
    dv.setUint32(dOff + 20, s0Rel, true);
    dv.setUint32(dOff + 24, s0Pay.length, true);
    dv.setUint32(dOff + 28, 0, true);
    // Entry 1
    dv.setUint32(dOff + 32, 0x42, true);
    dv.setUint32(dOff + 36, s1Rel, true);
    dv.setUint32(dOff + 40, s1Pay.length, true);
    dv.setUint32(dOff + 44, 0, true);
    rom.set(s0Pay, dOff + s0Rel);
    rom.set(s1Pay, dOff + s1Rel);
  }

  // 9. gfx.jpeg-jfif (Digital Eclipse 0xFF1A SOS variant, 24x16px, 62 B) at 0xD800
  {
    const jOff = 0xd800;
    const jpg = Uint8Array.from([
      0xff, 0xd8, // SOI
      0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, // APP0 JFIF
      0xff, 0xdb, 0x00, 0x04, 0x00, 0x10, // DQT
      0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x10, 0x00, 0x18, 0x01, 0x01, 0x11, 0x00, // SOF0 24x16
      0xff, 0xc4, 0x00, 0x04, 0x00, 0x00, // DHT
      0xff, 0x1a, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00, // DE 0xFF1A SOS
      0x12, 0x34, 0xff, 0x00, 0x56, 0xff, 0xd9, // scan + EOI
    ]);
    rom.set(jpg, jOff);
  }

  // 10. audio.fullfat-sample-bank at 0xDC00 (2 samples: OKI ADPCM XOR 0xEC 32B + S8 PCM 24B = 88 B)
  {
    const ffOff = 0xdc00;
    // Sample 0: codec=0 (OKI ADPCM XOR 0xEC), size=32, loop=0, reserved=0
    dv.setUint32(ffOff + 0, 0, true);
    dv.setUint32(ffOff + 4, 32, true);
    dv.setUint32(ffOff + 8, 0, true);
    dv.setUint32(ffOff + 12, 0, true);
    for (let i = 0; i < 32; i++) {
      rom[ffOff + 16 + i] = ((0x37 + i * 7) & 0xff) ^ 0xec;
    }
    // Sample 1: codec=1 (S8 PCM), size=24, loop=4, reserved=0
    const s1Off = ffOff + 48;
    dv.setUint32(s1Off + 0, 1, true);
    dv.setUint32(s1Off + 4, 24, true);
    dv.setUint32(s1Off + 8, 4, true);
    dv.setUint32(s1Off + 12, 0, true);
    for (let i = 0; i < 24; i++) {
      rom[s1Off + 16 + i] = (i * 4) & 0xff;
    }
  }

  return rom;
}

/**
 * Curated clean-room `formatkit.asset-map.v1` JSON referencing the synthetic ROM's
 * raw tileset (0x7000), screenblock tilemap (0x7200), LZ77 palette (0x4800), and
 * `gba.data.schema` record table (0x7400).
 */
export function buildCuratedAssetMapDoc() {
  return {
    schema: "formatkit.asset-map.v1",
    schema_version: 1,
    kit: "gbakit",
    media: {
      kind: "gba-rom",
      fingerprint: { game_code: "BTEE" },
      total_bytes: 0x100000,
    },
    entries: [
      {
        id: "pal_lz_4800",
        offset: 0x4800,
        size: 520,
        status: "mapped",
        format_id: "compress.bios-lz77",
        mapping: {
          kind: "compressed",
          inner_format: "gfx.gba-palette",
        },
      },
      {
        id: "tiles_lz_4000",
        offset: 0x4000,
        size: 1088,
        status: "mapped",
        format_id: "compress.bios-lz77",
        mapping: {
          kind: "compressed",
          params: { inner_format: "gfx.gba-tiles-4bpp", bpp: 4 },
          relations: { palette: "pal_lz_4800" },
        },
      },
      {
        id: "tiles_raw_7000",
        offset: 0x7000,
        size: 128,
        status: "mapped",
        format_id: "gfx.gba-tiles-4bpp",
        mapping: {
          kind: "raw-image",
          params: { bpp: 4, width: 2 },
          relations: { palette: "pal_lz_4800" },
        },
      },
      {
        id: "tilemap_7200",
        offset: 0x7200,
        size: 8,
        status: "mapped",
        format_id: "gfx.gba-tilemap",
        mapping: {
          kind: "companion",
          inner_format: "gfx.gba-tilemap",
          relations: { palette: "pal_lz_4800" },
        },
      },
      {
        id: "schema_items_7400",
        offset: 0x7400,
        size: 18,
        status: "mapped",
        format_id: "gba.data.schema",
        mapping: {
          kind: "opaque",
          opaque_class: "table",
          inner_format: "gba.data.schema",
          params: {
            schema: {
              schema_version: "formatkit.schema/1",
              id: "gba.e2e.items",
              endian: "little",
              coverage: "sparse",
              body: {
                kind: "record_table",
                stride: 6,
                count: { kind: "fixed", count: 3 },
                fields: [
                  { name: "id", offset: 0, field_type: { kind: "u8" }, bounds: { min: 1, max: 100 } },
                  { name: "atk", offset: 2, field_type: { kind: "u16" }, bounds: { min: 0, max: 999 } },
                  { name: "cost", offset: 4, field_type: { kind: "u16" } },
                ],
              },
            },
          },
        },
      },
    ],
  };
}

/**
 * Curated Workbench v2 Asset Map JSON covering Wave-8/9 Audio Preview,
 * Studio Archive Explorer, Pointer Table, ASCII & Shift-JIS Text Tables,
 * Mobius LZ Tileset visual preview, plus corrupt/empty adversarial edge cases.
 */
export function buildWorkbenchV2AssetMapDoc() {
  const mobiusTsLen = (0x200 + 65 * 3 + 16 * 64 + 48 * 4 + 3) & ~3;
  return {
    schema: "formatkit.asset-map.v1",
    schema_version: 1,
    kit: "gbakit",
    media: {
      kind: "gba-rom",
      fingerprint: { game_code: "BTEE" },
      total_bytes: 0x100000,
    },
    entries: [
      {
        id: "mobius_sfx_a000",
        offset: 0xa000,
        size: 268,
        status: "identified",
        format_id: "audio.mobius-sfx-pcm",
        mapping: { kind: "raw-audio" },
      },
      {
        id: "corrupt_audio_empty",
        offset: 0xc000,
        size: 0,
        status: "identified",
        format_id: "audio.gax-fx-sample",
        mapping: { kind: "raw-audio" },
      },
      {
        id: "brownie_bank_a400",
        offset: 0xa400,
        size: 96,
        status: "identified",
        format_id: "studio.brownie-offset-bank",
      },
      {
        id: "corrupt_brownie_c010",
        offset: 0xc010,
        size: 16,
        status: "identified",
        format_id: "studio.brownie-offset-bank",
      },
      {
        id: "ptr_table_a600",
        offset: 0xa600,
        size: 16,
        status: "identified",
        format_id: "rom.pointer-table",
      },
      {
        id: "text_ascii_a800",
        offset: 0xa800,
        size: 52,
        status: "identified",
        format_id: "text.ascii-table",
      },
      {
        id: "text_sjis_aa00",
        offset: 0xaa00,
        size: 23,
        status: "identified",
        format_id: "text.sjis-table",
      },
      {
        id: "mobius_tileset_b000",
        offset: 0xb000,
        size: mobiusTsLen,
        status: "identified",
        format_id: "studio.mobius-lz-tileset",
      },
      {
        id: "hbpak_d000",
        offset: 0xd000,
        size: 0x19d,
        status: "identified",
        format_id: "studio.halfbrick-hbpak",
      },
      {
        id: "torus_dpak_d400",
        offset: 0xd400,
        size: 84,
        status: "identified",
        format_id: "studio.torus-dpak",
      },
      {
        id: "jpeg_jfif_d800",
        offset: 0xd800,
        size: 62,
        status: "identified",
        format_id: "gfx.jpeg-jfif",
      },
      {
        id: "fullfat_bank_dc00",
        offset: 0xdc00,
        size: 88,
        status: "identified",
        format_id: "audio.fullfat-sample-bank",
        mapping: { kind: "raw-audio" },
      },
    ],
  };
}

/**
 * Purely synthetic 32 KiB A6RE save with valid CopyGroup mirrors (`save_tag` bytes +
 * `progress_flag_a` u8 constrained 0..=17) and valid `sum32_le_words` checksums.
 */
export function buildSyntheticA6reSave() {
  const sav = new Uint8Array(32768);
  const dv = new DataView(sav.buffer);

  // Slot 0 (0..2608, checksum at 2608) & Slot 1 (2612..5220, checksum at 5220)
  const tag = [0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x5f];
  sav.set(tag, 0);
  sav.set(tag, 2612);

  // active_record_index = 1
  sav[12] = 1;
  sav[2624] = 1;

  // status_flags = 1 (bit0 initialized)
  sav[26] = 1;
  sav[2638] = 1;

  // progress_flag_a (offset 249 / 2861, range 0..=17) = 5
  sav[249] = 5;
  sav[2861] = 5;

  // Magic signatures from A6RE save definition schema (offsets 2588 & 5200)
  const magic = Buffer.from("TAKARA2002CHORO-Q201", "ascii");
  sav.set(magic, 2588);
  sav.set(magic, 5200);

  const computeSum32Le = (start, end) => {
    let sum = 0;
    for (let off = start; off < end; off += 4) {
      sum = (sum + dv.getUint32(off, true)) >>> 0;
    }
    return sum >>> 0;
  };

  dv.setUint32(2608, computeSum32Le(0, 2608), true);
  dv.setUint32(5220, computeSum32Le(2612, 5220), true);
  return sav;
}

/**
 * Independent Node-side IPS patch applier for verifying generated `.ips` files.
 */
export function applyIpsPatch(origBytes, ipsBytes) {
  assert.ok(ipsBytes.length >= 8, "IPS patch too short");
  assert.equal(Buffer.from(ipsBytes.slice(0, 5)).toString("ascii"), "PATCH", "IPS header must be PATCH");

  let out = new Uint8Array(origBytes);
  let pos = 5;
  while (pos + 3 <= ipsBytes.length) {
    if (ipsBytes[pos] === 0x45 && ipsBytes[pos + 1] === 0x4f && ipsBytes[pos + 2] === 0x46) {
      pos += 3;
      if (pos + 3 === ipsBytes.length) {
        const truncLen = (ipsBytes[pos] << 16) | (ipsBytes[pos + 1] << 8) | ipsBytes[pos + 2];
        out = out.slice(0, truncLen);
      }
      return out;
    }
    const offset = (ipsBytes[pos] << 16) | (ipsBytes[pos + 1] << 8) | ipsBytes[pos + 2];
    pos += 3;
    const size = (ipsBytes[pos] << 8) | ipsBytes[pos + 1];
    pos += 2;
    if (size === 0) {
      const rleLen = (ipsBytes[pos] << 8) | ipsBytes[pos + 1];
      const val = ipsBytes[pos + 2];
      pos += 3;
      if (offset + rleLen > out.length) {
        const grown = new Uint8Array(offset + rleLen);
        grown.set(out);
        out = grown;
      }
      out.fill(val, offset, offset + rleLen);
    } else {
      const payload = ipsBytes.slice(pos, pos + size);
      pos += size;
      if (offset + size > out.length) {
        const grown = new Uint8Array(offset + size);
        grown.set(out);
        out = grown;
      }
      out.set(payload, offset);
    }
  }
  throw new Error("IPS patch missing EOF marker");
}

/**
 * Parse a 16-bit mono RIFF/WAVE PCM buffer and count non-zero samples.
 */
export function parseWavPcm16(wavBytes) {
  assert.ok(wavBytes.length > 44, `WAV too short: ${wavBytes.length} B`);
  assert.equal(Buffer.from(wavBytes.slice(0, 4)).toString("ascii"), "RIFF", "WAV missing RIFF header");
  assert.equal(Buffer.from(wavBytes.slice(8, 12)).toString("ascii"), "WAVE", "WAV missing WAVE header");
  assert.equal(Buffer.from(wavBytes.slice(12, 16)).toString("ascii"), "fmt ", "WAV missing fmt chunk");
  assert.equal(Buffer.from(wavBytes.slice(36, 40)).toString("ascii"), "data", "WAV missing data chunk");
  const dv = new DataView(wavBytes.buffer, wavBytes.byteOffset, wavBytes.byteLength);
  const sampleRate = dv.getUint32(24, true);
  const dataSize = dv.getUint32(40, true);
  const sampleCount = Math.floor(Math.min(dataSize, wavBytes.length - 44) / 2);
  let nonZeroSamples = 0;
  for (let i = 0; i < sampleCount; i++) {
    if (dv.getInt16(44 + i * 2, true) !== 0) {
      nonZeroSamples++;
    }
  }
  return { sampleRate, sampleCount, nonZeroSamples };
}
