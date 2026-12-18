import { startTransition, useActionState, useEffect, useRef, useState, type ReactNode } from "react";
import { Lightbulb } from "lucide-react";
import {
  errorMessage,
  listTranslationModels,
  onApiKeyUpdated,
  translateText,
} from "@/api/capture-api";
import type {
  LanguageCode,
  TranslationEngine,
  TranslationLanguages,
  TranslationModel,
} from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { NativeSelect, NativeSelectOption } from "@/components/ui/native-select";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useTauriEvent } from "@/hooks/use-tauri-event";
import ExplanationView, {
  runExplanation,
  sameExplanationTarget,
  type ExplainerSettings,
  type ExplanationRequest,
} from "@/views/ExplanationView";
import { ExportMarkButton, useExportMark } from "@/views/ExportMark";
import ModelPicker from "@/views/ModelPicker";

type Models =
  | { status: "loading" }
  | { status: "ready"; items: TranslationModel[] }
  | { status: "error"; message: string };

type TranslationRequest = {
  engine: TranslationEngine;
  source: string;
  model: string;
  languages: TranslationLanguages;
};

type Translation =
  | { status: "idle" }
  | {
      status: "ready";
      request: TranslationRequest;
      text: string;
      historyId: number | null;
      historyError: string | null;
    }
  | { status: "error"; request: TranslationRequest; message: string };

// Errors become state instead of being thrown: a rejected action would need an Error Boundary.
async function runTranslation(_previous: Translation, request: TranslationRequest): Promise<Translation> {
  try {
    const result = await translateText(
      request.engine,
      request.model,
      request.source,
      request.languages,
    );
    return {
      status: "ready",
      request,
      text: result.text,
      historyId: result.historyId,
      historyError: result.historyError,
    };
  } catch (error) {
    return { status: "error", request, message: errorMessage(error) };
  }
}

function sameRequest(a: TranslationRequest, b: TranslationRequest): boolean {
  return (
    a.engine.kind === b.engine.kind &&
    a.engine.customUrl === b.engine.customUrl &&
    a.engine.extraParams === b.engine.extraParams &&
    a.source === b.source &&
    a.model === b.model &&
    a.languages.source === b.languages.source &&
    a.languages.target === b.languages.target
  );
}

export type TranslationSettings = {
  engine: TranslationEngine;
  model: string;
  languages: TranslationLanguages;
};

// A Record, so a language added in Rust fails the build until it has a name here.
export const languageLabels: Record<LanguageCode, string> = {
  en: "Англійська",
  de: "Німецька",
  fr: "Французька",
  es: "Іспанська",
  it: "Італійська",
  pt: "Португальська",
  nl: "Нідерландська",
  pl: "Польська",
  cs: "Чеська",
  sk: "Словацька",
  sl: "Словенська",
  hr: "Хорватська",
  hu: "Угорська",
  ro: "Румунська",
  sv: "Шведська",
  da: "Данська",
  no: "Норвезька",
  fi: "Фінська",
  tr: "Турецька",
  id: "Індонезійська",
  ms: "Малайська",
  ja: "Японська",
  zh: "Китайська",
  uk: "Українська",
};

const languageOptions = (Object.entries(languageLabels) as [LanguageCode, string][])
  .map(([code, label]) => ({ code, label }))
  .sort((a, b) => a.label.localeCompare(b.label, "uk"));

