import "./styles.css";
import {
  applyPatch,
  classicNesUnlock,
  createPatch,
  ensureWasmReady,
  expandRomBytes,
  exportSaveSchema,
  exportTableSchema,
  extractAssetBytes,
  fixSaveChecksums,
  generateAssetMap,
  getGbakitVersion,
  inspectRom,
  inspectSave,
  listSaveDefinitions,
  patchSave,
  previewAssetRgba,
  previewPaletteRgba,
  replaceAssetBytes,
  scanTables,
  schemaDecodeCsv,
  schemaPatchCsv,
  type AssetEntry,
  type AssetMapDoc,
  type PatchFormat,
  type RomInspection,
  type SaveDefinitionSummary,
  type SaveInspection,
  type TableExportKind,
  type TableScanKind,
  type TableScanResult,
} from "./lib/gbakitWasm.ts";
import {
  classifyAssetDomain,
  getEffectiveInnerFormat,
  getInferredSubPalette,
  getInferredTilesPerRow,
  getOuterCompressionCodec,
  isPaletteEntry,
  resolvePairedPaletteId,
  resolveWasmFormatString,
  SEMANTIC_DOMAIN_TABS,
  type SemanticDomain,
} from "./lib/assetClassifier.ts";
import {
  downloadBytes,
  downloadText,
  escapeHtml,
  formatBytes,
  formatHex,
  readFileAsBytes,
} from "./lib/download.ts";

// ---------------------------------------------------------------------------
// Application State
// ---------------------------------------------------------------------------

interface WorkbenchState {
  version: string;
  activeTab: "inspector" | "assets" | "saves" | "tables" | "patcher";
  // ROM state
  romBytes: Uint8Array | null;
  romName: string;
  romInspection: RomInspection | null;
  // Asset Browser state
  assetMap: AssetMapDoc | null;
  assetDomain: SemanticDomain;
  assetSearch: string;
  selectedAssetId: string | null;
  selectedPaletteId: string;
  subPaletteIndex: number;
  subPaletteCount: number;
  tilesPerRow: number; // 0 = Auto
  zoom: number;
  replaceFileBytes: Uint8Array | null;
  replaceFileName: string;
  // Save Editor state
  saveDefs: SaveDefinitionSummary[];
  selectedSaveGameCode: string;
  saveSearch: string;
  savBytes: Uint8Array | null;
  savName: string;
  savInspection: SaveInspection | null;
  savPendingEdits: Map<string, string>;
  // Data Tables state
  tableScan: TableScanResult | null;
  selectedTable: { kind: TableExportKind; offset: number; count: number; stride: number } | null;
  activeSchemaJson: string;
  activeCsvText: string;
  // Patcher state
  patchApplyOrigBytes: Uint8Array | null;
  patchApplyOrigName: string;
  patchApplyPatchBytes: Uint8Array | null;
  patchApplyPatchName: string;
  patchCreateOrigBytes: Uint8Array | null;
  patchCreateOrigName: string;
  patchCreateModBytes: Uint8Array | null;
  patchCreateModName: string;
}

const state: WorkbenchState = {
  version: "loading...",
  activeTab: "inspector",
  romBytes: null,
  romName: "",
  romInspection: null,
  assetMap: null,
  assetDomain: "all",
  assetSearch: "",
  selectedAssetId: null,
  selectedPaletteId: "",
  subPaletteIndex: 0,
  subPaletteCount: 1,
  tilesPerRow: 0,
  zoom: 2,
  replaceFileBytes: null,
  replaceFileName: "",
  saveDefs: [],
  selectedSaveGameCode: "",
  saveSearch: "",
  savBytes: null,
  savName: "",
  savInspection: null,
  savPendingEdits: new Map(),
  tableScan: null,
  selectedTable: null,
  activeSchemaJson: "",
  activeCsvText: "",
  patchApplyOrigBytes: null,
  patchApplyOrigName: "",
  patchApplyPatchBytes: null,
  patchApplyPatchName: "",
  patchCreateOrigBytes: null,
  patchCreateOrigName: "",
  patchCreateModBytes: null,
  patchCreateModName: "",
};

const ASSET_RENDER_LIMIT = 400;

// ---------------------------------------------------------------------------
// DOM Helpers
// ---------------------------------------------------------------------------

function byId<T extends HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`Missing element #${id}`);
  return el as T;
}

function setNotice(id: string, kind: "ok" | "err" | "info" | "clear", message = ""): void {
  const el = byId<HTMLElement>(id);
  if (kind === "clear" || !message) {
    el.innerHTML = "";
    return;
  }
  el.innerHTML = `<div class="notice notice-${kind}">${escapeHtml(message)}</div>`;
}

function wireDropzone(
  dropEl: HTMLElement,
  inputEl: HTMLInputElement,
  onFile: (file: File) => void,
): void {
  dropEl.addEventListener("click", () => inputEl.click());
  dropEl.addEventListener("dragover", (e) => {
    e.preventDefault();
    dropEl.classList.add("dragover");
  });
  dropEl.addEventListener("dragleave", () => dropEl.classList.remove("dragover"));
  dropEl.addEventListener("drop", (e) => {
    e.preventDefault();
    dropEl.classList.remove("dragover");
    const file = e.dataTransfer?.files?.[0];
    if (file) onFile(file);
  });
  inputEl.addEventListener("change", () => {
    const file = inputEl.files?.[0];
    if (file) onFile(file);
  });
}

// ---------------------------------------------------------------------------
// Shell Rendering
// ---------------------------------------------------------------------------

