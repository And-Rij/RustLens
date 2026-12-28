import {
  startTransition,
  useActionState,
  useCallback,
  useEffect,
  useEffectEvent,
  useId,
  useOptimistic,
  useRef,
  useState,
  useTransition,
} from "react";
import { cn } from "cn";
import {
  Bookmark,
  BookmarkCheck,
  Download,
  FolderOpen,
  Pencil,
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
  updateHistoryEntry,
} from "@/api/capture-api";
import type {
  ExportResult,
  HistoryEdit,
  HistoryEntry,
  HistoryPage,
  WordDetails,
} from "@/bindings";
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
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Textarea } from "@/components/ui/textarea";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useTauriEvent } from "@/hooks/use-tauri-event";

type HistoryFilter = "all" | "export";

type ExportStatus =
  | { status: "idle" }
  | { status: "done"; result: ExportResult }
  | { status: "error"; message: string };

// Actions return failures as state: a rejected action would need an Error Boundary.
async function runExport(): Promise<ExportStatus> {
  try {
    return { status: "done", result: await exportAnkiTsv() };
  } catch (reason: unknown) {
    return { status: "error", message: errorMessage(reason) };
  }
}

async function runReveal(): Promise<string | null> {
  try {
    await revealLastExport();
    return null;
  } catch (reason: unknown) {
    return errorMessage(reason);
  }
}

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

  if (page.total === 0) return "Успішні переклади й пояснені слова зберігаються локально.";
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
  const [exportStatus, exportAction, exporting] = useActionState(runExport, { status: "idle" });
  const [revealError, revealAction, revealing] = useActionState(runReveal, null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const latestRequest = useRef(0);

  const load = useCallback((search: string, nextFilter: HistoryFilter) => {
    const trimmed = search.trim();
    const request = ++latestRequest.current;
    setLoading(true);
    void listHistory(trimmed || null, nextFilter === "export")
      .then((result) => {
        if (request !== latestRequest.current) return;
        setPage(result);
        setActiveQuery(trimmed);
        setActiveFilter(nextFilter);
        setError(null);
        setLoaded(true);
        setLoading(false);
      })
      .catch((reason: unknown) => {
        if (request !== latestRequest.current) return;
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

  // Rows confirm their own change here so the optimistic value never flickers back
  // while the `history-updated` reload is still on its way.
  const replaceEntry = useCallback((updated: HistoryEntry) => {
    setPage((current) => ({
      ...current,
      entries: current.entries.map((entry) => (entry.id === updated.id ? updated : entry)),
    }));
  }, []);

  const removeEntry = useCallback((id: number) => {
    setPage((current) => ({
      ...current,
      entries: current.entries.filter((entry) => entry.id !== id),
    }));
  }, []);

  const description = loaded
    ? describePage(page, activeQuery, activeFilter)
    : "Останні збережені переклади й слова.";

  return (
    <Card>
      <CardHeader>
        <CardTitle>Історія</CardTitle>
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
                disabled={page.exportTotal === 0 || exporting}
                onClick={() => startTransition(exportAction)}
              >
                <Download data-icon="inline-start" aria-hidden="true" />
                {exporting ? "Експортуємо…" : "Експорт в Anki"}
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
                  ? "Позначки знято. Якщо імпорт в Anki не вдасться, позначте записи знову."
                  : "Позначки не вдалося зняти — зніміть їх вручну, щоб не експортувати фрази повторно."}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={revealing}
                onClick={() => startTransition(revealAction)}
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

        {revealError ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>Не вдалося відкрити папку</AlertTitle>
            <AlertDescription>{revealError}</AlertDescription>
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
                Успішні переклади й пояснені слова автоматично з’являтимуться тут.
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
              <HistoryRow
                key={entry.id}
                entry={entry}
                first={index === 0}
                last={index === page.entries.length - 1}
                onError={setActionError}
                onChanged={replaceEntry}
                onDeleted={removeEntry}
              />
            ))}
          </ul>
        ) : null}
      </CardContent>
    </Card>
  );
}

