import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { cn } from "cn";
import {
  Bookmark,
  BookmarkCheck,
  Download,
  FolderOpen,
  RefreshCw,
  Trash2,
} from "lucide-react";
import {
  deleteHistoryEntry,
  errorMessage,
  exportAnkiTsv,
  listHistory,
  onHistoryUpdated,
  revealLastExport,
  setHistoryExportMark,
} from "@/api/capture-api";
import type { ExportResult, HistoryEntry, HistoryPage } from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useTauriEvent } from "@/hooks/use-tauri-event";

type HistoryFilter = "all" | "export";

type ExportStatus =
  | { status: "idle" }
  | { status: "running" }
  | { status: "done"; result: ExportResult }
  | { status: "error"; message: string };

const emptyPage: HistoryPage = {
  entries: [],
  total: 0,
  matched: 0,
  exportTotal: 0,
};

const timestampFormatter = new Intl.DateTimeFormat("uk-UA", {
  dateStyle: "short",
  timeStyle: "short",
});

function formatTimestamp(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : timestampFormatter.format(date);
}

function describePage(page: HistoryPage, query: string, filter: HistoryFilter): string {
  const shown = page.entries.length;

  if (query !== "") {
    if (filter === "export") {
      return shown < page.matched
        ? `У добірці до експорту показано ${shown} із ${page.matched} знайдених (позначено ${page.exportTotal}).`
        : `У добірці до експорту знайдено ${page.matched} із ${page.exportTotal}.`;
    }
    return shown < page.matched
      ? `Показано ${shown} із ${page.matched} знайдених (усього ${page.total}).`
      : `Знайдено ${page.matched} з ${page.total}.`;
  }

  if (filter === "export") {
    if (page.exportTotal === 0) return "Фраз до експорту ще немає.";
    return shown < page.exportTotal
      ? `До експорту показано ${shown} із ${page.exportTotal}.`
      : `Позначено до експорту: ${page.exportTotal}.`;
  }

  if (page.total === 0) return "Успішні переклади зберігаються локально.";
  return shown < page.total
    ? `Показано ${shown} із ${page.total} збережених.`
    : `Збережено записів: ${page.total}.`;
}

