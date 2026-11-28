import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { cn } from "cn";
import { Bookmark, BookmarkCheck, Download, FolderOpen, RefreshCw } from "lucide-react";
import {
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

  const refreshCurrent = useEffectEvent(() => {
    load(query, filter);
  });

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    function refresh() {
      if (!disposed) {
        refreshCurrent();
      }
    }

    void onHistoryUpdated(refresh)
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});

    window.addEventListener("focus", refresh);
    return () => {
      disposed = true;
      unlisten?.();
      window.removeEventListener("focus", refresh);
    };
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

  const description = !loaded
    ? "Останні збережені переклади."
    : activeQuery !== ""
      ? activeFilter === "export"
        ? page.entries.length < page.matched
          ? `У добірці до експорту показано ${page.entries.length} із ${page.matched} знайдених (позначено ${page.exportTotal}).`
          : `У добірці до експорту знайдено ${page.matched} із ${page.exportTotal}.`
        : page.entries.length < page.matched
          ? `Показано ${page.entries.length} із ${page.matched} знайдених (усього ${page.total}).`
          : `Знайдено ${page.matched} з ${page.total}.`
      : activeFilter === "export"
        ? page.exportTotal === 0
          ? "Фраз до експорту ще немає."
          : page.entries.length < page.exportTotal
            ? `До експорту показано ${page.entries.length} із ${page.exportTotal}.`
            : `Позначено до експорту: ${page.exportTotal}.`
        : page.total === 0
          ? "Успішні переклади зберігаються локально."
          : page.entries.length < page.total
            ? `Показано ${page.entries.length} із ${page.total} збережених.`
            : `Збережено записів: ${page.total}.`;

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
            <AlertTitle>Не вдалося оновити позначку</AlertTitle>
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