function renderShell(): void {
  const app = byId<HTMLElement>("app");
  app.innerHTML = `
    <header class="topbar">
      <div class="brand">
        <span class="brand-logo">GBAKIT</span>
        <div>
          <h1>GBA Browser Workbench</h1>
          <div class="brand-sub">100% Local WebAssembly ROM, Asset, Save, Table &amp; Patch Studio</div>
        </div>
      </div>
      <div class="rom-loader-bar">
        <div id="rom-dropzone" class="dropzone-inline" data-testid="rom-dropzone">
          <span>Load GBA ROM (.gba)</span>
          <span class="badge badge-info">Drop or Click</span>
        </div>
        <input id="rom-file-input" class="visually-hidden" type="file" accept=".gba,.bin,.rom" data-testid="rom-file-input" />
      </div>
    </header>

    <nav class="nav-tabs" role="tablist">
      <button class="nav-tab active" data-tab="inspector" data-testid="tab-inspector" role="tab">1. ROM Inspector &amp; Tools</button>
      <button class="nav-tab" data-tab="assets" data-testid="tab-assets" role="tab">2. Asset Browser &amp; Previewer</button>
      <button class="nav-tab" data-tab="saves" data-testid="tab-saves" role="tab">3. Save Editor</button>
      <button class="nav-tab" data-tab="tables" data-testid="tab-tables" role="tab">4. Data Tables &amp; Schema CSV</button>
      <button class="nav-tab" data-tab="patcher" data-testid="tab-patcher" role="tab">5. Patcher (IPS / BPS / UPS)</button>
    </nav>

    <main class="main-content">
      <!-- TAB 1: ROM INSPECTOR & TOOLS -->
      <section id="panel-inspector" class="tab-panel active" data-testid="panel-inspector">
        <div id="inspector-empty" class="card">
          <p class="muted" style="margin:0;">Load a <code>.gba</code> ROM above to inspect its header, audio engines, peripherals, Classic NES protection, free space, and ROM tools.</p>
        </div>
        <div id="inspector-body" style="display:none;">
          <div class="card">
            <div class="card-header">
              <h2 class="card-title">ROM Header &amp; Metadata</h2>
              <div id="inspector-badges"></div>
            </div>
            <div id="inspector-header-grid" class="kv-grid"></div>
          </div>

          <div class="grid-2">
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Audio Engines, Peripherals &amp; SDK Save Tags</h2>
              </div>
              <div id="inspector-engines"></div>
            </div>
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Free Space &amp; Classic NES Protection</h2>
              </div>
              <div id="inspector-freespace"></div>
            </div>
          </div>

          <div class="grid-2">
            <div class="card">
              <div class="card-header">
                <h2 class="card-title">ROM Expander</h2>
              </div>
              <div class="form-row">
                <div class="form-field">
                  <label for="expand-size-select">Target Size</label>
                  <select id="expand-size-select" data-testid="expand-size-select">
                    <option value="0">Next Pow2</option>
                    <option value="4194304">4 MiB (4m)</option>
                    <option value="8388608">8 MiB (8m)</option>
                    <option value="16777216">16 MiB (16m)</option>
                    <option value="33554432">32 MiB (32m)</option>
                  </select>
                </div>
                <div class="form-field">
                  <label for="expand-fill-select">Fill Byte</label>
                  <select id="expand-fill-select" data-testid="expand-fill-select">
                    <option value="255">0xFF (Flash Erased)</option>
                    <option value="0">0x00 (Zeroes)</option>
                  </select>
                </div>
                <label class="checkbox-label" style="margin-top:16px;">
                  <input id="expand-load-checkbox" type="checkbox" checked data-testid="expand-load-checkbox" />
                  Load expanded ROM into workbench
                </label>
              </div>
              <div class="form-row">
                <button id="expand-rom-btn" class="btn btn-primary" data-testid="expand-rom-btn">Expand &amp; Download .gba</button>
              </div>
              <div id="expand-notice"></div>
            </div>

            <div class="card">
              <div class="card-header">
                <h2 class="card-title">Classic NES / Famicom Mini Unlock</h2>
              </div>
              <div class="form-row">
                <label class="checkbox-label">
                  <input id="cnes-mirror-only" type="checkbox" data-testid="cnes-mirror-only" />
                  <code>--mirror-only</code> (ROM mirror check only)
                </label>
                <div class="form-field">
                  <label for="cnes-output-mode">Output Mode</label>
                  <select id="cnes-output-mode" data-testid="cnes-output-mode">
                    <option value="ips">IPS Patch (.ips)</option>
                    <option value="gba">Unlocked ROM (.gba)</option>
                  </select>
                </div>
              </div>
              <div class="form-row">
                <button id="cnes-unlock-btn" class="btn btn-primary" data-testid="cnes-unlock-btn">Generate Classic NES Unlock</button>
              </div>
              <div id="cnes-notice"></div>
            </div>
          </div>
        </div>
      </section>

      <!-- TAB 2: ASSET BROWSER & PREVIEWER -->
      <section id="panel-assets" class="tab-panel" data-testid="panel-assets">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">Asset Map Browser</h2>
            <div class="form-row" style="margin:0;">
              <input id="asset-search-input" type="search" placeholder="Filter by ID, offset, format..." data-testid="asset-search-input" />
              <button id="scan-assets-btn" class="btn btn-primary" data-testid="scan-assets-btn">Generate Asset Map</button>
            </div>
          </div>
          <div id="asset-domain-tabs" class="pill-bar" data-testid="asset-domain-tabs"></div>
          <div id="asset-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Assets</h3>
              <span id="asset-count-label" class="muted mono">0 entries</span>
            </div>
            <div class="table-wrap">
              <table data-testid="asset-table">
                <thead>
                  <tr>
                    <th>ID</th>
                    <th>Offset</th>
                    <th>Size</th>
                    <th>Format / Codec</th>
                  </tr>
                </thead>
                <tbody id="asset-table-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Preview &amp; Surgical Replace</h3>
              <span id="asset-selected-meta" class="muted mono">No asset selected</span>
            </div>
            <div class="form-row">
              <div class="form-field">
                <label for="palette-select">Palette</label>
                <select id="palette-select" data-testid="palette-select">
                  <option value="">Grayscale (Default)</option>
                </select>
              </div>
              <div class="form-field">
                <label for="subpalette-select">Sub-Palette (16-color BGR555)</label>
                <select id="subpalette-select" data-testid="subpalette-select">
                  <option value="0">#0</option>
                </select>
              </div>
              <div class="form-field">
                <label for="tiles-per-row-select">Tiles / Row</label>
                <select id="tiles-per-row-select" data-testid="tiles-per-row-select">
                  <option value="0">Auto</option>
                  <option value="1">1</option>
                  <option value="2">2</option>
                  <option value="4">4</option>
                  <option value="8">8</option>
                  <option value="12">12</option>
                  <option value="16">16</option>
                  <option value="24">24</option>
                  <option value="32">32</option>
                </select>
              </div>
              <div class="form-field">
                <label for="zoom-select">Zoom</label>
                <select id="zoom-select" data-testid="zoom-select">
                  <option value="1">1x</option>
                  <option value="2" selected>2x</option>
                  <option value="4">4x</option>
                </select>
              </div>
            </div>

            <div class="canvas-stage" data-testid="asset-canvas-stage">
              <canvas id="asset-preview-canvas" width="1" height="1" data-testid="asset-preview-canvas"></canvas>
            </div>
            <div id="asset-preview-info" class="muted mono" style="margin-top:6px;font-size:11px;"></div>

            <div class="form-row" style="margin-top:12px;padding-top:10px;border-top:1px solid var(--border-subtle);">
              <button id="asset-extract-btn" class="btn" disabled data-testid="asset-extract-btn">Extract / Download Bytes</button>
              <label class="btn" for="asset-replace-input">Choose Replacement File</label>
              <input id="asset-replace-input" class="visually-hidden" type="file" data-testid="asset-replace-input" />
              <label class="checkbox-label">
                <input id="asset-allow-relocate" type="checkbox" checked data-testid="asset-allow-relocate" />
                Allow Relocate
              </label>
              <button id="asset-replace-btn" class="btn btn-success" disabled data-testid="asset-replace-btn">Repack &amp; Download .gba</button>
            </div>
            <div id="asset-action-notice"></div>
          </div>
        </div>
      </section>

      <!-- TAB 3: SAVE EDITOR -->
      <section id="panel-saves" class="tab-panel" data-testid="panel-saves">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">GBA Save Editor (<span id="save-def-count" data-testid="save-def-count">0</span> Built-In Definitions)</h2>
            <div id="save-status-badges"></div>
          </div>
          <div class="form-row">
            <div class="form-field" style="flex:1;min-width:220px;">
              <label for="save-search-input">Search Save Definitions (Game Code or Title)</label>
              <input id="save-search-input" type="search" placeholder="Search e.g. BPEE, Emerald, AGSE, Mario..." data-testid="save-search-input" />
            </div>
            <div class="form-field" style="flex:1.4;min-width:260px;">
              <label for="save-def-select">Save Definition</label>
              <select id="save-def-select" data-testid="save-def-select"></select>
            </div>
            <div class="form-field">
              <label>Upload .sav</label>
              <div id="sav-dropzone" class="dropzone-inline" data-testid="sav-dropzone">
                <span>Load .sav File</span>
                <span class="badge badge-info">Drop or Click</span>
              </div>
              <input id="sav-file-input" class="visually-hidden" type="file" accept=".sav,.srm,.bin,.eep,.fla" data-testid="sav-file-input" />
            </div>
          </div>
          <div class="form-row">
            <button id="save-fix-checksums-btn" class="btn" disabled data-testid="save-fix-checksums-btn">Fix Checksums</button>
            <button id="save-apply-btn" class="btn btn-success" disabled data-testid="save-apply-btn">Apply Edits &amp; Download .sav</button>
            <button id="save-export-schema-btn" class="btn btn-primary" disabled data-testid="save-export-schema-btn">Export formatkit.schema/1 JSON</button>
          </div>
          <div id="save-notice"></div>
        </div>

        <div class="card">
          <div class="card-header">
            <h3 class="card-title">Decoded Save Fields</h3>
            <span id="save-field-count" class="muted mono">0 fields</span>
          </div>
          <div class="table-wrap">
            <table data-testid="save-fields-table">
              <thead>
                <tr>
                  <th>Field</th>
                  <th>Offset</th>
                  <th>Size</th>
                  <th>Type</th>
                  <th>Copy Group</th>
                  <th>Value (Editable)</th>
                </tr>
              </thead>
              <tbody id="save-fields-body"></tbody>
            </table>
          </div>
        </div>
      </section>

      <!-- TAB 4: DATA TABLES & SCHEMA CSV -->
      <section id="panel-tables" class="tab-panel" data-testid="panel-tables">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">Data Table Scanner &amp; Schema CSV Editor</h2>
            <div class="form-row" style="margin:0;">
              <select id="table-scan-kind" data-testid="table-scan-kind">
                <option value="all">All (Pointer + Record)</option>
                <option value="pointer">Pointer Tables Only</option>
                <option value="record">Record Tables Only</option>
              </select>
              <input id="table-min-entries" type="number" min="1" max="1000" value="4" style="width:90px;" title="Min entries/rows" data-testid="table-min-entries" />
              <button id="table-scan-btn" class="btn btn-primary" data-testid="table-scan-btn">Scan Loaded ROM</button>
            </div>
          </div>
          <div id="table-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Tables</h3>
              <span id="table-count-label" class="muted mono">0 tables</span>
            </div>
            <div class="table-wrap">
              <table data-testid="tables-list-table">
                <thead>
                  <tr>
                    <th>Kind</th>
                    <th>Offset</th>
                    <th>Count</th>
                    <th>Stride</th>
                    <th>Metrics</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody id="tables-list-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Schema JSON &amp; Editable CSV</h3>
              <div class="form-row" style="margin:0;">
                <button id="table-download-schema-btn" class="btn btn-sm" disabled data-testid="table-download-schema-btn">Download Schema JSON</button>
                <button id="table-decode-csv-btn" class="btn btn-sm btn-primary" disabled data-testid="table-decode-csv-btn">Decode to CSV</button>
                <button id="table-patch-csv-btn" class="btn btn-sm btn-success" disabled data-testid="table-patch-csv-btn">Patch CSV &amp; Download</button>
              </div>
            </div>
            <div class="form-field" style="margin-bottom:10px;">
              <label for="table-schema-textarea">formatkit.schema/1 JSON</label>
              <textarea id="table-schema-textarea" rows="7" placeholder="Select a discovered table and click Export Schema..." data-testid="table-schema-textarea"></textarea>
            </div>
            <div class="form-field">
              <label for="table-csv-textarea">Editable CSV</label>
              <textarea id="table-csv-textarea" rows="10" placeholder="Click Decode to CSV to edit rows..." data-testid="table-csv-textarea"></textarea>
            </div>
            <div id="table-csv-notice"></div>
          </div>
        </div>
      </section>

      <!-- TAB 5: PATCHER -->
      <section id="panel-patcher" class="tab-panel" data-testid="panel-patcher">
        <div class="grid-2">
          <div class="card">
            <div class="card-header">
              <h2 class="card-title">Apply Patch (IPS / BPS / UPS)</h2>
            </div>
            <div class="form-row">
              <div id="patch-apply-orig-drop" class="dropzone-box" style="flex:1;" data-testid="patch-apply-orig-drop">
                <div class="mono" id="patch-apply-orig-label">Original ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click (or use loaded ROM)</div>
              </div>
              <input id="patch-apply-orig-input" class="visually-hidden" type="file" data-testid="patch-apply-orig-input" />
              <div id="patch-apply-patch-drop" class="dropzone-box" style="flex:1;" data-testid="patch-apply-patch-drop">
                <div class="mono" id="patch-apply-patch-label">Patch File (.ips / .bps / .ups)</div>
                <div class="muted" style="font-size:11px;">Auto-detects format</div>
              </div>
              <input id="patch-apply-patch-input" class="visually-hidden" type="file" accept=".ips,.bps,.ups" data-testid="patch-apply-patch-input" />
            </div>
            <div class="form-row">
              <button id="patch-apply-use-loaded-btn" class="btn btn-sm" data-testid="patch-apply-use-loaded-btn">Use Loaded ROM as Original</button>
              <button id="patch-apply-btn" class="btn btn-primary" data-testid="patch-apply-btn">Apply Patch &amp; Download ROM</button>
            </div>
            <div id="patch-apply-notice"></div>
          </div>

          <div class="card">
            <div class="card-header">
              <h2 class="card-title">Create Patch (IPS / BPS / UPS)</h2>
            </div>
            <div class="form-row">
              <div id="patch-create-orig-drop" class="dropzone-box" style="flex:1;" data-testid="patch-create-orig-drop">
                <div class="mono" id="patch-create-orig-label">Original ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click</div>
              </div>
              <input id="patch-create-orig-input" class="visually-hidden" type="file" data-testid="patch-create-orig-input" />
              <div id="patch-create-mod-drop" class="dropzone-box" style="flex:1;" data-testid="patch-create-mod-drop">
                <div class="mono" id="patch-create-mod-label">Modified ROM (.gba)</div>
                <div class="muted" style="font-size:11px;">Drop or click</div>
              </div>
              <input id="patch-create-mod-input" class="visually-hidden" type="file" data-testid="patch-create-mod-input" />
            </div>
            <div class="form-row">
              <div class="form-field">
                <label for="patch-create-format">Patch Format</label>
                <select id="patch-create-format" data-testid="patch-create-format">
                  <option value="ips">IPS (.ips)</option>
                  <option value="bps">BPS (.bps)</option>
                  <option value="ups">UPS (.ups)</option>
                </select>
              </div>
              <button id="patch-create-btn" class="btn btn-success" style="margin-top:14px;" data-testid="patch-create-btn">Create &amp; Download Patch</button>
            </div>
            <div id="patch-create-notice"></div>
          </div>
        </div>
      </section>
    </main>

    <footer class="statusbar" data-testid="statusbar">
      <div class="statusbar-group">
        <span class="mono" id="status-version" data-testid="status-version">gbakit-wasm: initializing...</span>
        <span class="mono" id="status-rom" data-testid="status-rom">ROM: none</span>
        <span class="mono" id="status-sav" data-testid="status-sav">SAV: none</span>
      </div>
      <div class="statusbar-group">
        <span>Offline WebAssembly Mode • Zero Network Requests</span>
      </div>
    </footer>
  `;
}

