// Mirrors the serde types in src-tauri/src (camelCase). Keep in sync.

export interface CategoryRule {
  name: string;
  icon: string;
  extensions: string[];
}

export interface CategoryConfig {
  otherCategory: string;
  categories: CategoryRule[];
}

export interface ScanOptions {
  recursive: boolean;
  includeHidden: boolean;
  followSymlinks: boolean;
  excludedNames: string[];
  excludedSuffixes: string[];
  excludedPrefixes: string[];
}

export type ConflictPolicy = "keepBoth" | "skip" | "replace";

export interface PlanOptions {
  destination: string | null;
  byDate: boolean;
  bySize: boolean;
  conflictPolicy: ConflictPolicy;
}

export interface Settings {
  categories: CategoryConfig;
  scan: ScanOptions;
  organize: PlanOptions;
}

export interface FolderInfo {
  path: string;
  name: string;
  protectedReason: string | null;
}

export interface PlatformInfo {
  os: string;
  mobile: boolean;
  canPickFolders: boolean;
  workspace: string | null;
}

export interface ScanIssue {
  path: string;
  message: string;
}

export interface ScanSummary {
  root: string;
  fileCount: number;
  skipped: number;
  issues: ScanIssue[];
  cancelled: boolean;
}

export type Conflict = "existsOnDisk" | "sameNameInBatch";

export interface PlanItem {
  id: number;
  source: string;
  relativeSource: string;
  fileName: string;
  extension: string;
  category: string;
  size: number;
  modified: number | null;
  destinationDir: string;
  destination: string;
  relativeDestination: string;
  conflict: Conflict | null;
  willMove: boolean;
  note: string | null;
}

export interface CategorySummary {
  name: string;
  count: number;
  bytes: number;
}

export interface Plan {
  id: string;
  sourceRoot: string;
  destinationRoot: string;
  options: PlanOptions;
  items: PlanItem[];
  categories: CategorySummary[];
  totalFiles: number;
  totalBytes: number;
  unknownCount: number;
  conflictCount: number;
  alreadyInPlace: number;
}

export type ItemStatus = "moved" | "skipped" | "failed" | "notRun";

export interface ItemResult {
  id: number;
  fileName: string;
  status: ItemStatus;
  destination: string | null;
  message: string | null;
}

export interface OperationReport {
  opId: string;
  moved: number;
  skipped: number;
  failed: number;
  notRun: number;
  cancelled: boolean;
  copiedAcrossVolumes: number;
  metadataNotPreserved: number;
  items: ItemResult[];
}

export interface OrganizeProgress {
  done: number;
  total: number;
  item: ItemResult;
}

export interface OperationSummary {
  opId: string;
  createdAt: number;
  sourceRoot: string;
  destinationRoot: string;
  moved: number;
  skipped: number;
  failed: number;
  finished: boolean;
  cancelled: boolean;
  undone: boolean;
  restored: number;
  interrupted: boolean;
}

export interface UndoItem {
  fileName: string;
  restoredTo: string | null;
  error: string | null;
}

export interface UndoReport {
  opId: string;
  restored: number;
  failed: number;
  blockedByExisting: number;
  items: UndoItem[];
}

export interface RecoveryNote {
  opId: string;
  fileName: string;
  outcome: string;
}

export interface ImportReport {
  imported: number;
  failed: string[];
}

/** What this runtime can really do. The browser build is honest about its limits. */
export interface Capabilities {
  kind: "native" | "web";
  /** Files are really moved (native). Web with File System Access copies instead. */
  canMove: boolean;
  /** Web without File System Access: preview only. */
  canWrite: boolean;
  canUndo: boolean;
  canChooseDestination: boolean;
  note: string | null;
}

export interface Backend {
  capabilities(): Capabilities;
  platformInfo(): Promise<PlatformInfo>;
  loadSettings(): Promise<Settings>;
  saveSettings(s: Settings): Promise<string[]>;
  defaultSettings(): Promise<Settings>;
  pickFolder(): Promise<FolderInfo | null>;
  pickDestination(): Promise<FolderInfo | null>;
  importFiles(): Promise<ImportReport>;
  createDemoFolder(): Promise<FolderInfo>;
  scanFolder(
    root: string,
    options: ScanOptions,
    allowProtected: boolean,
    onProgress: (found: number) => void,
  ): Promise<ScanSummary>;
  cancelScan(): Promise<void>;
  buildPlan(categories: CategoryConfig, options: PlanOptions, allowProtected: boolean): Promise<Plan>;
  executePlan(
    planId: string,
    selectedIds: number[],
    confirmReplace: boolean,
    onProgress: (p: OrganizeProgress) => void,
  ): Promise<OperationReport>;
  cancelExecute(): Promise<void>;
  listHistory(): Promise<OperationSummary[]>;
  undoOperation(opId: string, restoreWithSuffix: boolean): Promise<UndoReport>;
  takeRecoveryNotes(): Promise<RecoveryNote[]>;
}