export default function TranslationPanel({
  children,
  text,
  selection = "",
  edited,
  compact,
  settingsReady,
  settings,
  explainer,
  onSettingsChange,
}: {
  children: ReactNode;
  text: string;
  /** Text selected in `children`; an explanation covers just it. */
  selection?: string;
  edited: boolean;
  compact: boolean;
  settingsReady: boolean;
  settings: TranslationSettings;
  /** Without it there is no "Пояснити" button, as on the welcome screen. */
  explainer?: ExplainerSettings;
  onSettingsChange: (settings: TranslationSettings) => void;
}) {
  const [models, setModels] = useState<Models>({ status: "loading" });
  const [revision, setRevision] = useState(0);
  const [translation, translate, translating] = useActionState(runTranslation, { status: "idle" });
  const [explanation, explain, explaining] = useActionState(runExplanation, { status: "idle" });
  const autoTranslated = useRef(false);
  const explanationRef = useRef<HTMLDivElement>(null);

  // In the small result window results sit above the text and buttons, out of view after a click.
  useEffect(() => {
    if (compact && translation.status !== "idle") window.scrollTo({ top: 0 });
  }, [compact, translation]);
  useEffect(() => {
    if (compact && explanation.status !== "idle") {
      explanationRef.current?.scrollIntoView({ block: "start" });
    }
  }, [compact, explanation]);

  const { kind, customUrl } = settings.engine;
  useEffect(() => {
    let current = true;
    setModels({ status: "loading" });
    void listTranslationModels({ kind, customUrl, extraParams: "" })
      .then((items) => {
        if (current) setModels({ status: "ready", items });
      })
      .catch((error: unknown) => {
        if (current) setModels({ status: "error", message: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [kind, customUrl, revision]);

  // A saved or removed key changes what the provider returns.
  useTauriEvent(
    (callback) => onApiKeyUpdated(compact ? "result" : "main", callback),
    (updated) => {
      if (updated === kind) setRevision((value) => value + 1);
    },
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
  const { engine } = settings;
  const request: TranslationRequest = { engine, source, model, languages };
  // A result or error is shown only for the text, model and languages it was produced for.
  const current =
    translation.status !== "idle" && sameRequest(translation.request, request) ? translation : null;
  const historyId = current?.status === "ready" ? current.historyId : null;
  // A new translation is never marked yet.
  const { mark, toggle: toggleExportMark } = useExportMark(historyId, false, compact);

  const explainHint = "Виділіть слово чи фразу в тексті, щоб пояснити саме їх.";
  const explainButtonProps = {
    type: "button",
    variant: "outline",
    disabled: source === "" || sameLanguage || explaining,
    onClick: startExplanation,
  } as const;
  const inMainWindow = compact ? " у головному вікні" : "";

  function startTranslation() {
    if (canTranslate) startTransition(() => translate(request));
  }

  const selected = selection.trim();
  const explanationRequest: ExplanationRequest | null = explainer
    ? { ...explainer, text: source, selection: selected || null, languages }
    : null;
  const currentExplanation =
    explanation.status !== "idle" &&
    explanationRequest &&
    sameExplanationTarget(explanation.request, explanationRequest)
      ? explanation
      : null;

  function startExplanation() {
    if (explanationRequest && source !== "" && !sameLanguage) {
      startTransition(() => explain(explanationRequest));
    }
  }

  useEffect(() => {
    if (compact && settingsReady && !edited && modelLoaded && canTranslate && !autoTranslated.current) {
      autoTranslated.current = true;
      startTransition(() => translate({ engine, source, model, languages }));
    }
  }, [canTranslate, compact, edited, modelLoaded, settingsReady, engine, source, model, languages, translate]);

  const feedback = (
    <>
      {translating ? (
        <p role="status" className="text-sm text-muted-foreground">Перекладаємо…</p>
      ) : null}
      {current?.status === "error" ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>Помилка перекладу</AlertTitle>
          <AlertDescription>{current.message}</AlertDescription>
        </Alert>
      ) : null}
      {current?.status === "ready" ? (
        <div className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-2">
            <h2 className="text-sm font-medium">Переклад</h2>
            {historyId !== null ? (
              <ExportMarkButton
                marked={mark.marked}
                updating={mark.updating}
                onToggle={() => void toggleExportMark()}
              />
            ) : null}
          </div>
          <p className="whitespace-pre-wrap text-sm leading-relaxed">{current.text}</p>
          {current.historyError ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>Не вдалося зберегти в історію</AlertTitle>
              <AlertDescription>{current.historyError}</AlertDescription>
            </Alert>
          ) : null}
          {mark.error ? (
            <Alert variant="destructive" role="alert">
              <AlertTitle>Не вдалося оновити позначку</AlertTitle>
              <AlertDescription>{mark.error}</AlertDescription>
            </Alert>
          ) : null}
        </div>
      ) : null}
      {explainer ? (
        // The margin clears the sticky header; an empty wrapper must not add a flex gap.
        <div ref={explanationRef} className="scroll-mt-12 empty:hidden">
          <ExplanationView
            state={currentExplanation}
            pending={explaining}
            compact={compact}
            builtin={explainer.engine.kind === "builtinGpu" || explainer.engine.kind === "builtinCpu"}
          />
        </div>
      ) : null}
    </>
  );

  return (
    <section aria-label="Переклад" className={compact ? "flex flex-col gap-3" : "flex flex-col gap-4"}>
      {compact ? feedback : null}
      {/* Edits during a request would hide its already-saved result as stale. */}
      <fieldset disabled={translating} className="min-w-0">
        {children}
      </fieldset>
      {compact ? null : (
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
      )}
      {sameLanguage ? (
        <p role="status" className="text-sm text-muted-foreground">
          Виберіть різні мови оригіналу й перекладу{inMainWindow}.
        </p>
      ) : null}
      {compact ? null : (
        <div className="flex flex-col gap-2">
          <label className="text-sm font-medium" htmlFor="translation-model">
            Модель перекладу
          </label>
          <ModelPicker
            id="translation-model"
            models={availableModels.map(({ id }) => id)}
            value={model}
            disabled={translating || availableModels.length === 0}
            placeholder={
              models.status === "loading" ? "Перевіряємо сервер перекладу…" : "Виберіть модель"
            }
            onChange={(value) => onSettingsChange({ ...settings, model: value })}
          />
        </div>
      )}
      {models.status === "error" ? (
        <p role="status" className="text-sm text-muted-foreground">
          {models.message}
        </p>
      ) : models.status === "ready" && availableModels.length === 0 ? (
        <p role="status" className="text-sm text-muted-foreground">
          Сервер не повідомив жодної моделі. Завантажте модель і оновіть список{inMainWindow}.
        </p>
      ) : compact && models.status === "ready" && model === "" ? (
        <p role="status" className="text-sm text-muted-foreground">
          Виберіть модель перекладу в головному вікні.
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button type="button" disabled={!canTranslate || translating} onClick={startTranslation}>
          Перекласти
        </Button>
        {explainer && compact ? (
          // The small result window has no room for a longer label or the hint as a separate line.
          <Tooltip>
            <TooltipTrigger render={<Button {...explainButtonProps} />}>
              <Lightbulb data-icon="inline-start" aria-hidden="true" />
              Пояснити
            </TooltipTrigger>
            <TooltipContent>{selected ? "Пояснити виділене" : explainHint}</TooltipContent>
          </Tooltip>
        ) : explainer ? (
          <Button {...explainButtonProps}>
            <Lightbulb data-icon="inline-start" aria-hidden="true" />
            {selected ? "Пояснити виділене" : "Пояснити"}
          </Button>
        ) : null}
        {compact ? null : (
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
        )}
      </div>
      {explainer && !selected && !compact ? (
        <p className="text-xs text-muted-foreground">{explainHint}</p>
      ) : null}
      {compact ? null : feedback}
    </section>
  );
}
