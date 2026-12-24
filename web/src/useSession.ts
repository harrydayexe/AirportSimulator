// The live session and its frame loop, shared by the airport page and the
// debug page. The loop hands every frame straight to the page's `onFrame`,
// outside React; React state changes a few times a second.
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import {
  type CommandResult,
  Preset,
  Session,
  SessionOptions,
  Speed,
  SurpriseLevel,
  TrafficLevel,
} from "./wasm/airport_play_wasm.js";
import {
  type Aircraft,
  type Event,
  type Frame,
  type PlainAirfield,
  type PlainDisruption,
  type PlainHistory,
  type PlainLayout,
  type PlainStats,
  applyRoster,
  copyAirfield,
  copyDisruptions,
  copyFrame,
  copyHistory,
  copyLayout,
  copyStats,
  isTrap,
  takeEvents,
  withDesign,
} from "./live";

const EVENTS_SHOWN = 200;
const PANEL_MS = 250;
const CHART_MS = 1_000;

/** Where a session is played: a preset, or the code of a design. */
export type Airport = Preset | string;

/** How to start a session. */
export interface Start {
  seed: bigint;
  airport: Airport;
  traffic: TrafficLevel;
  rushHours: boolean;
  surprises: SurpriseLevel;
  speed: Speed;
  /** Whether the first frame shows a morning under way, not an empty airport. */
  underWay: boolean;
}

/** The debug page's start, and what other starts change. */
export const DEFAULT_START: Start = {
  seed: 1n,
  airport: Preset.ParallelsAndCrossing,
  traffic: TrafficLevel.Normal,
  rushHours: true,
  surprises: SurpriseLevel.Occasional,
  speed: Speed.X20,
  underWay: false,
};

/** A running session and the latest of what it returned, kept outside React. */
export interface Live {
  session: Session;
  airport: Airport;
  seed: string;
  layout: PlainLayout;
  roster: Map<number, Aircraft>;
  airfield: PlainAirfield;
  airfieldVersion: number;
  frame: Frame;
  events: Event[];
  /** Whether the simulation has stopped, after which `session` can't be used. */
  stopped: boolean;
}

/** What became of a command, copied out of wasm. */
export interface Outcome {
  accepted: boolean;
  message: string;
}

/** What the page shows, refreshed a few times a second. */
export interface Panel {
  clock: string;
  stats: PlainStats;
  events: Event[];
  disruptions: PlainDisruption[];
  aircraft: [number, string][];
  surprises: SurpriseLevel;
}

interface SessionHandle {
  live: RefObject<Live | undefined>;
  layout: PlainLayout | undefined;
  airfield: PlainAirfield | undefined;
  panel: Panel | undefined;
  history: PlainHistory | undefined;
  speed: Speed;
  /** Why the simulation stopped, once it has. */
  stopped: string | undefined;
  /** Why the last session could not start. */
  error: string | undefined;
  start(options: Start): void;
  setSpeed(speed: Speed): void;
  command(run: (session: Session) => CommandResult): Outcome | undefined;
  /** Ends the simulation, because `e` left WebAssembly unable to run. */
  stop(e: unknown): void;
}

function open(session: Session, { airport, seed }: Start): Live {
  return {
    session,
    airport,
    seed: String(seed),
    layout: copyLayout(session),
    roster: new Map(),
    airfield: copyAirfield(session),
    airfieldVersion: session.airfieldVersion(),
    frame: copyFrame(session),
    events: [],
    stopped: false,
  };
}

/** A new session with these options at `airport`. */
function sessionAt(airport: Airport, options: SessionOptions): Session {
  if (typeof airport === "string") return withDesign(airport, (design) => Session.ofDesign(design, options));
  options.preset = airport;
  return new Session(options);
}

function panelOf(live: Live): Panel {
  return {
    clock: live.session.clockText(),
    stats: copyStats(live.session),
    events: live.events,
    disruptions: copyDisruptions(live.session),
    aircraft: Array.from(live.roster, ([id, a]) => [id, a.flight]),
    surprises: live.session.surpriseLevel(),
  };
}

/** Moves `live` on by `elapsedMs` of real time and stores what changed. */
function advance(live: Live, elapsedMs: number): void {
  live.session.tick(elapsedMs);
  applyRoster(live.session, live.roster);
  const fresh = takeEvents(live.session);
  if (fresh.length) live.events = [...fresh.reverse(), ...live.events].slice(0, EVENTS_SHOWN);
  const version = live.session.airfieldVersion();
  if (version !== live.airfieldVersion) {
    live.airfieldVersion = version;
    live.airfield = copyAirfield(live.session);
  }
  live.frame = copyFrame(live.session);
}

