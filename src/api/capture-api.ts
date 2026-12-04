import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  commands,
  type AppSettings,
  type ExportResult,
  type FragmentPreview,
  type FramePreview,
  type HistoryEntry,
  type HistoryPage,
  type ThemeMode,
  type TranslationLanguages,
  type TranslationModel,
  type TranslationResult,
} from "@/bindings";

export type ResolvedSettings = {
  model: string;
  languages: TranslationLanguages;
  theme: ThemeMode;
  shortcut: string;
};

export const defaultSettings: ResolvedSettings = {
  model: "",
  languages: { source: "en", target: "uk" },
  theme: "system",
  shortcut: "Ctrl+Shift+L",
};

function resolveSettings(settings: AppSettings): ResolvedSettings {
  return {
    model: settings.model ?? defaultSettings.model,
    languages: settings.languages ?? defaultSettings.languages,
    theme: settings.theme ?? defaultSettings.theme,
    shortcut: settings.shortcut ?? defaultSettings.shortcut,
  };
}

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

export function onSettingsUpdated(
  target: "main" | "result",
  cb: (settings: ResolvedSettings) => void,
): Promise<UnlistenFn> {
  return listen<AppSettings>("settings-updated", (event) => cb(resolveSettings(event.payload)), {
    target,
  });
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

export function listTranslationModels(): Promise<TranslationModel[]> {
  return unwrap(commands.listTranslationModels());
}

export function translateText(
  model: string,
  text: string,
  languages: TranslationLanguages,
): Promise<TranslationResult> {
  return unwrap(commands.translateText(model, text, languages));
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

export function exportAnkiTsv(): Promise<ExportResult> {
  return unwrap(commands.exportAnkiTsv());
}

export function revealLastExport(): Promise<null> {
  return unwrap(commands.revealLastExport());
}

export async function getSettings(): Promise<ResolvedSettings> {
  return resolveSettings(await unwrap(commands.getSettings()));
}

export async function updateSettings(settings: ResolvedSettings): Promise<ResolvedSettings> {
  return resolveSettings(await unwrap(commands.updateSettings(settings)));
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
