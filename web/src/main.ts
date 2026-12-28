import "./styles.css";
import {
  applyPatch,
  classicNesUnlock,
  createPatch,
  discoverSoundTracks,
  ensureWasmReady,
  expandRomBytes,
  exportSaveSchema,
  exportTableSchema,
  extractAssetBytes,
  fixSaveChecksums,
  generateAssetMap,
  getBundledDataSchema,
  getGbakitVersion,
  getRegisteredFormatCount,
  inspectRom,
  inspectSave,
  inspectStudioAsset,
  listBundledDataSchemas,
  listSaveDefinitions,
  normalizeJpegJfif,
  patchSave,
  previewAssetRgba,
  previewAudioAssetWav,
  previewPaletteRgba,
  previewSchemaAsset,
  renderSoundTrackWav,
  renderTilemapComposite,
  replaceAssetAndDiff,
  replaceAssetBytes,
  replaceSchemaAsset,
  scanTables,
  schemaDecodeCsv,
  schemaPatchCsv,
  type AssetEntry,
  type AssetMapDoc,
  type BundledDataSchemaSummary,
  type PatchFormat,
  type RomInspection,
  type SaveDefinitionSummary,
  type SaveFieldEntry,
  type SaveInspection,
  type SoundDiscoveryResult,
  type StudioAssetInspection,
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
  hasStudioVisualPreview,
  isAudioAssetEntry,
  isInspectableStudioOrTableEntry,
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
import {
  base64ToBytes,
  bytesToBase64,
  clearModProject,
  exportModProjectJson,
  loadModProject,
  saveModProject,
  validateAndParseModProjectJson,
  type ModProjectDoc,
  type QueuedModEntry,
} from "./lib/modProjectDb.ts";

// ---------------------------------------------------------------------------
// Application State
// ---------------------------------------------------------------------------

type WorkbenchTab = "inspector" | "assets" | "saves" | "tables" | "patcher" | "audio";

interface WorkbenchState {
  version: string;
  formatCount: number;
  activeTab: WorkbenchTab;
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
  assetAudioWavBytes: Uint8Array | null;
  assetAudioBlobUrl: string | null;
  // Tilemap composite state
  selectedTilesetId: string;
  tilemapWidthTiles: number;
  tilemapIs8bpp: boolean;
  // Hex + ASCII Inspector state
  hexOffset: number;
  // Save Editor state
  saveDefs: SaveDefinitionSummary[];
  selectedSaveGameCode: string;
  saveSearch: string;
  savBytes: Uint8Array | null;
  savName: string;
  savInspection: SaveInspection | null;
  savPendingEdits: Map<string, string>;
  // Data Tables state
  bundledDataSchemas: BundledDataSchemaSummary[];
  tableScan: TableScanResult | null;
  selectedTable: { kind: TableExportKind; offset: number; count: number; stride: number } | null;
  activeSchemaJson: string;
  activeCsvText: string;
  // Patcher & Mod Studio state
  patchApplyOrigBytes: Uint8Array | null;
  patchApplyOrigName: string;
  patchApplyPatchBytes: Uint8Array | null;
  patchApplyPatchName: string;
  patchCreateOrigBytes: Uint8Array | null;
  patchCreateOrigName: string;
  patchCreateModBytes: Uint8Array | null;
  patchCreateModName: string;
  modQueue: QueuedModEntry[];
  // Audio / BGM Player state (lazy discovery)
  audioDiscoveredForSha256: string | null;
  audioDiscovery: SoundDiscoveryResult | null;
  selectedAudioTrackIndex: number | null;
  audioMuteBits: number; // bitmask for channels 0..7
  audioSoloChannel: number | null; // 0..7 or null
  audioDurationSec: number;
  audioWavBytes: Uint8Array | null;
  audioBlobUrl: string | null;
}

const state: WorkbenchState = {
  version: "loading...",
  formatCount: 0,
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
  assetAudioWavBytes: null,
  assetAudioBlobUrl: null,
  selectedTilesetId: "",
  tilemapWidthTiles: 32,
  tilemapIs8bpp: false,
  hexOffset: 0,
  saveDefs: [],
  selectedSaveGameCode: "",
  saveSearch: "",
  savBytes: null,
  savName: "",
  savInspection: null,
  savPendingEdits: new Map(),
  bundledDataSchemas: [],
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
  modQueue: [],
  audioDiscoveredForSha256: null,
  audioDiscovery: null,
  selectedAudioTrackIndex: null,
  audioMuteBits: 0,
  audioSoloChannel: null,
  audioDurationSec: 5,
  audioWavBytes: null,
  audioBlobUrl: null,
};

const ASSET_RENDER_LIMIT = 400;
const HEX_PAGE_SIZE = 256;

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
  const roleAttr = kind === "err" ? ' role="alert"' : ' role="status"';
  el.innerHTML = `<div class="notice notice-${kind}"${roleAttr}>${escapeHtml(message)}</div>`;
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
    if (file) {
      onFile(file);
      inputEl.value = "";
    }
  });
}

function resolveEntrySchema(
  entry: AssetEntry | null,
  assetMap: AssetMapDoc | null = state.assetMap,
): unknown {
  if (!entry) return undefined;
  const schemaRef = entry.mapping?.schema_ref;
  if (schemaRef) {
    const sharedSchema = assetMap?.shared?.schemas?.[schemaRef];
    if (sharedSchema !== undefined) return sharedSchema;
  }
  return entry.mapping?.params?.schema;
}