/**
 * Runs the live session that the page starts, while `active`: a page that
 * isn't showing neither ticks nor draws.
 */
export function useSession({
  active,
  initialSpeed,
  onFrame,
  onPanel,
}: {
  active: boolean;
  /** What to show as the speed until there is a session. */
  initialSpeed: Speed;
  /** Draws a frame, every animation frame. */
  onFrame: (live: Live) => void;
  /** Reads more of the session for the panel, four times a second. */
  onPanel?: (live: Live) => void;
}): SessionHandle {
  const liveRef = useRef<Live | undefined>(undefined);
  const callbacks = useRef({ onFrame, onPanel });
  callbacks.current = { onFrame, onPanel };
  const [layout, setLayout] = useState<PlainLayout | undefined>();
  const [airfield, setAirfield] = useState<PlainAirfield | undefined>();
  const [panel, setPanel] = useState<Panel | undefined>();
  const [history, setHistory] = useState<PlainHistory | undefined>();
  const [speed, setSpeedState] = useState<Speed>(initialSpeed);
  const [stopped, setStopped] = useState<string | undefined>();
  const [error, setError] = useState<string | undefined>();
  const stoppedRef = useRef(false);

  /** A panic in WebAssembly traps, and the instance cannot be used again. */
  const stop = useCallback((e: unknown, seed = liveRef.current?.seed ?? "?") => {
    stoppedRef.current = true;
    if (liveRef.current) liveRef.current.stopped = true;
    setStopped(`Simulation stopped (seed ${seed}): ${String(e)}`);
  }, []);

  const start = useCallback(
    (from: Start) => {
      if (stoppedRef.current) return;
      const options = new SessionOptions();
      options.seed = from.seed;
      options.traffic = from.traffic;
      options.rushHours = from.rushHours;
      options.surprises = from.surprises;
      options.speed = from.speed;
      try {
        const session = sessionAt(from.airport, options);
        if (from.underWay) session.skipToOpening();
        options.free();
        const old = liveRef.current;
        const live = open(session, from);
        liveRef.current = live;
        old?.session.free();
        setLayout(live.layout);
        setAirfield(live.airfield);
        setPanel(panelOf(live));
        setHistory(copyHistory(session));
        setSpeedState(session.speed());
        setError(undefined);
      } catch (e: unknown) {
        if (isTrap(e)) stop(e, String(from.seed));
        else setError(String(e));
      }
    },
    [stop],
  );

  useEffect(() => {
    if (!active) return;
    let request = 0;
    let last = performance.now();
    let lastPanel = 0;
    let lastChart = 0;
    let shown: PlainAirfield | undefined;
    const loop = (now: number) => {
      request = requestAnimationFrame(loop);
      const live = liveRef.current;
      if (!live || stoppedRef.current) return;
      try {
        advance(live, Math.max(0, Math.round(now - last)));
        if (live.airfield !== shown) {
          shown = live.airfield;
          setAirfield(shown);
        }
        callbacks.current.onFrame(live);
        if (now - lastPanel > PANEL_MS) {
          lastPanel = now;
          setPanel(panelOf(live));
          callbacks.current.onPanel?.(live);
        }
        if (now - lastChart > CHART_MS) {
          lastChart = now;
          setHistory(copyHistory(live.session));
        }
      } catch (e: unknown) {
        stop(e);
      }
      last = now;
    };
    request = requestAnimationFrame((now) => {
      last = now;
      loop(now);
    });
    return () => cancelAnimationFrame(request);
  }, [active, stop]);

  const setSpeed = useCallback((to: Speed) => {
    const live = liveRef.current;
    if (!live || live.stopped) return;
    setSpeedState(to);
    live.session.setSpeed(to);
  }, []);

  const command = useCallback(
    (run: (session: Session) => CommandResult): Outcome | undefined => {
      const live = liveRef.current;
      if (!live || stoppedRef.current) return undefined;
      try {
        const result = run(live.session);
        const outcome = { accepted: result.accepted, message: result.message };
        result.free();
        return outcome;
      } catch (e: unknown) {
        stop(e);
        return undefined;
      }
    },
    [stop],
  );

  return {
    live: liveRef,
    layout,
    airfield,
    panel,
    history,
    speed,
    stopped,
    error,
    start,
    setSpeed,
    command,
    stop,
  };
}
