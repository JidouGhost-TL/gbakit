import type { AssetEntry } from "./gbakitWasm.ts";

/**
 * Strict gametl Section 7 semantic inner-domain tabs.
 * Compression is NEVER a top-level tab; outer compression codecs appear as subtle badges.
 */
export type SemanticDomain =
  | "all"
  | "images"
  | "tilemaps"
  | "palettes"
  | "audio"
  | "text"
  | "tables"
  | "schema"
  | "other";

export interface DomainTabDef {
  id: SemanticDomain;
  label: string;
}

export const SEMANTIC_DOMAIN_TABS: readonly DomainTabDef[] = [
  { id: "all", label: "All" },
  { id: "images", label: "Images / Tiles" },
  { id: "tilemaps", label: "Tilemaps" },
  { id: "palettes", label: "Palettes" },
  { id: "audio", label: "Audio" },
  { id: "text", label: "Text" },
  { id: "tables", label: "Tables" },
  { id: "schema", label: "Schema" },
  { id: "other", label: "Other" },
] as const;

export function getOuterCompressionCodec(entry: AssetEntry): string | null {
  const paramCodec = entry.mapping?.params?.codec;
  if (typeof paramCodec === "string" && paramCodec.trim().length > 0) {
    return paramCodec.trim();
  }
  const fmt = (entry.format_id ?? "").trim();
  if (fmt.startsWith("compress.")) {
    return fmt;
  }
  if (entry.mapping?.kind === "compressed") {
    return fmt || "compress.unknown";
  }
  return null;
}

export function getEffectiveInnerFormat(entry: AssetEntry): string {
  const directInner = (entry.mapping?.inner_format ?? "").trim();
  if (directInner) return directInner;
  const paramInner = entry.mapping?.params?.inner_format;
  if (typeof paramInner === "string" && paramInner.trim().length > 0) {
    return paramInner.trim();
  }
  const fmt = (entry.format_id ?? "").trim();
  if (fmt && !fmt.startsWith("compress.")) return fmt;
  return "";
}

export function classifyAssetDomain(entry: AssetEntry): Exclude<SemanticDomain, "all"> {
  const inner = getEffectiveInnerFormat(entry).toLowerCase();
  const fmt = (entry.format_id ?? "").toLowerCase();
  const combined = `${inner} ${fmt}`;
  const kind = entry.mapping?.kind;
  const opaqueClass = entry.mapping?.opaque_class;

  if (
    kind === "schema" ||
    inner === "gba.data.schema" ||
    inner === "data-schema" ||
    fmt === "gba.data.schema" ||
    Boolean(entry.mapping?.schema_ref) ||
    Boolean(entry.mapping?.params?.schema) ||
    Boolean(entry.mapping?.params?.schema_ref)
  ) {
    return "schema";
  }

  if (
    inner.includes("palette") ||
    inner.includes("bgr555") ||
    fmt.includes("palette") ||
    fmt.includes("bgr555") ||
    entry.id.startsWith("pal")
  ) {
    return "palettes";
  }

  if (
    inner.includes("tilemap") ||
    inner.includes("screenblock") ||
    fmt.includes("tilemap") ||
    fmt.includes("screenblock")
  ) {
    return "tilemaps";
  }

  if (
    kind === "raw-image" ||
    inner.startsWith("gfx.") ||
    inner.includes("4bpp") ||
    inner.includes("8bpp") ||
    inner.includes("tile") ||
    inner.includes("bitmap") ||
    inner.includes("sprite") ||
    inner.includes("dimps-bg") ||
    fmt.startsWith("gfx.") ||
    fmt.includes("4bpp") ||
    fmt.includes("8bpp") ||
    fmt.includes("dimps-bg")
  ) {
    return "images";
  }

  if (
    kind === "raw-audio" ||
    combined.includes("audio.") ||
    combined.includes("m4a") ||
    combined.includes("sound") ||
    combined.includes("song") ||
    combined.includes("pcm") ||
    combined.includes("gax") ||
    combined.includes("musyx")
  ) {
    return "audio";
  }

  if (
    combined.includes("text.") ||
    combined.includes("string") ||
    combined.includes("font") ||
    opaqueClass === "script"
  ) {
    return "text";
  }

  if (
    combined.includes("table.") ||
    combined.includes("gba.data.schema") ||
    combined.includes("pointer") ||
    combined.includes("record") ||
    opaqueClass === "table"
  ) {
    return "tables";
  }

  return "other";
}

