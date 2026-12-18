import { useEffect, useState } from "react";
import { errorMessage, recognizeFragment } from "@/api/capture-api";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Textarea } from "@/components/ui/textarea";
import type { ExplainerSettings } from "@/views/ExplanationView";
import TranslationPanel, { type TranslationSettings } from "@/views/TranslationPanel";

type Recognition =
  | { status: "loading" }
  | { status: "empty" }
  | { status: "ready"; text: string; edited: boolean }
  | { status: "error"; message: string };

export default function RecognizedText({
  id,
  compact,
  settingsReady,
  translationSettings,
  explainer,
  onTranslationSettingsChange,
}: {
  id: number;
  compact: boolean;
  settingsReady: boolean;
  translationSettings: TranslationSettings;
  explainer: ExplainerSettings;
  onTranslationSettingsChange: (settings: TranslationSettings) => void;
}) {
  const [recognition, setRecognition] = useState<Recognition>({ status: "loading" });
  const [selection, setSelection] = useState("");

  useEffect(() => {
    let current = true;
    void recognizeFragment(id)
      .then((text) => {
        if (current) {
          setRecognition(text.trim() ? { status: "ready", text, edited: false } : { status: "empty" });
        }
      })
      .catch((error: unknown) => {
        if (current) setRecognition({ status: "error", message: errorMessage(error) });
      });

    return () => {
      current = false;
    };
  }, [id]);

  if (recognition.status === "error") {
    return (
      <Alert variant="destructive" role="alert">
        <AlertTitle>Помилка розпізнавання</AlertTitle>
        <AlertDescription>{recognition.message}</AlertDescription>
      </Alert>
    );
  }

  if (recognition.status === "ready") {
    return (
      <TranslationPanel
        text={recognition.text}
        selection={selection}
        edited={recognition.edited}
        compact={compact}
        settingsReady={settingsReady}
        settings={translationSettings}
        explainer={explainer}
        onSettingsChange={onTranslationSettingsChange}
      >
        <div className="flex flex-col gap-2">
          <label className="text-sm font-medium" htmlFor="recognized-text">
            Розпізнаний текст
          </label>
          <Textarea
            id="recognized-text"
            className={compact ? undefined : "min-h-24"}
            value={recognition.text}
            onChange={(event) => setRecognition({ status: "ready", text: event.target.value, edited: true })}
            // The selection survives the click on "Пояснити", which moves focus to the button.
            onSelect={(event) => {
              const { value, selectionStart, selectionEnd } = event.currentTarget;
              setSelection(value.slice(selectionStart, selectionEnd));
            }}
          />
        </div>
      </TranslationPanel>
    );
  }

  return (
    <p role="status" className="text-sm text-muted-foreground">
      {recognition.status === "loading" ? "Розпізнаємо текст…" : "У фрагменті не знайдено тексту."}
    </p>
  );
}
