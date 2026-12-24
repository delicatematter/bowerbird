// The two film drawings that move while work goes on: the reels of a scan or an import and the strip of a Preview.
import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { PREVIEW_WORDS, wholeCountOf, wholeNumber } from "./words";

/** Draws the share done, and says whether more is to move. `way`: how far the film went since the last drawing, `run` in all; `dt` in seconds. */
type Draw = (share: number, way: number, run: number, dt: number) => boolean;

const SPEED = 34;
const DEGREES = 180 / Math.PI;

const set = (element: Element, values: Record<string, number | string>) => {
  for (const key in values) element.setAttribute(key, String(values[key]));
};
const show = (element: SVGElement, shown: boolean) => {
  element.style.display = shown ? "" : "none";
};

/** Seconds one round of the strip takes where the share is not known, and how many of them fill it. */
const ROUND = 1.4;
const FILL = 1;

/**
 * Moves the drawing towards `share`, or round and round without one. It stands still off screen, once the share is
 * whole, and for a person who asked for less motion.
 */
function useFilm(share: number | undefined, make: (svg: SVGSVGElement) => Draw): RefObject<SVGSVGElement | null> {
  const svg = useRef<SVGSVGElement>(null);
  const goal = useRef(share);
  goal.current = share;
  const moved = useRef<() => void>(undefined);
  useLayoutEffect(() => {
    const at = svg.current;
    if (!at) return;
    const draw = make(at);
    const still = matchMedia("(prefers-reduced-motion: reduce)");
    let shown = goal.current ?? 0;
    let run = 0;
    let round = 0;
    let last: number | undefined;
    let frame = 0;
    let seen = false;
    const step = (now: number) => {
      const dt = last === undefined ? 0 : Math.min(0.05, (now - last) / 1000);
      last = now;
      if (goal.current === undefined) {
        round = (round + dt) % ROUND;
        shown = Math.min(1, round / FILL);
      } else {
        shown = goal.current < shown ? goal.current : shown + (goal.current - shown) * (1 - Math.exp(-dt * 12));
        if (goal.current - shown < 0.0005) shown = goal.current;
      }
      const way = SPEED * dt;
      run += way;
      const moves = draw(shown, way, run, dt);
      frame = moves || goal.current === undefined ? requestAnimationFrame(step) : 0;
    };
    const stop = () => {
      cancelAnimationFrame(frame);
      frame = 0;
      last = undefined;
    };
    const go = () => {
      if (still.matches) {
        stop();
        shown = goal.current ?? 0.5;
        draw(shown, 0, run, 0);
      } else if (!seen) stop();
      else if (frame === 0) {
        last = undefined;
        frame = requestAnimationFrame(step);
      }
    };
    draw(shown, 0, 0, 0);
    go();
    moved.current = go;
    const watch = new IntersectionObserver((entries) => {
      seen = entries.at(-1)?.isIntersecting ?? false;
      go();
    });
    watch.observe(at);
    still.addEventListener("change", go);
    return () => {
      stop();
      watch.disconnect();
      still.removeEventListener("change", go);
    };
  }, [make]);
  useEffect(() => moved.current?.(), [share]);
  return svg;
}

const HUB = 7.5;
const FULL = 23;
const RIM = 26;
const LEFT = 28;
const RIGHT = 100;
const MIDDLE = 28;

/** A roll's radius when it holds `share` of the film: film winds by area. */
const wound = (share: number) => Math.sqrt(HUB * HUB + share * (FULL * FULL - HUB * HUB));

function drawReels(svg: SVGSVGElement): Draw {
  const rolls = svg.querySelectorAll(".reel-film");
  const wheels = svg.querySelectorAll("[data-part=turn]");
  const tape = svg.querySelectorAll<SVGElement>(".reel-strip, .reel-holes");
  const done = svg.querySelector<SVGElement>(".reel-done");
  const turned = [0, 0];
  return (share, way, run) => {
    const radii = [wound(1 - share), wound(share)];
    radii.forEach((r, i) => {
      turned[i] = (turned[i] + (way / r) * DEGREES) % 360;
      set(rolls[i], { r });
      set(wheels[i], { transform: `rotate(${turned[i]})` });
    });
    // The film between them lies on both rolls.
    const [from, to] = radii.map((r) => r - 2);
    const x = (from - to) / (RIGHT - LEFT);
    const y = -Math.sqrt(1 - x * x);
    for (const line of tape) {
      set(line, { x1: LEFT + from * x, y1: MIDDLE + from * y, x2: RIGHT + to * x, y2: MIDDLE + to * y, "stroke-dashoffset": -(run % 5) });
      show(line, share < 1);
    }
    if (done) show(done, share >= 1);
    return share < 1;
  };
}

const SPOKES = [0, 1, 2, 3, 4].map((i) => ((i * 72 - 90) * Math.PI) / 180);

