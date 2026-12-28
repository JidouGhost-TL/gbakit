#!/usr/bin/env node
/**
 * Zero-dependency automated built-site QA audit for gbakit / gh-pages.
 * Modeled directly on wonderswan-wiki/scripts/audit-site.mjs.
 *
 * Scans every generated HTML file in <targetDir> to catch:
 *   1. Unprefixed root-relative href="/..." or src="/..." missing baseUrl (/gbakit/)
 *   2. Broken internal href targets (both /gbakit/... and relative paths)
 *   3. Broken internal src targets (images, scripts, media, etc.)
 *   4. Accidentally escaped raw HTML tags (&lt;b>, &lt;code>, etc.) in rendered body text
 *   5. Unrendered Markdown links (](...)) or JS leaks ([object Object]) in body text
 *
 * Usage:
 *   node audit-site.mjs [buildDir] [--base /gbakit] [--json]
 *
 * Exits non-zero if any issue is found.
 */
import fs from 'node:fs';
import path from 'node:path';

const argv = process.argv.slice(2);
let buildDirArg = null;
let baseArg = '/gbakit';
let asJson = false;

for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  if (a === '--json') {
    asJson = true;
  } else if (a === '--base' && i + 1 < argv.length) {
    baseArg = argv[++i];
  } else if (!a.startsWith('-') && !buildDirArg) {
    buildDirArg = a;
  }
}

const BUILD_DIR = path.resolve(buildDirArg || path.join(process.cwd(), 'build'));
const BASE = baseArg.replace(/\/+$/, '');

if (!fs.existsSync(BUILD_DIR)) {
  console.error(`[audit-site] build directory not found: ${BUILD_DIR}`);
  process.exit(2);
}

function walkHtml(dir, out = []) {
  for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, ent.name);
    if (ent.isDirectory()) {
      walkHtml(full, out);
    } else if (ent.isFile() && ent.name.endsWith('.html')) {
      out.push(full);
    }
  }
  return out;
}

function fileExists(p) {
  try {
    return fs.existsSync(p) && fs.statSync(p).isFile();
  } catch {
    return false;
  }
}

function resolveCandidate(basePath, sub) {
  if (!sub) return fileExists(path.join(basePath, 'index.html')) ? path.join(basePath, 'index.html') : null;
  const trimmed = sub.replace(/\/+$/, '');
  const candidates = [
    path.join(basePath, sub),
    path.join(basePath, `${trimmed}.html`),
    path.join(basePath, trimmed, 'index.html'),
  ];
  for (const c of candidates) {
    const resolved = path.resolve(c);
    if (!resolved.startsWith(BUILD_DIR)) continue;
    if (fileExists(resolved)) return resolved;
  }
  return null;
}

function resolveLocal(urlStr, fromFile) {
  let clean = urlStr.split('?')[0].split('#')[0];
  if (!clean) return fromFile;
  try {
    clean = decodeURIComponent(clean);
  } catch {
    // keep as-is
  }
  if (clean === BASE || clean === `${BASE}/`) {
    return resolveCandidate(BUILD_DIR, '');
  }
  if (clean.startsWith(`${BASE}/`)) {
    return resolveCandidate(BUILD_DIR, clean.slice(BASE.length + 1));
  }
  if (clean.startsWith('/')) {
    return null;
  }
  // Relative path resolved against current HTML file's directory
  return resolveCandidate(path.dirname(fromFile), clean);
}

const htmlFiles = walkHtml(BUILD_DIR).sort();
const issues = {
  unprefixedHref: [],
  unprefixedSrc: [],
  brokenHref: [],
  brokenSrc: [],
  escapedHtml: [],
  rawMarkdown: [],
  jsLeak: [],
};

