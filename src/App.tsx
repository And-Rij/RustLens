import { useEffect, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  errorMessage,
  getShortcutError,
  onCaptureRequested,
} from "./api/capture-api";

const requestTimeFormat = new Intl.DateTimeFormat("uk-UA", {
  timeStyle: "medium",
});

function App() {
  const [pressCount, setPressCount] = useState(0);
  const [lastRequestAt, setLastRequestAt] = useState<Date | null>(null);
  const [shortcutError, setShortcutError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    const loadUnlisten = async () => {
      try {
        const stop = await onCaptureRequested(() => {
          setPressCount((prevCount) => prevCount + 1);
          setLastRequestAt(new Date());
        });

        if (disposed) {
          stop();
        } else {
          unlisten = stop;
        }
      } catch (error) {
        if (!disposed) {
          setLoadError(errorMessage(error));
        }
      }
    };

    const loadShortcutError = async () => {
      if (disposed) return;

      try {
        const error = await getShortcutError();
        setShortcutError(error);
      } catch (error) {
        setLoadError(errorMessage(error));
      }
    };

    void loadUnlisten();
    void loadShortcutError();

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  return (
    <main className="mx-auto flex min-h-svh w-full max-w-[720px] flex-col gap-6 p-8">
      <header className="flex flex-col gap-1">
        <h1 className="text-2xl font-semibold tracking-tight">RustLens</h1>
        <p className="text-sm text-muted-foreground">
          Ctrl+Shift+L — виділити фрагмент екрана
        </p>
      </header>

      <Card>
        <CardHeader>
          <CardTitle>Останній запит</CardTitle>
          <CardAction>
            <Badge variant="secondary">Натискань: {pressCount}</Badge>
          </CardAction>
        </CardHeader>
        <CardContent>
          {lastRequestAt ? (
            <div className="flex flex-col gap-1">
              <span className="text-lg tabular-nums">
                {requestTimeFormat.format(lastRequestAt)}
              </span>
              <span className="text-sm text-muted-foreground">
                Сигнал отримано
              </span>
            </div>
          ) : (
            <p className="text-sm text-muted-foreground">
              Очікуємо натискання…
            </p>
          )}
        </CardContent>
      </Card>

      {(shortcutError || loadError) && (
        <Alert variant="destructive">
          <AlertTitle>Гаряча клавіша недоступна</AlertTitle>
          <AlertDescription>{shortcutError ?? loadError}</AlertDescription>
        </Alert>
      )}
    </main>
  );
}

export default App;
