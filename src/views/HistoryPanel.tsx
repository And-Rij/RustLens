import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { cn } from "cn";
import { RefreshCw } from "lucide-react";
import { errorMessage, listHistory, onHistoryUpdated } from "@/api/capture-api";
import type { HistoryPage } from "@/bindings";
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

const emptyPage: HistoryPage = {
  entries: [],
  total: 0,
  matched: 0,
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
  const [loaded, setLoaded] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const searchInputRef = useRef<HTMLInputElement>(null);
  const latestRequest = useRef(0);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const load = useCallback((search: string) => {
    const trimmed = search.trim();
    const request = ++latestRequest.current;
    setLoading(true);
    void listHistory(trimmed || null)
      .then((result) => {
        if (!mounted.current || request !== latestRequest.current) return;
        setPage(result);
        setActiveQuery(trimmed);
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
      load("");
      return;
    }

    const timer = window.setTimeout(() => {
      load(trimmed);
    }, 120);
    return () => window.clearTimeout(timer);
  }, [load, query]);

  const refreshCurrent = useEffectEvent(() => {
    load(query);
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

  const description = !loaded
    ? "Останні збережені переклади."
    : activeQuery !== ""
      ? page.entries.length < page.matched
        ? `Показано ${page.entries.length} із ${page.matched} знайдених (усього ${page.total}).`
        : `Знайдено ${page.matched} з ${page.total}.`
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
            onClick={() => load(query)}
          >
            <RefreshCw data-icon="inline-start" aria-hidden="true" />
            Оновити
          </Button>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {page.total > 0 || query !== "" ? (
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
        ) : null}

        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>Не вдалося завантажити історію</AlertTitle>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        ) : null}

        {!loaded && loading ? (
          <p role="status" className="text-sm text-muted-foreground">
            Завантажуємо історію…
          </p>
        ) : page.total === 0 && !error && activeQuery === "" ? (
          <Empty className="p-8">
            <EmptyHeader>
              <EmptyTitle>Історія порожня</EmptyTitle>
              <EmptyDescription>
                Успішні переклади автоматично з’являтимуться тут.
              </EmptyDescription>
            </EmptyHeader>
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
                  <div className="flex items-center justify-between gap-2">
                    <Badge variant="secondary">
                      {entry.sourceLang} → {entry.targetLang}
                    </Badge>
                    <time
                      dateTime={entry.createdAt}
                      className="text-xs text-muted-foreground tabular-nums"
                    >
                      {formatTimestamp(entry.createdAt)}
                    </time>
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