// ---------------------------------------------------------------------------
// Status Bar & Tab Navigation
// ---------------------------------------------------------------------------

function updateStatusBar(): void {
  byId<HTMLElement>("status-version").textContent = `gbakit v${state.version}`;
  if (state.romBytes && state.romInspection) {
    const h = state.romInspection.header;
    byId<HTMLElement>("status-rom").textContent =
      `ROM: ${state.romName} [${h.game_code}] (${formatBytes(state.romBytes.length)})`;
  } else {
    byId<HTMLElement>("status-rom").textContent = "ROM: none";
  }

  if (state.savBytes) {
    byId<HTMLElement>("status-sav").textContent =
      `SAV: ${state.savName} (${formatBytes(state.savBytes.length)})`;
  } else {
    byId<HTMLElement>("status-sav").textContent = "SAV: none";
  }
}

function switchTab(tab: WorkbenchState["activeTab"]): void {
  state.activeTab = tab;
  document.querySelectorAll<HTMLButtonElement>(".nav-tab").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === tab);
  });
  document.querySelectorAll<HTMLElement>(".tab-panel").forEach((panel) => {
    panel.classList.toggle("active", panel.id === `panel-${tab}`);
  });
}

// ---------------------------------------------------------------------------
// ROM Loading & Tab 1: ROM Inspector & Tools
// ---------------------------------------------------------------------------

function loadRomBytes(bytes: Uint8Array, name: string): void {
  state.romBytes = bytes;
  state.romName = name;
  state.assetMap = null;
  state.selectedAssetId = null;
  state.tableScan = null;
  state.selectedTable = null;

  try {
    state.romInspection = inspectRom(bytes);
    renderInspector();
    // Auto-select matching save definition if present
    const code = state.romInspection.header.game_code;
    if (code && state.saveDefs.some((d) => d.game_code === code)) {
      state.selectedSaveGameCode = code;
      renderSaveDefinitionOptions();
    }
    // Reset asset & table views
    renderAssetBrowser();
    renderTablesList();
    updateStatusBar();
  } catch (err) {
    state.romInspection = null;
    updateStatusBar();
    setNotice("expand-notice", "err", `ROM inspect failed: ${String(err)}`);
  }
}

