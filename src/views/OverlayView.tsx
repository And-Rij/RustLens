import { useEffect, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import type { FramePreview } from "@/bindings";
import {
  cancelCapture,
  errorMessage,
  getCaptureFrame,
  showOverlay,
  submitSelection,
} from "@/api/capture-api";

type Point = { x: number; y: number };
type Drag = { start: Point; end: Point };

// StrictMode mounts twice; encoding the frame is expensive, so ask Rust once.
let frameRequest: Promise<FramePreview> | null = null;

function loadFrame() {
  frameRequest ??= getCaptureFrame();

  return frameRequest;
}

export function OverlayView() {
  const [frame, setFrame] = useState<FramePreview | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [error, setError] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const imageRef = useRef<HTMLImageElement>(null);
  const startRef = useRef<Point | null>(null);

  useEffect(() => {
    let disposed = false;

    void loadFrame()
      .then((value) => {
        if (!disposed) setFrame(value);
      })
      .catch((reason) => {
        if (disposed) return;

        setError(errorMessage(reason));
        void cancelCapture().catch(() => {});
      });

    return () => {
      disposed = true;
    };
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || submitting) return;

      event.preventDefault();
      void cancelCapture().catch(() => {});
    };

    window.addEventListener("keydown", onKeyDown);

    return () => window.removeEventListener("keydown", onKeyDown);
  }, [submitting]);

  function position(event: ReactPointerEvent<HTMLDivElement>): Point {
    return { x: event.clientX, y: event.clientY };
  }

  function startDrag(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.button !== 0 || submitting) return;

    event.currentTarget.setPointerCapture(event.pointerId);

    startRef.current = position(event);
    setDrag({ start: startRef.current, end: startRef.current });
    setError("");
  }

  function updateDrag(event: ReactPointerEvent<HTMLDivElement>) {
    const start = startRef.current;

    if (!start) return;

    setDrag({ start, end: position(event) });
  }

  function finishDrag(event: ReactPointerEvent<HTMLDivElement>) {
    const start = startRef.current;

    if (!start) return;

    const end = position(event);

    startRef.current = null;
    setDrag(null);

    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }

    void submit(start, end);
  }

  async function submit(start: Point, end: Point) {
    const image = imageRef.current;

    if (!image || submitting) return;

    const bounds = image.getBoundingClientRect();

    if (bounds.width === 0 || bounds.height === 0) return;

    const x = (Math.min(start.x, end.x) - bounds.left) / bounds.width;
    const y = (Math.min(start.y, end.y) - bounds.top) / bounds.height;
    const width = Math.abs(end.x - start.x) / bounds.width;
    const height = Math.abs(end.y - start.y) / bounds.height;

    setSubmitting(true);

    try {
      await submitSelection(x, y, width, height);
    } catch (reason) {
      setError(errorMessage(reason));
      setSubmitting(false);
    }
  }

  if (frame === null && !error) {
    return <div className="h-screen w-screen bg-black" />;
  }

  const box = drag ? selectionBox(drag) : null;

  return (
    <div
      className="fixed inset-0 cursor-crosshair touch-none overflow-hidden select-none"
      onPointerDown={startDrag}
      onPointerMove={updateDrag}
      onPointerUp={finishDrag}
      onPointerCancel={() => {
        startRef.current = null;
        setDrag(null);
      }}
    >
      {frame !== null ? (
        <img
          ref={imageRef}
          src={frame.imageUrl}
          alt="Захоплений екран"
          draggable={false}
          className="h-full w-full object-fill"
          onLoad={() => {
            void showOverlay().catch(() => {});
          }}
        />
      ) : (
        <div className="h-full w-full bg-black" />
      )}

      <div className="pointer-events-none absolute inset-0 bg-black/25" />

      {box !== null && (
        <div
          className="pointer-events-none absolute border border-primary bg-primary/10"
          style={box}
        />
      )}

      <p
        role={error ? "alert" : "status"}
        className="pointer-events-none absolute bottom-20 left-1/2 -translate-x-1/2 border border-border bg-card px-3 py-2 text-sm text-card-foreground"
      >
        {error !== "" ? error : "Обведіть фрагмент · Esc — скасувати"}
      </p>
    </div>
  );
}

function selectionBox(drag: Drag) {
  const left = Math.min(drag.start.x, drag.end.x);
  const top = Math.min(drag.start.y, drag.end.y);

  return {
    left,
    top,
    width: Math.abs(drag.end.x - drag.start.x),
    height: Math.abs(drag.end.y - drag.start.y),
  };
}
