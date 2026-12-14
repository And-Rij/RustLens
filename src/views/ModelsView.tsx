import { useEffect, useRef, useState, useTransition } from "react";
import { HardDriveDownload, Server } from "lucide-react";
import type {
  BuiltinModel,
  BuiltinState,
  BuiltinStatus,
  EngineKind,
  TranslationEngine,
  TranslationModel,
} from "@/bindings";
import {
  cancelBuiltinDownload,
  deleteBuiltinModel,
  downloadBuiltinModel,
  errorMessage,
  getBuiltinStatus,
  hasApiKey,
  listTranslationModels,
  onBuiltinProgress,
  openGemmaTerms,
  setApiKey,
} from "@/api/capture-api";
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
import { Progress, ProgressLabel, ProgressValue } from "@/components/ui/progress";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Textarea } from "@/components/ui/textarea";
import { useTauriEvent } from "@/hooks/use-tauri-event";
import ModelPicker from "@/views/ModelPicker";

type EngineOption = { kind: EngineKind; name: string; description: string };

/** The same screen sets up the translation engine and the explanation engine. */
const roles = {
  translation: {
    builtinName: "TranslateGemma 4B",
    legend: "Рушій перекладу",
    intro:
      "Вбудована модель працює в RustLens без інших програм. Локальні сервери теж працюють без інтернету. Хмарні провайдери отримують текст для перекладу через інтернет і потребують ключа API.",
    modelLabel: "Модель перекладу",
    modelChosen: "Виділений текст перекладатиметься цією моделлю одразу у вікні результату.",
    modelMissing: "Виберіть модель, щоб виділений текст перекладався одразу у вікні результату.",
    requests: "запиту перекладу",
  },
  explanation: {
    builtinName: "Gemma 4 E4B",
    legend: "Рушій пояснень",
    intro:
      "Пояснює слова й ідіоми з розпізнаного тексту: значення, короткий переклад і приклади. Потрібна загальна модель — TranslateGemma вміє лише перекладати. Вбудована Gemma 4 працює без інших програм, хмарні провайдери отримують текст через інтернет.",
    modelLabel: "Модель пояснень",
    modelChosen: "Слова пояснюватиме ця модель.",
    modelMissing: "Виберіть загальну модель, не TranslateGemma: вона вміє лише перекладати.",
    requests: "запиту пояснення",
  },
} satisfies Record<BuiltinModel, unknown>;

