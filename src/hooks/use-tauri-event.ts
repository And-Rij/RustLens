import { useEffect, useEffectEvent } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";

/**
 * Subscribes to a Tauri event for the component's lifetime and always calls the latest handler.
 * `subscribe` is read once per enable: event targets are fixed per window.
 */
export function useTauriEvent<A extends unknown[]>(
  subscribe: (callback: (...args: A) => void) => Promise<UnlistenFn>,
  handler: (...args: A) => void,
  { enabled = true, onSubscribed }: { enabled?: boolean; onSubscribed?: () => void } = {},
) {
  const subscribeLatest = useEffectEvent(subscribe);
  const onEvent = useEffectEvent(handler);
  const onReady = useEffectEvent(() => onSubscribed?.());

  useEffect(() => {
    if (!enabled) return;

    let disposed = false;
    let unlisten: UnlistenFn | undefined;

    void subscribeLatest((...args) => {
      if (!disposed) onEvent(...args);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {})
      // Runs after the listener is attached, so an initial fetch here cannot miss an event.
      .finally(() => {
        if (!disposed) onReady();
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [enabled]);
}
