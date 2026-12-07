import { useEffect, useState } from "react";
import { Server } from "lucide-react";
import type { EngineKind, TranslationEngine, TranslationModel } from "@/bindings";
import { errorMessage, listTranslationModels } from "@/api/capture-api";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Field,
  FieldContent,
  FieldDescription,
  FieldLabel,
  FieldLegend,
  FieldSet,
  FieldTitle,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemTitle,
} from "@/components/ui/item";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";

const engines: { kind: EngineKind; name: string; description: string }[] = [
  { kind: "llamaApp", name: "Llama App", description: "Офлайн · локальний сервер · порт 9931" },
  { kind: "ollama", name: "Ollama", description: "Офлайн · локальний сервер · порт 11434" },
  { kind: "lmStudio", name: "LM Studio", description: "Офлайн · локальний сервер · порт 1234" },
  {
    kind: "custom",
    name: "Власний сервер",
    description: "Будь-який OpenAI-сумісний API за вашою адресою",
  },
];

type Check =
  | { status: "loading" }
  | { status: "ready"; models: TranslationModel[] }
  | { status: "error"; message: string };

export default function ModelsView({
  engine,
  onChange,
}: {
  engine: TranslationEngine;
  onChange: (engine: TranslationEngine) => void;
}) {
  const [check, setCheck] = useState<Check>({ status: "loading" });
  const [revision, setRevision] = useState(0);
  const { kind, customUrl } = engine;

  useEffect(() => {
    let current = true;
    setCheck({ status: "loading" });
    void listTranslationModels({ kind, customUrl })
      .then((models) => {
        if (current) setCheck({ status: "ready", models });
      })
      .catch((error: unknown) => {
        if (current) setCheck({ status: "error", message: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [kind, customUrl, revision]);

  return (
    <div className="flex flex-col gap-8">
      <FieldSet>
        <FieldLegend>Рушій перекладу</FieldLegend>
        <FieldDescription>
          Переклад виконує сервер моделей на цьому комп’ютері. RustLens надсилає йому лише текст
          для перекладу.
        </FieldDescription>
        <RadioGroup
          value={kind}
          onValueChange={(value) => {
            const next = engines.find((item) => item.kind === value);
            if (next) onChange({ ...engine, kind: next.kind });
          }}
        >
          {engines.map((item) => (
            <FieldLabel key={item.kind} htmlFor={`engine-${item.kind}`}>
              <Field orientation="horizontal">
                <FieldContent>
                  <FieldTitle>{item.name}</FieldTitle>
                  <FieldDescription>{item.description}</FieldDescription>
                </FieldContent>
                <RadioGroupItem value={item.kind} id={`engine-${item.kind}`} />
              </Field>
            </FieldLabel>
          ))}
        </RadioGroup>
      </FieldSet>

      {kind === "custom" ? (
        // Keyed so the draft resets when the saved address changes elsewhere.
        <CustomUrlForm
          key={customUrl}
          saved={customUrl}
          onSave={(url) => onChange({ ...engine, customUrl: url })}
        />
      ) : null}

      <Item variant="outline">
        <ItemMedia variant="icon">
          <Server aria-hidden="true" />
        </ItemMedia>
        <ItemContent>
          <ItemTitle>З’єднання</ItemTitle>
          <ItemDescription role="status">
            {check.status === "loading"
              ? "Перевіряємо сервер…"
              : check.status === "error"
                ? "Сервер недоступний."
                : check.models.length === 0
                  ? "Сервер працює, але моделей немає. Завантажте модель і перевірте знову."
                  : `Доступно моделей: ${check.models.length} — ${check.models.map(({ id }) => id).join(", ")}`}
          </ItemDescription>
        </ItemContent>
        <ItemActions>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={check.status === "loading"}
            onClick={() => setRevision((value) => value + 1)}
          >
            Перевірити
          </Button>
        </ItemActions>
      </Item>
      {check.status === "error" ? (
        <Alert variant="destructive">
          <AlertTitle>Немає з’єднання</AlertTitle>
          <AlertDescription>{check.message}</AlertDescription>
        </Alert>
      ) : null}
    </div>
  );
}

function CustomUrlForm({ saved, onSave }: { saved: string; onSave: (url: string) => void }) {
  const [draft, setDraft] = useState(saved);

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        onSave(draft.trim());
      }}
    >
      <Field>
        <FieldLabel htmlFor="engine-custom-url">Адреса API</FieldLabel>
        <div className="flex gap-2">
          <Input
            id="engine-custom-url"
            value={draft}
            placeholder="http://127.0.0.1:8080/v1"
            spellCheck={false}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button type="submit" disabled={draft.trim() === saved}>
            Зберегти
          </Button>
        </div>
        <FieldDescription>
          Базова адреса з <code>/v1</code>. Текст для перекладу надсилатиметься саме на неї.
        </FieldDescription>
      </Field>
    </form>
  );
}