function renderInspector(): void {
  const empty = byId<HTMLElement>("inspector-empty");
  const body = byId<HTMLElement>("inspector-body");
  const info = state.romInspection;

  if (!info) {
    empty.style.display = "block";
    body.style.display = "none";
    return;
  }

  empty.style.display = "none";
  body.style.display = "block";

  const h = info.header;
  byId<HTMLElement>("inspector-badges").innerHTML = `
    <span class="badge ${info.checksum_ok ? "badge-ok" : "badge-err"}" data-testid="header-checksum-badge">
      Checksum ${info.checksum_ok ? "VALID" : "INVALID"} (0x${h.header_checksum.toString(16).toUpperCase().padStart(2, "0")})
    </span>
    <span class="badge ${h.has_nintendo_logo ? "badge-ok" : "badge-warn"}">
      Logo ${h.has_nintendo_logo ? "OK" : "Missing"}
    </span>
    ${info.has_save_definition ? '<span class="badge badge-info">Save Def Available</span>' : ""}
  `;

  byId<HTMLElement>("inspector-header-grid").innerHTML = `
    <div class="kv-item"><div class="kv-label">Title</div><div class="kv-value mono" data-testid="rom-title">${escapeHtml(h.title || "(empty)")}</div></div>
    <div class="kv-item"><div class="kv-label">Game Code</div><div class="kv-value mono" data-testid="rom-game-code">${escapeHtml(h.game_code)}</div></div>
    <div class="kv-item"><div class="kv-label">Maker Code</div><div class="kv-value mono" data-testid="rom-maker-code">${escapeHtml(h.maker_code)}</div></div>
    <div class="kv-item"><div class="kv-label">ROM Size</div><div class="kv-value mono" data-testid="rom-size">${formatBytes(info.size)} (${info.size.toLocaleString()} B)</div></div>
    <div class="kv-item"><div class="kv-label">Header Family</div><div class="kv-value mono">${escapeHtml(h.header_family)}</div></div>
    <div class="kv-item"><div class="kv-label">Version</div><div class="kv-value mono">v1.${h.software_version}</div></div>
    <div class="kv-item"><div class="kv-label">Entry Opcode</div><div class="kv-value mono">${formatHex(h.entry_opcode)}</div></div>
    <div class="kv-item"><div class="kv-label">SHA-256</div><div class="kv-value mono" style="font-size:11px;">${escapeHtml(info.sha256.slice(0, 24))}...</div></div>
  `;

  const enginesHtml =
    info.audio_engines.length > 0
      ? info.audio_engines
          .map(
            (e) =>
              `<div style="margin-bottom:6px;"><span class="badge badge-info">${escapeHtml(e.label)}</span> <span class="mono muted">${escapeHtml(e.detail ?? "")}</span></div>`,
          )
          .join("")
      : '<div class="muted">No known audio engine detected</div>';

  const periphHtml =
    info.peripherals.length > 0
      ? info.peripherals
          .map((p) => `<span class="badge badge-warn" style="margin-right:6px;">${escapeHtml(typeof p === "string" ? p : JSON.stringify(p))}</span>`)
          .join("")
      : '<span class="muted">None detected</span>';

  const tagsHtml =
    info.sdk_save_tags.length > 0
      ? info.sdk_save_tags
          .map((t) => `<span class="badge badge-ok" style="margin-right:6px;">${escapeHtml(t.tag)} @ ${escapeHtml(t.offset_hex)}</span>`)
          .join("")
      : '<span class="muted">None detected</span>';

  byId<HTMLElement>("inspector-engines").innerHTML = `
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Audio Engines</div>${enginesHtml}</div>
    <div style="margin-bottom:10px;"><div class="kv-label" style="margin-bottom:4px;">Peripherals</div>${periphHtml}</div>
    <div><div class="kv-label" style="margin-bottom:4px;">SDK Save Tags</div>${tagsHtml}</div>
  `;

  const fs = info.free_space;
  const cn = info.classic_nes;
  byId<HTMLElement>("inspector-freespace").innerHTML = `
    <div class="kv-grid" style="margin-bottom:10px;">
      <div class="kv-item">
        <div class="kv-label">Trailing Padding</div>
        <div class="kv-value mono">${fs.has_trailing_padding ? `${formatBytes(fs.padding_bytes)} (${escapeHtml(fs.kind ?? "pad")})` : "None"}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Payload / Padding Offset</div>
        <div class="kv-value mono">${formatHex(fs.padding_offset)}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Classic NES Code</div>
        <div class="kv-value mono">${cn.is_classic_nes_code ? "Yes (F***)" : "No"}</div>
      </div>
      <div class="kv-item">
        <div class="kv-label">Classic NES Protected</div>
        <div class="kv-value mono">${cn.protected ? `Yes (${cn.checks_detected.length} checks)` : "No"}</div>
      </div>
    </div>
  `;
}

// ---------------------------------------------------------------------------
// Tab 2: Asset Browser & Previewer (Strict gametl Section 7)
// ---------------------------------------------------------------------------

function getPaletteEntries(): AssetEntry[] {
  if (!state.assetMap) return [];
  return state.assetMap.entries.filter(isPaletteEntry);
}

function getFilteredAssets(): AssetEntry[] {
  if (!state.assetMap) return [];
  const q = state.assetSearch.trim().toLowerCase();
  return state.assetMap.entries.filter((entry) => {
    if (state.assetDomain !== "all" && classifyAssetDomain(entry) !== state.assetDomain) {
      return false;
    }
    if (!q) return true;
    const offHex = entry.offset !== undefined ? formatHex(entry.offset).toLowerCase() : "";
    const fmt = (entry.format_id ?? "").toLowerCase();
    const inner = getEffectiveInnerFormat(entry).toLowerCase();
    return (
      entry.id.toLowerCase().includes(q) ||
      offHex.includes(q) ||
      fmt.includes(q) ||
      inner.includes(q)
    );
  });
}

function renderAssetDomainTabs(): void {
  const container = byId<HTMLElement>("asset-domain-tabs");
  const entries = state.assetMap?.entries ?? [];
  const counts = new Map<SemanticDomain, number>();
  counts.set("all", entries.length);
  for (const t of SEMANTIC_DOMAIN_TABS) {
    if (t.id !== "all") counts.set(t.id, 0);
  }
  for (const e of entries) {
    const dom = classifyAssetDomain(e);
    counts.set(dom, (counts.get(dom) ?? 0) + 1);
  }

  container.innerHTML = SEMANTIC_DOMAIN_TABS.map(
    (tab) => `
      <button
        class="pill-btn ${state.assetDomain === tab.id ? "active" : ""}"
        data-domain="${tab.id}"
        data-testid="asset-domain-${tab.id}"
      >
        <span>${escapeHtml(tab.label)}</span>
        <span class="pill-count">${counts.get(tab.id) ?? 0}</span>
      </button>
    `,
  ).join("");

  container.querySelectorAll<HTMLButtonElement>(".pill-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.assetDomain = btn.dataset.domain as SemanticDomain;
      renderAssetBrowser();
    });
  });
}

function renderPaletteDropdown(): void {
  const select = byId<HTMLSelectElement>("palette-select");
  const palettes = getPaletteEntries();
  const options = ['<option value="">Grayscale (Default)</option>'];
  for (const p of palettes) {
    const off = p.offset !== undefined ? formatHex(p.offset) : "?";
    options.push(
      `<option value="${escapeHtml(p.id)}" ${p.id === state.selectedPaletteId ? "selected" : ""}>${escapeHtml(p.id)} (${off}, ${p.size} B)</option>`,
    );
  }
  select.innerHTML = options.join("");
}

function updateSubPaletteOptions(paletteBytes: Uint8Array): void {
  const count = Math.max(1, Math.ceil(paletteBytes.length / 32));
  state.subPaletteCount = count;
  if (state.subPaletteIndex >= count) {
    state.subPaletteIndex = 0;
  }
  const select = byId<HTMLSelectElement>("subpalette-select");
  const opts: string[] = [];
  for (let i = 0; i < count; i++) {
    opts.push(
      `<option value="${i}" ${i === state.subPaletteIndex ? "selected" : ""}>#${i} (bytes ${i * 32}..${(i + 1) * 32})</option>`,
    );
  }
  select.innerHTML = opts.join("");
}

function getSelectedPaletteBytes(): Uint8Array {
  if (!state.romBytes || !state.assetMap || !state.selectedPaletteId) {
    return new Uint8Array(0);
  }
  const pal = state.assetMap.entries.find((e) => e.id === state.selectedPaletteId);
  if (!pal || pal.offset === undefined) return new Uint8Array(0);
  try {
    return extractAssetBytes(
      state.romBytes,
      pal.offset,
      pal.size,
      resolveWasmFormatString(pal),
    );
  } catch {
    return new Uint8Array(0);
  }
}