function HistoryRow({
  entry,
  first,
  last,
  onError,
  onChanged,
  onDeleted,
}: {
  entry: HistoryEntry;
  first: boolean;
  last: boolean;
  onError: (message: string | null) => void;
  onChanged: (entry: HistoryEntry) => void;
  onDeleted: (id: number) => void;
}) {
  const [shown, setShown] = useOptimistic(entry);
  const [removing, setRemoving] = useOptimistic(false);
  const [pending, startRowTransition] = useTransition();
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [editing, setEditing] = useState(false);
  const editButtonRef = useRef<HTMLButtonElement>(null);

  function finishEditing(updated: HistoryEntry | null) {
    setEditing(false);
    if (updated) startTransition(() => onChanged(updated));
    editButtonRef.current?.focus();
  }

  function toggleExportMark() {
    const marked = !shown.markedForExport;
    onError(null);
    startRowTransition(async () => {
      setShown({ ...shown, markedForExport: marked });
      try {
        const updated = await setHistoryExportMark(entry.id, marked);
        startTransition(() => onChanged(updated));
      } catch (reason: unknown) {
        onError(errorMessage(reason));
      }
    });
  }

  function deleteEntry() {
    setConfirmDelete(false);
    onError(null);
    startRowTransition(async () => {
      setRemoving(true);
      try {
        await deleteHistoryEntry(entry.id);
        startTransition(() => onDeleted(entry.id));
      } catch (reason: unknown) {
        onError(errorMessage(reason));
      }
    });
  }

  if (removing) return null;

  return (
    <li className="flex flex-col">
      {first ? null : <Separator />}
      <div className={cn("flex flex-col gap-2 py-4", first && "pt-0", last && "pb-0")}>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Badge variant="secondary">
              {shown.sourceLang} → {shown.targetLang}
            </Badge>
            {shown.word ? <Badge variant="outline">Слово</Badge> : null}
          </div>
          <div className="flex items-center gap-2">
            <time
              dateTime={shown.createdAt}
              className="text-xs text-muted-foreground tabular-nums"
            >
              {formatTimestamp(shown.createdAt)}
            </time>
            <Button
              type="button"
              variant={shown.markedForExport ? "secondary" : "outline"}
              size="sm"
              aria-pressed={shown.markedForExport}
              disabled={pending}
              onClick={toggleExportMark}
            >
              {shown.markedForExport ? (
                <BookmarkCheck data-icon="inline-start" aria-hidden="true" />
              ) : (
                <Bookmark data-icon="inline-start" aria-hidden="true" />
              )}
              {shown.markedForExport ? "В експорті" : "До експорту"}
            </Button>
            <Button
              ref={editButtonRef}
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label="Редагувати запис"
              title="Редагувати запис"
              disabled={pending}
              onClick={() => setEditing(true)}
            >
              <Pencil aria-hidden="true" />
            </Button>
            {confirmDelete ? (
              <Button
                type="button"
                variant="destructive"
                size="sm"
                autoFocus
                disabled={pending}
                onClick={deleteEntry}
                onBlur={() => setConfirmDelete(false)}
                onKeyDown={(event) => {
                  if (event.key === "Escape") {
                    event.preventDefault();
                    setConfirmDelete(false);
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
                disabled={pending}
                onClick={() => setConfirmDelete(true)}
              >
                <Trash2 aria-hidden="true" />
              </Button>
            )}
          </div>
        </div>
        {editing ? (
          <HistoryEditForm entry={shown} onDone={finishEditing} />
        ) : shown.word ? (
          <WordDetailsView entry={shown} word={shown.word} />
        ) : (
          <>
            <p lang={shown.targetLang} className="whitespace-pre-wrap text-sm leading-relaxed">
              {shown.translatedText}
            </p>
            <p
              lang={shown.sourceLang}
              className="whitespace-pre-wrap text-sm leading-relaxed text-muted-foreground"
            >
              {shown.sourceText}
            </p>
          </>
        )}
      </div>
    </li>
  );
}

function WordDetailsView({ entry, word }: { entry: HistoryEntry; word: WordDetails }) {
  return (
    <>
      <p className="text-sm font-semibold">
        <span lang={entry.sourceLang}>{entry.sourceText}</span>
        {word.lemma.toLocaleLowerCase() !== entry.sourceText.toLocaleLowerCase() ? (
          <span lang={entry.sourceLang} title="Словникова форма" className="font-normal">
            {" "}({word.lemma})
          </span>
        ) : null}
        {entry.translatedText ? (
          <span lang={entry.targetLang} className="font-normal text-muted-foreground">
            {" "}— {entry.translatedText}
          </span>
        ) : null}
      </p>
      <p lang={entry.sourceLang} className="text-sm leading-relaxed">{word.meaning}</p>
      {word.examples.length > 0 ? (
        <ul
          lang={entry.sourceLang}
          className="flex list-disc flex-col gap-1 pl-4 text-sm text-muted-foreground"
        >
          {word.examples.map((example, index) => (
            <li key={index}>{example}</li>
          ))}
        </ul>
      ) : null}
      {word.context ? (
        <p
          lang={entry.sourceLang}
          className="whitespace-pre-wrap text-sm leading-relaxed text-muted-foreground"
        >
          {word.context}
        </p>
      ) : null}
    </>
  );
}

/** Fields are uncontrolled: the row keeps showing the saved entry until Rust confirms the edit. */
function HistoryEditForm({
  entry,
  onDone,
}: {
  entry: HistoryEntry;
  onDone: (updated: HistoryEntry | null) => void;
}) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const id = useId();
  const word = entry.word;

  async function save(form: HTMLFormElement) {
    const data = new FormData(form);
    const text = (name: string) => String(data.get(name) ?? "");
    const edit: HistoryEdit = {
      sourceText: text("source"),
      translatedText: text("translation"),
      word: word
        ? {
            lemma: text("lemma"),
            meaning: text("meaning"),
            examples: text("examples").split("\n"),
            context: text("context"),
          }
        : null,
    };
    setSaving(true);
    setError(null);
    try {
      onDone(await updateHistoryEntry(entry.id, edit));
    } catch (reason: unknown) {
      setError(errorMessage(reason));
      setSaving(false);
    }
  }

  const field = (name: string, label: string, value: string, lang: string, multiline = false) => (
    <Field>
      <FieldLabel htmlFor={`${id}-${name}`}>{label}</FieldLabel>
      {multiline ? (
        <Textarea
          id={`${id}-${name}`}
          name={name}
          lang={lang}
          defaultValue={value}
          autoFocus={name === "source"}
        />
      ) : (
        <Input
          id={`${id}-${name}`}
          name={name}
          lang={lang}
          defaultValue={value}
          autoFocus={name === "source"}
        />
      )}
    </Field>
  );

  return (
    <form
      aria-label="Редагування запису"
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void save(event.currentTarget);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onDone(null);
        } else if (event.key === "Enter" && event.ctrlKey) {
          event.preventDefault();
          event.currentTarget.requestSubmit();
        }
      }}
    >
      <fieldset disabled={saving} className="contents">
        <FieldGroup>
          {word ? (
            <>
              {field("source", "Слово з рядка", entry.sourceText, entry.sourceLang)}
              {field("lemma", "Словникова форма", word.lemma, entry.sourceLang)}
              {field("translation", "Переклад", entry.translatedText, entry.targetLang)}
              {field("meaning", "Значення", word.meaning, entry.sourceLang, true)}
              {field("examples", "Приклади, по одному в рядку", word.examples.join("\n"), entry.sourceLang, true)}
              {field("context", "Рядок із гри", word.context, entry.sourceLang, true)}
            </>
          ) : (
            <>
              {field("source", "Оригінал", entry.sourceText, entry.sourceLang, true)}
              {field("translation", "Переклад", entry.translatedText, entry.targetLang, true)}
            </>
          )}
        </FieldGroup>
        {error ? <FieldError>{error}</FieldError> : null}
        <div className="flex gap-2">
          <Button type="submit" size="sm">
            {saving ? "Зберігаємо…" : "Зберегти"}
          </Button>
          <Button type="button" variant="outline" size="sm" onClick={() => onDone(null)}>
            Скасувати
          </Button>
        </div>
      </fieldset>
    </form>
  );
}
