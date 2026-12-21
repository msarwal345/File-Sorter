// Browser/PWA adapter. Honest about what a browser can do:
// - Chromium (File System Access API): scan a folder you pick and COPY files into
//   category folders inside it. Browsers cannot move or delete your originals here,
//   so originals stay where they are. No undo.
// - Other browsers: read-only preview via a folder upload input. Nothing is written.
// Nothing ever leaves the device.
import type {
  Backend,
  Capabilities,
  CategoryConfig,
  FolderInfo,
  ItemResult,
  OperationReport,
  Plan,
  PlanItem,
  PlanOptions,
  ScanOptions,
  ScanSummary,
  Settings,
} from "../types/api";
import { Classifier, defaultSettingsLocal, extensionOf, isExcluded, sizeBand, validateConfig } from "./classify";

interface DirHandle {
  name: string;
  kind: "directory";
  values(): AsyncIterable<DirHandle | FileHandle>;
  getDirectoryHandle(name: string, opts?: { create?: boolean }): Promise<DirHandle>;
  getFileHandle(name: string, opts?: { create?: boolean }): Promise<FileHandle>;
}
interface FileHandle {
  name: string;
  kind: "file";
  getFile(): Promise<File>;
  createWritable(): Promise<{ write(data: Blob): Promise<void>; close(): Promise<void>; abort(): Promise<void> }>;
}
type PickerWindow = Window & { showDirectoryPicker?: (o?: { mode?: "read" | "readwrite"; id?: string }) => Promise<DirHandle> };

interface Entry {
  relPath: string;
  name: string;
  size: number;
  modified: number;
  handle?: FileHandle;
}

const SETTINGS_KEY = "file-sorter.settings";
const hasFsAccess = typeof window !== "undefined" && typeof (window as PickerWindow).showDirectoryPicker === "function";

let root: DirHandle | null = null;
let rootName = "";
let uploaded: File[] = [];
let entries: Entry[] = [];
let plan: Plan | null = null;
let cancelScan = false;
let cancelExec = false;

function pickViaInput(): Promise<File[] | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.setAttribute("webkitdirectory", "");
    input.onchange = () => resolve(input.files ? Array.from(input.files) : null);
    input.oncancel = () => resolve(null);
    input.click();
  });
}

async function walk(dir: DirHandle, prefix: string, opts: ScanOptions, out: Entry[], onProgress: (n: number) => void) {
  for await (const h of dir.values()) {
    if (cancelScan) return;
    const hidden = h.name.startsWith(".");
    if ((hidden && !opts.includeHidden) || isExcluded(h.name, opts)) continue;
    const rel = prefix ? `${prefix}/${h.name}` : h.name;
    if (h.kind === "directory") {
      if (opts.recursive) await walk(h, rel, opts, out, onProgress);
    } else {
      const f = await h.getFile();
      out.push({ relPath: rel, name: h.name, size: f.size, modified: Math.floor(f.lastModified / 1000), handle: h });
      if (out.length % 100 === 0) onProgress(out.length);
    }
  }
}

async function dirAt(parts: string[], create: boolean): Promise<DirHandle | null> {
  if (!root) return null;
  let d = root;
  for (const p of parts) {
    try {
      d = await d.getDirectoryHandle(p, { create });
    } catch {
      return null;
    }
  }
  return d;
}

async function fileExists(dir: DirHandle | null, name: string): Promise<boolean> {
  if (!dir) return false;
  try {
    await dir.getFileHandle(name);
    return true;
  } catch {
    return false;
  }
}

function splitName(name: string): [string, string] {
  const i = name.lastIndexOf(".");
  return i > 0 ? [name.slice(0, i), name.slice(i)] : [name, ""];
}

async function uniqueName(dir: DirHandle | null, name: string, reserved: Set<string>, dirKey: string) {
  const free = async (n: string) => !reserved.has(`${dirKey}/${n}`.toLowerCase()) && !(await fileExists(dir, n));
  if (await free(name)) return name;
  const [stem, ext] = splitName(name);
  for (let i = 1; ; i++) {
    const n = `${stem} (${i})${ext}`;
    if (await free(n)) return n;
  }
}

