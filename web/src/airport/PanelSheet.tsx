import { type ReactNode, useEffect, useRef } from "react";

/** The panel over the whole screen, where there is no room for it beside the airport. */
export function PanelSheet({
  name,
  onClose,
  children,
}: {
  /** The airport's name. */
  name: string | undefined;
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    // Rather than its first button, so that the arrow keys scroll it.
    dialog?.focus();
    return () => dialog?.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className="panel-sheet"
      tabIndex={-1}
      aria-label="How the airport is doing"
      // Escape, or Android's back button.
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onKeyDown={(e) => {
        // The page's own Escape drops the selected plane.
        if (e.key === "Escape") e.stopPropagation();
      }}
    >
      <div className="sheet-title">
        <strong>{name}</strong>
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
      {children}
    </dialog>
  );
}
