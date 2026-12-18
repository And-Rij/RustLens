import { startTransition, useCallback, useEffect, useOptimistic, useRef, useState } from "react";
import { AppWindow, X } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { SidebarInset, SidebarProvider } from "@/components/ui/sidebar";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import type { AppSettings, FragmentPreview } from "@/bindings";
import {
  defaultSettings,
  errorMessage,
  fitResultWindow,
  getFragment,
  getSettings,
  getShortcutError,
  hideResultWindow,
  onCaptureError,
  onFragmentReady,
  onSettingsUpdated,
  showMainWindow,
  updateSettings,
} from "@/api/capture-api";
import GamesView from "@/views/GamesView";
import HistoryPanel from "@/views/HistoryPanel";
import RecognizedText from "@/views/RecognizedText";
import { languageLabels } from "@/views/TranslationPanel";
import ModelsView from "@/views/ModelsView";
import SettingsView from "@/views/SettingsView";
import WelcomeView from "@/views/WelcomeView";
import AppSidebar, { screenLabels, type Screen } from "@/views/AppSidebar";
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
  const [screen, setScreen] = useState<Screen>("translate");
  // `confirmedSettings` is what Rust has saved; `settings` adds the in-flight edit on top and
  // falls back to the confirmed value by itself when a save fails.
  const [confirmedSettings, setConfirmedSettings] = useState<AppSettings>(defaultSettings);
  const [settings, setOptimisticSettings] = useOptimistic(confirmedSettings);
  const [settingsReady, setSettingsReady] = useState(false);
  // Once Rust has broadcast or confirmed settings, the slower initial load must not overwrite them.
  const settingsSynced = useRef(false);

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
  const shownFragmentId = useRef<number | null>(null);
  const refreshFragment = useCallback(() => {
    const request = ++latestFragmentRequest.current;
    void getFragment()
      .then((value) => {
        if (request !== latestFragmentRequest.current) return;
        setFragment(value);
        // Main learns about new captures on focus, not via `fragment-ready`, so switch here.
        if (!compact && value && value.id !== shownFragmentId.current) setScreen("translate");
        shownFragmentId.current = value?.id ?? null;
      })
      .catch((reason) => {
        if (request === latestFragmentRequest.current) {
          setCaptureProblem({
            title: "Не вдалося показати фрагмент",
            message: errorMessage(reason),
          });
        }
      });
  }, [compact]);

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

  const compactMain = useRef<HTMLElement>(null);
  useEffect(() => {
    const main = compactMain.current;
    if (!compact || !main) return;

    // The window follows the content height, so a short result needs no scrolling.
    const observer = new ResizeObserver(() => {
      void fitResultWindow(Math.ceil(main.getBoundingClientRect().height)).catch((reason) => {
        setCaptureProblem({ title: "Не вдалося змінити розмір вікна", message: errorMessage(reason) });
      });
    });
    observer.observe(main);
    return () => observer.disconnect();
  }, [compact]);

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

    void getSettings()
      .then((saved) => {
        if (disposed || settingsSynced.current) return;
        setConfirmedSettings(saved);
        setSettingsProblem(null);
      })
      .catch((reason) => {
        if (disposed || settingsSynced.current) return;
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
      settingsSynced.current = true;
      setConfirmedSettings(next);
      setSettingsReady(true);
    },
  );

  function saveSettings(next: AppSettings) {
    setSettingsProblem(null);
    startTransition(async () => {
      setOptimisticSettings(next);
      try {
        const saved = await updateSettings(next);
        settingsSynced.current = true;
        // Updates after `await` leave the transition unless wrapped again.
        startTransition(() => {
          setConfirmedSettings(saved);
          setSettingsReady(true);
          setShortcutProblem(null);
        });
      } catch (reason) {
        setSettingsProblem({
          title: "Не вдалося зберегти налаштування",
          message: errorMessage(reason),
        });
      }
    });
  }

  const problem = captureProblem ?? shortcutProblem ?? settingsProblem;
  const recognizedText = fragment ? (
    <RecognizedText
      key={fragment.id}
      id={fragment.id}
      compact={compact}
      settingsReady={settingsReady}
      translationSettings={{
        engine: settings.engine,
        model: settings.model,
        languages: settings.languages,
      }}
      explainer={{ engine: settings.explainer, model: settings.explainerModel }}
      onTranslationSettingsChange={(next) =>
        saveSettings({ ...settings, model: next.model, languages: next.languages })
      }
    />
  ) : null;
  
  // The result window sits next to the game, so it shows text only.
  const preview = fragment && !compact ? (
    <figure className="flex flex-col gap-2">
      <img
        src={fragment.preview.imageUrl}
        alt="Виділений фрагмент"
        className="max-h-64 w-full border border-border object-contain"
      />
      <figcaption className="text-xs text-muted-foreground tabular-nums">
        {fragment.preview.width} × {fragment.preview.height} px
      </figcaption>
    </figure>
  ) : null;

  const problemAlert = problem ? (
    <Alert variant="destructive">
      <AlertTitle>{problem.title}</AlertTitle>
      <AlertDescription>{problem.message}</AlertDescription>
    </Alert>
  ) : null;

  if (compact) {
    const { source, target } = settings.languages;
    const openMain = () => {
      void showMainWindow().catch((reason) => {
        setCaptureProblem({ title: "Не вдалося відкрити RustLens", message: errorMessage(reason) });
      });
    };
    return (
      <main ref={compactMain} className="flex w-full flex-col gap-3 px-3 pb-3">
        <header className="sticky top-0 z-10 flex items-center gap-2 bg-background py-2">
          <h1 className="text-sm font-semibold">RustLens</h1>
          <Badge
            variant="secondary"
            title={`${languageLabels[source]} → ${languageLabels[target]}`}
          >
            {source.toUpperCase()} → {target.toUpperCase()}
          </Badge>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            className="ml-auto"
            aria-label="Відкрити RustLens"
            title="Мови й модель змінюються в головному вікні"
            onClick={openMain}
          >
            <AppWindow aria-hidden="true" />
          </Button>
          <Button type="button" variant="ghost" size="icon-sm" aria-label="Закрити" onClick={closeResult}>
            <X aria-hidden="true" />
          </Button>
        </header>
        {recognizedText ?? (!problem && (
          <p role="status" className="text-sm text-muted-foreground">Завантажуємо фрагмент…</p>
        ))}
        {problemAlert}
      </main>
    );
  }

  if (settingsReady && !settings.onboarded) {
    return (
      <WelcomeView
        settings={settings}
        settingsReady={settingsReady}
        problem={problemAlert}
        onChange={saveSettings}
      />
    );
  }

  // Translate, History and Games stay mounted and are only hidden: unmounting would drop edited text, translations
  // and a round in progress (a new fragment switches to Translate),
  // and <Activity> re-runs effects, which would reset the edited text to the cached OCR result.
  return (
    <SidebarProvider defaultOpen={false}>
      <AppSidebar screen={screen} onScreenChange={setScreen} />
      <SidebarInset>
        <div className="mx-auto flex w-full max-w-[720px] flex-col gap-6 p-8">
          <h1 className="sr-only">RustLens — {screenLabels[screen]}</h1>
          {problemAlert}
          <div hidden={screen !== "translate"}>
            <Card>
              <CardHeader>
                <CardTitle>Останній фрагмент</CardTitle>
                <CardDescription>
                  {fragment
                    ? "Виділена область екрана."
                    : `Натисніть ${settings.shortcut} і обведіть фрагмент із текстом. ${settings.repeatShortcut} потім перекладає ту саму область без виділення.`}
                </CardDescription>
              </CardHeader>
              <CardContent className="flex flex-col gap-4">
                {preview ?? (
                  <p className="text-sm text-muted-foreground">Esc — скасувати виділення.</p>
                )}
                {recognizedText}
              </CardContent>
            </Card>
          </div>
          <div hidden={screen !== "history"}>
            <HistoryPanel />
          </div>
          <div hidden={screen !== "games"}>
            <GamesView />
          </div>
          {/* Models and Settings unmount on leave: their state lives in Rust, and unmounting
              ends shortcut recording, which otherwise keeps the global hotkey paused. */}
          {screen === "models" ? (
            // Inactive panels unmount, so the two views never share element ids.
            <Tabs defaultValue="translation" className="gap-6">
              <TabsList>
                <TabsTrigger value="translation">Переклад</TabsTrigger>
                <TabsTrigger value="explanation">Пояснення</TabsTrigger>
              </TabsList>
              <TabsContent value="translation">
                <ModelsView
                  role="translation"
                  engine={settings.engine}
                  model={settings.model}
                  onChange={(engine) => saveSettings({ ...settings, engine })}
                  onModelChange={(model) => saveSettings({ ...settings, model })}
                />
              </TabsContent>
              <TabsContent value="explanation">
                <ModelsView
                  role="explanation"
                  engine={settings.explainer}
                  model={settings.explainerModel}
                  onChange={(explainer) => saveSettings({ ...settings, explainer })}
                  onModelChange={(explainerModel) => saveSettings({ ...settings, explainerModel })}
                />
              </TabsContent>
            </Tabs>
          ) : null}
          {screen === "settings" ? (
            <SettingsView settings={settings} onChange={saveSettings} />
          ) : null}
        </div>
      </SidebarInset>
    </SidebarProvider>
  );
}

export default App;
