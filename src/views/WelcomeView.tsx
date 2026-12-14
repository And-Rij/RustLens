import { useState, type ReactNode } from "react";
import { Keyboard } from "lucide-react";
import type { AppSettings } from "@/bindings";
import { defaultSettings } from "@/api/capture-api";
import { Button } from "@/components/ui/button";
import {
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemMedia,
  ItemTitle,
} from "@/components/ui/item";
import { Textarea } from "@/components/ui/textarea";
import ModelsView from "@/views/ModelsView";
import ShortcutControl from "@/views/ShortcutControl";
import TranslationPanel from "@/views/TranslationPanel";

const sampleText = "Find the key to open the old door.";

/** First run: pick a translator, then try it on a sample and learn the capture hotkey. */
export default function WelcomeView({
  settings,
  settingsReady,
  problem,
  onChange,
}: {
  settings: AppSettings;
  settingsReady: boolean;
  problem: ReactNode;
  onChange: (settings: AppSettings) => void;
}) {
  const [step, setStep] = useState<1 | 2>(1);
  const [sample, setSample] = useState(sampleText);

  function goTo(next: 1 | 2) {
    setStep(next);
    // The new step starts with its heading, not where the previous one was scrolled to.
    window.scrollTo(0, 0);
  }

  return (
    <main className="mx-auto flex w-full max-w-[720px] flex-col gap-8 p-8">
      <header className="flex flex-col gap-2">
        <p className="text-xs text-muted-foreground">Крок {step} з 2</p>
        <h1 className="text-2xl font-semibold">
          {step === 1 ? "Виберіть перекладач" : "Перевірте переклад"}
        </h1>
        <p className="text-sm text-muted-foreground">
          {step === 1
            ? "RustLens розпізнає текст з екрана й перекладає його вибраним перекладачем. Найпростіше почати з вбудованої моделі: вона працює без інтернету й інших програм. Змінити вибір можна будь-коли на екрані «Моделі»."
            : "Перекладіть зразок, щоб переконатися, що все працює. Потім спробуйте гарячу клавішу на справжньому тексті — у грі чи в браузері. Гра має бути у віконному або borderless режимі."}
        </p>
      </header>

      {problem}

      {step === 1 ? (
        <ModelsView
          role="translation"
          engine={settings.engine}
          model={settings.model}
          advanced={false}
          onChange={(engine) => onChange({ ...settings, engine })}
          onModelChange={(model) => onChange({ ...settings, model })}
        />
      ) : (
        <>
          <Item variant="outline">
            <ItemMedia variant="icon">
              <Keyboard aria-hidden="true" />
            </ItemMedia>
            <ItemContent>
              <ItemTitle>Гаряча клавіша</ItemTitle>
              <ItemDescription>
                Натисніть і обведіть текст. Esc — скасувати.
              </ItemDescription>
            </ItemContent>
            <ItemActions>
              <ShortcutControl
                value={settings.shortcut}
                defaultShortcut={defaultSettings.shortcut}
                onChange={(shortcut) => onChange({ ...settings, shortcut })}
              />
            </ItemActions>
          </Item>
          <TranslationPanel
            text={sample}
            edited
            compact={false}
            settingsReady={settingsReady}
            settings={{ engine: settings.engine, model: settings.model, languages: settings.languages }}
            onSettingsChange={(next) =>
              onChange({ ...settings, model: next.model, languages: next.languages })
            }
          >
            <div className="flex flex-col gap-2">
              <label className="text-sm font-medium" htmlFor="welcome-sample">
                Текст для перевірки
              </label>
              <Textarea
                id="welcome-sample"
                className="min-h-24"
                value={sample}
                onChange={(event) => setSample(event.target.value)}
              />
            </div>
          </TranslationPanel>
        </>
      )}

      <footer className="flex justify-between gap-2 border-t border-border pt-6">
        {step === 2 ? (
          <Button type="button" variant="outline" onClick={() => goTo(1)}>
            Назад
          </Button>
        ) : (
          <span />
        )}
        {step === 1 ? (
          <Button type="button" onClick={() => goTo(2)}>
            Далі
          </Button>
        ) : (
          <Button type="button" onClick={() => onChange({ ...settings, onboarded: true })}>
            Почати роботу
          </Button>
        )}
      </footer>
    </main>
  );
}