/** Two film reels: the full one winds onto the empty one as `share` goes from 0 to 1, then a check stands on it. */
function Reels({ share }: { share: number }) {
  const svg = useFilm(share, drawReels);
  return (
    <svg ref={svg} className="reels" viewBox="0 0 128 56" aria-hidden="true">
      {[LEFT, RIGHT].map((x) => (
        <g key={x}>
          <circle className="film-dark" cx={x} cy={MIDDLE} r={RIM} />
          <circle className="reel-film" cx={x} cy={MIDDLE} />
        </g>
      ))}
      <line className="reel-strip" />
      <line className="reel-holes" />
      {[LEFT, RIGHT].map((x) => (
        <g key={x} transform={`translate(${x} ${MIDDLE})`}>
          <g data-part="turn">
            {SPOKES.map((angle) => (
              <line key={angle} className="reel-spoke" x2={RIM * Math.cos(angle)} y2={RIM * Math.sin(angle)} />
            ))}
            <circle className="reel-hub" r={HUB} />
            <circle className="film-dark" r="2" />
            <circle className="film-dark" cy="-4.8" r="1.1" />
            <circle className="film-dark" cx="4.16" cy="2.4" r="1.1" />
            <circle className="film-dark" cx="-4.16" cy="2.4" r="1.1" />
          </g>
          <circle className="reel-rim" r={RIM} />
        </g>
      ))}
      <g className="reel-done" transform={`translate(${RIGHT} ${MIDDLE})`}>
        <circle r="12" />
        <path d="M-5 .5-1.5 4 5.5-4" />
      </g>
    </svg>
  );
}

/** How far counted work is: the reels, then its count. Near the middle both reels look alike, so the count always stands there. */
export function CountedReels({ share, words }: { share: number; words: string }) {
  return (
    <span className="import-reels">
      <Reels share={share} />
      <span className="figure">{words}</span>
    </span>
  );
}

/** How far a running import is. */
export function ImportReels({ done, of, unit }: { done: number; of: number; /** What is counted, where its place does not say it. */ unit?: "Title" }) {
  return <CountedReels share={Math.min(1, done / Math.max(1, of))} words={`${wholeNumber(done)} of ${unit ? wholeCountOf(of, unit) : wholeNumber(of)}`} />;
}

const FRAMES = 10;
const PITCH = 17;

function drawStrip(svg: SVGSVGElement): Draw {
  const strip = svg.querySelector("[data-part=slide]");
  const part = svg.querySelector(".strip-part");
  const frames = [...svg.querySelectorAll<SVGElement>(".strip-frame")];
  const ages: number[] = [];
  let held: number | undefined;
  return (share, _way, _run, dt) => {
    const full = Math.floor(share * FRAMES + 1e-6);
    if (held === undefined || full < held) ages.length = 0;
    frames.forEach((frame, i) => {
      show(frame, i < full);
      if (i >= full) return;
      // One filled since the last drawing is new; any other is long there.
      ages[i] = ages[i] === undefined ? (held !== undefined && dt > 0 ? 0 : Infinity) : ages[i] + dt;
      // It lands bright and a little large, then settles.
      const lit = Math.exp(-ages[i] * 4);
      const grown = lit * 1.5;
      for (const rect of frame.children) set(rect, { x: i * PITCH + 1 - grown, y: 14 - grown, width: 15 + 2 * grown, height: 28 + 2 * grown });
      set(frame.children[1], { opacity: lit });
    });
    held = full;
    if (part) set(part, { x: full * PITCH + 1, width: full < FRAMES ? Math.max(0, (share * FRAMES - full) * 15) : 0 });
    if (strip) set(strip, { transform: `translate(${17 - 16 * share} 0)` });
    return share < 1 || ages[full - 1] < 1;
  };
}

const HOLES = Array.from({ length: 32 }, (_, i) => i * 8.5 - 38.5);
const EMPTY = Array.from({ length: 14 }, (_, i) => i * PITCH - 33);

/** A strip of film whose frames fill one by one: to `share` where the progress is known, else round and round. */
export function FilmStrip({ share }: { share?: number }) {
  const svg = useFilm(share, drawStrip);
  return (
    <svg ref={svg} className="film-strip" viewBox="0 0 188 56" aria-hidden="true">
      <g data-part="slide">
        <rect className="strip-film" x="-34" y="4" width="256" height="48" />
        {HOLES.map((x) => (
          <g key={x} className="film-dark">
            <rect x={x} y="7" width="4.5" height="4" rx="1" />
            <rect x={x} y="45" width="4.5" height="4" rx="1" />
          </g>
        ))}
        {EMPTY.map((x) => (
          <rect key={x} className="film-dark" x={x} y="14" width="15" height="28" rx="1" />
        ))}
        <rect className="strip-part" y="14" height="28" rx="1" />
        {Array.from({ length: FRAMES }, (_, i) => (
          <g key={i} className="strip-frame">
            <rect rx="1" />
            <rect rx="1" />
          </g>
        ))}
      </g>
    </svg>
  );
}

/** What every Preview shows until it knows what the change will do; its answer goes through `leastWait`. */
export function Calculating({ share }: { share?: number }) {
  return (
    <p className="calculating" role="status">
      <FilmStrip share={share} />
      {PREVIEW_WORDS.calculating}
    </p>
  );
}