function isSchemaAssetEntry(entry: AssetEntry | null): boolean {
  if (!entry) return false;
  const fmt = (entry.format_id ?? "").toLowerCase();
  const inner = getEffectiveInnerFormat(entry).toLowerCase();
  return (
    (entry.mapping?.kind === "schema" ||
      fmt === "gba.data.schema" ||
      inner === "gba.data.schema") &&
    resolveEntrySchema(entry) !== undefined
  );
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
          <div class="brand-sub">100% Local WebAssembly ROM, Asset, Save, Table, Audio &amp; Mod Studio</div>
        </div>
      </div>
      <div class="rom-loader-bar">
        <div id="rom-dropzone" class="dropzone-inline" data-testid="rom-dropzone">
          <span>Load GBA ROM (.gba)</span>
          <span class="badge badge-info">Drop or Click</span>
        </div>
        <button id="clear-rom-btn" class="btn btn-sm btn-danger" disabled data-testid="clear-rom-btn">Clear ROM</button>
        <input id="rom-file-input" class="visually-hidden" type="file" accept=".gba,.bin,.rom" data-testid="rom-file-input" />
      </div>
    </header>

    <nav class="nav-tabs" role="tablist">
      <button class="nav-tab active" data-tab="inspector" data-testid="tab-inspector" role="tab">1. ROM Inspector &amp; Tools</button>
      <button class="nav-tab" data-tab="assets" data-testid="tab-assets" role="tab">2. Asset Browser &amp; Previewer</button>
      <button class="nav-tab" data-tab="saves" data-testid="tab-saves" role="tab">3. Save Editor</button>
      <button class="nav-tab" data-tab="tables" data-testid="tab-tables" role="tab">4. Data Tables &amp; Schema CSV</button>
      <button class="nav-tab" data-tab="patcher" data-testid="tab-patcher" role="tab">5. Patcher &amp; Mod Studio</button>
      <button class="nav-tab" data-tab="audio" data-testid="tab-audio" role="tab">6. Audio / BGM Player</button>
    </nav>

    <main class="main-content">
      <!-- TAB 1: ROM INSPECTOR & TOOLS -->
      <section id="panel-inspector" class="tab-panel active" data-testid="panel-inspector">
        <div id="inspector-notice" data-testid="inspector-notice"></div>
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
              <label class="btn" for="import-asset-map-input">Import Asset Map JSON</label>
              <input id="import-asset-map-input" class="visually-hidden" type="file" accept=".json" data-testid="import-asset-map-input" />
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
                <div style="display:flex;gap:6px;align-items:center;">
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
                    <option value="custom">Custom</option>
                  </select>
                  <input
                    id="tiles-per-row-custom"
                    type="number"
                    min="1"
                    max="256"
                    step="1"
                    placeholder="1..256"
                    title="Custom tiles per row (1..256)"
                    style="width:78px;"
                    data-testid="tiles-per-row-custom"
                  />
                </div>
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

            <!-- Composite Tilemap Controls (visible when a tilemap entry is selected) -->
            <div id="tilemap-composite-controls" class="form-row" style="display:none;padding:8px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="tilemap-composite-controls">
              <div class="form-field">
                <label for="tilemap-tileset-select">Composite Tileset</label>
                <select id="tilemap-tileset-select" data-testid="tilemap-tileset-select">
                  <option value="">Select Tileset...</option>
                </select>
              </div>
              <div class="form-field">
                <label for="tilemap-width-select">Map Width (Tiles)</label>
                <select id="tilemap-width-select" data-testid="tilemap-width-select">
                  <option value="16">16</option>
                  <option value="32" selected>32</option>
                  <option value="64">64</option>
                </select>
              </div>
              <label class="checkbox-label" style="margin-top:14px;">
                <input id="tilemap-8bpp-checkbox" type="checkbox" data-testid="tilemap-8bpp-checkbox" />
                8bpp
              </label>
              <button id="tilemap-render-composite-btn" class="btn btn-primary" style="margin-top:14px;" data-testid="tilemap-render-composite-btn">Render Composite</button>
            </div>

            <div class="canvas-stage" data-testid="asset-canvas-stage">
              <canvas id="asset-preview-canvas" width="1" height="1" data-testid="asset-preview-canvas"></canvas>
            </div>
            <div id="asset-preview-info" class="muted mono" style="margin-top:6px;font-size:11px;"></div>

            <!-- Inline Audio Preview Panel (visible when an audio entry is selected) -->
            <div id="asset-audio-panel" style="display:none;margin-top:12px;padding:10px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="asset-audio-panel">
              <div class="card-header" style="margin-bottom:8px;">
                <h4 class="card-title" style="font-size:13px;">Inline Audio Preview</h4>
                <span id="asset-audio-meta" class="muted mono" data-testid="asset-audio-meta"></span>
              </div>
              <div class="form-row" style="align-items:center;margin-bottom:8px;">
                <audio id="asset-audio-player" controls style="flex:1;min-width:220px;height:34px;" data-testid="asset-audio-player"></audio>
                <button id="asset-audio-play-btn" class="btn btn-sm btn-primary" data-testid="asset-audio-play-btn">Play</button>
                <button id="asset-audio-stop-btn" class="btn btn-sm" data-testid="asset-audio-stop-btn">Stop</button>
                <button id="asset-audio-download-btn" class="btn btn-sm btn-success" disabled data-testid="asset-audio-download-btn">Download .wav</button>
              </div>
              <div id="asset-audio-notice" data-testid="asset-audio-notice"></div>
            </div>

            <!-- Inline Studio Archive / Pointer Table / Text Table Inspector -->
            <div id="asset-archive-panel" style="display:none;margin-top:12px;padding:10px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg);" data-testid="asset-archive-panel">
              <div class="card-header" style="margin-bottom:8px;">
                <h4 class="card-title" style="font-size:13px;">Archive / Table Inspector</h4>
                <span id="asset-archive-summary" class="muted mono" data-testid="asset-archive-summary"></span>
              </div>
              <div id="asset-archive-badges" class="form-row" style="margin-bottom:8px;gap:6px;"></div>
              <div class="table-wrap" style="max-height:240px;">
                <table data-testid="asset-archive-table">
                  <thead id="asset-archive-thead"></thead>
                  <tbody id="asset-archive-tbody"></tbody>
                </table>
              </div>
              <div id="asset-archive-notice" data-testid="asset-archive-notice"></div>
            </div>

            <!-- Inline gba.data.schema JSON Editor (visible when a gba.data.schema entry is selected) -->
            <div id="schema-editor-panel" style="display:none;margin-top:12px;padding-top:10px;border-top:1px solid var(--border-subtle);" data-testid="schema-editor-panel">
              <div class="form-field" style="margin-bottom:8px;">
                <label for="schema-editor-textarea">gba.data.schema Inline JSON Editor</label>
                <textarea id="schema-editor-textarea" rows="10" data-testid="schema-editor-textarea"></textarea>
              </div>
              <div class="form-row">
                <button id="schema-patch-btn" class="btn btn-success" data-testid="schema-patch-btn">Patch Schema &amp; Download .gba</button>
                <button id="schema-queue-mod-btn" class="btn btn-primary" data-testid="schema-queue-mod-btn">Queue Schema Edit to Mod Studio</button>
              </div>
            </div>

            <div class="form-row" style="margin-top:12px;padding-top:10px;border-top:1px solid var(--border-subtle);">
              <button id="asset-extract-btn" class="btn" disabled data-testid="asset-extract-btn">Extract / Download Bytes</button>
              <label class="btn" for="asset-replace-input">Choose Replacement File</label>
              <input id="asset-replace-input" class="visually-hidden" type="file" data-testid="asset-replace-input" />
              <label class="checkbox-label">
                <input id="asset-allow-relocate" type="checkbox" checked data-testid="asset-allow-relocate" />
                Allow Relocate
              </label>
              <button id="asset-replace-btn" class="btn btn-success" disabled data-testid="asset-replace-btn">Repack &amp; Download .gba</button>
              <select id="asset-patch-format" data-testid="asset-patch-format" title="1-Click Patch Format">
                <option value="ips">IPS</option>
                <option value="bps">BPS</option>
                <option value="ups">UPS</option>
              </select>
              <button id="asset-replace-diff-btn" class="btn btn-primary" disabled data-testid="asset-replace-diff-btn">Download IPS/BPS Patch</button>
              <button id="asset-queue-mod-btn" class="btn" disabled data-testid="asset-queue-mod-btn">Queue to Mod Studio</button>
            </div>
            <div id="asset-action-notice"></div>
          </div>
        </div>

        <!-- Hex + ASCII Inspector -->
        <div id="hex-inspector-card" class="card" data-testid="hex-inspector-card">
          <div class="card-header">
            <h3 class="card-title">Hex + ASCII Inspector</h3>
            <div class="form-row" style="margin:0;">
              <input id="hex-jump-input" type="text" class="mono" placeholder="0x000000" style="width:120px;" data-testid="hex-jump-input" />
              <button id="hex-jump-btn" class="btn btn-sm btn-primary" data-testid="hex-jump-btn">Go</button>
              <button id="hex-prev-btn" class="btn btn-sm" data-testid="hex-prev-btn">Prev 256B</button>
              <button id="hex-next-btn" class="btn btn-sm" data-testid="hex-next-btn">Next 256B</button>
            </div>
          </div>
          <pre id="hex-inspector-view" class="hex-inspector-pre" data-testid="hex-inspector-view">Load a ROM to inspect bytes at any offset.</pre>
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
            <button id="save-clear-btn" class="btn btn-danger" disabled data-testid="save-clear-btn">Clear Save</button>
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
                    <th>Metrics / Target</th>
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
            <div class="form-row" style="margin-bottom:10px;align-items:flex-end;" data-testid="bundled-schema-bar">
              <div class="form-field" style="flex:1;">
                <label for="bundled-schema-select">Bundled Flagship Schemas</label>
                <select id="bundled-schema-select" data-testid="bundled-schema-select"></select>
              </div>
              <button id="bundled-schema-load-btn" class="btn btn-sm btn-primary" data-testid="bundled-schema-load-btn">Load</button>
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

      <!-- TAB 5: PATCHER & MOD STUDIO -->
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

        <!-- IndexedDB Multi-Asset Mod Studio -->
        <div class="card" data-testid="mod-studio-card">
          <div class="card-header">
            <h2 class="card-title">Multi-Asset Mod Studio (IndexedDB Persisted)</h2>
            <span id="mod-studio-count" class="badge badge-info" data-testid="mod-studio-count">0 queued</span>
          </div>
          <div class="form-row">
            <button id="mod-export-json-btn" class="btn btn-sm" disabled data-testid="mod-export-json-btn">Export .gbakit-mod.json</button>
            <label class="btn btn-sm" for="mod-import-json-input">Import .gbakit-mod.json</label>
            <input id="mod-import-json-input" class="visually-hidden" type="file" accept=".json,.gbakit-mod.json" data-testid="mod-import-json-input" />
            <button id="mod-clear-btn" class="btn btn-sm btn-danger" disabled data-testid="mod-clear-btn">Clear Queue</button>
            <select id="mod-build-format" data-testid="mod-build-format">
              <option value="ips">IPS (.ips)</option>
              <option value="bps">BPS (.bps)</option>
              <option value="ups">UPS (.ups)</option>
            </select>
            <button id="mod-build-patch-btn" class="btn btn-sm btn-primary" disabled data-testid="mod-build-patch-btn">Build Combined Patch</button>
            <button id="mod-build-rom-btn" class="btn btn-sm btn-success" disabled data-testid="mod-build-rom-btn">Build Patched .gba</button>
          </div>
          <div id="mod-studio-notice"></div>
          <div class="table-wrap" style="margin-top:8px;">
            <table data-testid="mod-studio-list">
              <thead>
                <tr>
                  <th>Entry ID</th>
                  <th>Kind</th>
                  <th>Offset</th>
                  <th>Capacity</th>
                  <th>Relocate</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody id="mod-studio-body"></tbody>
            </table>
          </div>
        </div>
      </section>

      <!-- TAB 6: AUDIO / BGM PLAYER (Lazy Discovery, Persistent <audio>) -->
      <section id="panel-audio" class="tab-panel" data-testid="panel-audio">
        <div class="card">
          <div class="card-header">
            <h2 class="card-title">GBA Audio / BGM Player (Lazy Discovery)</h2>
            <div class="form-row" style="margin:0;">
              <div class="form-field">
                <label for="audio-duration-select">Render Length</label>
                <select id="audio-duration-select" data-testid="audio-duration-select">
                  <option value="2">2s</option>
                  <option value="5" selected>5s</option>
                  <option value="10">10s</option>
                  <option value="15">15s</option>
                </select>
              </div>
              <button id="audio-rescan-btn" class="btn btn-sm" style="margin-top:14px;" data-testid="audio-rescan-btn">Rescan Audio</button>
            </div>
          </div>
          <div id="audio-engines-summary" class="form-row" data-testid="audio-engines-summary">
            <span class="muted">Visit this tab with a ROM loaded to lazily scan audio engines and tracks.</span>
          </div>
          <div class="audio-player-bar">
            <audio id="audio-bgm-player" controls data-testid="audio-bgm-player"></audio>
            <button id="audio-render-btn" class="btn btn-primary" disabled data-testid="audio-render-btn">Render Track WAV</button>
            <button id="audio-download-wav-btn" class="btn btn-success" disabled data-testid="audio-download-wav-btn">Download WAV</button>
          </div>
          <div id="audio-notice"></div>
        </div>

        <div class="split-pane">
          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Discovered Tracks</h3>
              <span id="audio-track-count" class="muted mono" data-testid="audio-track-count">0 tracks</span>
            </div>
            <div class="table-wrap">
              <table data-testid="audio-tracks-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Track Name</th>
                    <th>Engine</th>
                    <th>Ch</th>
                    <th>Offset</th>
                  </tr>
                </thead>
                <tbody id="audio-tracks-body"></tbody>
              </table>
            </div>
          </div>

          <div class="card">
            <div class="card-header">
              <h3 class="card-title">Channel Mixer (Mute / Solo 0..7)</h3>
              <button id="audio-reset-mixer-btn" class="btn btn-sm" data-testid="audio-reset-mixer-btn">Reset Mixer</button>
            </div>
            <div id="audio-channel-mixer" class="channel-mixer-grid" data-testid="audio-channel-mixer"></div>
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
  const fmtSuffix = state.formatCount > 0 ? ` • ${state.formatCount} formats` : "";
  byId<HTMLElement>("status-version").textContent = `gbakit v${state.version}${fmtSuffix}`;
  byId<HTMLButtonElement>("clear-rom-btn").disabled = !state.romBytes;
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

function switchTab(tab: WorkbenchTab): void {
  state.activeTab = tab;
  document.querySelectorAll<HTMLButtonElement>(".nav-tab").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.tab === tab);
  });
  document.querySelectorAll<HTMLElement>(".tab-panel").forEach((panel) => {
    panel.classList.toggle("active", panel.id === `panel-${tab}`);
  });
  // Lazy audio discovery on first visit to Tab 6
  if (tab === "audio" && state.romBytes && state.romInspection) {
    if (state.audioDiscoveredForSha256 !== state.romInspection.sha256) {
      runAudioDiscovery();
    }
  }
}

// ---------------------------------------------------------------------------
// Hex + ASCII Inspector & jumpToOffset
// ---------------------------------------------------------------------------

function renderHexInspector(): void {
  const pre = byId<HTMLElement>("hex-inspector-view");
  const jumpInput = byId<HTMLInputElement>("hex-jump-input");

  if (!state.romBytes || state.romBytes.length === 0) {
    pre.textContent = "Load a ROM to inspect bytes at any offset.";
    jumpInput.value = "";
    return;
  }

  const maxOffset = Math.max(0, state.romBytes.length - 1);
  const aligned = Math.max(0, Math.min(state.hexOffset, maxOffset)) & ~0x0f;
  state.hexOffset = aligned;
  jumpInput.value = formatHex(aligned, 6);

  const end = Math.min(state.romBytes.length, aligned + HEX_PAGE_SIZE);
  const lines: string[] = [];
  for (let rowOff = aligned; rowOff < end; rowOff += 16) {
    const hexParts: string[] = [];
    let ascii = "";
    for (let i = 0; i < 16; i++) {
      if (rowOff + i < end) {
        const b = state.romBytes[rowOff + i];
        hexParts.push(b.toString(16).toUpperCase().padStart(2, "0"));
        ascii += b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : ".";
      } else {
        hexParts.push("  ");
        ascii += " ";
      }
      if (i === 7) hexParts.push("");
    }
    lines.push(`${formatHex(rowOff, 8)}  ${hexParts.join(" ")}  |${ascii}|`);
  }
  pre.textContent = lines.join("\n");
}