function renderAssetBrowser(): void {
  renderAssetDomainTabs();
  renderPaletteDropdown();

  const filtered = getFilteredAssets();
  const shown = filtered.slice(0, ASSET_RENDER_LIMIT);
  byId<HTMLElement>("asset-count-label").textContent =
    filtered.length > ASSET_RENDER_LIMIT
      ? `${shown.length} / ${filtered.length} entries (filtered)`
      : `${filtered.length} entries`;

  const tbody = byId<HTMLTableSectionElement>("asset-table-body");
  if (shown.length === 0) {
    tbody.innerHTML = `<tr><td colspan="4" class="muted">No assets in this view. Load a ROM and click "Generate Asset Map".</td></tr>`;
    return;
  }

  tbody.innerHTML = shown
    .map((entry) => {
      const offHex = entry.offset !== undefined ? formatHex(entry.offset) : "—";
      const codec = getOuterCompressionCodec(entry);
      const inner = getEffectiveInnerFormat(entry) || entry.mapping?.opaque_class || entry.status;
      const codecPill = codec
        ? ` <span class="badge badge-codec" title="Outer compression codec">${escapeHtml(codec)}</span>`
        : "";
      const selected = entry.id === state.selectedAssetId ? "selected" : "";
      return `
        <tr class="clickable ${selected}" data-asset-id="${escapeHtml(entry.id)}">
          <td class="mono">${escapeHtml(entry.id)}</td>
          <td class="mono">${offHex}</td>
          <td class="mono">${entry.size} B</td>
          <td class="mono">${escapeHtml(inner)}${codecPill}</td>
        </tr>
      `;
    })
    .join("");

  tbody.querySelectorAll<HTMLTableRowElement>("tr[data-asset-id]").forEach((tr) => {
    tr.addEventListener("click", () => {
      const id = tr.dataset.assetId ?? null;
      selectAssetEntry(id);
    });
  });
}

function selectAssetEntry(assetId: string | null): void {
  state.selectedAssetId = assetId;
  const entry = state.assetMap?.entries.find((e) => e.id === assetId) ?? null;

  // Highlight row without full re-render
  document.querySelectorAll<HTMLTableRowElement>("#asset-table-body tr").forEach((tr) => {
    tr.classList.toggle("selected", tr.dataset.assetId === assetId);
  });

  if (entry) {
    const pairedPal = resolvePairedPaletteId(entry);
    const palettes = getPaletteEntries();
    if (pairedPal && palettes.some((p) => p.id === pairedPal)) {
      state.selectedPaletteId = pairedPal;
    } else if (!state.selectedPaletteId && palettes.length > 0 && !isPaletteEntry(entry)) {
      state.selectedPaletteId = palettes[0].id;
    }
    state.subPaletteIndex = getInferredSubPalette(entry);
    const inferredW = getInferredTilesPerRow(entry);
    state.tilesPerRow = inferredW ?? 0;
    byId<HTMLSelectElement>("tiles-per-row-select").value =
      ["0", "1", "2", "4", "8", "12", "16", "24", "32"].includes(String(state.tilesPerRow))
        ? String(state.tilesPerRow)
        : "0";
    renderPaletteDropdown();
  }

  renderAssetPreview();
}

function drawRgbaToCanvas(rgba: Uint8Array, width: number, height: number, zoom: number): void {
  const canvas = byId<HTMLCanvasElement>("asset-preview-canvas");
  canvas.width = width;
  canvas.height = height;
  canvas.style.width = `${width * zoom}px`;
  canvas.style.height = `${height * zoom}px`;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const clamped = new Uint8ClampedArray(rgba.byteLength);
  clamped.set(rgba);
  const imgData = new ImageData(clamped, width, height);
  ctx.putImageData(imgData, 0, 0);
}

function renderAssetPreview(): void {
  const metaEl = byId<HTMLElement>("asset-selected-meta");
  const infoEl = byId<HTMLElement>("asset-preview-info");
  const extractBtn = byId<HTMLButtonElement>("asset-extract-btn");
  const replaceBtn = byId<HTMLButtonElement>("asset-replace-btn");
  const canvas = byId<HTMLCanvasElement>("asset-preview-canvas");

  const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId) ?? null;
  if (!entry || !state.romBytes || entry.offset === undefined) {
    metaEl.textContent = "No asset selected";
    infoEl.textContent = "";
    extractBtn.disabled = true;
    replaceBtn.disabled = true;
    canvas.width = 1;
    canvas.height = 1;
    return;
  }

  metaEl.textContent = `${entry.id} @ ${formatHex(entry.offset)} (${entry.size} B)`;
  extractBtn.disabled = false;
  replaceBtn.disabled = !state.replaceFileBytes;

  const domain = classifyAssetDomain(entry);
  const wasmFmt = resolveWasmFormatString(entry);

  try {
    if (domain === "palettes") {
      const palOut = previewPaletteRgba(state.romBytes, entry.offset, entry.size, wasmFmt);
      drawRgbaToCanvas(palOut.rgba, palOut.width, palOut.height, state.zoom);
      infoEl.textContent = `Palette: ${palOut.count} colors (${palOut.sub_palettes} sub-palettes), ${palOut.width}x${palOut.height}px`;
      setNotice("asset-action-notice", "clear");
    } else if (domain === "images" || domain === "tilemaps") {
      const palBytes = getSelectedPaletteBytes();
      updateSubPaletteOptions(palBytes);
      const out = previewAssetRgba(
        state.romBytes,
        entry.offset,
        entry.size,
        wasmFmt,
        palBytes,
        state.subPaletteIndex,
        state.tilesPerRow,
      );
      drawRgbaToCanvas(out.rgba, out.width, out.height, state.zoom);
      infoEl.textContent = `Rendered ${out.width}x${out.height}px (${state.zoom}x zoom) | format=${wasmFmt} | sub-palette=#${state.subPaletteIndex} | tiles/row=${state.tilesPerRow === 0 ? "Auto" : state.tilesPerRow}`;
      setNotice("asset-action-notice", "clear");
    } else {
      // Non-graphical asset: show hex summary
      const raw = extractAssetBytes(state.romBytes, entry.offset, entry.size, wasmFmt);
      canvas.width = 1;
      canvas.height = 1;
      const previewHex = Array.from(raw.slice(0, 32))
        .map((b) => b.toString(16).toUpperCase().padStart(2, "0"))
        .join(" ");
      infoEl.textContent = `${domain.toUpperCase()} (${raw.length} B decoded) | Head: ${previewHex}`;
      setNotice("asset-action-notice", "clear");
    }
  } catch (err) {
    infoEl.textContent = `Preview unavailable: ${String(err)}`;
  }
}

// ---------------------------------------------------------------------------
// Tab 3: Save Editor
// ---------------------------------------------------------------------------

function renderSaveDefinitionOptions(): void {
  const select = byId<HTMLSelectElement>("save-def-select");
  const q = state.saveSearch.trim().toLowerCase();
  const filtered = q
    ? state.saveDefs.filter(
        (d) =>
          d.game_code.toLowerCase().includes(q) ||
          d.title.toLowerCase().includes(q) ||
          d.id.toLowerCase().includes(q),
      )
    : state.saveDefs;

  const shown = filtered.slice(0, 300);
  if (
    state.selectedSaveGameCode &&
    !shown.some((d) => d.game_code === state.selectedSaveGameCode)
  ) {
    const exact = state.saveDefs.find((d) => d.game_code === state.selectedSaveGameCode);
    if (exact) shown.unshift(exact);
  }

  select.innerHTML = shown
    .map(
      (d) =>
        `<option value="${escapeHtml(d.game_code)}" ${d.game_code === state.selectedSaveGameCode ? "selected" : ""}>[${escapeHtml(d.game_code)}] ${escapeHtml(d.title)} (${escapeHtml(d.media)}, ${d.field_count} fields)</option>`,
    )
    .join("");

  if (!state.selectedSaveGameCode && shown.length > 0) {
    state.selectedSaveGameCode = shown[0].game_code;
    select.value = state.selectedSaveGameCode;
  }

  byId<HTMLButtonElement>("save-export-schema-btn").disabled = !state.selectedSaveGameCode;
}

function inspectLoadedSave(): void {
  if (!state.savBytes || !state.selectedSaveGameCode) return;
  try {
    state.savInspection = inspectSave(state.savBytes, state.selectedSaveGameCode);
    state.savPendingEdits.clear();
    renderSaveInspector();
    setNotice("save-notice", "clear");
  } catch (err) {
    state.savInspection = null;
    renderSaveInspector();
    setNotice("save-notice", "err", `Inspect save failed: ${String(err)}`);
  }
}

