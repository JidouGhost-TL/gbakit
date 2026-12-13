import initWasm, {
  apply_patch,
  classic_nes_unlock,
  create_patch,
  discover_sound_tracks,
  expand_rom_bytes,
  export_save_schema,
  export_table_schema,
  extract_asset_bytes,
  fix_save_checksums,
  gbakit_version,
  generate_asset_map,
  get_bundled_data_schema,
  inspect_rom,
  inspect_save,
  inspect_studio_asset,
  list_bundled_data_schemas,
  list_save_definitions,
  normalize_jpeg_jfif,
  patch_save,
  preview_asset_rgba,
  preview_audio_asset_wav,
  preview_palette_rgba,
  preview_schema_asset,
  registered_format_count,
  render_sound_track_wav,
  render_tilemap_composite,
  replace_asset_and_diff,
  replace_asset_bytes,
  replace_schema_asset,
  scan_tables,
  schema_decode_csv,
  schema_patch_csv,
} from "../../../crates/gbakit-wasm/pkg/gbakit_wasm.js";
import wasmUrl from "../../../crates/gbakit-wasm/pkg/gbakit_wasm_bg.wasm?url";

// ---------------------------------------------------------------------------
// TypeScript Interfaces for all 20 gbakit-wasm functions
// ---------------------------------------------------------------------------

export interface RomHeaderInfo {
  title: string;
  game_code: string;
  header_family: string;
  maker_code: string;
  fixed_value: number;
  unit_code: number;
  device_type: number;
  software_version: number;
  entry_opcode: number;
  header_checksum: number;
  computed_checksum: number;
  valid: boolean;
  has_nintendo_logo: boolean;
}

export interface SdkSaveTag {
  tag: string;
  offset: number;
  offset_hex: string;
}

export interface SoundEngineInfo {
  engine: string;
  label: string;
  detail: string | null;
}

export interface ClassicNesInfo {
  is_classic_nes_code: boolean;
  protected: boolean;
  checks_detected: unknown[];
  stage2_rom_offset: number;
  stage2_orig_comp_size: number;
}

export interface FreeSpaceInfo {
  has_trailing_padding: boolean;
  payload_bytes: number;
  padding_bytes: number;
  padding_offset: number;
  kind: string | null;
}

export interface MultibootPayloadInfo {
  offset: number;
  title: string;
  game_code: string;
  length: number;
  confirmed_exact_length: boolean;
}

export interface RomInspection {
  size: number;
  sha256: string;
  header: RomHeaderInfo;
  checksum_ok: boolean;
  sdk_save_tags: SdkSaveTag[];
  audio_engines: SoundEngineInfo[];
  peripherals: unknown[];
  classic_nes: ClassicNesInfo;
  free_space: FreeSpaceInfo;
  multiboot_payloads: MultibootPayloadInfo[];
  has_save_definition: boolean;
}

export interface AssetMapping {
  kind: "raw-image" | "raw-audio" | "compressed" | "exe-indexed" | "companion" | "opaque" | "schema";
  schema_ref?: string;
  params?: Record<string, unknown>;
  paired_with?: string | string[];
  relations?: Record<string, string | string[]>;
  inner_format?: string;
  opaque_class?: "script" | "collision" | "table" | "padding" | "bytecode" | "other";
  evidence?: string;
}

export interface AssetEntry {
  id: string;
  path?: string;
  offset?: number;
  lba?: number;
  size: number;
  reserved_capacity?: number;
  sha256?: string;
  status: "identified" | "mapped" | "opaque" | "unknown";
  format_id?: string;
  entropy?: number;
  code_refs?: string[];
  references?: unknown[];
  mapping?: AssetMapping;
  verified?: boolean;
}

