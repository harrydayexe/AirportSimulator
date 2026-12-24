import { PAGES } from "../pages";
import { Popover } from "./Popover";

/** The menu of the other pages, which this one covers. */
export function PageMenu() {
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
          {PAGES.filter((p) => p.hash !== "#airport").map((p) => (
            <a key={p.hash} href={p.hash} onClick={close}>
              {p.label}
            </a>
          ))}
          <Attribution />
        </nav>
      )}
    </Popover>
  );
}

/** Whose data the airports are drawn from. */
export function Attribution() {
  return (
    <small className="attribution">
      Airport data from <a href="https://ourairports.com/">OurAirports</a>. Map data ©{" "}
      <a href="https://www.openstreetmap.org/copyright">OpenStreetMap contributors</a>.
    </small>
  );
}
