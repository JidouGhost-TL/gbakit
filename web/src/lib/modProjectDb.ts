// ---------------------------------------------------------------------------
// IndexedDB Multi-Asset Mod Studio Persistence + .gbakit-mod.json Codec
// ---------------------------------------------------------------------------

export interface QueuedModEntry {
  id: string;
  kind: "asset-bytes" | "schema-json";
  label: string;
  offset: number;
  capacity: number;
  allowRelocate: boolean;
  bytesBase64?: string;
  schemaJson?: string;
  editsJson?: string;
  createdAt: string;
}

export interface ModProjectDoc {
  schema: "gbakit.mod-project/1";
  romSha256: string;
  romTitle: string;
  romGameCode: string;
  entries: QueuedModEntry[];
  updatedAt: string;
}

const DB_NAME = "gbakit-workbench-mods";
const DB_VERSION = 1;
const STORE_NAME = "projects";

function openModDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof indexedDB === "undefined") {
      reject(new Error("IndexedDB is unavailable in this browser context"));
      return;
    }
    const req = indexedDB.open(DB_NAME, DB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME, { keyPath: "romSha256" });
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("Failed to open IndexedDB"));
  });
}

export async function saveModProject(project: ModProjectDoc): Promise<void> {
  if (!project.romSha256) return;
  const db = await openModDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, "readwrite");
      const store = tx.objectStore(STORE_NAME);
      store.put(project);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error ?? new Error("IndexedDB transaction failed"));
      tx.onabort = () => reject(tx.error ?? new Error("IndexedDB transaction aborted"));
    });
  } finally {
    db.close();
  }
}

export async function loadModProject(romSha256: string): Promise<ModProjectDoc | null> {
  if (!romSha256) return null;
  const db = await openModDb();
  try {
    return await new Promise<ModProjectDoc | null>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, "readonly");
      const store = tx.objectStore(STORE_NAME);
      const req = store.get(romSha256);
      req.onsuccess = () => resolve((req.result as ModProjectDoc | undefined) ?? null);
      req.onerror = () => reject(req.error ?? new Error("Failed to read mod project"));
    });
  } finally {
    db.close();
  }
}

export async function clearModProject(romSha256: string): Promise<void> {
  if (!romSha256) return;
  const db = await openModDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, "readwrite");
      const store = tx.objectStore(STORE_NAME);
      store.delete(romSha256);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error ?? new Error("Failed to delete mod project"));
    });
  } finally {
    db.close();
  }
}

export function bytesToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export function base64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export function exportModProjectJson(project: ModProjectDoc): string {
  return JSON.stringify(project, null, 2);
}

/**
 * Strictly validate and parse a `.gbakit-mod.json` document:
 * - Rejects malformed JSON or wrong schema version
 * - Rejects ROM SHA-256 mismatch against the currently loaded ROM
 * - Rejects duplicate entry IDs
 */
export function validateAndParseModProjectJson(
  jsonText: string,
  expectedRomSha256?: string,
): ModProjectDoc {
  let raw: unknown;
  try {
    raw = JSON.parse(jsonText);
  } catch (err) {
    throw new Error(`Invalid .gbakit-mod.json syntax: ${String(err)}`);
  }

  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("Invalid .gbakit-mod.json: root must be a JSON object");
  }

  const doc = raw as Record<string, unknown>;
  if (doc.schema !== "gbakit.mod-project/1") {
    throw new Error(
      `Unsupported mod project schema ${JSON.stringify(doc.schema)}; expected "gbakit.mod-project/1"`,
    );
  }

  const romSha256 = typeof doc.romSha256 === "string" ? doc.romSha256.trim().toLowerCase() : "";
  if (!romSha256) {
    throw new Error("Invalid .gbakit-mod.json: missing romSha256");
  }

  if (expectedRomSha256 && expectedRomSha256.trim().toLowerCase() !== romSha256) {
    throw new Error(
      `ROM SHA-256 mismatch: mod project targets ${romSha256.slice(0, 16)}... but loaded ROM is ${expectedRomSha256.slice(0, 16)}...`,
    );
  }

  if (!Array.isArray(doc.entries)) {
    throw new Error("Invalid .gbakit-mod.json: entries must be an array");
  }

  const seenIds = new Set<string>();
  const entries: QueuedModEntry[] = [];

  for (let i = 0; i < doc.entries.length; i++) {
    const item = doc.entries[i] as Record<string, unknown> | null;
    if (!item || typeof item !== "object") {
      throw new Error(`Invalid .gbakit-mod.json: entry #${i} must be an object`);
    }
    const id = typeof item.id === "string" ? item.id.trim() : "";
    if (!id) {
      throw new Error(`Invalid .gbakit-mod.json: entry #${i} missing non-empty id`);
    }
    if (seenIds.has(id)) {
      throw new Error(`Duplicate entry ID "${id}" in .gbakit-mod.json`);
    }
    seenIds.add(id);

    const kind = item.kind;
    if (kind !== "asset-bytes" && kind !== "schema-json") {
      throw new Error(`Invalid mod entry "${id}": unsupported kind ${JSON.stringify(kind)}`);
    }

    const offset = Number(item.offset);
    const capacity = Number(item.capacity);
    if (!Number.isInteger(offset) || offset < 0) {
      throw new Error(`Invalid mod entry "${id}": offset must be a non-negative integer`);
    }
    if (!Number.isInteger(capacity) || capacity <= 0) {
      throw new Error(`Invalid mod entry "${id}": capacity must be a positive integer`);
    }

    if (kind === "asset-bytes" && typeof item.bytesBase64 !== "string") {
      throw new Error(`Invalid mod entry "${id}": asset-bytes requires bytesBase64`);
    }
    if (
      kind === "schema-json" &&
      (typeof item.schemaJson !== "string" || typeof item.editsJson !== "string")
    ) {
      throw new Error(`Invalid mod entry "${id}": schema-json requires schemaJson and editsJson`);
    }

    entries.push({
      id,
      kind,
      label: typeof item.label === "string" && item.label ? item.label : id,
      offset,
      capacity,
      allowRelocate: Boolean(item.allowRelocate),
      bytesBase64: typeof item.bytesBase64 === "string" ? item.bytesBase64 : undefined,
      schemaJson: typeof item.schemaJson === "string" ? item.schemaJson : undefined,
      editsJson: typeof item.editsJson === "string" ? item.editsJson : undefined,
      createdAt: typeof item.createdAt === "string" ? item.createdAt : new Date().toISOString(),
    });
  }

  return {
    schema: "gbakit.mod-project/1",
    romSha256,
    romTitle: typeof doc.romTitle === "string" ? doc.romTitle : "",
    romGameCode: typeof doc.romGameCode === "string" ? doc.romGameCode : "",
    entries,
    updatedAt: typeof doc.updatedAt === "string" ? doc.updatedAt : new Date().toISOString(),
  };
}
