import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { commands } from "@/bindings";

export function onCaptureRequested(cb: () => void): Promise<UnlistenFn> {
  return listen("capture-requested", cb);
}

export async function getShortcutError(): Promise<string | null> {
  const result = await commands.getShortcutStatus();

  if (result.status === "error") {
    throw new Error(result.error);
  }

  return result.data;
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) {
    return error.message;
  }

  return String(error);
}
