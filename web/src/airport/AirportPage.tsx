// The airport page: the scene, and the controls laid over it. It only draws:
// every position, time, rule and word of status comes from the session.
import { type KeyboardEvent, type PointerEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  type CommandResult,
  EventKind,
  type Session,
  Severity,
  Speed,
  SurpriseKind,
} from "../wasm/airport_play_wasm.js";
import { type Event as PlaneEvent, type PlainAirportCard, type PlainCard, copyCard, copyCatalogue, isTrap, readDesign } from "../live";
import { airportAt, asksForAirport, designAt, drawingAddress } from "../pages";
import { type Airport, DEFAULT_START, type Live, type Panel, type Start, useSession } from "../useSession";
import type { View } from "./camera";
import { AirportPicker, type Chosen } from "./AirportPicker";
import { AirspaceMap, type AirspaceHandle } from "./AirspaceMap";
import { DisruptionBar } from "./DisruptionBar";
import { type Asked, DrawPage } from "./DrawPage";
import { FindPlane } from "./FindPlane";
import { type Label, Labels, Places, labelsFor, overlaps } from "./labels";
import { Options } from "./Options";
import { PlaneCard } from "./PlaneCard";
import { nearest } from "./pick";
import { Popover } from "./Popover";
import { AirportScene } from "./scene";
import { SidePanel } from "./SidePanel";
import { TopStrip } from "./TopStrip";

/** How the first airport chosen starts: busy from the first frame. */
const START: Omit<Start, "airport"> = {
  ...DEFAULT_START,
  speed: Speed.X10,
  underWay: true,
};

const APP_NAME = "Airport Simulator";
const DESIGN_WORDS = { name: "Your airport", opening: "Opening your airport…" };

const VIEWS: [View, string][] = [
  ["airport", "Airport"],
  ["gates", "Gates"],
  ["runway", "Runway"],
];

/** Whether the address asks for what each frame costs. */
const COUNTING = new URLSearchParams(window.location.search).has("debug");
const COUNT_MS = 1_000;

const MESSAGE_MS = 6_000;
/** A press that moves further than this drags the view. */
const CLICK_PIXELS = 5;
const PAN_PIXELS = 80;
const ZOOM_STEP = 1.25;
/** How far a label floats above what it names, or further to clear the ring round a plane. */
const LABEL_LIFT = 20;
const WIDE_ENOUGH = "(min-width: 1024px)";

/** A mayday the user asked for, whose plane is not in the scene yet. */
interface Mayday {
  /** The newest event before it. */
  after: PlaneEvent | undefined;
  /** The flight that declared it, once known. */
  flight?: string;
}

/** The pages an airport is chosen on. */
type Chooser = "cards" | "drawing";

/** What the address asks for of a design, if it asks for one: the one the drawing page opens on if there is none. */
function askedFor(hash: string): Asked | undefined {
  const asked = designAt(hash);
  if (!asked) return undefined;
  try {
    return { design: readDesign(asked.code), playing: asked.playing && asked.code !== undefined, reason: undefined };
  } catch (e: unknown) {
    if (isTrap(e) || !(e instanceof Error)) return { design: undefined, playing: false, reason: String(e) };
    return { design: readDesign(), playing: false, reason: e.message };
  }
}

/** Runs `work` once the page has been painted as it is now. Returns how to call it off. */
function afterPaint(work: () => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const request = requestAnimationFrame(() => {
    timer = setTimeout(work);
  });
  return () => {
    cancelAnimationFrame(request);
    clearTimeout(timer);
  };
}