export interface AssetMapDoc {
  schema: string;
  schema_version: number;
  kit: string;
  media: {
    kind: string;
    fingerprint: Record<string, string | undefined>;
    total_bytes?: number;
    file_count?: number;
  };
  free_space?: Array<{
    offset: number;
    size: number;
    bank?: number;
    note?: string;
  }>;
  shared?: {
    schemas?: Record<string, unknown>;
    [key: string]: unknown;
  };
  entries: AssetEntry[];
}

export interface RgbaImageOutput {
  width: number;
  height: number;
  rgba: Uint8Array;
}

export interface PalettePreviewOutput {
  count: number;
  sub_palettes: number;
  width: number;
  height: number;
  rgba: Uint8Array;
}

export interface ReplaceAssetOutput {
  rom: Uint8Array;
  relocated: boolean;
  new_offset: number;
  patched_pointers: number;
}

export interface ReplaceAssetAndDiffOutput {
  rom: Uint8Array;
  patch: Uint8Array;
  relocated: boolean;
  new_offset: number;
  patched_pointers: number;
}

export interface SoundTrackEntry {
  index: number;
  name: string;
  engine: string;
  channels: number;
  offset: number;
}

export interface SoundDiscoveryResult {
  engines: SoundEngineInfo[];
  tracks: SoundTrackEntry[];
}

export interface SchemaPreviewResult {
  schema_id: string;
  claimed_bytes: number;
  value: unknown;
}

export interface SaveDefinitionSummary {
  id: string;
  game_code: string;
  title: string;
  media: string;
  size_bytes: number;
  has_checksums: boolean;
  field_count: number;
}

export interface SaveMagicResult {
  offset?: number;
  expected?: unknown;
  actual?: unknown;
  valid?: boolean;
  ok?: boolean;
  [key: string]: unknown;
}

export interface SaveChecksumResult {
  name?: string;
  algorithm?: string;
  offset?: number;
  expected?: unknown;
  actual?: unknown;
  valid?: boolean;
  ok?: boolean;
  [key: string]: unknown;
}

export interface SaveFieldEntry {
  index: number;
  name: string;
  offset: number;
  size: number;
  field_type: unknown;
  confidence?: string;
  constraint?: unknown;
  copy_group: string | null;
  value: unknown;
}

export interface SaveInspection {
  id: string;
  game_code: string;
  title: string;
  media: string;
  size_bytes: number;
  actual_size: number;
  geometry: unknown;
  valid: boolean;
  size_matches: boolean;
  magics: SaveMagicResult[];
  checksums: SaveChecksumResult[];
  copy_groups: unknown[];
  fields: SaveFieldEntry[];
}

export interface ExpandRomReport {
  original_size: number;
  expanded_size: number;
  added_bytes: number;
  free_space_start: number;
  free_space_end: number;
  free_space_bus_start: number;
  free_space_bus_end: number;
  fill_byte: number;
  game_code: string;
  title: string;
  warnings: string[];
}

export interface ExpandRomResult {
  rom: Uint8Array;
  report: ExpandRomReport;
}

export interface ClassicNesUnlockReport {
  protected?: boolean;
  checks_patched?: unknown[];
  stage2_rom_offset?: number;
  stage2_orig_comp_size?: number;
  [key: string]: unknown;
}

export interface ClassicNesUnlockResult {
  bytes: Uint8Array;
  report: ClassicNesUnlockReport;
}

export interface PointerTableEntry {
  offset: number;
  offset_hex: string;
  byte_len: number;
  entries: number;
  non_null_count: number;
  distinct_targets: number;
  min_target_offset: number;
  max_target_offset: number;
  aligned2_percent: number;
  aligned4_percent: number;
  monotonic_ascending: boolean;
}

export interface RecordTableEntry {
  offset: number;
  offset_hex: string;
  stride: number;
  count: number;
  byte_len: number;
  distinct_rows: number;
  overall_entropy: number;
  mean_column_entropy: number;
  entropy_drop: number;
  coprime_drop: number;
  columns: unknown[];
}

