// A Title's card, the one wherever a Title is shown as a poster.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Bar, Frames, KindMark, Poster, Year } from "./common";
import { countedFrames } from "./frames";
import { liveDownload, useNow } from "./live";
import { platesFor, type Plates } from "./plate-colors";
import { Link } from "./router";
import type { TitleSummary, WantProgress } from "./types";
import {
  PART_STATE_LABEL,
  UNCHECKED_WORD,
  WANT_STATE_LABEL,
  helpLabel,
  filesNotFoundLabel,
  NO_MATCH_LABEL,
  notWhole,
  outOf,
  pillClass,
  sizeLabel,
  titleState,
  tone,
  withoutYear,
} from "./words";

const HELD_WORDS = [PART_STATE_LABEL.available, WANT_STATE_LABEL.available];

/**
 * `to`: where the card opens, the Title's page by default. `children`: a page's own lines under the card.
 * `counted`: a Want's Scope on Wants, counted in place of the Title's held of out.
 */
type CardProps = {
  summary: TitleSummary;
  to?: string;
  counted?: Pick<WantProgress, "available" | "parts" | "unreleased">;
  /** The metadata source found nothing for it: its state reads No match. */
  noMatch?: boolean;
  children?: ReactNode;
};

export function TitleCard(props: CardProps) {
  return props.summary.downloads.length > 0 ? <DownloadingCard {...props} /> : <Card {...props} />;
}

/** Re-draws as the Live stream brings each Download's progress. */
function DownloadingCard({ summary, ...rest }: CardProps) {
  useNow();
  return <Card summary={{ ...summary, downloads: summary.downloads.map(liveDownload) }} {...rest} />;
}

function Card({ summary, to, counted, noMatch, children }: CardProps) {
  const { title, downloads } = summary;
  const { available, parts: base, unreleased } = counted ?? {
    available: summary.parts_available,
    parts: summary.parts_out_all,
    unreleased: summary.parts_unreleased,
  };
  const out = counted ? outOf(counted) : base;
  const film = title.kind === "film";
  const name = withoutYear(title.name, title.year);
  const ratio = base === 0 ? 0 : available / base;
  // Parts the running Downloads carry, and how many of them they have fetched, as the client last
  // reported; a `processing` Part's Download is done and no longer on it. A queued one with bytes
  // (a recheck, the client's queue limit) still holds them (#1955).
  const running = downloads.filter((d) => d.state !== "queued" || d.progress > 0);
  const processing = summary.parts_processing;
  const fetchingParts = running.reduce((sum, d) => sum + d.part_ids.length, processing);
  const fetched = running.reduce((sum, d) => sum + d.progress * d.part_ids.length, processing);
  const frames = countedFrames(base, available, fetchingParts, summary.want_state != null ? "wanted" : "empty", counted ? unreleased : 0);
  const state = noMatch ? { word: NO_MATCH_LABEL, tone: tone("needs_pick") } : titleState(summary, counted === undefined);
  // A Want's card: its Downloads' lines under it say the percent. Held goes unsaid in the Library; it always says its state, In Library too.
  const pill = counted !== undefined || !HELD_WORDS.includes(state.word);
  const gate = useRef<HTMLDivElement>(null);
  const plates = usePlates(gate, film ? undefined : title.poster);
  return (
    <li>
      <Link to={to ?? `/titles/${title.id}`} className={`card card-${title.kind}`}>
        <div className="gate" ref={gate} style={plates && ({ "--plate-back": plates.back, "--plate-middle": plates.middle } as CSSProperties)}>
          <Poster url={title.poster} />
        </div>
        <div className="card-body">
          <span className="card-name" title={name}>
            {name}
          </span>
          <span className="card-meta">
            <KindMark kind={title.kind} />
            {title.genre && <span className="genre">{title.genre}</span>}
            {title.rating != null && (
              <span className="rating" title={`${title.rating.toFixed(1)} of 10`}>
                ★ <span className="figure">{title.rating.toFixed(1)}</span>
              </span>
            )}
            <Year year={title.year} />
          </span>
          <span className="card-state">
            {pill && <span className={pillClass(state.tone)}>{state.word}</span>}
            {film
              ? summary.bytes > 0 && <FileLine summary={summary} named={state.word === notWhole(summary)?.word} />
              : out > 0 && (
                  // The size is the Title's, so a Scope's count goes without it.
                  <HeldOf key={`${available}/${out}/${summary.bytes}`} held={available} total={out} bytes={counted ? 0 : summary.bytes} />
                )}
            {title.locked && <span className="card-locked">Locked</span>}
          </span>
          {!film && summary.parts_needs_help > 0 && (
            <span className="card-note trouble">{helpLabel(summary.parts_needs_help)}</span>
          )}
          {summary.not_found > 0 && <span className="card-note">{filesNotFoundLabel(summary.not_found)}</span>}
          {!film && unreleased > 0 && (
            <span className="card-note">{unreleased} not out yet</span>
          )}
          {/* A film with nothing held or fetching would draw one empty frame; its state word says it. */}
          {base > 0 &&
            (available < base || fetchingParts > 0) &&
            !(film && available === 0 && fetchingParts === 0) &&
            (frames ? (
              <Frames frames={frames} done={fetchingParts > 0 ? fetched / fetchingParts : undefined} />
            ) : (
              <Bar held={ratio} fetching={fetched / base} />
            ))}
        </div>
      </Link>
      {children}
    </li>
  );
}

