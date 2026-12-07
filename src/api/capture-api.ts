import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  commands,
  type AppSettings,
  type BuiltinStatus,
  type EngineKind,
  type ExportResult,
  type FragmentPreview,
  type FramePreview,
  type HistoryEntry,
  type HistoryPage,
  type TranslationEngine,
  type TranslationLanguages,
  type TranslationModel,
  type TranslationResult,
} from "@/bindings";

// Placeholder until `getSettings` answers; Rust owns the real defaults.
export const defaultSettings: AppSettings = {
  model: "",
  languages: { source: "en", target: "uk" },
  theme: "system",
  shortcut: "Ctrl+Shift+L",
  engine: { kind: "llamaApp", customUrl: "", extraParams: "" },
};

type CommandResult<T> = { status: "ok"; data: T } | { status: "error"; error: string };

/** Peel the specta result union so callers work with plain values or errors. */
async function unwrap<T>(result: Promise<CommandResult<T>>): Promise<T> {
  const value = await result;

  if (value.status === "error") {
    throw new Error(value.error);
  }

  return value.data;
}

export function onCaptureRequested(cb: () => void): Promise<UnlistenFn> {
  return listen("capture-requested", cb);
}

export function onCaptureError(cb: (message: string) => void): Promise<UnlistenFn> {
  return listen<string>("capture-error", (event) => cb(event.payload));
}

export function onFragmentReady(target: "main" | "result", cb: () => void): Promise<UnlistenFn> {
  return listen("fragment-ready", () => cb(), { target });
}

export function onHistoryUpdated(cb: () => void): Promise<UnlistenFn> {
  return listen("history-updated", () => cb(), { target: "main" });
}

export function onHistoryEntryUpdated(
  target: "main" | "result",
  cb: (entry: HistoryEntry) => void,
): Promise<UnlistenFn> {
  return listen<HistoryEntry>("history-entry-updated", (event) => cb(event.payload), { target });
}

export function onSettingsUpdated(
  target: "main" | "result",
  cb: (settings: AppSettings) => void,
): Promise<UnlistenFn> {
  return listen<AppSettings>("settings-updated", (event) => cb(event.payload), { target });
}

export function onApiKeyUpdated(
  target: "main" | "result",
  cb: (kind: EngineKind) => void,
): Promise<UnlistenFn> {
  return listen<EngineKind>("api-key-updated", (event) => cb(event.payload), { target });
}

export function hasApiKey(kind: EngineKind): Promise<boolean> {
  return unwrap(commands.hasApiKey(kind));
}

/** An empty key deletes the stored one. */
export function setApiKey(kind: EngineKind, key: string): Promise<null> {
  return unwrap(commands.setApiKey(kind, key));
}

export function onBuiltinProgress(cb: (status: BuiltinStatus) => void): Promise<UnlistenFn> {
  return listen<BuiltinStatus>("builtin-model-progress", (event) => cb(event.payload), {
    target: "main",
  });
}

export function getBuiltinStatus(): Promise<BuiltinStatus> {
  return commands.getBuiltinStatus();
}

export function downloadBuiltinModel(): Promise<BuiltinStatus> {
  return unwrap(commands.downloadBuiltinModel());
}

export function cancelBuiltinDownload(): Promise<null> {
  return unwrap(commands.cancelBuiltinDownload());
}

export function deleteBuiltinModel(): Promise<BuiltinStatus> {
  return unwrap(commands.deleteBuiltinModel());
}

export function openGemmaTerms(): Promise<null> {
  return unwrap(commands.openGemmaTerms());
}

export function getShortcutError(): Promise<string | null> {
  return unwrap(commands.getShortcutStatus());
}

export function setShortcutPaused(paused: boolean): Promise<null> {
  return unwrap(commands.setShortcutPaused(paused));
}

export function startCapture(): Promise<null> {
  return unwrap(commands.startCapture());
}

export function getCaptureFrame(): Promise<FramePreview> {
  return unwrap(commands.getCaptureFrame());
}

export function showOverlay(): Promise<null> {
  return unwrap(commands.showOverlay());
}

export function submitSelection(
  x: number,
  y: number,
  width: number,
  height: number,
): Promise<null> {
  return unwrap(commands.submitSelection(x, y, width, height));
}

export function getFragment(): Promise<FragmentPreview | null> {
  return unwrap(commands.getFragment());
}

export function hideResultWindow(): Promise<null> {
  return unwrap(commands.hideResultWindow());
}

export function recognizeFragment(id: number): Promise<string> {
  return unwrap(commands.recognizeFragment(id));
}

export function listTranslationModels(engine: TranslationEngine): Promise<TranslationModel[]> {
  return unwrap(commands.listTranslationModels(engine));
}

export function translateText(
  engine: TranslationEngine,
  model: string,
  text: string,
  languages: TranslationLanguages,
): Promise<TranslationResult> {
  return unwrap(commands.translateText(engine, model, text, languages));
}

export function listHistory(
  query: string | null = null,
  exportOnly: boolean | null = null,
  limit: number | null = null,
): Promise<HistoryPage> {
  return unwrap(commands.listHistory(query, exportOnly, limit));
}

export function setHistoryExportMark(
  id: number,
  marked: boolean,
): Promise<HistoryEntry> {
  return unwrap(commands.setHistoryExportMark(id, marked));
}

export function deleteHistoryEntry(id: number): Promise<null> {
  return unwrap(commands.deleteHistoryEntry(id));
}

export function exportAnkiTsv(): Promise<ExportResult> {
  return unwrap(commands.exportAnkiTsv());
}

export function revealLastExport(): Promise<null> {
  return unwrap(commands.revealLastExport());
}

export function getSettings(): Promise<AppSettings> {
  return unwrap(commands.getSettings());
}

export function updateSettings(settings: AppSettings): Promise<AppSettings> {
  return unwrap(commands.updateSettings(settings));
}

export function cancelCapture(): Promise<null> {
  return unwrap(commands.cancelCapture());
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) {
    return error.message;
  }

  return String(error);
}