function jumpToOffset(offset: number): void {
  if (!state.romBytes) return;
  // Normalize GBA Wait State 0 bus address (0x08xxxxxx) to ROM file offset
  let normalized = offset >>> 0;
  if (normalized >= 0x08000000 && normalized < 0x0a000000) {
    normalized = normalized - 0x08000000;
  }
  state.hexOffset = Math.max(0, Math.min(normalized, Math.max(0, state.romBytes.length - 1)));
  switchTab("assets");
  renderHexInspector();
  byId<HTMLElement>("hex-inspector-card").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

// ---------------------------------------------------------------------------
// ROM Loading, Cross-ROM Reset & Tab 1: ROM Inspector & Tools
// ---------------------------------------------------------------------------

function resetAudioState(): void {
  state.audioDiscoveredForSha256 = null;
  state.audioDiscovery = null;
  state.selectedAudioTrackIndex = null;
  state.audioMuteBits = 0;
  state.audioSoloChannel = null;
  state.audioWavBytes = null;
  if (state.audioBlobUrl) {
    URL.revokeObjectURL(state.audioBlobUrl);
    state.audioBlobUrl = null;
  }
  const player = byId<HTMLAudioElement>("audio-bgm-player");
  player.pause();
  player.removeAttribute("src");
  player.load();
  setNotice("audio-notice", "clear");
  resetAssetAudioPreview();
  renderAudioPanel();
}

function resetAssetAudioPreview(): void {
  state.assetAudioWavBytes = null;
  if (state.assetAudioBlobUrl) {
    URL.revokeObjectURL(state.assetAudioBlobUrl);
    state.assetAudioBlobUrl = null;
  }
  const player = document.getElementById("asset-audio-player") as HTMLAudioElement | null;
  if (player) {
    player.pause();
    player.removeAttribute("src");
    player.load();
  }
  const dlBtn = document.getElementById("asset-audio-download-btn") as HTMLButtonElement | null;
  if (dlBtn) dlBtn.disabled = true;
  const metaEl = document.getElementById("asset-audio-meta");
  if (metaEl) metaEl.textContent = "";
  setNotice("asset-audio-notice", "clear");
}

let sjisDecoder: TextDecoder | null = null;
function decodeSjisHex(hex: string | undefined, fallbackText: string): string {
  if (!hex) return fallbackText;
  try {
    if (!sjisDecoder) {
      sjisDecoder = new TextDecoder("shift-jis", { fatal: false });
    }
    const len = hex.length / 2;
    const bytes = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
    }
    return sjisDecoder.decode(bytes);
  } catch {
    return fallbackText;
  }
}

function renderBundledDataSchemaOptions(): void {
  const select = byId<HTMLSelectElement>("bundled-schema-select");
  const loadBtn = byId<HTMLButtonElement>("bundled-schema-load-btn");
  if (!state.bundledDataSchemas.length) {
    select.innerHTML = `<option value="">(No bundled schemas)</option>`;
    loadBtn.disabled = true;
    return;
  }

  const loadedCode = state.romInspection?.header.game_code?.trim().toUpperCase() ?? "";
  const prevValue = select.value;
  const matching = loadedCode
    ? state.bundledDataSchemas.filter((s) => s.game_code.toUpperCase() === loadedCode)
    : [];
  const others = loadedCode
    ? state.bundledDataSchemas.filter((s) => s.game_code.toUpperCase() !== loadedCode)
    : state.bundledDataSchemas;

  const formatOption = (s: BundledDataSchemaSummary, isMatch: boolean): string => {
    const prefix = isMatch ? "★ [MATCH] " : "";
    const label = `${prefix}[${s.game_code} v${s.revision}] ${s.game_title} — ${s.table_name} (${s.rows} rows, ${s.stride}B @ ${s.rom_offset_hex})`;
    return `<option value="${escapeHtml(s.id)}" data-game-code="${escapeHtml(s.game_code)}"${isMatch ? ' data-rom-match="true"' : ""}>${escapeHtml(label)}</option>`;
  };

  if (matching.length > 0) {
    select.innerHTML =
      `<optgroup label="Matching Loaded ROM (${escapeHtml(loadedCode)})">` +
      matching.map((s) => formatOption(s, true)).join("") +
      `</optgroup>` +
      `<optgroup label="Other Flagship Schemas">` +
      others.map((s) => formatOption(s, false)).join("") +
      `</optgroup>`;
    select.value = matching[0].id;
  } else {
    select.innerHTML = others.map((s) => formatOption(s, false)).join("");
    if (prevValue && state.bundledDataSchemas.some((s) => s.id === prevValue)) {
      select.value = prevValue;
    } else {
      select.value = state.bundledDataSchemas[0].id;
    }
  }
  loadBtn.disabled = false;
}

function renderJpegPreviewToCanvas(
  romBytes: Uint8Array,
  offset: number,
  size: number,
  inspected: StudioAssetInspection,
  infoEl: HTMLElement,
): void {
  const canvas = byId<HTMLCanvasElement>("asset-preview-canvas");
  try {
    const stdJpeg = normalizeJpegJfif(romBytes, offset, size);
    const blob = new Blob([stdJpeg.slice().buffer], { type: "image/jpeg" });
    infoEl.textContent = `${inspected.summary} | Standard JPEG ${stdJpeg.length.toLocaleString()} B`;
    if (typeof createImageBitmap === "function") {
      void createImageBitmap(blob)
        .then((bmp) => {
          const z = Math.max(1, state.zoom);
          canvas.width = bmp.width * z;
          canvas.height = bmp.height * z;
          const ctx = canvas.getContext("2d");
          if (ctx) {
            ctx.imageSmoothingEnabled = false;
            ctx.clearRect(0, 0, canvas.width, canvas.height);
            ctx.drawImage(bmp, 0, 0, canvas.width, canvas.height);
          }
          bmp.close();
          infoEl.textContent = `${inspected.summary} | Preview ${bmp.width}x${bmp.height}px (${z}x)`;
        })
        .catch(() => {
          canvas.width = 1;
          canvas.height = 1;
          infoEl.textContent = `${inspected.summary} (normalized JPEG ${stdJpeg.length.toLocaleString()} B)`;
        });
    } else {
      canvas.width = 1;
      canvas.height = 1;
    }
  } catch (err) {
    canvas.width = 1;
    canvas.height = 1;
    infoEl.textContent = `${inspected.summary} (JPEG normalize failed: ${String(err)})`;
  }
}

function renderAssetArchiveInspector(entry: AssetEntry): StudioAssetInspection | null {
  const panel = byId<HTMLElement>("asset-archive-panel");
  const summaryEl = byId<HTMLElement>("asset-archive-summary");
  const badgesEl = byId<HTMLElement>("asset-archive-badges");
  const thead = byId<HTMLElement>("asset-archive-thead");
  const tbody = byId<HTMLElement>("asset-archive-tbody");

  if (!state.romBytes || entry.offset === undefined) {
    panel.style.display = "none";
    return null;
  }

  const fmt = getEffectiveInnerFormat(entry) || (entry.format_id ?? "");
  panel.style.display = "block";
  setNotice("asset-archive-notice", "clear");

  try {
    const res = inspectStudioAsset(state.romBytes, entry.offset, entry.size, fmt);
    summaryEl.textContent = res.summary;
    badgesEl.innerHTML = [
      `<span class="badge badge-info">${escapeHtml(res.format_id)}</span>`,
      `<span class="badge">${res.entry_count.toLocaleString()} ${res.kind === "text_table" ? "strings" : "entries"}</span>`,
      res.truncated ? `<span class="badge badge-warn">Showing first 512</span>` : "",
    ]
      .filter(Boolean)
      .join("");

    if (res.kind === "text_table" && Array.isArray(res.strings)) {
      const isSjis = res.format_id === "text.sjis-table";
      thead.innerHTML = `<tr><th>#</th><th>Offset</th><th>Len</th><th>Decoded Text</th></tr>`;
      tbody.innerHTML = res.strings
        .map((s) => {
          const decoded = isSjis ? decodeSjisHex(s.bytes_hex, s.text) : s.text;
          return `<tr data-jump-offset="${s.offset}" style="cursor:pointer;">
            <td class="mono">${s.index}</td>
            <td class="mono">${escapeHtml(s.offset_hex)}</td>
            <td class="mono">${s.byte_len} B</td>
            <td class="mono" style="white-space:pre-wrap;word-break:break-word;">${escapeHtml(decoded)}</td>
          </tr>`;
        })
        .join("");
    } else if (Array.isArray(res.entries)) {
      thead.innerHTML = `<tr><th>#</th><th>Name / Value</th><th>Offset</th><th>Size</th><th>Kind / Detail</th></tr>`;
      tbody.innerHTML = res.entries
        .map(
          (e) => `<tr data-jump-offset="${e.offset}" style="cursor:pointer;">
            <td class="mono">${e.index}</td>
            <td class="mono">${escapeHtml(e.name)}</td>
            <td class="mono">${escapeHtml(e.offset_hex)}</td>
            <td class="mono">${e.size.toLocaleString()}</td>
            <td><span class="badge">${escapeHtml(e.kind)}</span> <span class="muted mono">${escapeHtml(e.detail ?? "")}</span></td>
          </tr>`,
        )
        .join("");
    } else {
      thead.innerHTML = "";
      tbody.innerHTML = `<tr><td class="muted">No sub-entries decoded.</td></tr>`;
    }

    tbody.querySelectorAll<HTMLTableRowElement>("tr[data-jump-offset]").forEach((tr) => {
      tr.addEventListener("click", () => {
        const off = Number(tr.dataset.jumpOffset);
        if (Number.isFinite(off) && off >= 0) {
          jumpToOffset(off);
        }
      });
    });

    return res;
  } catch (err) {
    summaryEl.textContent = "Inspection failed";
    badgesEl.innerHTML = `<span class="badge badge-err">${escapeHtml(fmt)}</span>`;
    thead.innerHTML = "";
    tbody.innerHTML = "";
    setNotice("asset-archive-notice", "err", `Archive/table inspection failed: ${String(err)}`);
    return null;
  }
}

function renderAssetAudioPreview(entry: AssetEntry): void {
  const panel = byId<HTMLElement>("asset-audio-panel");
  const metaEl = byId<HTMLElement>("asset-audio-meta");
  const player = byId<HTMLAudioElement>("asset-audio-player");
  const dlBtn = byId<HTMLButtonElement>("asset-audio-download-btn");

  resetAssetAudioPreview();
  if (!state.romBytes || entry.offset === undefined) {
    panel.style.display = "none";
    return;
  }

  panel.style.display = "block";
  const fmt = getEffectiveInnerFormat(entry) || (entry.format_id ?? "audio.pcm-s8");
  const rateParam =
    typeof entry.mapping?.params?.sample_rate === "number"
      ? Math.max(0, Math.floor(entry.mapping.params.sample_rate))
      : 0;

  try {
    const out = previewAudioAssetWav(state.romBytes, entry.offset, entry.size, fmt, rateParam);
    state.assetAudioWavBytes = out.wav;
    const blob = new Blob([out.wav.slice().buffer], { type: "audio/wav" });
    state.assetAudioBlobUrl = URL.createObjectURL(blob);
    player.src = state.assetAudioBlobUrl;
    dlBtn.disabled = false;
    const durSec = (out.duration_ms / 1000).toFixed(2);
    metaEl.textContent = `${out.encoding} • ${out.sample_rate} Hz • ${out.channels}ch • ${out.sample_count.toLocaleString()} samples (${durSec}s)`;
    setNotice("asset-audio-notice", "clear");
  } catch (err) {
    metaEl.textContent = "Audio decode failed";
    setNotice("asset-audio-notice", "err", `Audio preview failed: ${String(err)}`);
  }
}

