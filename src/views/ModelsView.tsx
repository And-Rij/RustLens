import { useEffect, useState, useTransition } from "react";
import { Server } from "lucide-react";
import type { EngineKind, TranslationEngine, TranslationModel } from "@/bindings";
import { errorMessage, hasApiKey, listTranslationModels, setApiKey } from "@/api/capture-api";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Field,
  FieldContent,
  FieldDescription,
  FieldError,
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
import { Textarea } from "@/components/ui/textarea";
import ModelPicker from "@/views/ModelPicker";

type EngineOption = { kind: EngineKind; name: string; description: string };

const localEngines: EngineOption[] = [
  { kind: "llamaApp", name: "Llama App", description: "Офлайн · локальний сервер · порт 9931" },
  { kind: "ollama", name: "Ollama", description: "Офлайн · локальний сервер · порт 11434" },
  { kind: "lmStudio", name: "LM Studio", description: "Офлайн · локальний сервер · порт 1234" },
  {
    kind: "custom",
    name: "Власний сервер",
    description: "Будь-який OpenAI-сумісний API за вашою адресою",
  },
];

const cloudEngines: EngineOption[] = [
  { kind: "openAi", name: "OpenAI", description: "Хмара · ключ API · platform.openai.com" },
  { kind: "gemini", name: "Gemini", description: "Хмара · ключ API · aistudio.google.com" },
  {
    kind: "openRouter",
    name: "OpenRouter",
    description: "Хмара · ключ API · моделі різних провайдерів",
  },
  { kind: "deepSeek", name: "DeepSeek", description: "Хмара · ключ API · platform.deepseek.com" },
];

type Check =
  | { status: "loading" }
  | { status: "ready"; models: TranslationModel[] }
  | { status: "error"; message: string };

function modelSummary(models: TranslationModel[]) {
  if (models.length === 0) return "Сервер працює, але моделей немає. Завантажте модель і перевірте знову.";
  // Cloud catalogs list hundreds of models; the translation screen has a searchable picker.
  if (models.length > 6) return `Доступно моделей: ${models.length}.`;
  return `Доступно моделей: ${models.length} — ${models.map(({ id }) => id).join(", ")}`;
}

