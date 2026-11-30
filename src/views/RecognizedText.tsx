import { useEffect, useState } from "react";
import { errorMessage, recognizeFragment } from "@/api/capture-api";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Textarea } from "@/components/ui/textarea";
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
  onTranslationSettingsChange,
}: {
  id: number;
  compact: boolean;
  settingsReady: boolean;
  translationSettings: TranslationSettings;
  onTranslationSettingsChange: (settings: TranslationSettings) => void;
}) {
  const [recognition, setRecognition] = useState<Recognition>({ status: "loading" });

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
        edited={recognition.edited}
        compact={compact}
        settingsReady={settingsReady}
        settings={translationSettings}
        onSettingsChange={onTranslationSettingsChange}
      >
        <div className="flex flex-col gap-2">
          <label className="text-sm font-medium" htmlFor="recognized-text">
            Розпізнаний текст
          </label>
          <Textarea
            id="recognized-text"
            className="min-h-24"
            value={recognition.text}
            onChange={(event) => setRecognition({ status: "ready", text: event.target.value, edited: true })}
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