function clearRomState(): void {
  state.romBytes = null;
  state.romName = "";
  state.romInspection = null;
  state.assetMap = null;
  state.assetDomain = "all";
  state.assetSearch = "";
  state.selectedAssetId = null;
  state.selectedPaletteId = "";
  state.subPaletteIndex = 0;
  state.subPaletteCount = 1;
  state.tilesPerRow = 0;
  state.replaceFileBytes = null;
  state.replaceFileName = "";
  state.selectedTilesetId = "";
  state.hexOffset = 0;
  state.tableScan = null;
  state.selectedTable = null;
  state.activeSchemaJson = "";
  state.activeCsvText = "";
  state.modQueue = [];

  if (!state.savBytes) {
    state.selectedSaveGameCode = state.saveDefs[0]?.game_code ?? "";
    renderSaveDefinitionOptions();
  }

  byId<HTMLInputElement>("rom-file-input").value = "";
  byId<HTMLInputElement>("asset-search-input").value = "";
  byId<HTMLTextAreaElement>("table-schema-textarea").value = "";
  byId<HTMLTextAreaElement>("table-csv-textarea").value = "";
  byId<HTMLButtonElement>("table-download-schema-btn").disabled = true;
  byId<HTMLButtonElement>("table-decode-csv-btn").disabled = true;
  byId<HTMLButtonElement>("table-patch-csv-btn").disabled = true;

  setNotice("inspector-notice", "clear");
  setNotice("expand-notice", "clear");
  setNotice("cnes-notice", "clear");
  setNotice("asset-notice", "clear");
  setNotice("asset-action-notice", "clear");
  setNotice("table-notice", "clear");
  setNotice("table-csv-notice", "clear");
  setNotice("mod-studio-notice", "clear");

  resetAudioState();
  renderInspector();
  renderAssetBrowser();
  renderAssetPreview();
  renderHexInspector();
  renderTablesList();
  renderBundledDataSchemaOptions();
  renderModStudio();
  updateStatusBar();
}

