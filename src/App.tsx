import { useCallback, useEffect, useRef, useState } from "react";
import { Monitor, Moon, Sun, X } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { AppSettings, FragmentPreview } from "@/bindings";
import {
  defaultSettings,
  errorMessage,
  getFragment,
  getSettings,
  getShortcutError,
  hideResultWindow,
  onCaptureError,
  onFragmentReady,
  onSettingsUpdated,
  updateSettings,
} from "@/api/capture-api";
import HistoryPanel from "@/views/HistoryPanel";
import RecognizedText from "@/views/RecognizedText";
import ShortcutControl from "@/views/ShortcutControl";
import { useTauriEvent } from "@/hooks/use-tauri-event";

type Problem = {
  title: string;
  message: string;
};

function applyDocumentTheme(dark: boolean) {
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
}

function App({ compact }: { compact: boolean }) {
  const [shortcutProblem, setShortcutProblem] = useState<Problem | null>(null);
  const [captureProblem, setCaptureProblem] = useState<Problem | null>(null);
  const [settingsProblem, setSettingsProblem] = useState<Problem | null>(null);
  const [fragment, setFragment] = useState<FragmentPreview | null>(null);
  const [settings, setSettings] = useState<AppSettings>(defaultSettings);
  const [settingsReady, setSettingsReady] = useState(false);
  const confirmedSettings = useRef<AppSettings>(defaultSettings);
  const latestSettingsRequest = useRef(0);

  useEffect(() => {
    if (compact) return;

    let disposed = false;

    void getShortcutError()
      .then((message) => {
        if (disposed || !message) return;

        setShortcutProblem({ title: "Гаряча клавіша недоступна", message });
      })
      .catch((reason) => {
        if (disposed) return;

        setShortcutProblem({
          title: "Не вдалося перевірити клавішу",
          message: errorMessage(reason),
        });
      });

    return () => {
      disposed = true;
    };
  }, [compact]);

  useTauriEvent(
    onCaptureError,
    (message) => setCaptureProblem({ title: "Помилка захоплення", message }),
    { enabled: !compact },
  );

  const latestFragmentRequest = useRef(0);
  const refreshFragment = useCallback(() => {
    const request = ++latestFragmentRequest.current;
    void getFragment()
      .then((value) => {
        if (request === latestFragmentRequest.current) setFragment(value);
      })
      .catch((reason) => {
        if (request === latestFragmentRequest.current) {
          setCaptureProblem({
            title: "Не вдалося показати фрагмент",
            message: errorMessage(reason),
          });
        }
      });
  }, []);

  useTauriEvent(
    (callback) => onFragmentReady(compact ? "result" : "main", callback),
    () => {
      setCaptureProblem(null);
      if (compact) window.scrollTo(0, 0);
      refreshFragment();
    },
    { onSubscribed: refreshFragment },
  );

  useEffect(() => {
    if (compact) return;

    window.addEventListener("focus", refreshFragment);
    return () => window.removeEventListener("focus", refreshFragment);
  }, [compact, refreshFragment]);

  const closeResult = useCallback(() => {
    void hideResultWindow().catch((reason) => {
      setCaptureProblem({
        title: "Не вдалося закрити вікно результату",
        message: errorMessage(reason),
      });
    });
  }, []);

  useEffect(() => {
    if (!compact) return;

    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        closeResult();
      }
    }

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [compact, closeResult]);

  useEffect(() => {
    if (settings.theme !== "system") {
      applyDocumentTheme(settings.theme === "dark");
      return;
    }

    const media = window.matchMedia("(prefers-color-scheme: dark)");
    applyDocumentTheme(media.matches);
    const onChange = (event: MediaQueryListEvent) => applyDocumentTheme(event.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [settings.theme]);

  useEffect(() => {
    let disposed = false;
    const request = ++latestSettingsRequest.current;

    void getSettings()
      .then((saved) => {
        if (disposed || request !== latestSettingsRequest.current) return;
        confirmedSettings.current = saved;
        setSettings(saved);
        setSettingsProblem(null);
      })
      .catch((reason) => {
        if (disposed || request !== latestSettingsRequest.current) return;
        setSettingsProblem({
          title: "Не вдалося завантажити налаштування",
          message: errorMessage(reason),
        });
      })
      .finally(() => {
        if (!disposed) setSettingsReady(true);
      });

    return () => {
      disposed = true;
    };
  }, []);

  useTauriEvent(
    (callback) => onSettingsUpdated(compact ? "result" : "main", callback),
    (next: AppSettings) => {
      // Advance the guard so any slower in-flight save/load cannot overwrite broadcast state.
      latestSettingsRequest.current += 1;
      confirmedSettings.current = next;
      setSettings(next);
      setSettingsReady(true);
    },
  );

  const saveSettings = useCallback((next: AppSettings) => {
    const request = ++latestSettingsRequest.current;
    setSettings(next);
    setSettingsReady(true);
    setSettingsProblem(null);

    void updateSettings(next)
      .then((saved) => {
        confirmedSettings.current = saved;
        if (request === latestSettingsRequest.current) {
          setSettings(saved);
          setSettingsProblem(null);
          setShortcutProblem(null);
        }
      })
      .catch((reason) => {
        if (request === latestSettingsRequest.current) {
          setSettings(confirmedSettings.current);
          setSettingsProblem({
            title: "Не вдалося зберегти налаштування",
            message: errorMessage(reason),
          });
        }
      });
  }, []);

  const problem = captureProblem ?? shortcutProblem ?? settingsProblem;
  const recognizedText = fragment ? (
    <RecognizedText
      key={fragment.id}
      id={fragment.id}
      compact={compact}
      settingsReady={settingsReady}
      translationSettings={{ model: settings.model, languages: settings.languages }}
      onTranslationSettingsChange={(next) =>
        saveSettings({ ...settings, model: next.model, languages: next.languages })
      }
    />
  ) : null;
  
  const preview = fragment ? (
    <figure className="flex flex-col gap-2">
      <img
        src={fragment.preview.imageUrl}
        alt="Виділений фрагмент"
        className={compact
          ? "max-h-20 w-full border border-border object-contain"
          : "max-h-64 w-full border border-border object-contain"}
      />
      {!compact && (
        <figcaption className="text-xs text-muted-foreground tabular-nums">
          {fragment.preview.width} × {fragment.preview.height} px
        </figcaption>
      )}
    </figure>
  ) : null;

  return (
    <main className={compact
      ? "flex min-h-svh w-full flex-col gap-3 px-3 pb-3"
      : "mx-auto flex min-h-svh w-full max-w-[720px] flex-col gap-6 p-8"}
    >
      {compact ? (
        <header className="sticky top-0 z-10 flex items-center justify-between gap-2 bg-background py-2">
          <h1 className="text-sm font-semibold">RustLens</h1>
          <Button type="button" variant="ghost" size="icon-sm" aria-label="Закрити" onClick={closeResult}>
            <X aria-hidden="true" />
          </Button>
        </header>
      ) : (
        <header className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col gap-1">
            <h1 className="text-2xl font-semibold tracking-tight">RustLens</h1>
            <p className="text-sm text-muted-foreground">
              Локальний переклад тексту з екрана
            </p>
          </div>
          <ToggleGroup
            aria-label="Тема інтерфейсу"
            variant="outline"
            size="sm"
            value={[settings.theme]}
            onValueChange={(values) => {
              const next = values[0];
              if (next === "system" || next === "light" || next === "dark") {
                saveSettings({ ...settings, theme: next });
              }
            }}
          >
            <ToggleGroupItem value="system">
              <Monitor data-icon="inline-start" aria-hidden="true" />
              Система
            </ToggleGroupItem>
            <ToggleGroupItem value="light">
              <Sun data-icon="inline-start" aria-hidden="true" />
              Світла
            </ToggleGroupItem>
            <ToggleGroupItem value="dark">
              <Moon data-icon="inline-start" aria-hidden="true" />
              Темна
            </ToggleGroupItem>
          </ToggleGroup>
        </header>
      )}

      {compact ? (
        <>
          {recognizedText ?? (!problem && (
            <p role="status" className="text-sm text-muted-foreground">Завантажуємо фрагмент…</p>
          ))}
          {preview}
        </>
      ) : (
        <>
          <Card>
            <CardHeader>
              <CardTitle>Останній фрагмент</CardTitle>
              <CardDescription>
                {fragment
                  ? "Виділена область екрана."
                  : `Натисніть ${settings.shortcut} і обведіть фрагмент із текстом.`}
              </CardDescription>
            </CardHeader>
            <CardContent className="flex flex-col gap-4">
              {preview ?? (
                <p className="text-sm text-muted-foreground">Esc — скасувати виділення.</p>
              )}
              <ShortcutControl
                value={settings.shortcut}
                defaultShortcut={defaultSettings.shortcut}
                onChange={(shortcut) => saveSettings({ ...settings, shortcut })}
              />
              {recognizedText}
            </CardContent>
          </Card>
          <HistoryPanel />
        </>
      )}

      {problem && (
        <Alert variant="destructive">
          <AlertTitle>{problem.title}</AlertTitle>
          <AlertDescription>{problem.message}</AlertDescription>
        </Alert>
      )}
    </main>
  );
}

export default App;