/** A show's plate colors from its poster, read once the card nears the screen, as the lazy poster loads. */
function usePlates(gate: RefObject<HTMLDivElement | null>, url?: string | null): Plates | undefined {
  const [plates, setPlates] = useState<Plates>();
  useEffect(() => {
    setPlates(undefined);
    const element = gate.current;
    if (!url || !element) return;
    let live = true;
    const observer = new IntersectionObserver(
      (seen) => {
        if (!seen.some((entry) => entry.isIntersecting)) return;
        observer.disconnect();
        void platesFor(url).then((found) => live && setPlates(found));
      },
      { rootMargin: "600px" },
    );
    observer.observe(element);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, [url]);
  return plates;
}

/**
 * "2160p · 2.7GB", or "cut short · 2.7GB"; the size alone when the line is short or the
 * resolution unknown. `named`: the state word already says the file is not whole.
 */
function FileLine({ summary, named }: { summary: TitleSummary; named: boolean }) {
  const size = sizeLabel(summary.bytes);
  const lead = summary.unchecked && !named ?UNCHECKED_WORD[summary.unchecked] : summary.resolution;
  const forms = lead ? [`${lead} · ${size}`, size] : [size];
  return <Fitted key={forms[0]} forms={forms} />;
}

/** "7 of 120 · 41.2GB" on every card; the size drops when the line is short. */
function HeldOf({ held, total, bytes }: { held: number; total: number; bytes: number }) {
  const count = (
    <>
      <span className="figure">{held}</span> of {total}
    </>
  );
  const forms = bytes > 0 ? [<>{count} · {sizeLabel(bytes)}</>, count] : [count];
  return <Fitted forms={forms} />;
}

/** Beside the state, the longest of `forms` its line has room for, so the line never wraps. */
function Fitted({ forms }: { forms: ReactNode[] }) {
  const [at, setAt] = useState(0);
  const [resized, setResized] = useState(0);
  const ref = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (line && at < forms.length && line.scrollWidth > line.clientWidth) setAt(at + 1);
  }, [at, resized]);
  useLayoutEffect(() => {
    const line = ref.current?.parentElement;
    if (!line) return;
    // A resize, or a web font loading after the first measure, starts over from the longest.
    let live = true;
    const restart = () => {
      if (!live) return;
      setAt(0);
      setResized((n) => n + 1);
    };
    const observer = new ResizeObserver(restart);
    observer.observe(line);
    void document.fonts?.ready.then(restart);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, []);
  return (
    <span ref={ref} className="held-of">
      {forms[at]}
    </span>
  );
}