function loadRomBytes(bytes: Uint8Array, name: string): void {
  state.romBytes = bytes;
  state.romName = name;
  state.assetMap = null;
  state.assetDomain = "all";
  state.assetSearch = "";
  state.selectedAssetId = null;
  state.selectedPaletteId = "";
  state.subPaletteIndex = 0;
  state.replaceFileBytes = null;
  state.replaceFileName = "";
  state.selectedTilesetId = "";
  state.hexOffset = 0;
  state.tableScan = null;
  state.selectedTable = null;
  state.activeSchemaJson = "";
  state.activeCsvText = "";
  state.modQueue = [];

  byId<HTMLInputElement>("asset-search-input").value = "";
  byId<HTMLTextAreaElement>("table-schema-textarea").value = "";
  byId<HTMLTextAreaElement>("table-csv-textarea").value = "";
  byId<HTMLButtonElement>("table-download-schema-btn").disabled = true;
  byId<HTMLButtonElement>("table-decode-csv-btn").disabled = true;
  byId<HTMLButtonElement>("table-patch-csv-btn").disabled = true;

  setNotice("inspector-notice", "clear");
  setNotice("asset-notice", "clear");
  setNotice("asset-action-notice", "clear");
  setNotice("table-notice", "clear");
  setNotice("table-csv-notice", "clear");
  setNotice("mod-studio-notice", "clear");

  resetAudioState();

  try {
    state.romInspection = inspectRom(bytes);
    renderInspector();
    // Auto-select matching save definition if present
    const code = state.romInspection.header.game_code;
    if (code && state.saveDefs.some((d) => d.game_code === code)) {
      state.selectedSaveGameCode = code;
      renderSaveDefinitionOptions();
    } else if (!state.savBytes) {
      state.selectedSaveGameCode = state.saveDefs[0]?.game_code ?? "";
      renderSaveDefinitionOptions();
    }
    // Reset asset, hex, table, and mod views
    renderAssetBrowser();
    renderAssetPreview();
    renderHexInspector();
    renderTablesList();
    renderBundledDataSchemaOptions();
    renderModStudio();
    updateStatusBar();

    // Load persisted IndexedDB mod queue for this ROM SHA-256
    const romSha = state.romInspection.sha256;
    void loadModProject(romSha)
      .then((proj) => {
        if (state.romInspection?.sha256 !== romSha) return;
        state.modQueue = proj ? proj.entries : [];
        renderModStudio();
      })
      .catch(() => {
        // IndexedDB unavailable in private mode; keep in-memory queue
      });

    // If user is currently on the Audio tab, trigger lazy discovery immediately
    if (state.activeTab === "audio") {
      runAudioDiscovery();
    }
  } catch (err) {
    clearRomState();
    setNotice("inspector-notice", "err", `ROM inspect failed for "${name}": ${String(err)}`);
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
          .map(
            (p) =>
              `<span class="badge badge-warn" style="margin-right:6px;">${escapeHtml(typeof p === "string" ? p : JSON.stringify(p))}</span>`,
          )
          .join("")
      : '<span class="muted">None detected</span>';

  const tagsHtml =
    info.sdk_save_tags.length > 0
      ? info.sdk_save_tags
          .map(
            (t) =>
              `<span class="badge badge-ok" style="margin-right:6px;">${escapeHtml(t.tag)} @ ${escapeHtml(t.offset_hex)}</span>`,
          )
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

function getTilesetEntries(): AssetEntry[] {
  if (!state.assetMap) return [];
  return state.assetMap.entries.filter((e) => classifyAssetDomain(e) === "images");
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

function renderTilesetDropdown(): void {
  const select = byId<HTMLSelectElement>("tilemap-tileset-select");
  const tilesets = getTilesetEntries();
  if (!state.selectedTilesetId && tilesets.length > 0) {
    state.selectedTilesetId = tilesets[0].id;
  }
  const options = ['<option value="">Select Tileset...</option>'];
  for (const t of tilesets) {
    const off = t.offset !== undefined ? formatHex(t.offset) : "?";
    options.push(
      `<option value="${escapeHtml(t.id)}" ${t.id === state.selectedTilesetId ? "selected" : ""}>${escapeHtml(t.id)} (${off}, ${t.size} B)</option>`,
    );
  }
  select.innerHTML = options.join("");
}

function updateSubPaletteOptions(paletteBytes: Uint8Array): void {
  const count = Math.max(1, Math.floor(paletteBytes.length / 32));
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

const TILES_PER_ROW_PRESETS = new Set(["0", "1", "2", "4", "8", "12", "16", "24", "32"]);

function syncTilesPerRowControls(value: number): void {
  const select = byId<HTMLSelectElement>("tiles-per-row-select");
  const customInput = byId<HTMLInputElement>("tiles-per-row-custom");
  const clamped = value <= 0 ? 0 : Math.min(256, Math.max(1, Math.floor(value)));
  state.tilesPerRow = clamped;
  const asStr = String(clamped);
  if (TILES_PER_ROW_PRESETS.has(asStr)) {
    select.value = asStr;
    customInput.value = clamped === 0 ? "" : asStr;
  } else {
    select.value = "custom";
    customInput.value = asStr;
  }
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
  renderTilesetDropdown();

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
    syncTilesPerRowControls(inferredW ?? 0);
    renderPaletteDropdown();
    renderTilesetDropdown();

    if (entry.offset !== undefined) {
      state.hexOffset = entry.offset;
      renderHexInspector();
    }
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

function renderCompositeTilemapPreview(): void {
  const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId) ?? null;
  if (!entry || !state.romBytes || entry.offset === undefined) return;
  const tileset = state.assetMap?.entries.find((e) => e.id === state.selectedTilesetId) ?? null;
  if (!tileset || tileset.offset === undefined) {
    setNotice("asset-action-notice", "err", "Select a tileset asset to render composite tilemap.");
    return;
  }
  const infoEl = byId<HTMLElement>("asset-preview-info");
  try {
    const palBytes = getSelectedPaletteBytes();
    updateSubPaletteOptions(palBytes);
    const out = renderTilemapComposite(
      state.romBytes,
      entry.offset,
      entry.size,
      resolveWasmFormatString(entry),
      tileset.offset,
      tileset.size,
      resolveWasmFormatString(tileset),
      palBytes,
      state.subPaletteIndex,
      state.tilemapWidthTiles,
      state.tilemapIs8bpp,
    );
    drawRgbaToCanvas(out.rgba, out.width, out.height, state.zoom);
    infoEl.textContent = `Composite Tilemap ${out.width}x${out.height}px (${state.zoom}x) | map=${entry.id} + tiles=${tileset.id} | width=${state.tilemapWidthTiles} tiles | ${state.tilemapIs8bpp ? "8bpp" : "4bpp"}`;
    setNotice("asset-action-notice", "clear");
  } catch (err) {
    setNotice("asset-action-notice", "err", `Composite render failed: ${String(err)}`);
  }
}

function renderAssetPreview(): void {
  const metaEl = byId<HTMLElement>("asset-selected-meta");
  const infoEl = byId<HTMLElement>("asset-preview-info");
  const extractBtn = byId<HTMLButtonElement>("asset-extract-btn");
  const replaceBtn = byId<HTMLButtonElement>("asset-replace-btn");
  const diffBtn = byId<HTMLButtonElement>("asset-replace-diff-btn");
  const queueBtn = byId<HTMLButtonElement>("asset-queue-mod-btn");
  const canvas = byId<HTMLCanvasElement>("asset-preview-canvas");
  const tilemapControls = byId<HTMLElement>("tilemap-composite-controls");
  const schemaPanel = byId<HTMLElement>("schema-editor-panel");
  const audioPanel = byId<HTMLElement>("asset-audio-panel");
  const archivePanel = byId<HTMLElement>("asset-archive-panel");

  const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId) ?? null;
  if (!entry || !state.romBytes || entry.offset === undefined) {
    metaEl.textContent = "No asset selected";
    infoEl.textContent = "";
    extractBtn.disabled = true;
    replaceBtn.disabled = true;
    diffBtn.disabled = true;
    queueBtn.disabled = true;
    tilemapControls.style.display = "none";
    schemaPanel.style.display = "none";
    audioPanel.style.display = "none";
    archivePanel.style.display = "none";
    resetAssetAudioPreview();
    canvas.width = 1;
    canvas.height = 1;
    return;
  }

  metaEl.textContent = `${entry.id} @ ${formatHex(entry.offset)} (${entry.size} B)`;
  extractBtn.disabled = false;
  const hasReplacement = Boolean(state.replaceFileBytes);
  replaceBtn.disabled = !hasReplacement;
  diffBtn.disabled = !hasReplacement;
  queueBtn.disabled = !hasReplacement;

  const domain = classifyAssetDomain(entry);
  const wasmFmt = resolveWasmFormatString(entry);
  tilemapControls.style.display = domain === "tilemaps" ? "flex" : "none";

  // Hide v2 panels by default unless matched below
  audioPanel.style.display = "none";
  archivePanel.style.display = "none";
  resetAssetAudioPreview();

  // Inline gba.data.schema JSON Editor
  if (isSchemaAssetEntry(entry)) {
    schemaPanel.style.display = "block";
    try {
      const schemaStr = JSON.stringify(resolveEntrySchema(entry));
      const decoded = previewSchemaAsset(state.romBytes, entry.offset, entry.size, schemaStr);
      byId<HTMLTextAreaElement>("schema-editor-textarea").value = JSON.stringify(decoded, null, 2);
      infoEl.textContent = `gba.data.schema (${decoded.schema_id}, ${decoded.claimed_bytes} claimed B)`;
      canvas.width = 1;
      canvas.height = 1;
      setNotice("asset-action-notice", "clear");
    } catch (err) {
      infoEl.textContent = `Schema decode failed: ${String(err)}`;
      setNotice("asset-action-notice", "err", `Schema preview failed: ${String(err)}`);
    }
    return;
  } else {
    schemaPanel.style.display = "none";
  }

  // Inline Audio Preview Panel (Wave-8/9/10/11 PCM/GSM/Krawall/GAX/EngineSW/M4A/FullFat)
  if (isAudioAssetEntry(entry)) {
    canvas.width = 1;
    canvas.height = 1;
    renderAssetAudioPreview(entry);
    if (isInspectableStudioOrTableEntry(entry)) {
      const inspected = renderAssetArchiveInspector(entry);
      infoEl.textContent = inspected
        ? inspected.summary
        : `AUDIO (${entry.format_id ?? "raw-audio"}, ${entry.size.toLocaleString()} B)`;
    } else {
      infoEl.textContent = `AUDIO (${entry.format_id ?? "raw-audio"}, ${entry.size.toLocaleString()} B)`;
    }
    setNotice("asset-action-notice", "clear");
    return;
  }

  // Inline Wave-8/9/10/11 Studio Archive / Pointer Table / Text Table / JPEG Inspector
  if (isInspectableStudioOrTableEntry(entry)) {
    const inspected = renderAssetArchiveInspector(entry);
    if (inspected && hasStudioVisualPreview(entry) && inspected.has_visual_preview) {
      if (inspected.format_id === "gfx.jpeg-jfif") {
        renderJpegPreviewToCanvas(state.romBytes, entry.offset, entry.size, inspected, infoEl);
      } else {
        try {
          const palBytes = getSelectedPaletteBytes();
          updateSubPaletteOptions(palBytes);
          const out = previewAssetRgba(
            state.romBytes,
            entry.offset,
            entry.size,
            inspected.format_id,
            palBytes,
            state.subPaletteIndex,
            state.tilesPerRow,
          );
          drawRgbaToCanvas(out.rgba, out.width, out.height, state.zoom);
          infoEl.textContent = `${inspected.summary} | Preview ${out.width}x${out.height}px (${state.zoom}x)`;
        } catch (err) {
          canvas.width = 1;
          canvas.height = 1;
          infoEl.textContent = `${inspected.summary} (visual preview unavailable: ${String(err)})`;
        }
      }
    } else {
      canvas.width = 1;
      canvas.height = 1;
      infoEl.textContent = inspected
        ? inspected.summary
        : `Inspection unavailable for ${entry.format_id ?? entry.id}`;
    }
    setNotice("asset-action-notice", "clear");
    return;
  }

  try {
    if (domain === "palettes") {
      const palOut = previewPaletteRgba(state.romBytes, entry.offset, entry.size, wasmFmt);
      drawRgbaToCanvas(palOut.rgba, palOut.width, palOut.height, state.zoom);
      infoEl.textContent = `Palette: ${palOut.count} colors (${palOut.sub_palettes} sub-palettes), ${palOut.width}x${palOut.height}px`;
      setNotice("asset-action-notice", "clear");
    } else if (domain === "tilemaps") {
      if (state.selectedTilesetId) {
        renderCompositeTilemapPreview();
      } else {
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
        infoEl.textContent = `Raw Tilemap View ${out.width}x${out.height}px — select a Tileset above and click Render Composite.`;
      }
    } else if (domain === "images") {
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
// Tab 3: Save Editor (Safety Polish + Constraint-Aware Inputs)
// ---------------------------------------------------------------------------

function isBlankSaveBuffer(bytes: Uint8Array): boolean {
  if (bytes.length === 0) return true;
  let allZero = true;
  let allFF = true;
  for (let i = 0; i < bytes.length; i++) {
    if (bytes[i] !== 0x00) allZero = false;
    if (bytes[i] !== 0xff) allFF = false;
    if (!allZero && !allFF) return false;
  }
  return allZero || allFF;
}

interface FieldInputMeta {
  isNumeric: boolean;
  isBytes: boolean;
  min?: number;
  max?: number;
}

function getFieldInputMeta(f: SaveFieldEntry): FieldInputMeta {
  const ftStr = (
    typeof f.field_type === "string" ? f.field_type : JSON.stringify(f.field_type)
  ).toLowerCase();
  const isBytes = ftStr.includes("bytes") || ftStr.includes("opaque");
  const isString = ftStr.includes("string") || ftStr.includes("text");
  const isNumeric =
    !isBytes &&
    !isString &&
    (ftStr.includes("u8") ||
      ftStr.includes("u16") ||
      ftStr.includes("u32") ||
      ftStr.includes("i8") ||
      ftStr.includes("i16") ||
      ftStr.includes("i32") ||
      ftStr.includes("int") ||
      ftStr.includes("uint"));

  let min: number | undefined;
  let max: number | undefined;
  if (isNumeric) {
    if (ftStr.includes("u8")) {
      min = 0;
      max = 255;
    } else if (ftStr.includes("u16")) {
      min = 0;
      max = 65535;
    } else if (ftStr.includes("u32")) {
      min = 0;
      max = 4294967295;
    } else if (ftStr.includes("i8")) {
      min = -128;
      max = 127;
    } else if (ftStr.includes("i16")) {
      min = -32768;
      max = 32767;
    } else if (ftStr.includes("i32")) {
      min = -2147483648;
      max = 2147483647;
    }
  }

  if (f.constraint && typeof f.constraint === "object") {
    const c = f.constraint as Record<string, unknown>;
    if (typeof c.min === "number" && Number.isFinite(c.min)) min = c.min;
    if (typeof c.max === "number" && Number.isFinite(c.max)) max = c.max;
    if (typeof c.minimum === "number" && Number.isFinite(c.minimum)) min = c.minimum;
    if (typeof c.maximum === "number" && Number.isFinite(c.maximum)) max = c.maximum;
    if (c.Range && typeof c.Range === "object") {
      const r = c.Range as Record<string, unknown>;
      if (typeof r.min === "number" && Number.isFinite(r.min)) min = r.min;
      if (typeof r.max === "number" && Number.isFinite(r.max)) max = r.max;
    }
  }

  return { isNumeric, isBytes, min, max };
}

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
    setNotice("save-notice", "err", `Inspect save failed: ${String(err)}`);
  }
}

function formatFieldValueForInput(val: unknown): string {
  if (val === null || val === undefined) return "";
  if (typeof val === "number") {
    return Number.isFinite(val) ? String(val) : "0";
  }
  if (typeof val === "object") {
    if (Array.isArray(val)) {
      return val
        .map((b) => {
          const n = Number(b);
          return (Number.isFinite(n) ? n & 0xff : 0).toString(16).toUpperCase().padStart(2, "0");
        })
        .join("");
    }
    const rec = val as Record<string, unknown>;
    if (typeof rec.kind === "string" && "value" in rec) {
      const inner = rec.value;
      if (Array.isArray(inner)) {
        return inner
          .map((b) => {
            const n = Number(b);
            return (Number.isFinite(n) ? n & 0xff : 0).toString(16).toUpperCase().padStart(2, "0");
          })
          .join("");
      }
      if (typeof inner === "number") {
        return Number.isFinite(inner) ? String(inner) : "0";
      }
      if (typeof inner === "string" || typeof inner === "boolean") {
        return String(inner);
      }
    }
    const keys = Object.keys(rec);
    if (keys.length === 1) {
      const inner = rec[keys[0]];
      if (Array.isArray(inner) && keys[0].toLowerCase().includes("byte")) {
        return inner
          .map((b) => {
            const n = Number(b);
            return (Number.isFinite(n) ? n & 0xff : 0).toString(16).toUpperCase().padStart(2, "0");
          })
          .join("");
      }
      if (typeof inner === "number") {
        return Number.isFinite(inner) ? String(inner) : "0";
      }
      if (typeof inner === "string" || typeof inner === "boolean") {
        return String(inner);
      }
    }
    if (typeof rec.raw === "number" && Number.isFinite(rec.raw)) {
      return String(rec.raw);
    }
    return JSON.stringify(val);
  }
  return String(val);
}

function parseAndValidateFieldEdit(raw: string, spec: SaveFieldEntry): unknown {
  const s = raw.trim();
  const meta = getFieldInputMeta(spec);

  if (meta.isBytes) {
    const cleaned = s.replace(/^(0x|hex:)/i, "").replace(/[\s:_-]+/g, "");
    if (cleaned.length === 0 || cleaned.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(cleaned)) {
      throw new Error(`Invalid hex value for bytes field "${spec.name}": "${raw}"`);
    }
    return cleaned;
  }

  if (meta.isNumeric) {
    if (!/^-?\d+$/.test(s) && !/^0x[0-9a-f]+$/i.test(s)) {
      throw new Error(`Field "${spec.name}" expects an integer value, got "${raw}"`);
    }
    const n = /^0x/i.test(s) ? parseInt(s, 16) : Number(s);
    if (!Number.isSafeInteger(n)) {
      throw new Error(`Field "${spec.name}" value "${raw}" is not a valid integer`);
    }
    if (meta.min !== undefined && n < meta.min) {
      throw new Error(`Field "${spec.name}" value ${n} is below minimum ${meta.min}`);
    }
    if (meta.max !== undefined && n > meta.max) {
      throw new Error(`Field "${spec.name}" value ${n} exceeds maximum ${meta.max}`);
    }
    return n;
  }

  const ft = (
    typeof spec.field_type === "string" ? spec.field_type : JSON.stringify(spec.field_type)
  ).toLowerCase();
  if (ft.includes("string") || ft.includes("text")) {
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
  const clearBtn = byId<HTMLButtonElement>("save-clear-btn");

  const info = state.savInspection;
  if (!info) {
    badgesEl.innerHTML = "";
    countEl.textContent = "0 fields";
    tbody.innerHTML = `<tr><td colspan="6" class="muted">Select a game definition and upload a .sav file to inspect &amp; edit fields.</td></tr>`;
    fixBtn.disabled = true;
    applyBtn.disabled = true;
    clearBtn.disabled = !state.savBytes;
    return;
  }

  fixBtn.disabled = false;
  applyBtn.disabled = false;
  clearBtn.disabled = false;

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
      const safeVal = valStr === "NaN" ? "0" : valStr;
      const typeStr = typeof f.field_type === "string" ? f.field_type : JSON.stringify(f.field_type);
      const meta = getFieldInputMeta(f);
      const inputType = meta.isNumeric ? "number" : "text";
      const minAttr = meta.min !== undefined ? ` min="${meta.min}"` : "";
      const maxAttr = meta.max !== undefined ? ` max="${meta.max}"` : "";
      const stepAttr = meta.isNumeric ? ' step="1"' : "";
      const placeholder = meta.isBytes ? ' placeholder="HEX bytes e.g. 0A1B"' : "";
      return `
        <tr>
          <td class="mono">${escapeHtml(f.name)}</td>
          <td class="mono">${formatHex(f.offset, 4)}</td>
          <td class="mono">${f.size} B</td>
          <td class="mono muted">${escapeHtml(typeStr)}</td>
          <td class="mono muted">${escapeHtml(f.copy_group ?? "—")}</td>
          <td>
            <input
              type="${inputType}"${stepAttr}${minAttr}${maxAttr}${placeholder}
              class="mono save-field-input"
              data-field-name="${escapeHtml(f.name)}"
              data-testid="save-field-${escapeHtml(f.name)}"
              value="${escapeHtml(safeVal)}"
              style="width:100%;min-width:120px;"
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
// Tab 4: Data Tables & Schema CSV (with jumpToOffset)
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
    const targetBus = (0x08000000 + pt.min_target_offset) >>> 0;
    rows.push(`
      <tr>
        <td><span class="badge badge-info">pointer</span></td>
        <td class="mono">
          <button class="jump-offset-btn" data-jump-offset="${pt.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${escapeHtml(pt.offset_hex)}</button>
        </td>
        <td class="mono">${pt.entries}</td>
        <td class="mono">4 B</td>
        <td class="mono muted">
          align4=${pt.aligned4_percent}% →
          <button class="jump-offset-btn" data-jump-offset="${targetBus}" data-testid="table-jump-target" title="Jump to pointer target in Hex Inspector">${formatHex(targetBus, 8)}</button>
        </td>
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
        <td class="mono">
          <button class="jump-offset-btn" data-jump-offset="${rt.offset}" data-testid="table-jump-offset" title="Jump to table in Hex Inspector">${escapeHtml(rt.offset_hex)}</button>
        </td>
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

  tbody.querySelectorAll<HTMLButtonElement>(".jump-offset-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const off = Number(btn.dataset.jumpOffset);
      if (Number.isFinite(off)) jumpToOffset(off);
    });
  });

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
        setNotice(
          "table-csv-notice",
          "ok",
          `Exported ${kind} table schema at ${formatHex(offset)} (${count} entries).`,
        );
      } catch (err) {
        setNotice("table-csv-notice", "err", `Export schema failed: ${String(err)}`);
      }
    });
  });
}

