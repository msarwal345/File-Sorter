// TypeScript twin of src-tauri/src/classifier, used only by the browser build.
// Both read the same shared/default-categories.json.
import defaults from "../../shared/default-categories.json";
import type { CategoryConfig, ScanOptions, Settings } from "../types/api";

export function defaultCategoryConfig(): CategoryConfig {
  return {
    otherCategory: defaults.otherCategory,
    categories: defaults.categories.map((c) => ({ ...c, extensions: [...c.extensions] })),
  };
}

export function defaultScanOptions(): ScanOptions {
  return {
    recursive: true,
    includeHidden: false,
    followSymlinks: false,
    excludedNames: [
      ".DS_Store", "Thumbs.db", "desktop.ini", ".localized", ".Spotlight-V100", ".Trashes",
      ".fseventsd", ".TemporaryItems", "$RECYCLE.BIN", "System Volume Information",
      "node_modules", ".git", ".svn", ".hg", "__pycache__", ".cache", ".venv", "venv",
      ".idea", ".vscode", "target", ".gradle", "Pods", "DerivedData", ".thumbnails",
      ".filesorter-replaced",
    ],
    excludedSuffixes: [".tmp", ".temp", ".part", ".crdownload", ".download", ".partial", "~", ".swp", ".lock"],
    excludedPrefixes: ["~$", ".~lock."],
  };
}

export function defaultSettingsLocal(): Settings {
  return {
    categories: defaultCategoryConfig(),
    scan: defaultScanOptions(),
    organize: { destination: null, byDate: false, bySize: false, conflictPolicy: "keepBoth" },
  };
}

export function normalizeExtension(raw: string): string | null {
  const e = raw.trim().replace(/^\.+/, "").toLowerCase();
  return e && !/[\s/\\]/.test(e) ? e : null;
}

export function extensionOf(name: string): string | null {
  const trimmed = name.replace(/^\.+/, "");
  const i = trimmed.lastIndexOf(".");
  return i < 0 ? null : normalizeExtension(trimmed.slice(i + 1));
}

// eslint-disable-next-line no-control-regex -- control characters are exactly what we reject
const FORBIDDEN = /[/\\:*?"<>|\u0000-\u001f]/;
const RESERVED = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;

/** Same rules as Rust `validate_component`. Returns an error message or null. */
export function validateFolderName(name: string): string | null {
  if (!name.trim()) return "Name is empty";
  if (name === "." || name === "..") return "Name cannot be '.' or '..'";
  if (FORBIDDEN.test(name)) return 'Name cannot contain / \\ : * ? " < > |';
  if (/[. ]$/.test(name) || /^ /.test(name)) return "Name cannot start with a space or end with a space or dot";
  if (RESERVED.test(name.split(".")[0])) return `"${name}" is reserved on Windows`;
  if (new TextEncoder().encode(name).length > 255) return "Name is too long";
  return null;
}

export class Classifier {
  private byExt = new Map<string, string>();
  readonly other: string;
  readonly duplicates: string[] = [];

  constructor(cfg: CategoryConfig) {
    this.other = cfg.otherCategory;
    for (const rule of cfg.categories) {
      for (const raw of rule.extensions) {
        const ext = normalizeExtension(raw);
        if (!ext) continue;
        const existing = this.byExt.get(ext);
        if (existing && existing !== rule.name) {
          this.duplicates.push(`.${ext} is listed in both ${existing} and ${rule.name}; ${existing} wins`);
        } else if (!existing) {
          this.byExt.set(ext, rule.name);
        }
      }
    }
  }

  classify(name: string, mime?: string): string {
    const ext = extensionOf(name);
    const hit = ext ? this.byExt.get(ext) : undefined;
    if (hit) return hit;
    if (mime) {
      const probe = mime.startsWith("image/")
        ? "png"
        : mime.startsWith("video/")
          ? "mp4"
          : mime.startsWith("audio/")
            ? "mp3"
            : mime === "application/pdf"
              ? "pdf"
              : null;
      const viaMime = probe ? this.byExt.get(probe) : undefined;
      if (viaMime) return viaMime;
    }
    return this.other;
  }
}

/** Validates a whole category config; returns a list of problems (empty = OK). */
export function validateConfig(cfg: CategoryConfig): string[] {
  const problems: string[] = [];
  const seen = new Set<string>();
  const otherErr = validateFolderName(cfg.otherCategory);
  if (otherErr) problems.push(`"Other" folder: ${otherErr}`);
  seen.add(cfg.otherCategory.toLowerCase());
  for (const c of cfg.categories) {
    const err = validateFolderName(c.name);
    if (err) problems.push(`${c.name || "(unnamed)"}: ${err}`);
    if (seen.has(c.name.toLowerCase())) problems.push(`"${c.name}" is used more than once`);
    seen.add(c.name.toLowerCase());
    for (const e of c.extensions) {
      if (!normalizeExtension(e)) problems.push(`${c.name}: "${e}" is not a valid extension`);
    }
  }
  return problems;
}

export function isExcluded(name: string, opts: ScanOptions): boolean {
  const lower = name.toLowerCase();
  return (
    opts.excludedNames.some((n) => n.toLowerCase() === lower) ||
    opts.excludedSuffixes.some((s) => lower.endsWith(s.toLowerCase())) ||
    opts.excludedPrefixes.some((p) => lower.startsWith(p.toLowerCase()))
  );
}

export function sizeBand(bytes: number): string {
  const MB = 1024 * 1024;
  if (bytes < MB) return "Small (under 1 MB)";
  if (bytes < 100 * MB) return "Medium (1-100 MB)";
  if (bytes < 1024 * MB) return "Large (100 MB-1 GB)";
  return "Huge (over 1 GB)";
}