function builtinEngines(role: BuiltinModel): EngineOption[] {
  const name = roles[role].builtinName;
  return [
    {
      kind: "builtinGpu",
      name: `${name} · GPU`,
      description: "Офлайн · вбудована · на відеокарті · найшвидше",
    },
    {
      kind: "builtinCpu",
      name: `${name} · CPU`,
      description: "Офлайн · вбудована · на процесорі · у кілька разів повільніше",
    },
  ];
}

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
  role,
  engine,
  model,
  advanced = true,
  onChange,
  onModelChange,
}: {
  role: BuiltinModel;
  engine: TranslationEngine;
  model: string;
  /** False on the welcome screen: request params only confuse a first setup. */
  advanced?: boolean;
  onChange: (engine: TranslationEngine) => void;
  onModelChange: (model: string) => void;
}) {
  const [check, setCheck] = useState<Check>({ status: "loading" });
  const [revision, setRevision] = useState(0);
  const { kind, customUrl, extraParams } = engine;
  const text = roles[role];
  const builtinOptions = builtinEngines(role);
  const cloud = cloudEngines.find((item) => item.kind === kind);
  const builtin = builtinOptions.some((item) => item.kind === kind);
  const [builtinState, setBuiltinState] = useState<BuiltinState | null>(null);
  // Before the files exist there is nothing to connect to; the download card says what to do.
  // The built-in explanation model has no model list to show either, and checking it would
  // load a 5 GB file just for visiting this screen: it starts on the first explanation.
  const skipCheck = builtin && (builtinState !== "ready" || role === "explanation");
  const details = useRef<HTMLDivElement>(null);
  const revealDetails = useRef(false);

  // The engine list is long: after a click the chosen engine's download, key or address
  // would otherwise sit below the fold. Arrow keys skip this so focus stays in view.
  useEffect(() => {
    if (!revealDetails.current) return;
    revealDetails.current = false;
    const element = details.current;
    if (element && element.getBoundingClientRect().top > window.innerHeight * 0.6) {
      element.scrollIntoView({ block: "start" });
    }
  }, [kind]);

  useEffect(() => {
    if (skipCheck) return;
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
  }, [kind, customUrl, revision, skipCheck]);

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
        <FieldLegend>{text.legend}</FieldLegend>
        <FieldDescription>{text.intro}</FieldDescription>
        <RadioGroup
          value={kind}
          onValueChange={(value, { event }) => {
            const next = [...builtinOptions, ...localEngines, ...cloudEngines].find(
              (item) => item.kind === value,
            );
            if (!next) return;
            revealDetails.current = !(event instanceof KeyboardEvent);
            onChange({ ...engine, kind: next.kind });
          }}
        >
          <p className="text-xs text-muted-foreground">Вбудована</p>
          {builtinOptions.map(engineCard)}
          <p className="pt-2 text-xs text-muted-foreground">Локальні сервери</p>
          {localEngines.map(engineCard)}
          <p className="pt-2 text-xs text-muted-foreground">Хмарні</p>
          {cloudEngines.map(engineCard)}
        </RadioGroup>
      </FieldSet>

      <div ref={details} className="flex scroll-mt-8 flex-col gap-8">
        {kind === "custom" ? (
          // Keyed so the draft resets when the saved address changes elsewhere.
          <CustomUrlForm
            key={customUrl}
            saved={customUrl}
            onSave={(url) => onChange({ ...engine, customUrl: url })}
          />
        ) : null}

        {builtin ? (
          <BuiltinModelCard
            model={role}
            name={text.builtinName}
            onStateChange={setBuiltinState}
          />
        ) : null}

        {cloud ? (
          <ApiKeyForm key={cloud.kind} engine={cloud} onSaved={() => setRevision((value) => value + 1)} />
        ) : null}

        {skipCheck ? null : (
          <>
        <Item variant="outline">
          <ItemMedia variant="icon">
            <Server aria-hidden="true" />
          </ItemMedia>
          <ItemContent>
            <ItemTitle>З’єднання</ItemTitle>
            <ItemDescription role="status">
              {check.status === "loading"
                ? builtin
                  ? "Запускаємо модель… Перший запуск на відеокарті триває до 20 секунд."
                  : "Перевіряємо сервер…"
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
          <ModelField
            models={check.models}
            model={model}
            label={text.modelLabel}
            chosen={text.modelChosen}
            missing={text.modelMissing}
            usesOnlyModel={role === "translation"}
            onChange={onModelChange}
          />
        ) : null}
        {check.status === "error" ? (
          <Alert variant="destructive">
            <AlertTitle>Немає з’єднання</AlertTitle>
            <AlertDescription>{check.message}</AlertDescription>
          </Alert>
        ) : null}
          </>
        )}
      </div>

      {advanced ? (
        <ExtraParamsForm
          key={extraParams}
          saved={extraParams}
          requests={text.requests}
          onSave={(params) => onChange({ ...engine, extraParams: params })}
        />
      ) : null}
    </div>
  );
}

function ModelField({
  models,
  model,
  label,
  chosen,
  missing,
  usesOnlyModel,
  onChange,
}: {
  models: TranslationModel[];
  model: string;
  label: string;
  chosen: string;
  missing: string;
  /** The translation panel falls back to a server's only model; explanations send the saved one. */
  usesOnlyModel: boolean;
  onChange: (model: string) => void;
}) {
  // A model saved for another engine is not offered here, so it reads as "not chosen".
  const selected = models.some(({ id }) => id === model)
    ? model
    : usesOnlyModel && models.length === 1
      ? models[0].id
      : "";

  return (
    <Field>
      <FieldLabel htmlFor="engine-model">{label}</FieldLabel>
      <ModelPicker
        id="engine-model"
        models={models.map(({ id }) => id)}
        value={selected}
        disabled={false}
        placeholder="Виберіть модель"
        onChange={onChange}
      />
      <FieldDescription>{selected ? chosen : missing}</FieldDescription>
    </Field>
  );
}

function gigabytes(megabytes: number) {
  return `${(megabytes / 1000).toLocaleString("uk-UA", { maximumFractionDigits: 2 })} ГБ`;
}