function formatFieldValueForInput(val: unknown): string {
  if (val === null || val === undefined) return "";
  if (typeof val === "object") {
    const rec = val as Record<string, unknown>;
    // Tagged enum variants from Rust serde (e.g. { UInt: 42 }, { Int: -5 }, { String: "ASH" }, { Bytes: [...] })
    const keys = Object.keys(rec);
    if (keys.length === 1) {
      const inner = rec[keys[0]];
      if (Array.isArray(inner) && keys[0].toLowerCase().includes("byte")) {
        return inner.map((b) => Number(b).toString(16).toUpperCase().padStart(2, "0")).join("");
      }
      if (typeof inner === "string" || typeof inner === "number" || typeof inner === "boolean") {
        return String(inner);
      }
    }
    if (Array.isArray(val)) {
      return val.map((b) => Number(b).toString(16).toUpperCase().padStart(2, "0")).join("");
    }
    return JSON.stringify(val);
  }
  return String(val);
}

function parseFieldEditValue(raw: string, fieldType: unknown): unknown {
  const s = raw.trim();
  const ft = typeof fieldType === "string" ? fieldType.toLowerCase() : JSON.stringify(fieldType).toLowerCase();
  if (ft.includes("string") || ft.includes("text") || ft.includes("bytes") || ft.includes("opaque")) {
    return raw;
  }
  if (s === "true") return true;
  if (s === "false") return false;
  if (/^-?\d+$/.test(s)) {
    const n = Number(s);
    if (Number.isSafeInteger(n)) return n;
  }
  if (/^0x[0-9a-f]+$/i.test(s)) {
    return parseInt(s, 16);
  }
  return raw;
}

function renderSaveInspector(): void {
  const badgesEl = byId<HTMLElement>("save-status-badges");
  const countEl = byId<HTMLElement>("save-field-count");
  const tbody = byId<HTMLTableSectionElement>("save-fields-body");
  const fixBtn = byId<HTMLButtonElement>("save-fix-checksums-btn");
  const applyBtn = byId<HTMLButtonElement>("save-apply-btn");

  const info = state.savInspection;
  if (!info) {
    badgesEl.innerHTML = "";
    countEl.textContent = "0 fields";
    tbody.innerHTML = `<tr><td colspan="6" class="muted">Select a game definition and upload a .sav file to inspect &amp; edit fields.</td></tr>`;
    fixBtn.disabled = true;
    applyBtn.disabled = true;
    return;
  }

  fixBtn.disabled = false;
  applyBtn.disabled = false;

  const checksumOkCount = info.checksums.filter((c) => c.valid === true || c.ok === true).length;
  const magicOkCount = info.magics.filter((m) => m.valid === true || m.ok === true).length;

  badgesEl.innerHTML = `
    <span class="badge badge-info">${escapeHtml(info.media)}</span>
    <span class="badge ${info.size_matches ? "badge-ok" : "badge-warn"}">Size ${info.actual_size} / ${info.size_bytes} B</span>
    <span class="badge ${info.valid ? "badge-ok" : "badge-err"}" data-testid="save-valid-badge">${info.valid ? "VALID" : "INVALID"}</span>
    <span class="badge ${magicOkCount === info.magics.length ? "badge-ok" : "badge-warn"}">Magics ${magicOkCount}/${info.magics.length}</span>
    <span class="badge ${checksumOkCount === info.checksums.length ? "badge-ok" : "badge-err"}" data-testid="save-checksum-badge">Checksums ${checksumOkCount}/${info.checksums.length}</span>
  `;

  countEl.textContent = `${info.fields.length} fields`;

  if (info.fields.length === 0) {
    tbody.innerHTML = `<tr><td colspan="6" class="muted">No mapped fields in this save definition.</td></tr>`;
    return;
  }

  tbody.innerHTML = info.fields
    .map((f) => {
      const valStr = state.savPendingEdits.has(f.name)
        ? state.savPendingEdits.get(f.name)!
        : formatFieldValueForInput(f.value);
      const typeStr = typeof f.field_type === "string" ? f.field_type : JSON.stringify(f.field_type);
      return `
        <tr>
          <td class="mono">${escapeHtml(f.name)}</td>
          <td class="mono">${formatHex(f.offset, 4)}</td>
          <td class="mono">${f.size} B</td>
          <td class="mono muted">${escapeHtml(typeStr)}</td>
          <td class="mono muted">${escapeHtml(f.copy_group ?? "—")}</td>
          <td>
            <input
              type="text"
              class="mono save-field-input"
              data-field-name="${escapeHtml(f.name)}"
              data-testid="save-field-${escapeHtml(f.name)}"
              value="${escapeHtml(valStr)}"
              style="width:100%;min-width:140px;"
            />
          </td>
        </tr>
      `;
    })
    .join("");

  tbody.querySelectorAll<HTMLInputElement>(".save-field-input").forEach((input) => {
    input.addEventListener("input", () => {
      const name = input.dataset.fieldName;
      if (name) state.savPendingEdits.set(name, input.value);
    });
  });
}

// ---------------------------------------------------------------------------
// Tab 4: Data Tables & Schema CSV
// ---------------------------------------------------------------------------

function renderTablesList(): void {
  const tbody = byId<HTMLTableSectionElement>("tables-list-body");
  const countEl = byId<HTMLElement>("table-count-label");
  const scan = state.tableScan;

  if (!scan) {
    countEl.textContent = "0 tables";
    tbody.innerHTML = `<tr><td colspan="6" class="muted">Load a ROM and click "Scan Loaded ROM" to discover pointer &amp; record tables.</td></tr>`;
    return;
  }

  const rows: string[] = [];
  for (const pt of scan.pointer_tables) {
    rows.push(`
      <tr>
        <td><span class="badge badge-info">pointer</span></td>
        <td class="mono">${escapeHtml(pt.offset_hex)}</td>
        <td class="mono">${pt.entries}</td>
        <td class="mono">4 B</td>
        <td class="mono muted">align4=${pt.aligned4_percent}% distinct=${pt.distinct_targets}</td>
        <td>
          <button
            class="btn btn-sm table-export-btn"
            data-kind="pointer"
            data-offset="${pt.offset}"
            data-count="${pt.entries}"
            data-stride="0"
          >Export Schema</button>
        </td>
      </tr>
    `);
  }

  for (const rt of scan.record_tables) {
    rows.push(`
      <tr>
        <td><span class="badge badge-ok">record</span></td>
        <td class="mono">${escapeHtml(rt.offset_hex)}</td>
        <td class="mono">${rt.count}</td>
        <td class="mono">${rt.stride} B</td>
        <td class="mono muted">H=${rt.overall_entropy} drop=${rt.entropy_drop}</td>
        <td>
          <button
            class="btn btn-sm table-export-btn"
            data-kind="record"
            data-offset="${rt.offset}"
            data-count="${rt.count}"
            data-stride="${rt.stride}"
          >Export Schema</button>
        </td>
      </tr>
    `);
  }

  const total = scan.pointer_tables.length + scan.record_tables.length;
  countEl.textContent = `${total} tables (${scan.total_pointer_tables} ptr, ${scan.total_record_tables} rec)`;

  if (rows.length === 0) {
    tbody.innerHTML = `<tr><td colspan="6" class="muted">No tables discovered with current settings.</td></tr>`;
    return;
  }

  tbody.innerHTML = rows.join("");
  tbody.querySelectorAll<HTMLButtonElement>(".table-export-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!state.romBytes) return;
      const kind = btn.dataset.kind as TableExportKind;
      const offset = Number(btn.dataset.offset);
      const count = Number(btn.dataset.count);
      const stride = Number(btn.dataset.stride);
      try {
        const schemaJson = exportTableSchema(state.romBytes, offset, count, stride, kind);
        state.selectedTable = { kind, offset, count, stride };
        state.activeSchemaJson = schemaJson;
        byId<HTMLTextAreaElement>("table-schema-textarea").value = schemaJson;
        byId<HTMLButtonElement>("table-download-schema-btn").disabled = false;
        byId<HTMLButtonElement>("table-decode-csv-btn").disabled = false;
        setNotice("table-csv-notice", "ok", `Exported ${kind} table schema at ${formatHex(offset)} (${count} entries).`);
      } catch (err) {
        setNotice("table-csv-notice", "err", `Export schema failed: ${String(err)}`);
      }
    });
  });
}

// ---------------------------------------------------------------------------
// Event Wiring
// ---------------------------------------------------------------------------