export interface TableScanResult {
  rom_bytes: number;
  kind: "pointer" | "record" | "all";
  total_pointer_tables: number;
  total_record_tables: number;
  pointer_tables: PointerTableEntry[];
  record_tables: RecordTableEntry[];
}

export interface AudioPreviewOutput {
  wav: Uint8Array;
  sample_rate: number;
  channels: number;
  sample_count: number;
  duration_ms: number;
  encoding: string;
}

export interface StudioSubEntry {
  index: number;
  name: string;
  offset: number;
  offset_hex: string;
  size: number;
  kind: string;
  detail?: string;
}

export interface StudioTextString {
  index: number;
  offset: number;
  offset_hex: string;
  byte_len: number;
  text: string;
  bytes_hex?: string;
}

export interface StudioAssetInspection {
  format_id: string;
  kind: "archive" | "pointer_table" | "text_table" | "tileset" | "sprite_bank" | "image";
  summary: string;
  entry_count: number;
  truncated: boolean;
  has_visual_preview: boolean;
  metadata?: Record<string, unknown>;
  entries?: StudioSubEntry[];
  strings?: StudioTextString[];
}

export interface BundledDataSchemaSummary {
  id: string;
  game_code: string;
  revision: number;
  game_title: string;
  table_name: string;
  rom_offset: number;
  rom_offset_hex: string;
  stride: number;
  rows: number;
  fields: number;
  filename: string;
  byte_len: number;
}

export type PatchFormat = "ips" | "bps" | "ups";
export type TableScanKind = "pointer" | "record" | "all";
export type TableExportKind = "pointer" | "record";

// ---------------------------------------------------------------------------
// Initialization (singleton)
// ---------------------------------------------------------------------------

let initPromise: Promise<void> | null = null;

export function ensureWasmReady(): Promise<void> {
  if (!initPromise) {
    initPromise = initWasm({ module_or_path: wasmUrl }).then(() => undefined);
  }
  return initPromise;
}

// ---------------------------------------------------------------------------
// Typed Wrappers for All 20 gbakit-wasm Functions
// ---------------------------------------------------------------------------

export function getGbakitVersion(): string {
  return gbakit_version();
}

export function getRegisteredFormatCount(): number {
  return registered_format_count();
}

export function previewAudioAssetWav(
  rom: Uint8Array,
  offset: number,
  length: number,
  format: string,
  sampleRateOverride = 0,
): AudioPreviewOutput {
  const res = preview_audio_asset_wav(rom, offset, length, format, sampleRateOverride) as {
    wav: Uint8Array;
    sample_rate: number;
    channels: number;
    sample_count: number;
    duration_ms: number;
    encoding: string;
  };
  return {
    wav: res.wav instanceof Uint8Array ? res.wav : new Uint8Array(res.wav),
    sample_rate: res.sample_rate,
    channels: res.channels,
    sample_count: res.sample_count,
    duration_ms: res.duration_ms,
    encoding: res.encoding,
  };
}

export function inspectStudioAsset(
  rom: Uint8Array,
  offset: number,
  length: number,
  format: string,
): StudioAssetInspection {
  return JSON.parse(inspect_studio_asset(rom, offset, length, format)) as StudioAssetInspection;
}

export function normalizeJpegJfif(rom: Uint8Array, offset: number, length: number): Uint8Array {
  return normalize_jpeg_jfif(rom, offset, length);
}

export function listBundledDataSchemas(): BundledDataSchemaSummary[] {
  return JSON.parse(list_bundled_data_schemas()) as BundledDataSchemaSummary[];
}

export function getBundledDataSchema(id: string): string {
  return get_bundled_data_schema(id);
}

export function inspectRom(rom: Uint8Array): RomInspection {
  return JSON.parse(inspect_rom(rom)) as RomInspection;
}

export function generateAssetMap(rom: Uint8Array): AssetMapDoc {
  return JSON.parse(generate_asset_map(rom)) as AssetMapDoc;
}

