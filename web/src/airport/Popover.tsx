import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";

/** Least pixels between a box and the edges of the window. */
const MARGIN = 12;

/** A button that opens a small box of controls, which Escape or a click elsewhere closes. */
export function Popover({
  label,
  name,
  align = "start",
  side,
  children,
}: {
  label: ReactNode;
  /** What screen readers call the button, if its label is a picture. */
  name?: string;
  align?: "start" | "end";
  /** Whether the box opens above or below the button. */
  side: "above" | "below";
  children: (close: () => void) => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const close = () => {
    if (root.current?.contains(document.activeElement)) button.current?.focus();
    setOpen(false);
  };

  useEffect(() => {
    if (!open) return;
    const outside = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      close();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape, true);
    };
  }, [open]);

  // After every render, not only on opening: the button moves when the strip it is in wraps.
  useLayoutEffect(() => {
    if (!open) return;
    const place = () => box.current && keepInWindow(box.current);
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  });

  return (
    <div className="popover" ref={root}>
      <button ref={button} type="button" aria-label={name} title={name} aria-expanded={open} onClick={() => setOpen(!open)}>
        {label}
      </button>
      {open && (
        <div ref={box} className={`popover-box ${side} ${align}`}>
          {children(close)}
        </div>
      )}
    </div>
  );
}

/** Moves `box` sideways as little as keeps it in the window, and lets it scroll if it is too tall. */
function keepInWindow(box: HTMLElement) {
  box.style.translate = "";
  box.style.maxHeight = "";
  const { left, right, top, bottom } = box.getBoundingClientRect();
  const { clientWidth, clientHeight } = document.documentElement;
  // The left edge wins if the box is wider than the window.
  const x = Math.max(MARGIN - left, Math.min(0, clientWidth - MARGIN - right));
  if (x !== 0) box.style.translate = `${x}px 0`;
  // It hangs from its button, so its far edge is the one that can leave the window.
  const over = Math.max(MARGIN - top, bottom - (clientHeight - MARGIN));
  if (over > 0) box.style.maxHeight = `${bottom - top - over}px`;
}
