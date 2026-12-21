import { isTauri } from "@tauri-apps/api/core";
import type { Backend } from "../types/api";
import { tauriBackend } from "./tauriBackend";
import { webBackend } from "./webBackend";

/** Native (Tauri) when running inside the app shell, otherwise the browser adapter. */
export const backend: Backend = isTauri() ? tauriBackend : webBackend;

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return JSON.stringify(e);
}