export function previewAssetRgba(
  rom: Uint8Array,
  offset: number,
  length: number,
  format: string,
  paletteBytes: Uint8Array,
  subPalette: number,
  tilesPerRow: number,
): RgbaImageOutput {
  const res = preview_asset_rgba(
    rom,
    offset,
    length,
    format,
    paletteBytes,
    subPalette,
    tilesPerRow,
  ) as { width: number; height: number; rgba: Uint8Array };
  return {
    width: res.width,
    height: res.height,
    rgba: res.rgba instanceof Uint8Array ? res.rgba : new Uint8Array(res.rgba),
  };
}

export function previewPaletteRgba(
  rom: Uint8Array,
  offset: number,
  length: number,
  format: string,
): PalettePreviewOutput {
  const res = preview_palette_rgba(rom, offset, length, format) as {
    count: number;
    sub_palettes: number;
    width: number;
    height: number;
    rgba: Uint8Array;
  };
  return {
    count: res.count,
    sub_palettes: res.sub_palettes,
    width: res.width,
    height: res.height,
    rgba: res.rgba instanceof Uint8Array ? res.rgba : new Uint8Array(res.rgba),
  };
}

export function extractAssetBytes(
  rom: Uint8Array,
  offset: number,
  length: number,
  format: string,
): Uint8Array {
  return extract_asset_bytes(rom, offset, length, format);
}

export function replaceAssetBytes(
  rom: Uint8Array,
  offset: number,
  capacity: number,
  newBytes: Uint8Array,
  allowRelocate: boolean,
): ReplaceAssetOutput {
  const res = replace_asset_bytes(rom, offset, capacity, newBytes, allowRelocate) as {
    rom: Uint8Array;
    relocated: boolean;
    new_offset: number;
    patched_pointers: number;
  };
  return {
    rom: res.rom instanceof Uint8Array ? res.rom : new Uint8Array(res.rom),
    relocated: Boolean(res.relocated),
    new_offset: res.new_offset,
    patched_pointers: res.patched_pointers,
  };
}

export function listSaveDefinitions(): SaveDefinitionSummary[] {
  return JSON.parse(list_save_definitions()) as SaveDefinitionSummary[];
}

export function inspectSave(sav: Uint8Array, gameCode: string): SaveInspection {
  return JSON.parse(inspect_save(sav, gameCode)) as SaveInspection;
}

export function patchSave(
  sav: Uint8Array,
  gameCode: string,
  edits: Record<string, unknown> | Array<{ path: string; value: unknown }>,
): Uint8Array {
  return patch_save(sav, gameCode, JSON.stringify(edits));
}

export function fixSaveChecksums(sav: Uint8Array, gameCode: string): Uint8Array {
  return fix_save_checksums(sav, gameCode);
}

export function exportSaveSchema(gameCode: string): string {
  return export_save_schema(gameCode);
}

export function expandRomBytes(
  rom: Uint8Array,
  targetSize: number,
  fillByte: number,
  exact: boolean,
): ExpandRomResult {
  const res = expand_rom_bytes(rom, targetSize, fillByte, exact) as {
    rom: Uint8Array;
    report_json: string;
  };
  return {
    rom: res.rom instanceof Uint8Array ? res.rom : new Uint8Array(res.rom),
    report: JSON.parse(res.report_json) as ExpandRomReport,
  };
}

export function classicNesUnlock(
  rom: Uint8Array,
  mirrorOnly: boolean,
  asIps: boolean,
): ClassicNesUnlockResult {
  const res = classic_nes_unlock(rom, mirrorOnly, asIps) as {
    bytes: Uint8Array;
    report_json: string;
  };
  return {
    bytes: res.bytes instanceof Uint8Array ? res.bytes : new Uint8Array(res.bytes),
    report: JSON.parse(res.report_json) as ClassicNesUnlockReport,
  };
}

