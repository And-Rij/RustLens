import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Bookmark, BookmarkCheck } from "lucide-react";
import {
  errorMessage,
  listTranslationModels,
  onHistoryEntryUpdated,
  setHistoryExportMark,
  translateText,
} from "@/api/capture-api";
import type { HistoryEntry, TranslationLanguages, TranslationModel } from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";
import { useTauriEvent } from "@/hooks/use-tauri-event";

type Models =
  | { status: "loading" }
  | { status: "ready"; items: TranslationModel[] }
  | { status: "error"; message: string };

type Translation =
  | { status: "idle" }
  | { status: "loading" }
  | {
      status: "ready";
      source: string;
      model: string;
      languages: TranslationLanguages;
      text: string;
      historyId: number | null;
      historyError: string | null;
      markedForExport: boolean;
      exportUpdating: boolean;
      exportError: string | null;
    }
  | { status: "error"; message: string };

export type TranslationSettings = {
  model: string;
  languages: TranslationLanguages;
};

const languageOptions = [
  { code: "en", label: "Англійська" },
  { code: "pl", label: "Польська" },
  { code: "de", label: "Німецька" },
  { code: "uk", label: "Українська" },
] as const;

export default function TranslationPanel({
  children,
  text,
  edited,
  compact,
  settingsReady,
  settings,
  onSettingsChange,
}: {
  children: ReactNode;
  text: string;
  edited: boolean;
  compact: boolean;
  settingsReady: boolean;
  settings: TranslationSettings;
  onSettingsChange: (settings: TranslationSettings) => void;
}) {
  const [models, setModels] = useState<Models>({ status: "loading" });
  const [revision, setRevision] = useState(0);
  const [translation, setTranslation] = useState<Translation>({ status: "idle" });
  const request = useRef<"idle" | "pending" | "finished">("idle");

  useEffect(() => {
    let current = true;
    void listTranslationModels()
      .then((items) => {
        if (current) setModels({ status: "ready", items });
      })
      .catch((error: unknown) => {
        if (current) setModels({ status: "error", message: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [revision]);

  useTauriEvent(
    (callback) => onHistoryEntryUpdated(compact ? "result" : "main", callback),
    (entry: HistoryEntry) =>
      setTranslation((current) =>
        current.status === "ready" && current.historyId === entry.id
          ? { ...current, markedForExport: entry.markedForExport }
          : current,
      ),
  );

  const availableModels = models.status === "ready" ? models.items : [];
  const loadedModels = availableModels.filter(({ loaded }) => loaded);
  const defaultLoadedModel = compact && loadedModels.length === 1 ? loadedModels[0] : undefined;
  const onlyModel = availableModels.length === 1 ? availableModels[0] : undefined;
  const selectedModel = availableModels.find(({ id }) => id === settings.model) ??
    defaultLoadedModel ?? onlyModel;
  const model = selectedModel?.id ?? "";
  const modelLoaded = selectedModel?.loaded === true;
  const { languages } = settings;
  const sameLanguage = languages.source === languages.target;
  const source = text.trim();
  const canTranslate = source !== "" && model !== "" && !sameLanguage;
  const translating = translation.status === "loading";
  const hasCurrentResult =
    translation.status === "ready" &&
    translation.source === source &&
    translation.model === model &&
    translation.languages.source === languages.source &&
    translation.languages.target === languages.target;

  const translate = useCallback(async () => {
    if (!canTranslate || request.current === "pending") return;

    request.current = "pending";
    setTranslation({ status: "loading" });
    try {
      const result = await translateText(model, source, languages);
      setTranslation({
        status: "ready",
        source,
        model,
        languages,
        text: result.text,
        historyId: result.historyId,
        historyError: result.historyError,
        markedForExport: false,
        exportUpdating: false,
        exportError: null,
      });
    } catch (error) {
      setTranslation({ status: "error", message: errorMessage(error) });
    } finally {
      request.current = "finished";
    }
  }, [canTranslate, languages, model, source]);

  const toggleExportMark = useCallback(async () => {
    if (
      translation.status !== "ready" ||
      translation.historyId === null ||
      translation.exportUpdating
    ) {
      return;
    }

    const id = translation.historyId;
    const nextMarked = !translation.markedForExport;

    setTranslation((current) =>
      current.status === "ready" && current.historyId === id
        ? { ...current, exportUpdating: true, exportError: null }
        : current,
    );

    try {
      const updated = await setHistoryExportMark(id, nextMarked);
      setTranslation((current) =>
        current.status === "ready" && current.historyId === id
          ? {
              ...current,
              markedForExport: updated.markedForExport,
              exportUpdating: false,
              exportError: null,
            }
          : current,
      );
    } catch (error) {
      setTranslation((current) =>
        current.status === "ready" && current.historyId === id
          ? {
              ...current,
              exportUpdating: false,
              exportError: errorMessage(error),
            }
          : current,
      );
    }
  }, [translation]);

  useEffect(() => {
    if (compact && settingsReady && !edited && modelLoaded && canTranslate && request.current === "idle") {
      void translate();
    }
  }, [canTranslate, compact, edited, modelLoaded, settingsReady, translate]);

  const feedback = (
    <>
      {translating ? (
        <p role="status" className="text-sm text-muted-foreground">Перекладаємо…</p>
      ) : null}
      {translation.status === "error" ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>Помилка перекладу</AlertTitle>
          <AlertDescription>{translation.message}</AlertDescription>
        </Alert>
      ) : null}
      {hasCurrentResult ? (
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-sm font-medium">Переклад</h2>
            {translation.historyId !== null ? (
              <Button
                type="button"
                variant={translation.markedForExport ? "secondary" : "outline"}
                size="sm"
                aria-pressed={translation.markedForExport}
                disabled={translation.exportUpdating}
                onClick={() => void toggleExportMark()}
              >
                {translation.markedForExport ? (
                  <BookmarkCheck data-icon="inline-start" aria-hidden="true" />
                ) : (
                  <Bookmark data-icon="inline-start" aria-hidden="true" />
                )}
                {translation.markedForExport ? "В експорті" : "До експорту"}
              </Button>
            ) : null}
          </div>
          <p className="whitespace-pre-wrap text-sm leading-relaxed">{translation.text}</p>
          {translation.historyError ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>Не вдалося зберегти в історію</AlertTitle>
              <AlertDescription>{translation.historyError}</AlertDescription>
            </Alert>
          ) : null}
          {translation.exportError ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>Не вдалося оновити позначку</AlertTitle>
              <AlertDescription>{translation.exportError}</AlertDescription>
            </Alert>
          ) : null}
        </div>
      ) : null}
    </>
  );

  return (
    <section aria-label="Переклад" className="flex flex-col gap-4">
      {compact ? feedback : null}
      {/* Edits during a request would hide its already-saved result as stale. */}
      <fieldset disabled={translating} className="min-w-0">
        {children}
      </fieldset>
      <div className="grid gap-4 sm:grid-cols-2">
        {(["source", "target"] as const).map((field) => (
          <div key={field} className="flex flex-col gap-2">
            <label className="text-sm font-medium" htmlFor={`translation-${field}`}>
              {field === "source" ? "Мова оригіналу" : "Мова перекладу"}
            </label>
            <NativeSelect
              id={`translation-${field}`}
              className="w-full"
              value={languages[field]}
              disabled={translating}
              onChange={(event) => {
                const language = languageOptions.find(({ code }) => code === event.target.value);
                if (!language) return;
                onSettingsChange({
                  ...settings,
                  languages: { ...languages, [field]: language.code },
                });
                setTranslation({ status: "idle" });
              }}
            >
              {languageOptions.filter(({ code }) => field === "target" || code !== "uk").map(
                ({ code, label }) => (
                  <NativeSelectOption key={code} value={code}>{label}</NativeSelectOption>
                ),
              )}
            </NativeSelect>
          </div>
        ))}
      </div>
      {sameLanguage ? (
        <p role="status" className="text-sm text-muted-foreground">
          Виберіть різні мови оригіналу й перекладу.
        </p>
      ) : null}
      <div className="flex flex-col gap-2">
        <label className="text-sm font-medium" htmlFor="translation-model">
          Модель перекладу
        </label>
        <NativeSelect
          id="translation-model"
          className="w-full min-w-0"
          value={model}
          disabled={translating || availableModels.length === 0}
          onChange={(event) => {
            onSettingsChange({ ...settings, model: event.target.value });
            setTranslation({ status: "idle" });
          }}
        >
          <NativeSelectOption value="" disabled>
            {models.status === "loading" ? "Перевіряємо Llama App…" : "Виберіть модель"}
          </NativeSelectOption>
          {availableModels.map(({ id }) => (
            <NativeSelectOption key={id} value={id}>
              {id}
            </NativeSelectOption>
          ))}
        </NativeSelect>
      </div>
      {models.status === "error" ? (
        <p role="status" className="text-sm text-muted-foreground">
          {models.message}
        </p>
      ) : models.status === "ready" && availableModels.length === 0 ? (
        <p role="status" className="text-sm text-muted-foreground">
          Завантажте модель у Llama App та оновіть список.
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button type="button" disabled={!canTranslate || translating} onClick={translate}>
          Перекласти
        </Button>
        <Button
          type="button"
          variant="outline"
          disabled={translating || models.status === "loading"}
          onClick={() => {
            setModels({ status: "loading" });
            setRevision((value) => value + 1);
          }}
        >
          Оновити список моделей
        </Button>
      </div>
      {compact ? null : feedback}
    </section>
  );
}
