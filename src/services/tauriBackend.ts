import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Backend,
  CategoryConfig,
  FolderInfo,
  ImportReport,
  OperationReport,
  OperationSummary,
  OrganizeProgress,
  Plan,
  PlanOptions,
  PlatformInfo,
  RecoveryNote,
  ScanOptions,
  ScanSummary,
  Settings,
  UndoReport,
} from "../types/api";

/** Native adapter: every filesystem operation happens in Rust. */
export const tauriBackend: Backend = {
  capabilities: () => ({
    kind: "native",
    canMove: true,
    canWrite: true,
    canUndo: true,
    canChooseDestination: true,
    note: null,
  }),
  platformInfo: () => invoke<PlatformInfo>("platform_info"),
  loadSettings: () => invoke<Settings>("load_settings"),
  saveSettings: (settings) => invoke<string[]>("save_settings", { settings }),
  defaultSettings: () => invoke<Settings>("default_settings"),
  pickFolder: () => invoke<FolderInfo | null>("pick_folder"),
  pickDestination: () => invoke<FolderInfo | null>("pick_destination"),
  importFiles: () => invoke<ImportReport>("import_files"),
  createDemoFolder: () => invoke<FolderInfo>("create_demo_folder"),

  async scanFolder(root: string, options: ScanOptions, allowProtected: boolean, onProgress) {
    const unlisten = await listen<{ found: number }>("scan-progress", (e) => onProgress(e.payload.found));
    try {
      return await invoke<ScanSummary>("scan_folder", { root, options, allowProtected });
    } finally {
      unlisten();
    }
  },
  cancelScan: () => invoke("cancel_scan"),
  buildPlan: (categories: CategoryConfig, options: PlanOptions, allowProtected: boolean) =>
    invoke<Plan>("build_plan", { categories, options, allowProtected }),

  async executePlan(planId, selectedIds, confirmReplace, onProgress) {
    const unlisten = await listen<OrganizeProgress>("organize-progress", (e) => onProgress(e.payload));
    try {
      return await invoke<OperationReport>("execute_plan", { planId, selectedIds, confirmReplace });
    } finally {
      unlisten();
    }
  },
  cancelExecute: () => invoke("cancel_execute"),
  listHistory: () => invoke<OperationSummary[]>("list_history"),
  undoOperation: (opId, restoreWithSuffix) => invoke<UndoReport>("undo_operation", { opId, restoreWithSuffix }),
  takeRecoveryNotes: () => invoke<RecoveryNote[]>("take_recovery_notes"),
};
