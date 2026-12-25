// A Title's card, the one wherever a Title is shown as a poster.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { KindMark, Poster, StatePill, When, Year } from "./common";
import { countedFrames } from "./frames";
import { liveDownload, useNow } from "./live";
import { platesFor, type Plates } from "./plate-colors";
import { Progress } from "./progress";
import { Link } from "./router";
import { STATES } from "./states";
import type { ListedWant, TitleSummary } from "./types";
import {
  UNCHECKED_WORD,
  filesNotFoundLabel,
  NO_MATCH_LABEL,
  notWhole,
  sizeLabel,
  titleState,
  wantCardState,
  withoutYear,
} from "./words";

/** `to`: where the card opens, the Title's page by default. */
type CardProps = {
  summary: TitleSummary;
  /** On Wants: the card always says this Want's state, and when it was last tried and is next. */
  want?: ListedWant;
  to?: string;
  /** The metadata source found nothing for it: its state reads No match. */
  noMatch?: boolean;
  /** In setup's Scan step, whose cards never change: No Tracker, asked for in the next step, and Looking up go unsaid. */
  settled?: boolean;
};

export function TitleCard(props: CardProps) {
  return props.summary.downloads.length > 0 ? <DownloadingCard {...props} /> : <Card {...props} />;
}

/** Re-draws as the Live stream brings each Download's progress. */
function DownloadingCard({ summary, ...rest }: CardProps) {
  useNow();
  return <Card summary={{ ...summary, downloads: summary.downloads.map(liveDownload) }} {...rest} />;
}

function Card({ summary, want, to, noMatch, settled }: CardProps) {
  const { title, downloads } = summary;
  const { parts_available: available, parts_out_all: out } = summary;
  const film = title.kind === "film";
  const name = withoutYear(title.name, title.year);
  // Parts the running Downloads carry, and how many of them they have fetched, as the client last
  // reported; a `processing` Part's Download is done and no longer on it. A queued one with bytes
  // (a recheck, the client's queue limit) still holds them.
  const running = downloads.filter((d) => d.state !== "queued" || d.progress > 0);
  const processing = summary.parts_processing;
  const fetchingParts = running.reduce((sum, d) => sum + d.part_ids.length, processing);
  const fetched = running.reduce((sum, d) => sum + d.progress * d.part_ids.length, processing);
  const frames = countedFrames(out, available, fetchingParts, summary.want_state != null ? "wanted" : "empty");
  const state = noMatch
    ? { word: NO_MATCH_LABEL, tone: STATES.needs_pick.tone }
    : want
      ? wantCardState(want.state, downloads)
      : titleState(summary);
  // Held goes unsaid in the Library.
  const pill = (want || state.word !== STATES.available.word) && !(settled && (state === STATES.no_tracker || state === STATES.not_matched));
  const gate = useRef<HTMLDivElement>(null);
  const plates = usePlates(gate, title.poster);
  return (
    <li>
      <Link to={to ?? `/titles/${title.id}`} className={`card card-${title.kind}`} style={plates && ({ "--plate-back": plates.back, "--plate-middle": plates.middle, "--plate-panel": plates.panel } as CSSProperties)}>
        <div className="gate" ref={gate}>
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
              <span title={`${title.rating.toFixed(1)} of 10`}>
                ★ <span className="figure">{title.rating.toFixed(1)}</span>
              </span>
            )}
            <Year year={title.year} />
          </span>
          <span className="card-state">
            {pill && <StatePill state={state} />}
            {summary.bytes > 0 && <SizeLine summary={summary} named={state.word === notWhole(summary)?.word} />}
            {title.locked && <span className="card-locked">Locked</span>}
          </span>
          {summary.not_found > 0 && <span className="card-note">{filesNotFoundLabel(summary.not_found)}</span>}
          {want && <Tries want={want} />}
          {/* A film with nothing held or fetching would draw one empty frame; its state word says it. */}
          {out > 0 &&
            (available < out || fetchingParts > 0) &&
            !(film && available === 0 && fetchingParts === 0) &&
            (frames ? (
              <Progress style="film" frames={frames} value={fetchingParts > 0 ? fetched : undefined} total={fetchingParts} />
            ) : (
              <Progress held={available} value={fetched} total={out} />
            ))}
        </div>
      </Link>
    </li>
  );
}

/** A Want's last and next search, or match while it is not matched. */
function Tries({ want }: { want: ListedWant }) {
  const last = want.last_attempt?.at ?? want.searched_at;
  const next = want.matched ? want.search_at : want.match_at;
  return (
    <>
      {last && (
        <span className="card-note">
          Last try <When at={last} />
        </span>
      )}
      {next && (
        <span className="card-note">
          Next try <When at={next} due />
        </span>
      )}
    </>
  );
}

/** A card's plate and panel colors from its poster, read once the card nears the screen, as the lazy poster loads. */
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
 * A film's "2160p · 2.7GB", or "cut short · 2.7GB"; the size alone for a show, when the line is short or the
 * resolution unknown. `named`: the state word already says the file is not whole.
 */
function SizeLine({ summary, named }: { summary: TitleSummary; named: boolean }) {
  const size = sizeLabel(summary.bytes);
  const lead = summary.title.kind !== "film" ? null : summary.unchecked && !named ? UNCHECKED_WORD[summary.unchecked] : summary.resolution;
  const forms = lead ? [`${lead} · ${size}`, size] : [size];
  return <Fitted key={forms[0]} forms={forms} />;
}

/** Beside the state, the longest of `forms` its line has room for, so the line never wraps. */
function Fitted({ forms }: { forms: string[] }) {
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
    <span ref={ref} className="card-size">
      {forms[at]}
    </span>
  );
}