export const webBackend: Backend = {
  capabilities(): Capabilities {
    return hasFsAccess
      ? {
          kind: "web",
          canMove: false,
          canWrite: true,
          canUndo: false,
          canChooseDestination: false,
          note: "Browser mode: files are copied into category folders and the originals are kept. Browsers cannot move or delete files, and there is no undo. Install the desktop app to really organize files.",
        }
      : {
          kind: "web",
          canMove: false,
          canWrite: false,
          canUndo: false,
          canChooseDestination: false,
          note: "Preview only: this browser cannot write to folders. You can see how files would be sorted; use the desktop app (or Chrome/Edge) to organize them.",
        };
  },
  async platformInfo() {
    return { os: "web", mobile: /Android|iPhone|iPad/i.test(navigator.userAgent), canPickFolders: true, workspace: null };
  },
  async loadSettings(): Promise<Settings> {
    try {
      const raw = localStorage.getItem(SETTINGS_KEY);
      if (raw) {
        const s = JSON.parse(raw) as Settings;
        if (validateConfig(s.categories).length === 0) return s;
      }
    } catch {
      /* fall through to defaults */
    }
    return defaultSettingsLocal();
  },
  async saveSettings(s) {
    const problems = validateConfig(s.categories);
    if (problems.length) throw problems.join("\n");
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
    return new Classifier(s.categories).duplicates;
  },
  async defaultSettings() {
    return defaultSettingsLocal();
  },
  async pickFolder(): Promise<FolderInfo | null> {
    if (hasFsAccess) {
      try {
        root = await (window as PickerWindow).showDirectoryPicker!({ mode: "readwrite", id: "file-sorter" });
      } catch {
        return null;
      }
      rootName = root.name;
    } else {
      const files = await pickViaInput();
      if (!files || files.length === 0) return null;
      uploaded = files;
      rootName = (files[0].webkitRelativePath || files[0].name).split("/")[0];
    }
    return { path: rootName, name: rootName, protectedReason: null };
  },
  async pickDestination() {
    throw "Browsers can only organize inside the folder you picked.";
  },
  async importFiles() {
    throw "Not available in the browser.";
  },
  async createDemoFolder() {
    throw "The demo folder is available in the desktop and mobile apps.";
  },
  async scanFolder(_root, options, _allow, onProgress): Promise<ScanSummary> {
    cancelScan = false;
    plan = null;
    const out: Entry[] = [];
    if (root) {
      await walk(root, "", options, out, onProgress);
    } else {
      for (const f of uploaded) {
        const rel = (f.webkitRelativePath || f.name).split("/").slice(1).join("/");
        const parts = rel.split("/");
        if (!options.recursive && parts.length > 1) continue;
        if (parts.some((p) => (p.startsWith(".") && !options.includeHidden) || isExcluded(p, options))) continue;
        out.push({ relPath: rel, name: f.name, size: f.size, modified: Math.floor(f.lastModified / 1000) });
      }
    }
    onProgress(out.length);
    entries = cancelScan ? [] : out;
    return { root: rootName, fileCount: out.length, skipped: 0, issues: [], cancelled: cancelScan };
  },
  async cancelScan() {
    cancelScan = true;
  },
  async buildPlan(categories: CategoryConfig, options: PlanOptions): Promise<Plan> {
    const problems = validateConfig(categories);
    if (problems.length) throw problems.join("\n");
    const c = new Classifier(categories);
    const reserved = new Set<string>();
    const items: PlanItem[] = [];
    let conflicts = 0;
    let inPlace = 0;
    for (const [i, e] of entries.entries()) {
      const category = c.classify(e.name);
      const parts = [category];
      if (options.byDate) {
        const d = new Date(e.modified * 1000);
        parts.push(String(d.getUTCFullYear()), String(d.getUTCMonth() + 1).padStart(2, "0"));
      }
      if (options.bySize) parts.push(sizeBand(e.size));
      const dirKey = parts.join("/");
      const natural = `${dirKey}/${e.name}`;
      const item: PlanItem = {
        id: i,
        source: e.relPath,
        relativeSource: e.relPath,
        fileName: e.name,
        extension: extensionOf(e.name) ?? "",
        category,
        size: e.size,
        modified: e.modified,
        destinationDir: dirKey,
        destination: natural,
        relativeDestination: natural,
        conflict: null,
        willMove: true,
        note: null,
      };
      if (natural.toLowerCase() === e.relPath.toLowerCase()) {
        item.willMove = false;
        item.note = "Already in the right folder";
        inPlace++;
        items.push(item);
        continue;
      }
      const onDisk = root ? await fileExists(await dirAt(parts, false), e.name) : false;
      const inBatch = reserved.has(natural.toLowerCase());
      if (onDisk || inBatch) {
        conflicts++;
        item.conflict = onDisk ? "existsOnDisk" : "sameNameInBatch";
        if (options.conflictPolicy === "skip") {
          item.willMove = false;
          item.note = "Skipped: a file with this name is already there";
        } else {
          const name = await uniqueName(root ? await dirAt(parts, false) : null, e.name, reserved, dirKey);
          item.destination = item.relativeDestination = `${dirKey}/${name}`;
          item.note = "Will be renamed to keep both files";
        }
      }
      if (item.willMove) reserved.add(item.destination.toLowerCase());
      items.push(item);
    }
    const cats = new Map<string, { count: number; bytes: number }>();
    for (const it of items) {
      const v = cats.get(it.category) ?? { count: 0, bytes: 0 };
      v.count++;
      v.bytes += it.size;
      cats.set(it.category, v);
    }
    plan = {
      id: `web-${Date.now()}`,
      sourceRoot: rootName,
      destinationRoot: rootName,
      options: { ...options, destination: null, conflictPolicy: options.conflictPolicy === "replace" ? "keepBoth" : options.conflictPolicy },
      items,
      categories: [...cats].map(([name, v]) => ({ name, ...v })).sort((a, b) => a.name.localeCompare(b.name)),
      totalFiles: items.length,
      totalBytes: items.reduce((s, i) => s + i.size, 0),
      unknownCount: items.filter((i) => i.category === c.other).length,
      conflictCount: conflicts,
      alreadyInPlace: inPlace,
    };
    return plan;
  },
  async executePlan(planId, selectedIds, _confirmReplace, onProgress): Promise<OperationReport> {
    if (!hasFsAccess || !root) throw "This browser cannot write files. Nothing was changed.";
    if (!plan || plan.id !== planId) throw "The preview is out of date. Run the preview again.";
    cancelExec = false;
    const chosen = plan.items.filter((i) => selectedIds.includes(i.id));
    const report: OperationReport = {
      opId: planId, moved: 0, skipped: 0, failed: 0, notRun: 0, cancelled: false,
      copiedAcrossVolumes: 0, metadataNotPreserved: 0, items: [],
    };
    const reserved = new Set<string>();
    for (const [n, item] of chosen.entries()) {
      let r: ItemResult;
      if (cancelExec) {
        report.cancelled = true;
        report.notRun++;
        r = { id: item.id, fileName: item.fileName, status: "notRun", destination: null, message: "Stopped before this file" };
      } else if (!item.willMove) {
        report.skipped++;
        r = { id: item.id, fileName: item.fileName, status: "skipped", destination: null, message: item.note };
      } else {
        try {
          const entry = entries[item.id];
          const parts = item.destinationDir.split("/");
          const dir = (await dirAt(parts, true))!;
          let name = item.fileName;
          if (await fileExists(dir, name) || reserved.has(`${item.destinationDir}/${name}`.toLowerCase())) {
            if (plan.options.conflictPolicy === "skip") throw "skip";
            name = await uniqueName(dir, name, reserved, item.destinationDir);
          }
          const target = await dir.getFileHandle(name, { create: true });
          const w = await target.createWritable();
          try {
            await w.write(await entry.handle!.getFile());
            await w.close();
          } catch (err) {
            await w.abort();
            throw err;
          }
          reserved.add(`${item.destinationDir}/${name}`.toLowerCase());
          report.moved++;
          report.metadataNotPreserved++;
          r = { id: item.id, fileName: item.fileName, status: "moved", destination: `${item.destinationDir}/${name}`, message: "Copied; original kept. Modified date is not preserved by browsers." };
        } catch (err) {
          if (err === "skip") {
            report.skipped++;
            r = { id: item.id, fileName: item.fileName, status: "skipped", destination: null, message: "A file with this name is already there" };
          } else {
            report.failed++;
            r = { id: item.id, fileName: item.fileName, status: "failed", destination: null, message: String(err) };
          }
        }
      }
      onProgress({ done: n + 1, total: chosen.length, item: r });
      report.items.push(r);
    }
    plan = null;
    return report;
  },
  async cancelExecute() {
    cancelExec = true;
  },
  async listHistory() {
    return [];
  },
  async undoOperation() {
    throw "Undo is not available in the browser. Copies can be deleted from the category folders; originals were never changed.";
  },
  async takeRecoveryNotes() {
    return [];
  },
};
