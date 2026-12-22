import { type ReactNode, useEffect, useRef, useState } from "react";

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

  return (
    <div className="popover" ref={root}>
      <button ref={button} type="button" aria-label={name} title={name} aria-expanded={open} onClick={() => setOpen(!open)}>
        {label}
      </button>
      {open && <div className={`popover-box ${side} ${align}`}>{children(close)}</div>}
    </div>
  );
}