export function AirportPage({
  ready,
  active,
  address,
  loadError,
}: {
  ready: boolean;
  active: boolean;
  /** Whose `#` says which airport to show: another object each time that the address changes. */
  address: { hash: string };
  loadError: string | undefined;
}) {
  const cards = useMemo(() => (ready ? copyCatalogue() : []), [ready]);
  const asked = useMemo(() => (ready ? askedFor(address.hash) : undefined), [ready, address]);
  const chosen = active ? chosenAt(address.hash, cards, asked) : undefined;
  const choosing = chosen || (!ready && asksToPlay(address.hash)) ? undefined : chooserAt(address.hash);
  /** The airport whose picture is in the scene. */
  const [drawn, setDrawn] = useState<Airport | undefined>();
  /** Where the airport was chosen, if on a page, which stays until its picture is ready. */
  const [chosenOn, setChosenOn] = useState<Chooser | undefined>();
  /** The code of the last design drawn. */
  const [design, setDesign] = useState<string | undefined>();
  const rootRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const labelsRef = useRef<HTMLDivElement>(null);
  const placesRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<AirspaceHandle>(null);
  const sceneRef = useRef<AirportScene | undefined>(undefined);
  const selectedRef = useRef<number | undefined>(undefined);
  const pressRef = useRef<{ x: number; y: number } | undefined>(undefined);
  const maydayRef = useRef<Mayday | undefined>(undefined);
  const resumeRef = useRef<Speed>(START.speed);
  const [start, setStart] = useState<Omit<Start, "airport">>(START);
  const [selected, setSelected] = useState<number | undefined>();
  const [card, setCard] = useState<PlainCard | undefined>();
  const [labels, setLabels] = useState<Label[]>([]);
  const [message, setMessage] = useState<string | undefined>();
  /** Why the scene can't be drawn, if it can't. */
  const [blind, setBlind] = useState<string | undefined>();
  const [cost, setCost] = useState("");
  /** How far clockwise from the top of the picture north is, in degrees. */
  const [north, setNorth] = useState<number | undefined>();
  const framesRef = useRef({ count: 0, sinceMs: performance.now() });
  const [panelOpen, setPanelOpen] = useState(() => window.matchMedia(WIDE_ENOUGH).matches);

  /** Shows the card of plane `id`, or none once it has gone. */
  const show = useCallback((id: number | undefined, live: Live | undefined) => {
    selectedRef.current = id;
    const found = live && !live.stopped && id !== undefined ? copyCard(live.session, id) : undefined;
    if (!found) selectedRef.current = undefined;
    setSelected(selectedRef.current);
    setCard(found);
    sceneRef.current?.select(selectedRef.current);
  }, []);

  /** Selects what the user chose, which ends any wait for a mayday. */
  const select = useCallback(
    (id: number | undefined, live: Live | undefined) => {
      maydayRef.current = undefined;
      show(id, live);
    },
    [show],
  );

  /** Selects the plane whose mayday the user asked for, once it is in the scene. */
  const followMayday = (live: Live) => {
    const mayday = maydayRef.current;
    if (!mayday) return;
    if (mayday.flight === undefined) {
      const seen = mayday.after ? live.events.indexOf(mayday.after) : -1;
      const fresh = seen < 0 ? live.events : live.events.slice(0, seen);
      mayday.flight = fresh.findLast((e) => e.kind === EventKind.Emergency)?.flight;
      if (mayday.flight === undefined) return;
    }
    const id = Array.from(live.roster).find(([, a]) => a.flight === mayday.flight)?.[0];
    if (id === undefined) maydayRef.current = undefined;
    else if (live.frame.ids.includes(id)) select(id, live);
  };

  /** Moves the labels, then the names of places, which give way to them and to each other. */
  const placeLabels = (scene: AirportScene, { frame, roster, layout }: Live) => {
    const taken: DOMRectReadOnly[] = [];
    labels.forEach((label, i) => {
      const element = labelsRef.current?.children[i] as HTMLElement | undefined;
      if (!element) return;
      const row = label.aircraft === undefined ? -1 : frame.ids.indexOf(label.aircraft);
      const at =
        label.runway !== undefined ? scene.pixelOfRunway(label.runway) : row >= 0 ? scene.pixelOf(frame, row) : undefined;
      element.hidden = at === undefined;
      const shape = label.aircraft === undefined ? undefined : roster.get(label.aircraft)?.shape;
      const lift = shape === undefined ? LABEL_LIFT : Math.max(LABEL_LIFT, scene.ringPixels(shape));
      if (!at) return;
      const { offsetWidth: width, offsetHeight: height } = element;
      const box = new DOMRectReadOnly(at.x - width / 2, at.y - lift - height, width, height);
      element.style.transform = `translate(${box.x}px, ${box.y}px)`;
      taken.push(box);
    });
    layout.surroundings?.names.forEach((name, i) => {
      const element = placesRef.current?.children[i] as HTMLElement | undefined;
      if (!element) return;
      const at = scene.pixelOfGround(name.x, name.y);
      const { offsetWidth: width, offsetHeight: height } = element;
      const box = new DOMRectReadOnly(at.x - width / 2, at.y - height / 2, width, height);
      const covered = taken.some((other) => overlaps(box, other));
      element.style.visibility = covered ? "hidden" : "visible";
      element.style.transform = `translate(${box.x}px, ${box.y}px)`;
      if (name.bearingDeg !== undefined) element.style.setProperty("--way", `${scene.slantOf(name.bearingDeg)}deg`);
      if (!covered) taken.push(box);
    });
  };

  const countFrames = () => {
    const now = performance.now();
    const { count, sinceMs } = framesRef.current;
    if (now - sinceMs < COUNT_MS) return;
    framesRef.current = { count: 0, sinceMs: now };
    const drawn = sceneRef.current?.cost();
    const fps = Math.round((count * 1_000) / (now - sinceMs));
    setCost(`${fps} fps, ${drawn?.calls ?? 0} draw calls, ${drawn?.triangles.toLocaleString("en-GB") ?? 0} triangles`);
  };

  const session = useSession({
    active: chosen !== undefined,
    initialSpeed: START.speed,
    onFrame: (live) => {
      mapRef.current?.update(live, selectedRef.current);
      const scene = sceneRef.current;
      framesRef.current.count++;
      if (scene?.layout === live.layout) {
        scene.update(live.frame, live.roster);
        placeLabels(scene, live);
      } else if (blind === undefined) return;
      if (drawn !== live.airport) setDrawn(live.airport);
    },
    onPanel: (live) => {
      setLabels(labelsFor(live.airfield, live.roster));
      if (COUNTING) countFrames();
      followMayday(live);
      if (selectedRef.current !== undefined) show(selectedRef.current, live);
    },
  });
  const { live, layout, airfield, panel, history, speed, stopped, error } = session;
  const problem = loadError ?? (stopped && `${stopped}. Reload the page to start afresh.`) ?? error;
  const elsewhere = drawn !== chosen?.airport;
  const waiting = chosenOn !== undefined && elsewhere && !problem;
  // An airport that can't open leaves the page it was chosen on up, not another airport under its name.
  const stuck = problem !== undefined && drawn !== undefined && elsewhere;
  /** The page that covers the airport. */
  const cover = choosing ?? (waiting || stuck ? (chosenOn ?? chooserAt(address.hash)) : undefined);
  const opening = waiting && !choosing ? chosen : undefined;

  useEffect(() => {
    if (choosing) setChosenOn(choosing);
    else if (chosenOn && !cover) {
      setChosenOn(undefined);
      canvasRef.current?.focus();
    }
  }, [choosing, cover, chosenOn]);

  /** Starts a session, at the speed there is now. */
  const begin = (from: Start) => {
    const next = { ...from, speed: speed === Speed.Paused ? resumeRef.current : speed };
    setStart(next);
    session.start(next);
  };
  /** Goes to another airport, with everything else as it is now. */
  const moveTo = (airport: Airport) => begin({ ...start, surprises: panel?.surprises ?? start.surprises, airport });
  const moveToRef = useRef(moveTo);
  moveToRef.current = moveTo;

  const airport = chosen?.airport;
  useEffect(() => {
    if (airport === undefined || live.current?.airport === airport) return;
    return afterPaint(() => moveToRef.current(airport));
  }, [airport, live]);

  useEffect(() => {
    const [canvas, root] = [canvasRef.current, rootRef.current];
    if (!canvas || !root || !layout) return;
    select(undefined, undefined);
    setLabels([]);
    let scene: AirportScene;
    try {
      scene = new AirportScene(canvas, layout);
    } catch {
      setBlind("This browser can't draw the airport: WebGL isn't available.");
      return;
    }
    setBlind(undefined);
    if (live.current) scene.setAirfield(live.current.airfield);
    sceneRef.current = scene;
    setNorth(scene.slantOf(0));
    const fit = () => {
      scene.setInsets(insetsOf(root));
      scene.resize();
    };
    const watcher = new ResizeObserver(fit);
    watcher.observe(canvas);
    for (const element of root.querySelectorAll("[data-covers]")) watcher.observe(element);
    const lost = (e: Event) => {
      e.preventDefault();
      setBlind("The browser took the graphics card away, so the airport can't be drawn. Reload the page to try again.");
    };
    canvas.addEventListener("webglcontextlost", lost);
    return () => {
      canvas.removeEventListener("webglcontextlost", lost);
      watcher.disconnect();
      sceneRef.current = undefined;
      scene.dispose();
    };
  }, [layout, live, select]);

  useEffect(() => {
    if (airfield) sceneRef.current?.setAirfield(airfield);
  }, [airfield]);

  useEffect(() => {
    document.title = chosen ? `${chosen.name}, ${APP_NAME}` : APP_NAME;
  }, [chosen?.name]);

  useEffect(() => {
    if (message === undefined) return;
    const timer = setTimeout(() => setMessage(undefined), MESSAGE_MS);
    return () => clearTimeout(timer);
  }, [message]);

  /** Runs a command, and says why if it was refused. */
  const command = (run: (s: Session) => CommandResult): boolean => {
    const outcome = session.command(run);
    setMessage(outcome && !outcome.accepted ? outcome.message : undefined);
    return outcome?.accepted ?? false;
  };

  const mayday = () => {
    const after = live.current?.events[0];
    if (command((s) => s.trigger(SurpriseKind.Mayday))) maydayRef.current = { after };
  };

  const changeSpeed = (to: Speed) => {
    if (to !== Speed.Paused) resumeRef.current = to;
    session.setSpeed(to);
  };
  const togglePause = () => changeSpeed(speed === Speed.Paused ? resumeRef.current : Speed.Paused);

  useEffect(() => {
    if (cover) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      const inControl = (e.target as Element).closest?.("button, input, select, a, summary");
      if (e.key === " " && !inControl) {
        e.preventDefault();
        togglePause();
      }
      if (e.key === "Escape") select(undefined, undefined);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const release = (e: PointerEvent<HTMLCanvasElement>) => {
    const press = pressRef.current;
    pressRef.current = undefined;
    const scene = sceneRef.current;
    if (!press || !scene || !live.current) return;
    if (Math.hypot(e.clientX - press.x, e.clientY - press.y) > CLICK_PIXELS) return;
    const { frame } = live.current;
    const box = e.currentTarget.getBoundingClientRect();
    const row = nearest(
      frame.ids.length,
      (i) => scene.pixelOf(frame, i),
      e.clientX - box.left,
      e.clientY - box.top,
    );
    select(row === undefined ? undefined : frame.ids[row], live.current);
  };

  const steer = (e: KeyboardEvent) => {
    const move = MOVES[e.key];
    if (!move) return;
    e.preventDefault();
    sceneRef.current?.nudge(...move);
  };

  const lastAlert = panel?.events.find((e) => e.severity === Severity.Alert)?.text;

  return (
    <>
      <AirportPicker
        cards={cards}
        design={design}
        showing={active && cover === "cards"}
        opening={opening}
        last={drawn}
        problem={problem}
      />
      <DrawPage
        asked={asked}
        showing={active && cover === "drawing"}
        opening={opening}
        problem={problem}
        onDesign={setDesign}
        onPanic={session.stop}
      />
      <div
        ref={rootRef}
        className="airport"
        hidden={choosing !== undefined}
        inert={cover !== undefined}
        onMouseDown={(e) => {
          if ((e.target as Element).closest("button")) e.preventDefault();
        }}
      >
        <canvas
          ref={canvasRef}
          className="scene"
          tabIndex={0}
          role="img"
          aria-label="The airport from above. Arrow keys move the view, plus and minus zoom."
          onKeyDown={steer}
          onPointerDown={(e) => {
            pressRef.current = e.isPrimary ? { x: e.clientX, y: e.clientY } : undefined;
          }}
          onPointerUp={release}
        />
        <div className={airfield && AirportScene.foggy(airfield) ? "haze on" : "haze"} />
        <Places names={layout?.surroundings?.names ?? []} ref={placesRef} />
        <Labels labels={labels} ref={labelsRef} />
        <div className="overlay">
          <div className="top" data-covers="top">
            <TopStrip
              name={chosen?.name}
              edit={typeof airport === "string" ? drawingAddress(airport) : undefined}
              clock={panel?.clock}
              airfield={airfield}
              speed={speed}
              onSpeed={changeSpeed}
              onPause={togglePause}
            >
              <div className="buttons" role="group" aria-label="View">
                {VIEWS.map(([view, label]) => (
                  <button key={view} type="button" onClick={() => sceneRef.current?.setView(view)}>
                    {label}
                  </button>
                ))}
              </div>
              <button type="button" aria-pressed={panelOpen} onClick={() => setPanelOpen(!panelOpen)}>
                Panel
              </button>
              {panel && (
                <Popover
                  side="below"
                  align="end"
                  name="Find a plane"
                  label={
                    <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
                      <path
                        d="M7 2a5 5 0 1 0 0 10A5 5 0 1 0 7 2zM10.6 10.6L14 14"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="1.6"
                        strokeLinecap="round"
                      />
                    </svg>
                  }
                >
                  {(close) => (
                    <FindPlane
                      aircraft={planesInView(panel, live.current)}
                      selected={selected}
                      onChoose={(id) => {
                        select(id, live.current);
                        close();
                      }}
                    />
                  )}
                </Popover>
              )}
              {layout && airfield && airport !== undefined && (
                <Popover side="below" align="end" label="Options">
                  {(close) => (
                    <Options
                      stopped={stopped !== undefined}
                      layout={layout}
                      airfield={airfield}
                      start={{ ...start, airport }}
                      level={panel?.surprises ?? start.surprises}
                      command={command}
                      onStart={(from) => {
                        begin(from);
                        close();
                      }}
                    />
                  )}
                </Popover>
              )}
            </TopStrip>
            {blind && (
              <p className="card notice" role="alert">
                {blind} <a href="#live">The debug page</a> draws a flat map instead.
              </p>
            )}
            {COUNTING && <p className="card cost">{cost}</p>}
            {problem && (
              <p className="card notice" role="alert">
                {problem}
              </p>
            )}
          </div>
          <div className="chosen" data-covers="left">
            {selected !== undefined && card && (
              <PlaneCard id={selected} card={card} command={command} onClose={() => select(undefined, undefined)} />
            )}
          </div>
          {north !== undefined && blind === undefined && <North slant={north} />}
          <div className="side" data-covers="right">
            {panelOpen && panel && <SidePanel panel={panel} history={history} />}
          </div>
          <div className="bottom" data-covers="bottom">
            <DisruptionBar airfield={airfield} message={message} command={command} onMayday={mayday} />
            <AirspaceMap ref={mapRef} onPick={(id) => select(id, live.current)} />
          </div>
        </div>
        <p className="visually-hidden" role="log" aria-live="assertive">
          {lastAlert}
        </p>
      </div>
    </>
  );
}

/** The airport the address asks to play, if there is one, and its words. */
function chosenAt(hash: string, cards: readonly PlainAirportCard[], asked: Asked | undefined): Chosen | undefined {
  if (asked?.playing && asked.design) return { airport: asked.design.code, ...DESIGN_WORDS };
  const card = airportAt(hash, cards);
  return card && { airport: card.preset, name: card.name, opening: `Opening ${card.name}…` };
}

/** Whether the address asks to play an airport, known or not. */
function asksToPlay(hash: string): boolean {
  const design = designAt(hash);
  return design ? design.playing && design.code !== undefined : asksForAirport(hash);
}

/** The page to choose an airport on that goes with the address. */
const chooserAt = (hash: string): Chooser => (designAt(hash) ? "drawing" : "cards");

/** An arrow to the north, because the picture is turned to suit the runways. */
function North({ slant }: { slant: number }) {
  return (
    <div className="north" role="img" aria-label="An arrow to the north">
      <svg viewBox="0 0 16 16" width="22" height="22" aria-hidden="true" style={{ transform: `rotate(${slant}deg)` }}>
        <path d="M8 1l5 13-5-3-5 3z" fill="currentColor" />
      </svg>
      N
    </div>
  );
}

/** What the arrow, plus and minus keys do to the view: pixels right and up, and how much closer. */
const MOVES: Record<string, [number, number, number]> = {
  ArrowLeft: [-PAN_PIXELS, 0, 1],
  ArrowRight: [PAN_PIXELS, 0, 1],
  ArrowUp: [0, PAN_PIXELS, 1],
  ArrowDown: [0, -PAN_PIXELS, 1],
  "+": [0, 0, ZOOM_STEP],
  "=": [0, 0, ZOOM_STEP],
  "-": [0, 0, 1 / ZOOM_STEP],
};

/** The planes in the scene now, by name. */
function planesInView({ aircraft }: Panel, live: Live | undefined): [number, string][] {
  return aircraft.filter(([id]) => live?.frame.ids.includes(id)).sort((a, b) => a[1].localeCompare(b[1]));
}

/** How much of the page's edges the controls cover. */
function insetsOf(root: HTMLElement) {
  const page = root.getBoundingClientRect();
  const of = (edge: string) => root.querySelector(`[data-covers="${edge}"]`)?.getBoundingClientRect();
  const [top, right, bottom, left] = [of("top"), of("right"), of("bottom"), of("left")];
  return {
    top: top ? top.bottom - page.top : 0,
    right: right && right.width > 0 ? page.right - right.left : 0,
    bottom: bottom ? page.bottom - bottom.top : 0,
    left: left && left.width > 0 ? left.right - page.left : 0,
  };
}