export default function HistoryPanel() {
  const [page, setPage] = useState<HistoryPage>(emptyPage);
  const [activeQuery, setActiveQuery] = useState("");
  const [activeFilter, setActiveFilter] = useState<HistoryFilter>("all");
  const [loaded, setLoaded] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const [pendingIds, setPendingIds] = useState<number[]>([]);
  const [confirmDeleteId, setConfirmDeleteId] = useState<number | null>(null);
  const [exportStatus, setExportStatus] = useState<ExportStatus>({ status: "idle" });
  const [revealing, setRevealing] = useState(false);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const latestRequest = useRef(0);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const load = useCallback((search: string, nextFilter: HistoryFilter) => {
    const trimmed = search.trim();
    const request = ++latestRequest.current;
    setLoading(true);
    void listHistory(trimmed || null, nextFilter === "export")
      .then((result) => {
        if (!mounted.current || request !== latestRequest.current) return;
        setPage(result);
        setActiveQuery(trimmed);
        setActiveFilter(nextFilter);
        setError(null);
        setLoaded(true);
        setLoading(false);
      })
      .catch((reason: unknown) => {
        if (!mounted.current || request !== latestRequest.current) return;
        setError(errorMessage(reason));
        setLoaded(true);
        setLoading(false);
      });
  }, []);

  useEffect(() => {
    const trimmed = query.trim();
    if (trimmed === "") {
      load("", filter);
      return;
    }

    const timer = window.setTimeout(() => {
      load(trimmed, filter);
    }, 120);
    return () => window.clearTimeout(timer);
  }, [filter, load, query]);

  const refreshCurrent = useEffectEvent(() => load(query, filter));

  useTauriEvent(onHistoryUpdated, () => load(query, filter));

  useEffect(() => {
    const refresh = () => refreshCurrent();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, []);

  const clearSearch = useCallback(() => {
    setQuery("");
    searchInputRef.current?.focus();
  }, []);

  const toggleExportMark = useCallback(
    async (entry: HistoryEntry) => {
      if (pendingIds.includes(entry.id)) return;

      setPendingIds((current) => [...current, entry.id]);
      setActionError(null);
      try {
        await setHistoryExportMark(entry.id, !entry.markedForExport);
      } catch (reason: unknown) {
        if (mounted.current) {
          setActionError(errorMessage(reason));
        }
      } finally {
        if (mounted.current) {
          setPendingIds((current) => current.filter((id) => id !== entry.id));
        }
      }
    },
    [pendingIds],
  );

  const deleteEntry = useCallback(
    async (id: number) => {
      if (pendingIds.includes(id)) return;

      setConfirmDeleteId(null);
      setPendingIds((current) => [...current, id]);
      setActionError(null);
      try {
        await deleteHistoryEntry(id);
      } catch (reason: unknown) {
        if (mounted.current) {
          setActionError(errorMessage(reason));
        }
      } finally {
        if (mounted.current) {
          setPendingIds((current) => current.filter((pending) => pending !== id));
        }
      }
    },
    [pendingIds],
  );

  const handleExport = useCallback(async () => {
    if (exportStatus.status === "running" || page.exportTotal === 0) return;

    setExportStatus({ status: "running" });
    setActionError(null);
    try {
      const result = await exportAnkiTsv();
      if (mounted.current) {
        setExportStatus({ status: "done", result });
      }
    } catch (reason: unknown) {
      if (mounted.current) {
        setExportStatus({ status: "error", message: errorMessage(reason) });
      }
    }
  }, [exportStatus.status, page.exportTotal]);

  const handleRevealExport = useCallback(async () => {
    if (revealing) return;

    setRevealing(true);
    setActionError(null);
    try {
      await revealLastExport();
    } catch (reason: unknown) {
      if (mounted.current) {
        setActionError(errorMessage(reason));
      }
    } finally {
      if (mounted.current) {
        setRevealing(false);
      }
    }
  }, [revealing]);

  const description = loaded
    ? describePage(page, activeQuery, activeFilter)
    : "Останні збережені переклади.";

  return (
    <Card>
      <CardHeader>
        <CardTitle>Історія перекладів</CardTitle>
        <CardDescription>{description}</CardDescription>
        <CardAction>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={loading}
            onClick={() => load(query, filter)}
          >
            <RefreshCw data-icon="inline-start" aria-hidden="true" />
            Оновити
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {page.total > 0 || query !== "" || filter === "export" ? (
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <ToggleGroup
                aria-label="Фільтр історії"
                variant="outline"
                size="sm"
                value={[filter]}
                onValueChange={(values) => {
                  const next = values[0];
                  if (next === "all" || next === "export") {
                    setFilter(next);
                  }
                }}
              >
                <ToggleGroupItem value="all">Усі ({page.total})</ToggleGroupItem>
                <ToggleGroupItem value="export">
                  До експорту ({page.exportTotal})
                </ToggleGroupItem>
              </ToggleGroup>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={page.exportTotal === 0 || exportStatus.status === "running"}
                onClick={() => void handleExport()}
              >
                <Download data-icon="inline-start" aria-hidden="true" />
                {exportStatus.status === "running" ? "Експортуємо…" : "Експорт в Anki"}
              </Button>
            </div>
            <div className="flex flex-col gap-2">
              <label htmlFor="history-search" className="sr-only">
                Пошук в історії
              </label>
              <Input
                ref={searchInputRef}
                id="history-search"
                type="search"
                placeholder="Пошук за оригіналом або перекладом…"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && query !== "") {
                    event.preventDefault();
                    clearSearch();
                  }
                }}
              />
            </div>
          </div>
        ) : null}

        {exportStatus.status === "done" ? (
          <Alert role="status">
            <AlertTitle>Експортовано карток: {exportStatus.result.count}</AlertTitle>
            <AlertDescription className="flex flex-col items-start gap-2">
              <span className="break-all text-xs">{exportStatus.result.path}</span>
              <span>
                {exportStatus.result.marksCleared
                  ? "Позначки знято. Якщо імпорт в Anki не вдасться, позначте фрази знову."
                  : "Позначки не вдалося зняти — зніміть їх вручну, щоб не експортувати фрази повторно."}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={revealing}
                onClick={() => void handleRevealExport()}
              >
                <FolderOpen data-icon="inline-start" aria-hidden="true" />
                Відкрити папку
              </Button>
            </AlertDescription>
          </Alert>
        ) : exportStatus.status === "error" ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>Не вдалося експортувати в Anki</AlertTitle>
            <AlertDescription>{exportStatus.message}</AlertDescription>
          </Alert>
        ) : null}

        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>Не вдалося завантажити історію</AlertTitle>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}

        {actionError ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>Не вдалося змінити запис</AlertTitle>
            <AlertDescription>{actionError}</AlertDescription>
          </Alert>
        ) : null}

        {!loaded && loading ? (
          <p role="status" className="text-sm text-muted-foreground">
            Завантажуємо історію…
          </p>
        ) : page.total === 0 && !error && activeQuery === "" && activeFilter === "all" ? (
          <Empty className="p-8">
            <EmptyHeader>
              <EmptyTitle>Історія порожня</EmptyTitle>
              <EmptyDescription>
                Успішні переклади автоматично з’являтимуться тут.
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : page.entries.length === 0 && activeQuery === "" && activeFilter === "export" && !error ? (
          <Empty className="p-8">
            <EmptyHeader>
              <EmptyTitle>Список експорту порожній</EmptyTitle>
              <EmptyDescription>
                Позначте потрібні фрази кнопкою «До експорту».
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setFilter("all")}
              >
                Показати всі
              </Button>
            </EmptyContent>
          </Empty>
        ) : page.entries.length === 0 && activeQuery !== "" && !error ? (
          <Empty className="p-8">
            <EmptyHeader>
              <EmptyTitle>Нічого не знайдено</EmptyTitle>
              <EmptyDescription>
                Немає записів за запитом «{activeQuery}».
              </EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={clearSearch}
              >
                Очистити пошук
              </Button>
            </EmptyContent>
          </Empty>
        ) : page.entries.length > 0 ? (
          <ul
            aria-label="Список перекладів"
            className="flex max-h-[480px] flex-col overflow-y-auto"
          >
            {page.entries.map((entry, index) => (
              <li key={entry.id} className="flex flex-col">
                {index > 0 ? <Separator /> : null}
                <div
                  className={cn(
                    "flex flex-col gap-2 py-4",
                    index === 0 && "pt-0",
                    index === page.entries.length - 1 && "pb-0",
                  )}
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <Badge variant="secondary">
                      {entry.sourceLang} → {entry.targetLang}
                    </Badge>
                    <div className="flex items-center gap-2">
                      <time
                        dateTime={entry.createdAt}
                        className="text-xs text-muted-foreground tabular-nums"
                      >
                        {formatTimestamp(entry.createdAt)}
                      </time>
                      <Button
                        type="button"
                        variant={entry.markedForExport ? "secondary" : "outline"}
                        size="sm"
                        aria-pressed={entry.markedForExport}
                        disabled={pendingIds.includes(entry.id)}
                        onClick={() => void toggleExportMark(entry)}
                      >
                        {entry.markedForExport ? (
                          <BookmarkCheck data-icon="inline-start" aria-hidden="true" />
                        ) : (
                          <Bookmark data-icon="inline-start" aria-hidden="true" />
                        )}
                        {entry.markedForExport ? "В експорті" : "До експорту"}
                      </Button>
                      {confirmDeleteId === entry.id ? (
                        <Button
                          type="button"
                          variant="destructive"
                          size="sm"
                          autoFocus
                          disabled={pendingIds.includes(entry.id)}
                          onClick={() => void deleteEntry(entry.id)}
                          onBlur={() => setConfirmDeleteId(null)}
                          onKeyDown={(event) => {
                            if (event.key === "Escape") {
                              event.preventDefault();
                              setConfirmDeleteId(null);
                            }
                          }}
                        >
                          <Trash2 data-icon="inline-start" aria-hidden="true" />
                          Видалити?
                        </Button>
                      ) : (
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label="Видалити запис"
                          title="Видалити запис"
                          disabled={pendingIds.includes(entry.id)}
                          onClick={() => setConfirmDeleteId(entry.id)}
                        >
                          <Trash2 aria-hidden="true" />
                        </Button>
                      )}
                    </div>
                  </div>
                  <p className="whitespace-pre-wrap text-sm leading-relaxed">
                    {entry.translatedText}
                  </p>
                  <p className="whitespace-pre-wrap text-sm leading-relaxed text-muted-foreground">
                    {entry.sourceText}
                  </p>
                </div>
              </li>
            ))}
          </ul>
        ) : null}
      </CardContent>
    </Card>
  );
}
