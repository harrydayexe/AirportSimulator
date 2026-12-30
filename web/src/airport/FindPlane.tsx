import { useEffect, useRef, useState } from "react";
import { useMedia } from "../useMedia";

/** How many flights show at once. */
const ROWS = 10;

/**
 * Every plane in the scene by name. The arrow keys and typing a name move
 * through the list; Enter or a click chooses.
 */
export function FindPlane({
  aircraft,
  selected,
  onChoose,
}: {
  aircraft: [number, string][];
  selected: number | undefined;
  onChoose: (id: number) => void;
}) {
  const list = useRef<HTMLSelectElement>(null);
  const byKeys = useRef(false);
  // Touch screens fold the list into one row, where choosing what is already marked does nothing.
  const folded = useMedia("(pointer: coarse)");
  const [marked, setMarked] = useState(selected ?? (folded ? undefined : aircraft[0]?.[0]));

  useEffect(() => list.current?.focus(), []);

  return (
    <label className="find">
      Find a plane
      <select
        ref={list}
        size={folded ? undefined : ROWS}
        value={marked ?? ""}
        onKeyDown={(e) => {
          byKeys.current = true;
          if (e.key !== "Enter") return;
          e.preventDefault();
          if (aircraft.some(([id]) => id === marked)) onChoose(marked!);
        }}
        onPointerDown={() => {
          byKeys.current = false;
        }}
        onChange={(e) => {
          const id = Number(e.target.value);
          setMarked(id);
          if (!byKeys.current) onChoose(id);
        }}
      >
        {folded && (
          <option value="" disabled>
            Choose a flight
          </option>
        )}
        {aircraft.map(([id, flight]) => (
          <option key={id} value={id} onClick={() => onChoose(id)}>
            {flight}
          </option>
        ))}
      </select>
    </label>
  );
}