// ---------------------------------------------------------------------------
// Tab 5: IndexedDB Multi-Asset Mod Studio
// ---------------------------------------------------------------------------

function buildCurrentModProjectDoc(): ModProjectDoc {
  return {
    schema: "gbakit.mod-project/1",
    romSha256: state.romInspection?.sha256 ?? "",
    romTitle: state.romInspection?.header.title ?? "",
    romGameCode: state.romInspection?.header.game_code ?? "",
    entries: [...state.modQueue],
    updatedAt: new Date().toISOString(),
  };
}

async function persistModQueue(): Promise<void> {
  if (!state.romInspection?.sha256) return;
  try {
    if (state.modQueue.length === 0) {
      await clearModProject(state.romInspection.sha256);
    } else {
      await saveModProject(buildCurrentModProjectDoc());
    }
  } catch {
    // Ignore IndexedDB quota/private-mode errors gracefully
  }
}

function enqueueModEntry(entry: QueuedModEntry): void {
  const existingIdx = state.modQueue.findIndex((e) => e.id === entry.id);
  if (existingIdx >= 0) {
    state.modQueue[existingIdx] = entry;
  } else {
    state.modQueue.push(entry);
  }
  renderModStudio();
  void persistModQueue();
}

function renderModStudio(): void {
  const countEl = byId<HTMLElement>("mod-studio-count");
  const tbody = byId<HTMLTableSectionElement>("mod-studio-body");
  const hasEntries = state.modQueue.length > 0;
  const hasRom = Boolean(state.romBytes && state.romInspection);

  countEl.textContent = `${state.modQueue.length} queued`;
  byId<HTMLButtonElement>("mod-export-json-btn").disabled = !hasEntries || !hasRom;
  byId<HTMLButtonElement>("mod-clear-btn").disabled = !hasEntries;
  byId<HTMLButtonElement>("mod-build-patch-btn").disabled = !hasEntries || !hasRom;
  byId<HTMLButtonElement>("mod-build-rom-btn").disabled = !hasEntries || !hasRom;

  if (!hasEntries) {
    tbody.innerHTML = `<tr><td colspan="6" class="muted">No queued mods for this ROM. Queue edits from Asset Browser or import a .gbakit-mod.json file.</td></tr>`;
    return;
  }

  tbody.innerHTML = state.modQueue
    .map(
      (m) => `
      <tr data-mod-id="${escapeHtml(m.id)}">
        <td class="mono">${escapeHtml(m.id)}</td>
        <td><span class="badge ${m.kind === "schema-json" ? "badge-ok" : "badge-info"}">${escapeHtml(m.kind)}</span></td>
        <td class="mono">${formatHex(m.offset, 6)}</td>
        <td class="mono">${m.capacity} B</td>
        <td class="mono">${m.allowRelocate ? "yes" : "no"}</td>
        <td>
          <button class="btn btn-sm btn-danger mod-remove-btn" data-mod-id="${escapeHtml(m.id)}">Remove</button>
        </td>
      </tr>
    `,
    )
    .join("");

  tbody.querySelectorAll<HTMLButtonElement>(".mod-remove-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.modId;
      state.modQueue = state.modQueue.filter((m) => m.id !== id);
      renderModStudio();
      void persistModQueue();
    });
  });
}

function buildCombinedModRom(): Uint8Array {
  if (!state.romBytes) throw new Error("No ROM loaded");
  let working: Uint8Array = new Uint8Array(state.romBytes);
  for (const mod of state.modQueue) {
    if (mod.kind === "asset-bytes") {
      if (!mod.bytesBase64) throw new Error(`Mod "${mod.id}" missing bytesBase64`);
      const replacement = base64ToBytes(mod.bytesBase64);
      const res = replaceAssetBytes(working, mod.offset, mod.capacity, replacement, mod.allowRelocate);
      working = res.rom;
    } else if (mod.kind === "schema-json") {
      if (!mod.schemaJson || !mod.editsJson) {
        throw new Error(`Schema mod "${mod.id}" missing schemaJson or editsJson`);
      }
      working = replaceSchemaAsset(working, mod.offset, mod.capacity, mod.schemaJson, mod.editsJson);
    }
  }
  return working;
}

// ---------------------------------------------------------------------------
// Tab 6: Audio / BGM Player (Lazy Discovery + Channel Mute/Solo)
// ---------------------------------------------------------------------------

function computeEffectiveMuteMask(): number {
  if (state.audioSoloChannel !== null) {
    // Mute every channel except the soloed channel
    return ~(1 << state.audioSoloChannel) & 0xff;
  }
  return state.audioMuteBits & 0xff;
}

function runAudioDiscovery(): void {
  if (!state.romBytes || !state.romInspection) return;
  try {
    state.audioDiscovery = discoverSoundTracks(state.romBytes);
    state.audioDiscoveredForSha256 = state.romInspection.sha256;
    state.selectedAudioTrackIndex =
      state.audioDiscovery.tracks.length > 0 ? state.audioDiscovery.tracks[0].index : null;
    renderAudioPanel();
    if (state.audioDiscovery.tracks.length > 0) {
      setNotice(
        "audio-notice",
        "info",
        `Discovered ${state.audioDiscovery.tracks.length} playable track(s). Select a track and click Render Track WAV.`,
      );
    } else {
      setNotice("audio-notice", "info", "No playable M4A songs or DirectSound PCM samples discovered in this ROM.");
    }
  } catch (err) {
    setNotice("audio-notice", "err", `Audio discovery failed: ${String(err)}`);
  }
}

function renderAudioChannelMixer(): void {
  const container = byId<HTMLElement>("audio-channel-mixer");
  const strips: string[] = [];
  for (let ch = 0; ch < 8; ch++) {
    const isMuted = (state.audioMuteBits & (1 << ch)) !== 0;
    const isSolo = state.audioSoloChannel === ch;
    strips.push(`
      <div class="channel-strip">
        <div class="channel-strip-label">Channel ${ch}</div>
        <div class="channel-strip-btns">
          <button class="btn btn-sm ${isMuted ? "btn-toggle-active" : ""}" data-audio-mute="${ch}" data-testid="audio-mute-ch-${ch}">M</button>
          <button class="btn btn-sm ${isSolo ? "btn-solo-active" : ""}" data-audio-solo="${ch}" data-testid="audio-solo-ch-${ch}">S</button>
        </div>
      </div>
    `);
  }
  container.innerHTML = strips.join("");

  container.querySelectorAll<HTMLButtonElement>("[data-audio-mute]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const ch = Number(btn.dataset.audioMute);
      state.audioMuteBits ^= 1 << ch;
      if (state.audioSoloChannel === ch) state.audioSoloChannel = null;
      renderAudioChannelMixer();
    });
  });

  container.querySelectorAll<HTMLButtonElement>("[data-audio-solo]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const ch = Number(btn.dataset.audioSolo);
      state.audioSoloChannel = state.audioSoloChannel === ch ? null : ch;
      renderAudioChannelMixer();
    });
  });
}

function renderAudioPanel(): void {
  const summaryEl = byId<HTMLElement>("audio-engines-summary");
  const countEl = byId<HTMLElement>("audio-track-count");
  const tbody = byId<HTMLTableSectionElement>("audio-tracks-body");
  const renderBtn = byId<HTMLButtonElement>("audio-render-btn");
  const dlBtn = byId<HTMLButtonElement>("audio-download-wav-btn");

  renderAudioChannelMixer();

  const disc = state.audioDiscovery;
  if (!disc) {
    summaryEl.innerHTML =
      '<span class="muted">Load a ROM and visit this tab to lazily discover audio engines and tracks.</span>';
    countEl.textContent = "0 tracks";
    tbody.innerHTML =
      '<tr><td colspan="5" class="muted">No audio scan performed yet.</td></tr>';
    renderBtn.disabled = true;
    dlBtn.disabled = !state.audioWavBytes;
    return;
  }

  summaryEl.innerHTML =
    disc.engines.length > 0
      ? disc.engines
          .map(
            (e) =>
              `<span class="badge badge-info">${escapeHtml(e.label)}</span> <span class="mono muted">${escapeHtml(e.detail ?? "")}</span>`,
          )
          .join(" ")
      : '<span class="muted">No named engine banner detected (scanned raw DirectSound chains)</span>';

  countEl.textContent = `${disc.tracks.length} tracks`;
  renderBtn.disabled = state.selectedAudioTrackIndex === null;
  dlBtn.disabled = !state.audioWavBytes;

  if (disc.tracks.length === 0) {
    tbody.innerHTML = '<tr><td colspan="5" class="muted">No playable tracks found.</td></tr>';
    return;
  }

  tbody.innerHTML = disc.tracks
    .map((t) => {
      const selected = t.index === state.selectedAudioTrackIndex ? "selected" : "";
      return `
        <tr class="clickable ${selected}" data-track-index="${t.index}">
          <td class="mono">${t.index}</td>
          <td class="mono">${escapeHtml(t.name)}</td>
          <td><span class="badge badge-info">${escapeHtml(t.engine)}</span></td>
          <td class="mono">${t.channels}</td>
          <td class="mono">${formatHex(t.offset, 6)}</td>
        </tr>
      `;
    })
    .join("");

  tbody.querySelectorAll<HTMLTableRowElement>("tr[data-track-index]").forEach((tr) => {
    tr.addEventListener("click", () => {
      state.selectedAudioTrackIndex = Number(tr.dataset.trackIndex);
      renderAudioPanel();
    });
  });
}

function renderSelectedAudioTrack(): void {
  if (!state.romBytes || state.selectedAudioTrackIndex === null) return;
  try {
    const muteMask = computeEffectiveMuteMask();
    const wavBytes = renderSoundTrackWav(
      state.romBytes,
      state.selectedAudioTrackIndex,
      state.audioDurationSec,
      muteMask,
    );
    state.audioWavBytes = wavBytes;

    if (state.audioBlobUrl) {
      URL.revokeObjectURL(state.audioBlobUrl);
    }
    const copy = new Uint8Array(wavBytes.byteLength);
    copy.set(wavBytes);
    const blob = new Blob([copy], { type: "audio/wav" });
    state.audioBlobUrl = URL.createObjectURL(blob);

    const player = byId<HTMLAudioElement>("audio-bgm-player");
    player.src = state.audioBlobUrl;
    player.load();

    byId<HTMLButtonElement>("audio-download-wav-btn").disabled = false;
    setNotice(
      "audio-notice",
      "ok",
      `Rendered Track #${state.selectedAudioTrackIndex} (${formatBytes(wavBytes.length)}, ${state.audioDurationSec}s, muteMask=0x${muteMask.toString(16).toUpperCase().padStart(2, "0")}).`,
    );
  } catch (err) {
    setNotice("audio-notice", "err", `Audio render failed: ${String(err)}`);
  }
}

