import { errorMessage, explainText } from "@/api/capture-api";
import type { Explanation, TranslationEngine, TranslationLanguages } from "@/bindings";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";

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
}: {
  /** Only a result for the current text, or null. */
  state: ExplanationState | null;
  pending: boolean;
  /** The built-in server starts on the first explanation, which takes a while. */
  builtin: boolean;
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

  const { source, target } = state.request.languages;
  return (
    <section aria-label="Пояснення" className="flex flex-col gap-3">
      <h2 className="text-sm font-medium">Пояснення</h2>
      {state.explanation.items.map((item, index) => (
        <article key={index} className="flex flex-col gap-1">
          <h3 className="text-sm font-semibold">
            <span lang={source}>{item.phrase}</span>
            {item.translation ? (
              <span lang={target} className="font-normal text-muted-foreground">
                {" "}— {item.translation}
              </span>
            ) : null}
          </h3>
          <p lang={source} className="text-sm leading-relaxed">{item.meaning}</p>
          {item.examples.length > 0 ? (
            <ul lang={source} className="flex list-disc flex-col gap-1 pl-4 text-sm text-muted-foreground">
              {item.examples.map((example, exampleIndex) => (
                <li key={exampleIndex}>{example}</li>
              ))}
            </ul>
          ) : null}
        </article>
      ))}
      <p className="text-xs text-muted-foreground">Пояснення пише мовна модель, вона може помилятися.</p>
    </section>
  );
}
