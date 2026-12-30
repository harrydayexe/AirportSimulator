import { EXTRA_PAGES } from "#extra-pages";
import licences from "../wasm/licences.txt" with { type: "file" };
import { Popover } from "./Popover";

/** The menu of the other pages, which this one covers, if this build has any. */
export function PageMenu() {
  if (EXTRA_PAGES.length === 0) return null;
  return (
    <Popover
      side="below"
      name="Other pages"
      label={
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <path d="M2 4h12M2 8h12M2 12h12" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </svg>
      }
    >
      {(close) => (
        <nav className="page-menu" aria-label="Pages">
          {EXTRA_PAGES.map((p) => (
            <a key={p.hash} href={p.hash} onClick={close}>
              {p.label}
            </a>
          ))}
        </nav>
      )}
    </Popover>
  );
}

/** Whose data the airports are drawn from, which must be in sight wherever one is, and the licences of the code. */
export function Attribution() {
  return (
    <small className="attribution">
      Data © <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a>,{" "}
      <a href="https://ourairports.com/">OurAirports</a> · <a href={licences}>Licences</a>
    </small>
  );
}