// ---------------------------------------------------------------------------
// Event Wiring
// ---------------------------------------------------------------------------

function wireEvents(): void {
  // Navigation tabs
  document.querySelectorAll<HTMLButtonElement>(".nav-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      const tab = btn.dataset.tab as WorkbenchTab;
      switchTab(tab);
    });
  });

  // Global ROM loader + Clear ROM
  wireDropzone(
    byId<HTMLElement>("rom-dropzone"),
    byId<HTMLInputElement>("rom-file-input"),
    async (file) => {
      const bytes = await readFileAsBytes(file);
      loadRomBytes(bytes, file.name);
    },
  );

  byId<HTMLButtonElement>("clear-rom-btn").addEventListener("click", () => {
    clearRomState();
  });

  // Tab 1: ROM Expander
  byId<HTMLButtonElement>("expand-rom-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const targetSize = Number(byId<HTMLSelectElement>("expand-size-select").value);
    const fillByte = Number(byId<HTMLSelectElement>("expand-fill-select").value);
    const loadBack = byId<HTMLInputElement>("expand-load-checkbox").checked;
    try {
      const res = expandRomBytes(state.romBytes, targetSize, fillByte, false);
      const outName =
        state.romName.replace(/\.gba$/i, "") + `_expanded_${res.report.expanded_size}.gba`;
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
      const tilesets = getTilesetEntries();
      state.selectedTilesetId = tilesets.length > 0 ? tilesets[0].id : "";
      renderAssetBrowser();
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

  byId<HTMLInputElement>("import-asset-map-input").addEventListener("change", async (e) => {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      let parsed: unknown;
      try {
        parsed = JSON.parse(text);
      } catch (err) {
        throw new Error(`Malformed Asset Map JSON: ${String(err)}`);
      }
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw new Error("Invalid Asset Map JSON: root must be an object");
      }
      const doc = parsed as Partial<AssetMapDoc>;
      if (doc.schema !== "formatkit.asset-map.v1" || !Array.isArray(doc.entries)) {
        throw new Error('Invalid Asset Map JSON: expected schema "formatkit.asset-map.v1" with entries[]');
      }
      state.assetMap = doc as AssetMapDoc;
      state.selectedAssetId = null;
      const palettes = getPaletteEntries();
      state.selectedPaletteId = palettes.length > 0 ? palettes[0].id : "";
      const tilesets = getTilesetEntries();
      state.selectedTilesetId = tilesets.length > 0 ? tilesets[0].id : "";
      renderAssetBrowser();
      if (state.assetMap.entries.length > 0) {
        selectAssetEntry(state.assetMap.entries[0].id);
      } else {
        renderAssetPreview();
      }
      setNotice(
        "asset-notice",
        "ok",
        `Imported Asset Map "${file.name}" (${state.assetMap.entries.length} entries).`,
      );
    } catch (err) {
      setNotice("asset-notice", "err", String(err));
    } finally {
      input.value = "";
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
    const raw = (e.target as HTMLSelectElement).value;
    const customInput = byId<HTMLInputElement>("tiles-per-row-custom");
    if (raw === "custom") {
      customInput.focus();
      const parsed = Number.parseInt(customInput.value, 10);
      if (Number.isFinite(parsed) && parsed >= 1 && parsed <= 256) {
        state.tilesPerRow = parsed;
        renderAssetPreview();
      }
      return;
    }
    syncTilesPerRowControls(Number(raw));
    renderAssetPreview();
  });

  byId<HTMLInputElement>("tiles-per-row-custom").addEventListener("input", (e) => {
    const raw = (e.target as HTMLInputElement).value.trim();
    if (raw === "") {
      syncTilesPerRowControls(0);
      renderAssetPreview();
      return;
    }
    const parsed = Number.parseInt(raw, 10);
    if (!Number.isFinite(parsed)) return;
    const clamped = Math.min(256, Math.max(1, parsed));
    state.tilesPerRow = clamped;
    const asStr = String(clamped);
    byId<HTMLSelectElement>("tiles-per-row-select").value = TILES_PER_ROW_PRESETS.has(asStr)
      ? asStr
      : "custom";
    renderAssetPreview();
  });

  byId<HTMLSelectElement>("zoom-select").addEventListener("change", (e) => {
    state.zoom = Number((e.target as HTMLSelectElement).value);
    renderAssetPreview();
  });

  // Composite Tilemap Controls
  byId<HTMLSelectElement>("tilemap-tileset-select").addEventListener("change", (e) => {
    state.selectedTilesetId = (e.target as HTMLSelectElement).value;
  });

  byId<HTMLSelectElement>("tilemap-width-select").addEventListener("change", (e) => {
    state.tilemapWidthTiles = Number((e.target as HTMLSelectElement).value) || 32;
  });

  byId<HTMLInputElement>("tilemap-8bpp-checkbox").addEventListener("change", (e) => {
    state.tilemapIs8bpp = (e.target as HTMLInputElement).checked;
  });

  byId<HTMLButtonElement>("tilemap-render-composite-btn").addEventListener("click", () => {
    renderCompositeTilemapPreview();
  });

  // Hex + ASCII Inspector navigation
  byId<HTMLButtonElement>("hex-jump-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    const raw = byId<HTMLInputElement>("hex-jump-input").value.trim();
    const parsed = /^0x/i.test(raw) ? parseInt(raw, 16) : parseInt(raw, 16);
    if (!Number.isFinite(parsed) || parsed < 0) return;
    jumpToOffset(parsed);
  });

  byId<HTMLButtonElement>("hex-prev-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    state.hexOffset = Math.max(0, state.hexOffset - HEX_PAGE_SIZE);
    renderHexInspector();
  });

  byId<HTMLButtonElement>("hex-next-btn").addEventListener("click", () => {
    if (!state.romBytes) return;
    state.hexOffset = Math.min(
      Math.max(0, state.romBytes.length - 16),
      state.hexOffset + HEX_PAGE_SIZE,
    );
    renderHexInspector();
  });

  // Inline gba.data.schema editor buttons
  byId<HTMLButtonElement>("schema-patch-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId) ?? null;
    if (!entry || !state.romBytes || entry.offset === undefined || !isSchemaAssetEntry(entry)) return;
    const schemaStr = JSON.stringify(resolveEntrySchema(entry));
    const editsStr = byId<HTMLTextAreaElement>("schema-editor-textarea").value;
    try {
      const patched = replaceSchemaAsset(state.romBytes, entry.offset, entry.size, schemaStr, editsStr);
      const outName = (state.romName.replace(/\.gba$/i, "") || "rom") + `_${entry.id}_schema.gba`;
      downloadBytes(patched, outName);
      setNotice("asset-action-notice", "ok", `Patched schema asset ${entry.id} → ${outName}.`);
    } catch (err) {
      setNotice("asset-action-notice", "err", `Schema patch failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("schema-queue-mod-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId) ?? null;
    if (!entry || !state.romBytes || entry.offset === undefined || !isSchemaAssetEntry(entry)) return;
    const schemaStr = JSON.stringify(resolveEntrySchema(entry));
    const editsStr = byId<HTMLTextAreaElement>("schema-editor-textarea").value;
    try {
      // Dry-run validate before queueing
      replaceSchemaAsset(state.romBytes, entry.offset, entry.size, schemaStr, editsStr);
      enqueueModEntry({
        id: entry.id,
        kind: "schema-json",
        label: `${entry.id} (schema)`,
        offset: entry.offset,
        capacity: entry.size,
        allowRelocate: false,
        schemaJson: schemaStr,
        editsJson: editsStr,
        createdAt: new Date().toISOString(),
      });
      setNotice("asset-action-notice", "ok", `Queued schema edit "${entry.id}" into Mod Studio.`);
    } catch (err) {
      setNotice("asset-action-notice", "err", `Schema validation failed: ${String(err)}`);
    }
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
    const enabled = Boolean(state.selectedAssetId);
    byId<HTMLButtonElement>("asset-replace-btn").disabled = !enabled;
    byId<HTMLButtonElement>("asset-replace-diff-btn").disabled = !enabled;
    byId<HTMLButtonElement>("asset-queue-mod-btn").disabled = !enabled;
    setNotice(
      "asset-action-notice",
      "info",
      `Loaded replacement: ${file.name} (${state.replaceFileBytes.length} B).`,
    );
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

  // 1-Click IPS/BPS/UPS Patch Export via replace_asset_and_diff
  byId<HTMLButtonElement>("asset-replace-diff-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId);
    if (!entry || !state.romBytes || entry.offset === undefined || !state.replaceFileBytes) return;
    const allowRelocate = byId<HTMLInputElement>("asset-allow-relocate").checked;
    const capacity = entry.reserved_capacity ?? entry.size;
    const fmt = byId<HTMLSelectElement>("asset-patch-format").value as PatchFormat;
    try {
      const res = replaceAssetAndDiff(
        state.romBytes,
        entry.offset,
        capacity,
        state.replaceFileBytes,
        allowRelocate,
        fmt,
      );
      const outName = `${state.romName.replace(/\.gba$/i, "") || "rom"}_${entry.id}.${fmt}`;
      downloadBytes(res.patch, outName);
      setNotice(
        "asset-action-notice",
        "ok",
        `Exported ${fmt.toUpperCase()} patch ${outName} (${res.patch.length} B, relocated=${res.relocated}, patched_pointers=${res.patched_pointers}).`,
      );
    } catch (err) {
      setNotice("asset-action-notice", "err", `Patch export failed: ${String(err)}`);
    }
  });

  // Queue Asset Replacement into IndexedDB Mod Studio
  byId<HTMLButtonElement>("asset-queue-mod-btn").addEventListener("click", () => {
    const entry = state.assetMap?.entries.find((e) => e.id === state.selectedAssetId);
    if (!entry || !state.romBytes || entry.offset === undefined || !state.replaceFileBytes) return;
    const allowRelocate = byId<HTMLInputElement>("asset-allow-relocate").checked;
    const capacity = entry.reserved_capacity ?? entry.size;
    enqueueModEntry({
      id: entry.id,
      kind: "asset-bytes",
      label: `${entry.id} (${state.replaceFileName || "replacement"})`,
      offset: entry.offset,
      capacity,
      allowRelocate,
      bytesBase64: bytesToBase64(state.replaceFileBytes),
      createdAt: new Date().toISOString(),
    });
    setNotice(
      "asset-action-notice",
      "ok",
      `Queued "${entry.id}" (${state.replaceFileBytes.length} B) into Mod Studio.`,
    );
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
      const candidate = await readFileAsBytes(file);
      if (isBlankSaveBuffer(candidate)) {
        setNotice(
          "save-notice",
          "err",
          `Refused blank save file "${file.name}" (all 0x00 / 0xFF bytes). Existing save buffer preserved.`,
        );
        return;
      }
      if (!state.selectedSaveGameCode) {
        setNotice("save-notice", "err", "Select a save definition before uploading a .sav file.");
        return;
      }
      try {
        const inspected = inspectSave(candidate, state.selectedSaveGameCode);
        state.savBytes = candidate;
        state.savName = file.name;
        state.savInspection = inspected;
        state.savPendingEdits.clear();
        renderSaveInspector();
        updateStatusBar();
        setNotice("save-notice", "clear");
      } catch (err) {
        setNotice(
          "save-notice",
          "err",
          `Inspect save failed for "${file.name}": ${String(err)}. Existing save buffer preserved.`,
        );
      }
    },
  );

  byId<HTMLButtonElement>("save-clear-btn").addEventListener("click", () => {
    state.savBytes = null;
    state.savName = "";
    state.savInspection = null;
    state.savPendingEdits.clear();
    byId<HTMLInputElement>("sav-file-input").value = "";
    renderSaveInspector();
    updateStatusBar();
    setNotice("save-notice", "clear");
  });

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
        if (!spec) continue;
        editsObj[name] = parseAndValidateFieldEdit(rawVal, spec);
      }
      const patched = patchSave(state.savBytes, state.selectedSaveGameCode, editsObj);
      state.savBytes = patched;
      const outName =
        (state.savName.replace(/\.sav$/i, "") || state.selectedSaveGameCode) + "_edited.sav";
      downloadBytes(patched, outName);
      inspectLoadedSave();
      setNotice(
        "save-notice",
        "ok",
        `Patched ${Object.keys(editsObj).length} field(s) & re-signed checksums → ${outName}.`,
      );
    } catch (err) {
      // Preserve loaded save buffer untouched on validation/patch error
      setNotice("save-notice", "err", `Patch save failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("save-export-schema-btn").addEventListener("click", () => {
    if (!state.selectedSaveGameCode) return;
    try {
      const schemaJson = exportSaveSchema(state.selectedSaveGameCode);
      downloadText(
        schemaJson,
        `${state.selectedSaveGameCode.toLowerCase()}.schema.json`,
        "application/json",
      );
      setNotice(
        "save-notice",
        "ok",
        `Exported formatkit.schema/1 JSON for ${state.selectedSaveGameCode}.`,
      );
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

  byId<HTMLTextAreaElement>("table-schema-textarea").addEventListener("input", () => {
    const hasSchema = byId<HTMLTextAreaElement>("table-schema-textarea").value.trim().length > 0;
    byId<HTMLButtonElement>("table-download-schema-btn").disabled = !hasSchema;
    byId<HTMLButtonElement>("table-decode-csv-btn").disabled = !hasSchema || !state.romBytes;
  });

  byId<HTMLButtonElement>("bundled-schema-load-btn").addEventListener("click", () => {
    const select = byId<HTMLSelectElement>("bundled-schema-select");
    const id = select.value;
    if (!id) return;
    try {
      const schemaJson = getBundledDataSchema(id);
      state.activeSchemaJson = schemaJson;
      byId<HTMLTextAreaElement>("table-schema-textarea").value = schemaJson;
      byId<HTMLButtonElement>("table-download-schema-btn").disabled = false;
      byId<HTMLButtonElement>("table-decode-csv-btn").disabled = !state.romBytes;
      const meta = state.bundledDataSchemas.find((s) => s.id === id);
      const label = meta
        ? `${meta.game_title} [${meta.game_code}] — ${meta.table_name} (${meta.rows} rows, ${meta.stride}B @ ${meta.rom_offset_hex})`
        : id;
      setNotice("table-csv-notice", "ok", `Loaded bundled schema: ${label}.`);
    } catch (err) {
      setNotice("table-csv-notice", "err", `Failed to load bundled schema: ${String(err)}`);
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
      setNotice(
        "table-csv-notice",
        "ok",
        `Patched ROM from CSV (${formatBytes(patched.length)}) → ${outName}.`,
      );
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
      byId<HTMLElement>("patch-apply-orig-label").textContent =
        `${file.name} (${formatBytes(state.patchApplyOrigBytes.length)})`;
    },
  );

  wireDropzone(
    byId<HTMLElement>("patch-apply-patch-drop"),
    byId<HTMLInputElement>("patch-apply-patch-input"),
    async (file) => {
      state.patchApplyPatchBytes = await readFileAsBytes(file);
      state.patchApplyPatchName = file.name;
      byId<HTMLElement>("patch-apply-patch-label").textContent =
        `${file.name} (${formatBytes(state.patchApplyPatchBytes.length)})`;
    },
  );

  byId<HTMLButtonElement>("patch-apply-use-loaded-btn").addEventListener("click", () => {
    if (!state.romBytes) {
      setNotice("patch-apply-notice", "err", "No ROM currently loaded.");
      return;
    }
    state.patchApplyOrigBytes = state.romBytes;
    state.patchApplyOrigName = state.romName;
    byId<HTMLElement>("patch-apply-orig-label").textContent =
      `${state.romName} (${formatBytes(state.romBytes.length)})`;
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
      byId<HTMLElement>("patch-create-orig-label").textContent =
        `${file.name} (${formatBytes(state.patchCreateOrigBytes.length)})`;
    },
  );

  wireDropzone(
    byId<HTMLElement>("patch-create-mod-drop"),
    byId<HTMLInputElement>("patch-create-mod-input"),
    async (file) => {
      state.patchCreateModBytes = await readFileAsBytes(file);
      state.patchCreateModName = file.name;
      byId<HTMLElement>("patch-create-mod-label").textContent =
        `${file.name} (${formatBytes(state.patchCreateModBytes.length)})`;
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

  // Tab 5: Mod Studio actions
  byId<HTMLButtonElement>("mod-export-json-btn").addEventListener("click", () => {
    if (!state.romInspection || state.modQueue.length === 0) return;
    const json = exportModProjectJson(buildCurrentModProjectDoc());
    const base = state.romName.replace(/\.gba$/i, "") || state.romInspection.header.game_code || "project";
    downloadText(json, `${base}.gbakit-mod.json`, "application/json");
    setNotice("mod-studio-notice", "ok", `Exported ${state.modQueue.length} mod(s) to ${base}.gbakit-mod.json.`);
  });

  byId<HTMLInputElement>("mod-import-json-input").addEventListener("change", async (e) => {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = validateAndParseModProjectJson(text, state.romInspection?.sha256);
      state.modQueue = parsed.entries;
      renderModStudio();
      await persistModQueue();
      setNotice(
        "mod-studio-notice",
        "ok",
        `Imported ${parsed.entries.length} mod(s) from ${file.name}.`,
      );
    } catch (err) {
      setNotice("mod-studio-notice", "err", `Import rejected: ${String(err)}`);
    } finally {
      input.value = "";
    }
  });

  byId<HTMLButtonElement>("mod-clear-btn").addEventListener("click", () => {
    state.modQueue = [];
    renderModStudio();
    void persistModQueue();
    setNotice("mod-studio-notice", "info", "Cleared mod queue.");
  });

  byId<HTMLButtonElement>("mod-build-patch-btn").addEventListener("click", () => {
    if (!state.romBytes || state.modQueue.length === 0) return;
    const fmt = byId<HTMLSelectElement>("mod-build-format").value as PatchFormat;
    try {
      const combinedRom = buildCombinedModRom();
      const patchBytes = createPatch(state.romBytes, combinedRom, fmt);
      const outName = `${state.romName.replace(/\.gba$/i, "") || "mod"}_combined.${fmt}`;
      downloadBytes(patchBytes, outName);
      setNotice(
        "mod-studio-notice",
        "ok",
        `Built combined ${fmt.toUpperCase()} patch (${patchBytes.length} B from ${state.modQueue.length} mod(s)) → ${outName}.`,
      );
    } catch (err) {
      setNotice("mod-studio-notice", "err", `Build combined patch failed: ${String(err)}`);
    }
  });

  byId<HTMLButtonElement>("mod-build-rom-btn").addEventListener("click", () => {
    if (!state.romBytes || state.modQueue.length === 0) return;
    try {
      const combinedRom = buildCombinedModRom();
      const outName = `${state.romName.replace(/\.gba$/i, "") || "mod"}_combined.gba`;
      downloadBytes(combinedRom, outName);
      setNotice(
        "mod-studio-notice",
        "ok",
        `Built patched ROM (${formatBytes(combinedRom.length)} from ${state.modQueue.length} mod(s)) → ${outName}.`,
      );
    } catch (err) {
      setNotice("mod-studio-notice", "err", `Build patched ROM failed: ${String(err)}`);
    }
  });

  // Tab 6: Audio / BGM Player
  byId<HTMLSelectElement>("audio-duration-select").addEventListener("change", (e) => {
    state.audioDurationSec = Number((e.target as HTMLSelectElement).value) || 5;
  });

  byId<HTMLButtonElement>("audio-rescan-btn").addEventListener("click", () => {
    if (!state.romBytes) {
      setNotice("audio-notice", "err", "Load a GBA ROM first.");
      return;
    }
    runAudioDiscovery();
  });

  byId<HTMLButtonElement>("audio-render-btn").addEventListener("click", () => {
    renderSelectedAudioTrack();
  });

  byId<HTMLButtonElement>("audio-download-wav-btn").addEventListener("click", () => {
    if (!state.audioWavBytes || state.selectedAudioTrackIndex === null) return;
    const base = state.romName.replace(/\.gba$/i, "") || "gba";
    downloadBytes(state.audioWavBytes, `${base}_track_${state.selectedAudioTrackIndex}.wav`, "audio/wav");
  });

  byId<HTMLButtonElement>("audio-reset-mixer-btn").addEventListener("click", () => {
    state.audioMuteBits = 0;
    state.audioSoloChannel = null;
    renderAudioChannelMixer();
  });

  // Tab 2: Inline Asset Audio Preview controls
  byId<HTMLButtonElement>("asset-audio-play-btn").addEventListener("click", () => {
    const player = byId<HTMLAudioElement>("asset-audio-player");
    if (player.src) {
      player.currentTime = 0;
      void player.play().catch(() => {
        /* Headless/autoplay browsers may reject play(); keep zero console errors */
      });
    }
  });

  byId<HTMLButtonElement>("asset-audio-stop-btn").addEventListener("click", () => {
    const player = byId<HTMLAudioElement>("asset-audio-player");
    player.pause();
    player.currentTime = 0;
  });

  byId<HTMLButtonElement>("asset-audio-download-btn").addEventListener("click", () => {
    if (!state.assetAudioWavBytes || !state.selectedAssetId) return;
    downloadBytes(state.assetAudioWavBytes, `${state.selectedAssetId}.wav`, "audio/wav");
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
  state.formatCount = getRegisteredFormatCount();
  state.saveDefs = listSaveDefinitions();
  state.bundledDataSchemas = listBundledDataSchemas();
  byId<HTMLElement>("save-def-count").textContent = state.saveDefs.length.toLocaleString();
  renderSaveDefinitionOptions();
  renderBundledDataSchemaOptions();
  renderAssetBrowser();
  renderHexInspector();
  renderSaveInspector();
  renderTablesList();
  renderModStudio();
  renderAudioPanel();
  updateStatusBar();

  const slugParam = new URLSearchParams(window.location.search).get("slug")?.trim();
  if (slugParam) {
    setNotice(
      "inspector-notice",
      "info",
      `Selected ROM: ${slugParam} — drop your .gba file to inspect.`,
    );
  }
}

bootstrap().catch((err) => {
  console.error("Gbakit Workbench bootstrap error:", err);
  const app = document.getElementById("app");
  if (app) {
    app.innerHTML = `<div class="main-content"><div class="notice notice-err" role="alert">Failed to initialize gbakit-wasm: ${escapeHtml(String(err))}</div></div>`;
  }
});