function BuiltinModelCard({
  model,
  name,
  onStateChange,
}: {
  model: BuiltinModel;
  name: string;
  onStateChange: (state: BuiltinState) => void;
}) {
  const [status, setStatus] = useState<BuiltinStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, startBusy] = useTransition();

  function apply(next: BuiltinStatus) {
    // Progress events of both models share one channel.
    if (next.model !== model) return;
    setStatus(next);
    onStateChange(next.state);
    if (next.error) setError(next.error);
  }

  useEffect(() => {
    let current = true;
    void getBuiltinStatus(model).then((next) => {
      if (current) apply(next);
    });
    return () => {
      current = false;
    };
    // `apply` touches nothing but state setters and `model`.
  }, [model]);

  useTauriEvent(onBuiltinProgress, apply);

  function run(action: () => Promise<BuiltinStatus | null>) {
    setError(null);
    setConfirmDelete(false);
    startBusy(async () => {
      try {
        const next = await action();
        if (next) apply(next);
      } catch (reason) {
        setError(errorMessage(reason));
      }
    });
  }

  if (!status) {
    // Takes the card's place right away, so the page does not jump and the reveal scroll lands on it.
    return (
      <Item variant="outline">
        <ItemMedia variant="icon">
          <HardDriveDownload aria-hidden="true" />
        </ItemMedia>
        <ItemContent>
          <ItemTitle>Файли моделі</ItemTitle>
          <ItemDescription role="status">Перевіряємо файли моделі…</ItemDescription>
        </ItemContent>
      </Item>
    );
  }
  const { state, downloadedMb: downloaded, totalMb: total } = status;
  const remaining = total - downloaded;
  const percent = total > 0 ? Math.floor((downloaded / total) * 100) : 0;

  return (
    <div className="flex flex-col gap-3">
      <Item variant="outline">
        <ItemMedia variant="icon">
          <HardDriveDownload aria-hidden="true" />
        </ItemMedia>
        <ItemContent>
          <ItemTitle>Файли моделі</ItemTitle>
          <ItemDescription role="status">
            {state === "unsupported"
              ? "Вбудована модель поки недоступна на цій платформі."
              : state === "ready"
                ? `Завантажено · ${gigabytes(total)} на диску.`
                : state === "verifying"
                  ? "Перевіряємо цілісність файлів…"
                  : state === "downloading"
                    ? `${gigabytes(downloaded)} з ${gigabytes(total)}`
                    : downloaded > 0
                      ? `Завантажено ${gigabytes(downloaded)} з ${gigabytes(total)}. Можна продовжити з того ж місця.`
                      : `${name}, ${gigabytes(total)}. Зберігається лише на цьому ПК.`}
          </ItemDescription>
        </ItemContent>
        <ItemActions>
          {state === "missing" ? (
            <Button
              type="button"
              size="sm"
              disabled={busy}
              onClick={() => run(() => downloadBuiltinModel(model))}
            >
              {downloaded > 0
                ? `Продовжити · ${gigabytes(remaining)}`
                : `Завантажити · ${gigabytes(total)}`}
            </Button>
          ) : state === "downloading" ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => run(cancelBuiltinDownload)}
            >
              Скасувати
            </Button>
          ) : state === "ready" ? (
            <Button
              type="button"
              variant={confirmDelete ? "destructive" : "outline"}
              size="sm"
              disabled={busy}
              onBlur={() => setConfirmDelete(false)}
              onKeyDown={(event) => {
                if (event.key === "Escape") setConfirmDelete(false);
              }}
              onClick={() =>
                confirmDelete ? run(() => deleteBuiltinModel(model)) : setConfirmDelete(true)
              }
            >
              {confirmDelete ? "Точно видалити?" : "Видалити"}
            </Button>
          ) : null}
        </ItemActions>
      </Item>
      {state === "downloading" || state === "verifying" ? (
        <Progress value={state === "verifying" ? null : percent}>
          <ProgressLabel>
            {state === "verifying" ? "Перевірка SHA-256" : "Завантаження"}
          </ProgressLabel>
          <ProgressValue />
        </Progress>
      ) : null}
      {state !== "unsupported" && state !== "ready" && model === "explanation" ? (
        <p className="text-xs text-muted-foreground">
          Модель — Google Gemma 4 E4B у квантизації QAT Q4_0, поширюється за ліцензією Apache 2.0.
        </p>
      ) : null}
      {state !== "unsupported" && state !== "ready" && model === "translation" ? (
        <p className="text-xs text-muted-foreground">
          Модель — квантизована копія Google TranslateGemma 4B, що поширюється за Умовами
          використання Gemma. Завантажуючи її, ви погоджуєтеся з ними.{" "}
          <Button
            type="button"
            variant="link"
            size="xs"
            className="h-auto p-0 align-baseline"
            // Not through `run`: opening the terms must not hide a download error.
            onClick={() => void openGemmaTerms().catch((reason) => setError(errorMessage(reason)))}
          >
            Умови Gemma
          </Button>
        </p>
      ) : null}
      {error ? (
        <Alert variant="destructive">
          <AlertTitle>Вбудована модель</AlertTitle>
          <AlertDescription>{error}</AlertDescription>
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
          Базова адреса з <code>/v1</code>. Розпізнаний текст надсилатиметься саме на неї.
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
          Розпізнаний текст надсилається {name}. Провайдер може стягувати плату за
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

function ExtraParamsForm({
  saved,
  requests,
  onSave,
}: {
  saved: string;
  requests: string;
  onSave: (params: string) => void;
}) {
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
          Необов’язково. JSON-поля додаються до кожного {requests} й замінюють однойменні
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
