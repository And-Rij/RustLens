import { useState } from "react";
import { Bookmark, BookmarkCheck } from "lucide-react";
import { errorMessage, onHistoryEntryUpdated, setHistoryExportMark } from "@/api/capture-api";
import type { HistoryEntry } from "@/bindings";
import { Button } from "@/components/ui/button";
import { useTauriEvent } from "@/hooks/use-tauri-event";

type ExportMarkState = {
  historyId: number;
  marked: boolean;
  updating: boolean;
  error: string | null;
};

/** Export mark of a history entry shown outside the History screen, kept in sync across windows. */
export function useExportMark(historyId: number | null, initialMarked: boolean, compact: boolean) {
  const [state, setState] = useState<ExportMarkState | null>(null);
  const mark =
    historyId !== null && state?.historyId === historyId
      ? state
      : { historyId, marked: initialMarked, updating: false, error: null };

  useTauriEvent(
    (callback) => onHistoryEntryUpdated(compact ? "result" : "main", callback),
    (entry: HistoryEntry) => {
      if (entry.id !== historyId) return;
      setState((previous) => ({
        historyId: entry.id,
        marked: entry.markedForExport,
        updating: previous?.historyId === entry.id && previous.updating,
        error: null,
      }));
    },
  );

  async function toggle() {
    if (historyId === null || mark.updating) return;

    setState({ historyId, marked: mark.marked, updating: true, error: null });
    try {
      const updated = await setHistoryExportMark(historyId, !mark.marked);
      setState({ historyId, marked: updated.markedForExport, updating: false, error: null });
    } catch (error) {
      setState({ historyId, marked: mark.marked, updating: false, error: errorMessage(error) });
    }
  }

  return { mark, toggle };
}

export function ExportMarkButton({
  marked,
  updating,
  onToggle,
}: {
  marked: boolean;
  updating: boolean;
  onToggle: () => void;
}) {
  return (
    <Button
      type="button"
      variant={marked ? "secondary" : "outline"}
      size="sm"
      aria-pressed={marked}
      disabled={updating}
      onClick={onToggle}
    >
      {marked ? (
        <BookmarkCheck data-icon="inline-start" aria-hidden="true" />
      ) : (
        <Bookmark data-icon="inline-start" aria-hidden="true" />
      )}
      {marked ? "В експорті" : "До експорту"}
    </Button>
  );
}