export function createPatch(
  orig: Uint8Array,
  modified: Uint8Array,
  format: PatchFormat,
): Uint8Array {
  return create_patch(orig, modified, format);
}

export function applyPatch(orig: Uint8Array, patch: Uint8Array): Uint8Array {
  return apply_patch(orig, patch);
}

export function scanTables(
  rom: Uint8Array,
  kind: TableScanKind,
  minEntries: number,
  limit: number,
): TableScanResult {
  return JSON.parse(scan_tables(rom, kind, minEntries, limit)) as TableScanResult;
}

export function exportTableSchema(
  rom: Uint8Array,
  offset: number,
  count: number,
  stride: number,
  kind: TableExportKind,
): string {
  return export_table_schema(rom, offset, count, stride, kind);
}

export function schemaDecodeCsv(data: Uint8Array, schemaJson: string): string {
  return schema_decode_csv(data, schemaJson);
}

export function schemaPatchCsv(
  data: Uint8Array,
  schemaJson: string,
  csvText: string,
): Uint8Array {
  return schema_patch_csv(data, schemaJson, csvText);
}

export function previewSchemaAsset(
  rom: Uint8Array,
  offset: number,
  length: number,
  schemaJson: string,
): SchemaPreviewResult {
  return JSON.parse(preview_schema_asset(rom, offset, length, schemaJson)) as SchemaPreviewResult;
}

export function replaceSchemaAsset(
  rom: Uint8Array,
  offset: number,
  length: number,
  schemaJson: string,
  editsJson: string,
): Uint8Array {
  return replace_schema_asset(rom, offset, length, schemaJson, editsJson);
}

export function renderTilemapComposite(
  rom: Uint8Array,
  tilemapOffset: number,
  tilemapLength: number,
  tilemapFormat: string,
  tilesOffset: number,
  tilesLength: number,
  tilesFormat: string,
  paletteBytes: Uint8Array,
  subPalette: number,
  mapWidthTiles: number,
  is8bpp: boolean,
): RgbaImageOutput {
  const res = render_tilemap_composite(
    rom,
    tilemapOffset,
    tilemapLength,
    tilemapFormat,
    tilesOffset,
    tilesLength,
    tilesFormat,
    paletteBytes,
    subPalette,
    mapWidthTiles,
    is8bpp,
  ) as { width: number; height: number; rgba: Uint8Array };
  return {
    width: res.width,
    height: res.height,
    rgba: res.rgba instanceof Uint8Array ? res.rgba : new Uint8Array(res.rgba),
  };
}

export function discoverSoundTracks(rom: Uint8Array): SoundDiscoveryResult {
  return JSON.parse(discover_sound_tracks(rom)) as SoundDiscoveryResult;
}

export function renderSoundTrackWav(
  rom: Uint8Array,
  trackIndex: number,
  maxSeconds: number,
  muteMask: number,
): Uint8Array {
  return render_sound_track_wav(rom, trackIndex, maxSeconds, muteMask);
}

export function replaceAssetAndDiff(
  rom: Uint8Array,
  offset: number,
  capacity: number,
  newBytes: Uint8Array,
  allowRelocate: boolean,
  patchFormat: PatchFormat,
): ReplaceAssetAndDiffOutput {
  const res = replace_asset_and_diff(
    rom,
    offset,
    capacity,
    newBytes,
    allowRelocate,
    patchFormat,
  ) as {
    rom: Uint8Array;
    patch: Uint8Array;
    relocated: boolean;
    new_offset: number;
    patched_pointers: number;
  };
  return {
    rom: res.rom instanceof Uint8Array ? res.rom : new Uint8Array(res.rom),
    patch: res.patch instanceof Uint8Array ? res.patch : new Uint8Array(res.patch),
    relocated: Boolean(res.relocated),
    new_offset: res.new_offset,
    patched_pointers: res.patched_pointers,
  };
}