export function isPaletteEntry(entry: AssetEntry): boolean {
  return classifyAssetDomain(entry) === "palettes";
}

/**
 * Resolve the format string to pass into `preview_asset_rgba` / `extract_asset_bytes`.
 * Combines outer compression codec + inner bpp when both are present.
 */
export function resolveWasmFormatString(entry: AssetEntry): string {
  const codec = getOuterCompressionCodec(entry);
  const inner = getEffectiveInnerFormat(entry).toLowerCase();
  const paramsBpp =
    typeof entry.mapping?.params?.bpp === "number" ? entry.mapping.params.bpp : null;
  const is8bpp = paramsBpp === 8 || inner.includes("8bpp") || (entry.format_id ?? "").includes("8bpp");

  if (codec) {
    return is8bpp ? `${codec}-8bpp` : `${codec}-4bpp`;
  }
  if (inner) {
    return inner;
  }
  return entry.format_id ?? (is8bpp ? "8bpp" : "4bpp");
}

export function resolvePairedPaletteId(entry: AssetEntry): string | null {
  const relPal = entry.mapping?.relations?.palette;
  if (typeof relPal === "string" && relPal.length > 0) return relPal;
  if (Array.isArray(relPal) && relPal.length > 0) return relPal[0];

  const paired = entry.mapping?.paired_with;
  if (typeof paired === "string" && paired.length > 0) return paired;
  if (Array.isArray(paired) && paired.length > 0) return paired[0];

  return null;
}

export function getInferredTilesPerRow(entry: AssetEntry): number | null {
  const w = entry.mapping?.params?.width;
  if (typeof w === "number" && Number.isFinite(w) && w > 0) {
    return Math.round(w);
  }
  return null;
}

export function getInferredSubPalette(entry: AssetEntry): number {
  const idx = entry.mapping?.params?.palette_index;
  if (typeof idx === "number" && Number.isFinite(idx) && idx >= 0) {
    return Math.floor(idx);
  }
  return 0;
}

const STUDIO_INSPECTABLE_FORMATS = new Set([
  "studio.magicpockets-vfs",
  "studio.brownie-offset-bank",
  "studio.torus-southpaw-tex-bank",
  "studio.vv-sprite-bank",
  "studio.mobius-lz-tileset",
  "studio.torus-dpak",
  "studio.halfbrick-hbpak",
  "studio.visual-impact-vfs",
  "studio.independent-arts-daup",
  "studio.capcom-mmbn-sprite",
  "studio.digitaleclipse-sprite-bank",
  "studio.dimps-stage-map",
  "studio.dimps-bg",
  "audio.fullfat-sample-bank",
  "gfx.jpeg-jfif",
  "rom.pointer-table",
  "text.ascii-table",
  "text.sjis-table",
]);

const STUDIO_VISUAL_PREVIEW_FORMATS = new Set([
  "studio.mobius-lz-tileset",
  "studio.torus-southpaw-tex-bank",
  "studio.vv-sprite-bank",
  "studio.capcom-mmbn-sprite",
  "studio.digitaleclipse-sprite-bank",
  "studio.dimps-bg",
  "studio.dimps-stage-map",
  "gfx.jpeg-jfif",
]);

export function isAudioAssetEntry(entry: AssetEntry | null): boolean {
  if (!entry) return false;
  return classifyAssetDomain(entry) === "audio";
}

export function isInspectableStudioOrTableEntry(entry: AssetEntry | null): boolean {
  if (!entry) return false;
  const fmt = getEffectiveInnerFormat(entry).toLowerCase() || (entry.format_id ?? "").toLowerCase();
  return STUDIO_INSPECTABLE_FORMATS.has(fmt);
}

export function hasStudioVisualPreview(entry: AssetEntry | null): boolean {
  if (!entry) return false;
  const fmt = getEffectiveInnerFormat(entry).toLowerCase() || (entry.format_id ?? "").toLowerCase();
  return STUDIO_VISUAL_PREVIEW_FORMATS.has(fmt);
}