function wireEvents(): void {
  // Navigation tabs
  document.querySelectorAll<HTMLButtonElement>(".nav-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab as WorkbenchState["activeTab"];
      switchTab(tab);
    });
  });

  // Global ROM loader
  wireDropzone(
    byId<HTMLElement>("rom-dropzone"),
    byId<HTMLInputElement>("rom-file-input"),
    async (file) => {
      const bytes = await readFileAsBytes(file);
      loadRomBytes(bytes, file.name);
    },
  );

  // Tab 1: ROM Expander
  byId<HTMLButtonElement>("expand-rom-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const targetSize = Number(byId<HTMLSelectElement>("expand-size-select").value);
    const fillByte = Number(byId<HTMLSelectElement>("expand-fill-select").value);
    const loadBack = byId<HTMLInputElement>("expand-load-checkbox").checked;
    try {
      const res = expandRomBytes(state.romBytes, targetSize, fillByte, false);
      const outName = state.romName.replace(/\.gba$/i, "") + `_expanded_${res.report.expanded_size}.gba`;
      downloadBytes(res.rom, outName);
      setNotice(
        "expand-notice",
        "ok",
        `Expanded ${formatBytes(res.report.original_size)} → ${formatBytes(res.report.expanded_size)} (+${formatBytes(res.report.added_bytes)} free space at ${formatHex(res.report.free_space_start)}).`,
      );
      if (loadBack) {
        loadRomBytes(res.rom, outName);
      }
    } catch (err) {
      setNotice("expand-notice", "err", `Expand failed: ${String(err)}`);
    }
  });

  // Tab 1: Classic NES Unlock
  byId<HTMLButtonElement>("cnes-unlock-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const mirrorOnly = byId<HTMLInputElement>("cnes-mirror-only").checked;
    const asIps = byId<HTMLSelectElement>("cnes-output-mode").value === "ips";
    try {
      const res = classicNesUnlock(state.romBytes, mirrorOnly, asIps);
      const base = state.romName.replace(/\.gba$/i, "") || "rom";
      const outName = asIps ? `${base}_unlock.ips` : `${base}_unlocked.gba`;
      downloadBytes(res.bytes, outName);
      const checks = Array.isArray(res.report.checks_patched) ? res.report.checks_patched.length : 0;
      setNotice(
        "cnes-notice",
        "ok",
        `Generated ${outName} (${formatBytes(res.bytes.length)}, ${checks} check(s) patched).`,
      );
    } catch (err) {
      setNotice("cnes-notice", "err", `Classic NES unlock: ${String(err)}`);
    }
  });

  // Tab 2: Asset Browser
  byId<HTMLButtonElement>("scan-assets-btn").addEventListener("click", () => {
    if (!state.romBytes) {
      setNotice("asset-notice", "err", "Load a GBA ROM first.");
      return;
    }
    try {
      state.assetMap = generateAssetMap(state.romBytes);
      state.selectedAssetId = null;
      const palettes = getPaletteEntries();
      state.selectedPaletteId = palettes.length > 0 ? palettes[0].id : "";
      renderAssetBrowser();
      // Auto-select first graphical asset if available
      const firstImg = state.assetMap.entries.find((e) => classifyAssetDomain(e) === "images");
      if (firstImg) {
        selectAssetEntry(firstImg.id);
      } else if (state.assetMap.entries.length > 0) {
        selectAssetEntry(state.assetMap.entries[0].id);
      }
      setNotice(
        "asset-notice",
        "ok",
        `Discovered ${state.assetMap.entries.length} asset entries (${palettes.length} palettes).`,
      );
    } catch (err) {
      setNotice("asset-notice", "err", `Asset map generation failed: ${String(err)}`);
    }
  });

  byId<HTMLInputElement>("asset-search-input").addEventListener("input", (e) => {
    state.assetSearch = (e.target as HTMLInputElement).value;
    renderAssetBrowser();
  });

  byId<HTMLSelectElement>("palette-select").addEventListener("change", (e) => {
    state.selectedPaletteId = (e.target as HTMLSelectElement).value;
    state.subPaletteIndex = 0;
    renderAssetPreview();
  });

  byId<HTMLSelectElement>("subpalette-select").addEventListener("change", (e) => {
    state.subPaletteIndex = Number((e.target as HTMLSelectElement).value);
    renderAssetPreview();
  });

  byId<HTMLSelectElement>("tiles-per-row-select").addEventListener("change", (e) => {
    state.tilesPerRow = Number((e.target as HTMLSelectElement).value);
    renderAssetPreview();
  });

  byId<HTMLSelectElement>("zoom-select").addEventListener("change", (e) => {
    state.zoom = Number((e.target as HTMLSelectElement).value);
    renderAssetPreview();
  });

  byId<HTMLButtonElement>("asset-extract-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId);
    if (!entry || !state.romBytes || entry.offset === undefined) return;
    try {
      const bytes = extractAssetBytes(
        state.romBytes,
        entry.offset,
        entry.size,
        resolveWasmFormatString(entry),
      );
      downloadBytes(bytes, `${entry.id}.bin`);
      setNotice("asset-action-notice", "ok", `Extracted ${entry.id}.bin (${bytes.length} B).`);
    } catch (err) {
      setNotice("asset-action-notice", "err", `Extract failed: ${String(err)}`);
    }
  });

  byId<HTMLInputElement>("asset-replace-input").addEventListener("change", async (e) => {
    const file = (e.target as HTMLInputElement).files?.[0];
    if (!file) return;
    state.replaceFileBytes = await readFileAsBytes(file);
    state.replaceFileName = file.name;
    byId<HTMLButtonElement>("asset-replace-btn").disabled = !state.selectedAssetId;
    setNotice("asset-action-notice", "info", `Loaded replacement: ${file.name} (${state.replaceFileBytes.length} B).`);
  });

  byId<HTMLButtonElement>("asset-replace-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId);
    if (!entry || !state.romBytes || entry.offset === undefined || !state.replaceFileBytes) return;
    const allowRelocate = byId<HTMLInputElement>("asset-allow-relocate").checked;
    const capacity = entry.reserved_capacity ?? entry.size;
    try {
      const res = replaceAssetBytes(
        state.romBytes,
        entry.offset,
        capacity,
        state.replaceFileBytes,
        allowRelocate,
      );
      const outName = (state.romName.replace(/\.gba$/i, "") || "rom") + `_${entry.id}_replaced.gba`;
      downloadBytes(res.rom, outName);
      setNotice(
        "asset-action-notice",
        "ok",
        `Replaced ${entry.id} → ${formatHex(res.new_offset)} (relocated=${res.relocated}, patched_pointers=${res.patched_pointers}).`,
      );
    } catch (err) {
      setNotice("asset-action-notice", "err", `Replace failed: ${String(err)}`);
    }
  });

  // Tab 3: Save Editor
  byId<HTMLInputElement>("save-search-input").addEventListener("input", (e) => {
    state.saveSearch = (e.target as HTMLInputElement).value;
    renderSaveDefinitionOptions();
  });

  byId<HTMLSelectElement>("save-def-select").addEventListener("change", (e) => {
    state.selectedSaveGameCode = (e.target as HTMLSelectElement).value;
    byId<HTMLButtonElement>("save-export-schema-btn").disabled = !state.selectedSaveGameCode;
    if (state.savBytes) inspectLoadedSave();
  });

  wireDropzone(
    byId<HTMLElement>("sav-dropzone"),
    byId<HTMLInputElement>("sav-file-input"),
    async (file) => {
      state.savBytes = await readFileAsBytes(file);
      state.savName = file.name;
      updateStatusBar();
      inspectLoadedSave();
    },
  );

  byId<HTMLButtonElement>("save-fix-checksums-btn").addEventListener("click", () => {
    if (!state.savBytes || !state.selectedSaveGameCode) return;
    try {
      const fixed = fixSaveChecksums(state.savBytes, state.selectedSaveGameCode);
      state.savBytes = fixed;
      inspectLoadedSave();
      setNotice("save-notice", "ok", `Checksums repaired for ${state.selectedSaveGameCode}.`);
    } catch (err) {
      setNotice("save-notice", "err", `Fix checksums failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("save-apply-btn").addEventListener("click", () => {
    if (!state.savBytes || !state.selectedSaveGameCode || !state.savInspection) return;
    try {
      const editsObj: Record<string, unknown> = {};
      for (const [name, rawVal] of state.savPendingEdits.entries()) {
        const spec = state.savInspection.fields.find((f) => f.name === name);
        editsObj[name] = parseFieldEditValue(rawVal, spec?.field_type ?? "");
      }
      const patched = patchSave(state.savBytes, state.selectedSaveGameCode, editsObj);
      state.savBytes = patched;
      const outName = (state.savName.replace(/\.sav$/i, "") || state.selectedSaveGameCode) + "_edited.sav";
      downloadBytes(patched, outName);
      inspectLoadedSave();
      setNotice(
        "save-notice",
        "ok",
        `Patched ${Object.keys(editsObj).length} field(s) & re-signed checksums → ${outName}.`,
      );
    } catch (err) {
      setNotice("save-notice", "err", `Patch save failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("save-export-schema-btn").addEventListener("click", () => {
    if (!state.selectedSaveGameCode) return;
    try {
      const schemaJson = exportSaveSchema(state.selectedSaveGameCode);
      downloadText(schemaJson, `${state.selectedSaveGameCode.toLowerCase()}.schema.json`, "application/json");
      setNotice("save-notice", "ok", `Exported formatkit.schema/1 JSON for ${state.selectedSaveGameCode}.`);
    } catch (err) {
      setNotice("save-notice", "err", `Export schema failed: ${String(err)}`);
    }
  });

  // Tab 4: Data Tables & Schema CSV
  byId<HTMLButtonElement>("table-scan-btn").addEventListener("click", () => {
    if (!state.romBytes) {
      setNotice("table-notice", "err", "Load a GBA ROM first.");
      return;
    }
    const kind = byId<HTMLSelectElement>("table-scan-kind").value as TableScanKind;
    const minEntries = Number(byId<HTMLInputElement>("table-min-entries").value) || 4;
    try {
      state.tableScan = scanTables(state.romBytes, kind, minEntries, 100);
      renderTablesList();
      setNotice(
        "table-notice",
        "ok",
        `Found ${state.tableScan.total_pointer_tables} pointer table(s) and ${state.tableScan.total_record_tables} record table(s).`,
      );
    } catch (err) {
      setNotice("table-notice", "err", `Table scan failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("table-download-schema-btn").addEventListener("click", () => {
    const schema = byId<HTMLTextAreaElement>("table-schema-textarea").value.trim();
    if (!schema) return;
    const off = state.selectedTable ? formatHex(state.selectedTable.offset) : "table";
    downloadText(schema, `table_${off}.schema.json`, "application/json");
  });

  byId<HTMLButtonElement>("table-decode-csv-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const schema = byId<HTMLTextAreaElement>("table-schema-textarea").value.trim();
    if (!schema) {
      setNotice("table-csv-notice", "err", "Export or paste a formatkit.schema/1 JSON first.");
      return;
    }
    try {
      const csv = schemaDecodeCsv(state.romBytes, schema);
      state.activeCsvText = csv;
      byId<HTMLTextAreaElement>("table-csv-textarea").value = csv;
      byId<HTMLButtonElement>("table-patch-csv-btn").disabled = false;
      const lineCount = csv.trim().split(/\r?\n/).length;
      setNotice("table-csv-notice", "ok", `Decoded ${Math.max(0, lineCount - 1)} CSV row(s).`);
    } catch (err) {
      setNotice("table-csv-notice", "err", `CSV decode failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("table-patch-csv-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const schema = byId<HTMLTextAreaElement>("table-schema-textarea").value.trim();
    const csv = byId<HTMLTextAreaElement>("table-csv-textarea").value;
    try {
      const patched = schemaPatchCsv(state.romBytes, schema, csv);
      const outName = (state.romName.replace(/\.gba$/i, "") || "rom") + "_csv_patched.gba";
      downloadBytes(patched, outName);
      setNotice("table-csv-notice", "ok", `Patched ROM from CSV (${formatBytes(patched.length)}) → ${outName}.`);
    } catch (err) {
      setNotice("table-csv-notice", "err", `CSV patch failed: ${String(err)}`);
    }
  });

  // Tab 5: Patcher
  wireDropzone(
    byId<HTMLElement>("patch-apply-orig-drop"),
    byId<HTMLInputElement>("patch-apply-orig-input"),
    async (file) => {
      state.patchApplyOrigBytes = await readFileAsBytes(file);
      state.patchApplyOrigName = file.name;
      byId<HTMLElement>("patch-apply-orig-label").textContent = `${file.name} (${formatBytes(state.patchApplyOrigBytes.length)})`;
    },
  );

  wireDropzone(
    byId<HTMLElement>("patch-apply-patch-drop"),
    byId<HTMLInputElement>("patch-apply-patch-input"),
    async (file) => {
      state.patchApplyPatchBytes = await readFileAsBytes(file);
      state.patchApplyPatchName = file.name;
      byId<HTMLElement>("patch-apply-patch-label").textContent = `${file.name} (${formatBytes(state.patchApplyPatchBytes.length)})`;
    },
  );

  byId<HTMLButtonElement>("patch-apply-use-loaded-btn").addEventListener("click", () => {
    if (!state.romBytes) {
      setNotice("patch-apply-notice", "err", "No ROM currently loaded.");
      return;
    }
    state.patchApplyOrigBytes = state.romBytes;
    state.patchApplyOrigName = state.romName;
    byId<HTMLElement>("patch-apply-orig-label").textContent = `${state.romName} (${formatBytes(state.romBytes.length)})`;
  });

  byId<HTMLButtonElement>("patch-apply-btn").addEventListener("click", () => {
    if (!state.patchApplyOrigBytes || !state.patchApplyPatchBytes) {
      setNotice("patch-apply-notice", "err", "Load both an Original ROM and a Patch file.");
      return;
    }
    try {
      const patched = applyPatch(state.patchApplyOrigBytes, state.patchApplyPatchBytes);
      const outName = (state.patchApplyOrigName.replace(/\.gba$/i, "") || "rom") + "_patched.gba";
      downloadBytes(patched, outName);
      setNotice(
        "patch-apply-notice",
        "ok",
        `Applied ${state.patchApplyPatchName} → ${outName} (${formatBytes(patched.length)}).`,
      );
    } catch (err) {
      setNotice("patch-apply-notice", "err", `Apply patch failed: ${String(err)}`);
    }
  });

  wireDropzone(
    byId<HTMLElement>("patch-create-orig-drop"),
    byId<HTMLInputElement>("patch-create-orig-input"),
    async (file) => {
      state.patchCreateOrigBytes = await readFileAsBytes(file);
      state.patchCreateOrigName = file.name;
      byId<HTMLElement>("patch-create-orig-label").textContent = `${file.name} (${formatBytes(state.patchCreateOrigBytes.length)})`;
    },
  );

  wireDropzone(
    byId<HTMLElement>("patch-create-mod-drop"),
    byId<HTMLInputElement>("patch-create-mod-input"),
    async (file) => {
      state.patchCreateModBytes = await readFileAsBytes(file);
      state.patchCreateModName = file.name;
      byId<HTMLElement>("patch-create-mod-label").textContent = `${file.name} (${formatBytes(state.patchCreateModBytes.length)})`;
    },
  );

  byId<HTMLButtonElement>("patch-create-btn").addEventListener("click", () => {
    if (!state.patchCreateOrigBytes || !state.patchCreateModBytes) {
      setNotice("patch-create-notice", "err", "Load both Original and Modified ROMs.");
      return;
    }
    const fmt = byId<HTMLSelectElement>("patch-create-format").value as PatchFormat;
    try {
      const patchBytes = createPatch(state.patchCreateOrigBytes, state.patchCreateModBytes, fmt);
      const outName = `${state.patchCreateOrigName.replace(/\.gba$/i, "") || "patch"}.${fmt}`;
      downloadBytes(patchBytes, outName);
      setNotice(
        "patch-create-notice",
        "ok",
        `Created ${fmt.toUpperCase()} patch (${patchBytes.length} B) → ${outName}.`,
      );
    } catch (err) {
      setNotice("patch-create-notice", "err", `Create patch failed: ${String(err)}`);
    }
  });
}

// ---------------------------------------------------------------------------
// Bootstrap
// ---------------------------------------------------------------------------

async function bootstrap(): Promise<void> {
  renderShell();
  wireEvents();
  await ensureWasmReady();

  state.version = getGbakitVersion();
  state.saveDefs = listSaveDefinitions();
  byId<HTMLElement>("save-def-count").textContent = state.saveDefs.length.toLocaleString();
  renderSaveDefinitionOptions();
  renderAssetBrowser();
  renderSaveInspector();
  renderTablesList();
  updateStatusBar();
}

bootstrap().catch((err) => {
  console.error("Gbakit Workbench bootstrap error:", err);
  const app = document.getElementById("app");
  if (app) {
    app.innerHTML = `<div class="main-content"><div class="notice notice-err">Failed to initialize gbakit-wasm: ${escapeHtml(String(err))}</div></div>`;
  }
});