export default function ModelsView({
  engine,
  model,
  onChange,
  onModelChange,
}: {
  engine: TranslationEngine;
  model: string;
  onChange: (engine: TranslationEngine) => void;
  onModelChange: (model: string) => void;
}) {
  const [check, setCheck] = useState<Check>({ status: "loading" });
  const [revision, setRevision] = useState(0);
  const { kind, customUrl, extraParams } = engine;
  const cloud = cloudEngines.find((item) => item.kind === kind);

  useEffect(() => {
    let current = true;
    setCheck({ status: "loading" });
    void listTranslationModels({ kind, customUrl, extraParams: "" })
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

  function engineCard(item: EngineOption) {
    return (
      <FieldLabel key={item.kind} htmlFor={`engine-${item.kind}`}>
        <Field orientation="horizontal">
          <FieldContent>
            <FieldTitle>{item.name}</FieldTitle>
            <FieldDescription>{item.description}</FieldDescription>
          </FieldContent>
          <RadioGroupItem value={item.kind} id={`engine-${item.kind}`} />
        </Field>
      </FieldLabel>
    );
  }

  return (
    <div className="flex flex-col gap-8">
      <FieldSet>
        <FieldLegend>Рушій перекладу</FieldLegend>
        <FieldDescription>
          Локальні сервери працюють на цьому комп’ютері без інтернету. Хмарні провайдери
          отримують текст для перекладу через інтернет і потребують ключа API.
        </FieldDescription>
        <RadioGroup
          value={kind}
          onValueChange={(value) => {
            const next = [...localEngines, ...cloudEngines].find((item) => item.kind === value);
            if (next) onChange({ ...engine, kind: next.kind });
          }}
        >
          <p className="text-xs text-muted-foreground">Локальні</p>
          {localEngines.map(engineCard)}
          <p className="pt-2 text-xs text-muted-foreground">Хмарні</p>
          {cloudEngines.map(engineCard)}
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

      {cloud ? (
        <ApiKeyForm key={cloud.kind} engine={cloud} onSaved={() => setRevision((value) => value + 1)} />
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
                ? "Немає з’єднання."
                : modelSummary(check.models)}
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
      {check.status === "ready" && check.models.length > 0 ? (
        <ModelField models={check.models} model={model} onChange={onModelChange} />
      ) : null}
      {check.status === "error" ? (
        <Alert variant="destructive">
          <AlertTitle>Немає з’єднання</AlertTitle>
          <AlertDescription>{check.message}</AlertDescription>
        </Alert>
      ) : null}

      <ExtraParamsForm
        key={extraParams}
        saved={extraParams}
        onSave={(params) => onChange({ ...engine, extraParams: params })}
      />
    </div>
  );
}

function ModelField({
  models,
  model,
  onChange,
}: {
  models: TranslationModel[];
  model: string;
  onChange: (model: string) => void;
}) {
  // A model saved for another engine is not offered here, so it reads as "not chosen".
  const selected = models.some(({ id }) => id === model) ? model : "";

  return (
    <Field>
      <FieldLabel htmlFor="engine-model">Модель перекладу</FieldLabel>
      <ModelPicker
        id="engine-model"
        models={models.map(({ id }) => id)}
        value={selected}
        disabled={false}
        placeholder="Виберіть модель"
        onChange={onChange}
      />
      <FieldDescription>
        {selected
          ? "Виділений текст перекладатиметься цією моделлю одразу у вікні результату."
          : "Виберіть модель, щоб виділений текст перекладався одразу у вікні результату."}
      </FieldDescription>
    </Field>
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

type KeyStatus =
  | { status: "loading" }
  | { status: "ready"; stored: boolean }
  | { status: "error"; message: string };

function ApiKeyForm({ engine, onSaved }: { engine: EngineOption; onSaved: () => void }) {
  const [keyStatus, setKeyStatus] = useState<KeyStatus>({ status: "loading" });
  const [draft, setDraft] = useState("");
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saving, startSaving] = useTransition();
  const { kind, name } = engine;

  useEffect(() => {
    let current = true;
    void hasApiKey(kind)
      .then((stored) => {
        if (current) setKeyStatus({ status: "ready", stored });
      })
      .catch((error: unknown) => {
        if (current) setKeyStatus({ status: "error", message: errorMessage(error) });
      });
    return () => {
      current = false;
    };
  }, [kind]);

  function save(key: string) {
    setSaveError(null);
    startSaving(async () => {
      try {
        await setApiKey(kind, key);
        setDraft("");
        setKeyStatus({ status: "ready", stored: key.trim() !== "" });
        onSaved();
      } catch (error) {
        setSaveError(errorMessage(error));
      }
    });
  }

  const stored = keyStatus.status === "ready" && keyStatus.stored;

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        save(draft);
      }}
    >
      <Field data-invalid={saveError ? true : undefined}>
        <FieldLabel htmlFor="engine-api-key">Ключ API {name}</FieldLabel>
        <div className="flex gap-2">
          <Input
            id="engine-api-key"
            type="password"
            value={draft}
            autoComplete="off"
            spellCheck={false}
            placeholder={stored ? "Введіть новий ключ, щоб замінити збережений" : "Вставте ключ"}
            aria-invalid={saveError ? true : undefined}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button type="submit" disabled={saving || draft.trim() === ""}>
            Зберегти
          </Button>
          {stored ? (
            <Button type="button" variant="outline" disabled={saving} onClick={() => save("")}>
              Видалити
            </Button>
          ) : null}
        </div>
        <FieldDescription role="status">
          {keyStatus.status === "loading"
            ? "Перевіряємо сховище ключів…"
            : keyStatus.status === "error"
              ? keyStatus.message
              : keyStatus.stored
                ? "Ключ збережено в системному сховищі облікових даних. RustLens не показує його повторно."
                : "Ключа немає. Він зберігається в системному сховищі облікових даних, а не у файлі налаштувань."}
        </FieldDescription>
        {saveError ? <FieldError>{saveError}</FieldError> : null}
      </Field>
      <Alert>
        <AlertTitle>Текст іде в інтернет</AlertTitle>
        <AlertDescription>
          Розпізнаний текст надсилається {name} для перекладу. Провайдер може стягувати плату за
          запити й зберігати їх за власними правилами.
        </AlertDescription>
      </Alert>
    </form>
  );
}

function paramsError(value: string) {
  if (value.trim() === "") return null;
  try {
    const parsed: unknown = JSON.parse(value);
    if (parsed !== null && typeof parsed === "object" && !Array.isArray(parsed)) return null;
  } catch {
    // Reported below.
  }
  return "Потрібен JSON-об’єкт у фігурних дужках.";
}

function ExtraParamsForm({ saved, onSave }: { saved: string; onSave: (params: string) => void }) {
  const [draft, setDraft] = useState(saved);
  const error = paramsError(draft);

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (!error) onSave(draft.trim());
      }}
    >
      <Field data-invalid={error ? true : undefined}>
        <FieldLabel htmlFor="engine-extra-params">Додаткові параметри запиту</FieldLabel>
        <Textarea
          id="engine-extra-params"
          value={draft}
          rows={3}
          spellCheck={false}
          className="font-mono"
          placeholder={'{"reasoning_effort": "low"}'}
          aria-invalid={error ? true : undefined}
          onChange={(event) => setDraft(event.target.value)}
        />
        <FieldDescription>
          Необов’язково. JSON-поля додаються до кожного запиту перекладу й замінюють однойменні
          стандартні. Підходять для параметрів конкретного провайдера чи моделі.
        </FieldDescription>
        {error ? <FieldError>{error}</FieldError> : null}
      </Field>
      <div>
        <Button type="submit" variant="outline" disabled={error !== null || draft.trim() === saved}>
          Зберегти параметри
        </Button>
      </div>
    </form>
  );
}
