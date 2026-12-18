import { useEffect, useEffectEvent, useRef, useState } from "react";
import { RotateCcw } from "lucide-react";
import { setShortcutPaused } from "@/api/capture-api";
import { Button } from "@/components/ui/button";

const MODIFIER_CODES = new Set([
  "ControlLeft",
  "ControlRight",
  "ShiftLeft",
  "ShiftRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
]);

const SPECIAL_CODES: Record<string, string> = {
  Space: "Space",
  Tab: "Tab",
  Backquote: "Backquote",
  Minus: "Minus",
  Equal: "Equal",
  BracketLeft: "BracketLeft",
  BracketRight: "BracketRight",
  Backslash: "Backslash",
  Semicolon: "Semicolon",
  Quote: "Quote",
  Comma: "Comma",
  Period: "Period",
  Slash: "Slash",
  Insert: "Insert",
  Delete: "Delete",
  Home: "Home",
  End: "End",
  PageUp: "PageUp",
  PageDown: "PageDown",
  ArrowUp: "ArrowUp",
  ArrowDown: "ArrowDown",
  ArrowLeft: "ArrowLeft",
  ArrowRight: "ArrowRight",
};

function mapPhysicalKey(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F(?:[1-9]|1[0-2])$/.test(code)) return code;
  if (/^Numpad[0-9]$/.test(code)) return code;
  return SPECIAL_CODES[code] ?? null;
}

export function shortcutFromKeyboardEvent(
  event: KeyboardEvent,
): { shortcut: string } | { hint: string } | null {
  if (event.repeat || MODIFIER_CODES.has(event.code)) {
    return null;
  }

  const key = mapPhysicalKey(event.code);
  if (!key) {
    return { hint: "Ця клавіша не підтримується для глобального виклику." };
  }

  const modifiers: string[] = [];
  if (event.ctrlKey) modifiers.push("Ctrl");
  if (event.altKey) modifiers.push("Alt");
  if (event.shiftKey) modifiers.push("Shift");
  if (event.metaKey) modifiers.push("Super");

  const isFunctionKey = /^F(?:[1-9]|1[0-2])$/.test(key);
  if (modifiers.length === 0 && !isFunctionKey) {
    return { hint: "Додайте Ctrl, Alt або Shift, або натисніть F1–F12." };
  }

  return { shortcut: [...modifiers, key].join("+") };
}

export default function ShortcutControl({
  value,
  defaultShortcut,
  onChange,
}: {
  value: string;
  defaultShortcut: string;
  onChange: (shortcut: string) => void;
}) {
  const [recording, setRecording] = useState(false);
  const [hint, setHint] = useState<string | null>(null);
  const submittedRef = useRef(false);
  const rootRef = useRef<HTMLDivElement>(null);
  // Parent passes a fresh callback each render; it must not restart recording (pause/unpause).
  const submit = useEffectEvent((shortcut: string) => onChange(shortcut));

  useEffect(() => {
    if (!recording) return;

    submittedRef.current = false;
    void setShortcutPaused(true).catch(() => {});

    const cancelRecording = () => {
      setRecording(false);
      setHint(null);
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat) return;

      const noModifiers =
        !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey;
      if (event.code === "Escape" && noModifiers) {
        event.preventDefault();
        event.stopPropagation();
        cancelRecording();
        return;
      }

      if (MODIFIER_CODES.has(event.code)) {
        return;
      }

      event.preventDefault();
      event.stopPropagation();

      const parsed = shortcutFromKeyboardEvent(event);
      if (!parsed) return;

      if ("hint" in parsed) {
        setHint(parsed.hint);
        return;
      }

      submittedRef.current = true;
      setRecording(false);
      setHint(null);
      submit(parsed.shortcut);
    };

    // Pressing or focusing anything else (such as the second shortcut's «Змінити») ends recording,
    // so two controls never catch the same keys.
    const onOutside = (event: Event) => {
      if (!rootRef.current?.contains(event.target as Node)) cancelRecording();
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", cancelRecording);
    window.addEventListener("pointerdown", onOutside, true);
    window.addEventListener("focusin", onOutside, true);

    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", cancelRecording);
      window.removeEventListener("pointerdown", onOutside, true);
      window.removeEventListener("focusin", onOutside, true);
      if (!submittedRef.current) {
        void setShortcutPaused(false).catch(() => {});
      }
    };
  }, [recording]);

  return (
    <div ref={rootRef} className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <kbd className="border border-border bg-muted px-2 py-1 text-xs font-semibold tracking-wider text-foreground">
          {recording ? "Натисніть комбінацію…" : value}
        </kbd>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant={recording ? "secondary" : "outline"}
            size="sm"
            onClick={() => {
              setHint(null);
              setRecording((current) => !current);
            }}
          >
            {recording ? "Скасувати" : "Змінити"}
          </Button>
          {value !== defaultShortcut && !recording ? (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                setHint(null);
                onChange(defaultShortcut);
              }}
            >
              <RotateCcw data-icon="inline-start" aria-hidden="true" />
              Скинути
            </Button>
          ) : null}
        </div>
      </div>
      {hint || recording ? (
        <p role="status" className="max-w-xs text-xs text-muted-foreground">
          {hint ??
            "Якщо нічого не відбувається — комбінацію зайнято іншою програмою. Esc — скасувати."}
        </p>
      ) : null}
    </div>
  );
}
