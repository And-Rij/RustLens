import { errorMessage, explainText } from "@/api/capture-api";
import type {
  Explanation,
  ExplanationItem,
  TranslationEngine,
  TranslationLanguages,
} from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { ExportMarkButton, useExportMark } from "@/views/ExportMark";

export type ExplainerSettings = { engine: TranslationEngine; model: string };

export type ExplanationRequest = ExplainerSettings & {
  text: string;
  selection: string | null;
  languages: TranslationLanguages;
};

export type ExplanationState =
  | { status: "idle" }
  | { status: "ready"; request: ExplanationRequest; explanation: Explanation }
  | { status: "error"; request: ExplanationRequest; message: string };

// Errors become state instead of being thrown: a rejected action would need an Error Boundary.
export async function runExplanation(
  _previous: ExplanationState,
  request: ExplanationRequest,
): Promise<ExplanationState> {
  try {
    const explanation = await explainText(
      request.engine,
      request.model,
      request.text,
      request.selection,
      request.languages,
    );
    return { status: "ready", request, explanation };
  } catch (error) {
    return { status: "error", request, message: errorMessage(error) };
  }
}

/** The selection is left out: clicking in the text to read on must not hide the answer. */
export function sameExplanationTarget(a: ExplanationRequest, b: ExplanationRequest): boolean {
  return (
    a.engine.kind === b.engine.kind &&
    a.engine.customUrl === b.engine.customUrl &&
    a.engine.extraParams === b.engine.extraParams &&
    a.model === b.model &&
    a.text === b.text &&
    a.languages.source === b.languages.source &&
    a.languages.target === b.languages.target
  );
}

export default function ExplanationView({
  state,
  pending,
  builtin,
  compact,
}: {
  /** Only a result for the current text, or null. */
  state: ExplanationState | null;
  pending: boolean;
  /** The built-in server starts on the first explanation, which takes a while. */
  builtin: boolean;
  compact: boolean;
}) {
  if (pending) {
    return (
      <p role="status" className="text-sm text-muted-foreground">
        Пояснюємо…{builtin ? " Перший запуск моделі пояснень може тривати до пів хвилини." : null}
      </p>
    );
  }
  if (state?.status === "error") {
    return (
      <Alert variant="destructive" role="alert">
        <AlertTitle>Помилка пояснення</AlertTitle>
        <AlertDescription>{state.message}</AlertDescription>
      </Alert>
    );
  }
  if (state?.status !== "ready") return null;

  const { languages } = state.request;
  return (
    <section aria-label="Пояснення" className="flex flex-col gap-3">
      <h2 className="text-sm font-medium">Пояснення</h2>
      {state.explanation.items.map((item, index) => (
        <ExplanationItemView
          key={index}
          item={item}
          languages={languages}
          compact={compact}
        />
      ))}
      {state.explanation.historyError ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>Не вдалося зберегти в історію</AlertTitle>
          <AlertDescription>{state.explanation.historyError}</AlertDescription>
        </Alert>
      ) : null}
      <p className="text-xs text-muted-foreground">Пояснення пише мовна модель, вона може помилятися.</p>
    </section>
  );
}

function ExplanationItemView({
  item,
  languages: { source, target },
  compact,
}: {
  item: ExplanationItem;
  languages: TranslationLanguages;
  compact: boolean;
}) {
  const historyId = item.historyId ?? null;
  const { mark, toggle } = useExportMark(historyId, item.markedForExport ?? false, compact);

  return (
    <article className="flex flex-col gap-1">
      <div className="flex items-start justify-between gap-2">
        <h3 className="text-sm font-semibold">
          <span lang={source}>{item.phrase}</span>
          {item.lemma && item.lemma.toLocaleLowerCase() !== item.phrase.toLocaleLowerCase() ? (
            <span lang={source} title="Словникова форма" className="font-normal">
              {" "}({item.lemma})
            </span>
          ) : null}
          {item.translation ? (
            <span lang={target} className="font-normal text-muted-foreground">
              {" "}— {item.translation}
            </span>
          ) : null}
        </h3>
        {historyId !== null ? (
          <ExportMarkButton
            marked={mark.marked}
            updating={mark.updating}
            onToggle={() => void toggle()}
          />
        ) : null}
      </div>
      <p lang={source} className="text-sm leading-relaxed">{item.meaning}</p>
      {item.examples.length > 0 ? (
        <ul lang={source} className="flex list-disc flex-col gap-1 pl-4 text-sm text-muted-foreground">
          {item.examples.map((example, exampleIndex) => (
            <li key={exampleIndex}>{example}</li>
          ))}
        </ul>
      ) : null}
      {mark.error ? (
        <Alert variant="destructive" role="alert">
          <AlertTitle>Не вдалося оновити позначку</AlertTitle>
          <AlertDescription>{mark.error}</AlertDescription>
        </Alert>
      ) : null}
    </article>
  );
}