const HREF_RE = /<a\b[^>]*\bhref=(["'])([^"']+)\1/gi;
const SRC_RE = /<(?:img|source)\b[^>]*\bsrc=(["'])([^"']+)\1/gi;
const STRIP_NON_TEXT_RE = /<(script|style|noscript|pre|code)\b[^>]*>[\s\S]*?<\/\1>/gi;
const ESCAPED_HTML_RE =
  /&lt;\/?(?:b|i|em|strong|code|br|a|sub|sup|p|td|tr|table|img|div|span)\b[^&]{0,30}&gt;|&lt;\/?(?:b|i|em|strong|br|sub|sup)\s*\/?>/gi;
const RAW_MD_LINK_RE = /\]\((?:https?:\/\/|\/|#)/g;

for (const file of htmlFiles) {
  const rel = path.relative(BUILD_DIR, file);
  if (rel === '404.html') continue;
  const raw = fs.readFileSync(file, 'utf8');

  // Strip <script> and <style> before scanning href/src so JS template literals don't false-positive
  const htmlWithoutScripts = raw.replace(/<(script|style)\b[^>]*>[\s\S]*?<\/\1>/gi, '');

  // 1. Check <a href="..."> or <a href='...'>
  for (const m of htmlWithoutScripts.matchAll(HREF_RE)) {
    const h = m[2].trim();
    if (
      !h ||
      h.startsWith('#') ||
      h.startsWith('http://') ||
      h.startsWith('https://') ||
      h.startsWith('mailto:') ||
      h.startsWith('javascript:') ||
      h.startsWith('data:')
    ) {
      continue;
    }
    if (h.startsWith('/') && h !== BASE && !h.startsWith(`${BASE}/`)) {
      issues.unprefixedHref.push(`${rel} -> ${h}`);
    } else {
      if (!resolveLocal(h, file)) {
        issues.brokenHref.push(`${rel} -> ${h}`);
      }
    }
  }

  // 2. Check <img|source src="..."> or <img|source src='...'>
  for (const m of htmlWithoutScripts.matchAll(SRC_RE)) {
    const s = m[2].trim();
    if (
      !s ||
      s.startsWith('data:') ||
      s.startsWith('http://') ||
      s.startsWith('https://')
    ) {
      continue;
    }
    if (s.startsWith('/') && !s.startsWith(`${BASE}/`)) {
      issues.unprefixedSrc.push(`${rel} -> ${s}`);
    } else {
      if (!resolveLocal(s, file)) {
        issues.brokenSrc.push(`${rel} -> ${s}`);
      }
    }
  }

  // 3. Check body text (outside script/style/pre/code) for escaped HTML, raw MD, JS leaks
  const bodyMatch = raw.match(/<body\b[^>]*>([\s\S]*)<\/body>/i);
  const body = bodyMatch ? bodyMatch[1] : raw;
  const stripped = body.replace(STRIP_NON_TEXT_RE, ' ');

  for (const m of stripped.matchAll(ESCAPED_HTML_RE)) {
    issues.escapedHtml.push(`${rel} -> ${m[0]}`);
  }

  const textOnly = stripped.replace(/<[^>]+>/g, ' ');
  if (textOnly.includes('[object Object]')) {
    issues.jsLeak.push(`${rel} -> [object Object]`);
  }
  for (const m of textOnly.matchAll(RAW_MD_LINK_RE)) {
    const start = Math.max(0, m.index - 20);
    const snippet = textOnly.slice(start, start + 70).replace(/\s+/g, ' ').trim();
    issues.rawMarkdown.push(`${rel} -> ${snippet}`);
  }
}

const total = Object.values(issues).reduce((acc, list) => acc + list.length, 0);

if (asJson) {
  console.log(
    JSON.stringify(
      {
        buildDir: BUILD_DIR,
        baseUrl: BASE,
        htmlPagesScanned: htmlFiles.length,
        totalIssues: total,
        counts: Object.fromEntries(Object.entries(issues).map(([k, v]) => [k, v.length])),
        samples: Object.fromEntries(Object.entries(issues).map(([k, v]) => [k, v.slice(0, 25)])),
      },
      null,
      2
    )
  );
  process.exit(total > 0 ? 1 : 0);
}

console.log(`[audit-site] Scanned ${htmlFiles.length} built HTML pages under ${BUILD_DIR} (baseUrl=${BASE})`);
for (const [key, list] of Object.entries(issues)) {
  if (list.length > 0) {
    console.error(`\n[FAIL] ${key}: ${list.length}`);
    for (const item of list.slice(0, 15)) {
      console.error(`  - ${item}`);
    }
    if (list.length > 15) {
      console.error(`  ... (+${list.length - 15} more)`);
    }
  } else {
    console.log(`[PASS] ${key}: 0`);
  }
}

if (total > 0) {
  console.error(`\n[audit-site] FAILED with ${total} total issue(s).`);
  process.exit(1);
}
console.log('\n[audit-site] ALL CHECKS PASSED (0 issues).');
