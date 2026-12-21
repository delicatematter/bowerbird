// Settings > Stats: Bowerbird's own `/metrics`, polled while the page is open and drawn here (#1519).
import { useEffect, useState } from "react";
import { PageHead } from "../page-head";
import { Link } from "../router";
import {
  Collected,
  GAP_SECONDS,
  METRICS_PATH,
  METRICS_SWITCH,
  POLL_SECONDS,
  latest,
  parseMetrics,
  shown,
  type GraphSpec,
  type Sample,
  type Series,
} from "../stats";
import { useNames, type Names } from "../tracker-names";
import type { JobOutcome } from "../types";
import {
  DIRECTION_WORDS,
  JOB_OUTCOME_LABEL,
  JOB_STATE_LABEL,
  METADATA_ANSWER_WORDS,
  METRICS_OFF,
  POLL_FAILED,
  STATS_NONE,
  STATS_TOTAL,
  STATS_WAITING,
  momentLabel,
  sizeLabel,
  speedLabel,
} from "../words";
import { EVENTS, type EventName } from "./Activity";

type Graph = GraphSpec & {
  title: string;
  /** Bytes: a value reads as a speed. Otherwise a count, and a counter's rate reads per minute. */
  bytes?: boolean;
  name?: (key: string, names: Names) => string;
};

const tracker = (key: string, names: Names) => names.tracker(key);
const RELEASE_EVENTS: EventName[] = ["release_grabbed", "release_placed", "release_refused"];

/** The list and why each is there: observability.md, "The Stats page". */
const GRAPHS: Graph[] = [
  {
    title: "Speed",
    metric: "bowerbird_downloads_speed_bytes",
    counter: false,
    by: "direction",
    bytes: true,
    name: (key) => DIRECTION_WORDS[key] ?? key,
  },
  {
    title: "Uploaded by Tracker",
    metric: "bowerbird_transferred_bytes_total",
    counter: true,
    by: "indexer",
    keep: (labels) => labels.direction === "up" && labels.indexer !== "none",
    bytes: true,
    name: tracker,
  },
  { title: "Tracker calls", metric: "bowerbird_indexer_requests_total", counter: true, by: "indexer", name: tracker },
  {
    title: "Tracker failures",
    metric: "bowerbird_indexer_requests_total",
    counter: true,
    by: "indexer",
    keep: (labels) => labels.outcome !== "ok",
    name: tracker,
  },
  {
    title: "Releases",
    metric: "bowerbird_events_total",
    counter: true,
    by: "event",
    keep: (labels) => RELEASE_EVENTS.includes(labels.event as EventName),
    name: (key) => EVENTS[key as EventName]?.label ?? key,
  },
  {
    title: "Jobs ended",
    metric: "bowerbird_jobs_finished_total",
    counter: true,
    by: "outcome",
    name: (key) => JOB_OUTCOME_LABEL[key as JobOutcome] ?? JOB_STATE_LABEL[key as keyof typeof JOB_STATE_LABEL] ?? key,
  },
  {
    title: "Metadata calls",
    metric: "bowerbird_metadata_requests_total",
    counter: true,
    by: "answer",
    name: (key) => METADATA_ANSWER_WORDS[key] ?? key,
  },
  { title: "Warnings", metric: "bowerbird_warnings", counter: false },
];

/** Up to one decimal under 10, whole above. */
const figure = (value: number) => (value >= 10 || Number.isInteger(value) ? String(Math.round(value)) : value.toFixed(1));

/** A counter's rate per second reads per minute. */
function valueLabel(graph: Graph, value: number): string {
  if (graph.bytes) return speedLabel(value);
  return graph.counter ? `${figure(value * 60)}/min` : figure(value);
}

/** The scale's top: the peak rounded up to 1, 2 or 5 times a power of ten as the graph reads it, at least 1. */
function scaleTop(graph: Graph, peak: number): number {
  const per = graph.counter && !graph.bytes ? 60 : 1;
  const read = Math.max(1, peak * per);
  const power = 10 ** Math.floor(Math.log10(read));
  // The slack keeps float error from lifting an exact step to the next.
  const step = [1, 2, 5, 10].find((one) => one * power >= read * (1 - 1e-9)) ?? 10;
  return (step * power) / per;
}

type Poll = { off: boolean; failed: boolean };

/** A counter draws from its second poll, so that one comes soon after the first. */
const SECOND_POLL_SECONDS = 2;

/** Polls `/metrics` every `POLL_SECONDS` while the tab shows, into `collected`. */
function usePolls(collected: Collected): Poll {
  const [poll, setPoll] = useState<Poll>({ off: false, failed: false });
  useEffect(() => {
    const unmounted = new AbortController();
    let timer: ReturnType<typeof setInterval> | undefined;
    let second: ReturnType<typeof setTimeout> | undefined;
    const once = async () => {
      const at = Date.now() / 1000;
      let samples: Sample[] | undefined;
      let off = false;
      try {
        const response = await fetch(METRICS_PATH, {
          signal: AbortSignal.any([unmounted.signal, AbortSignal.timeout(POLL_SECONDS * 1000)]),
        });
        off = response.status === 404;
        if (response.ok) samples = parseMetrics(await response.text());
      } catch {
        // A poll the server did not answer in time leaves a gap.
      }
      if (unmounted.signal.aborted) return;
      if (!off) collected.add(at, samples);
      setPoll({ off, failed: !off && !samples });
    };
    const start = () => {
      if (timer !== undefined || document.visibilityState === "hidden") return;
      void once();
      second = setTimeout(() => void once(), SECOND_POLL_SECONDS * 1000);
      timer = setInterval(() => void once(), POLL_SECONDS * 1000);
    };
    const stop = () => {
      clearInterval(timer);
      clearTimeout(second);
      timer = undefined;
    };
    const visibility = () => (document.visibilityState === "hidden" ? stop() : start());
    document.addEventListener("visibilitychange", visibility);
    start();
    return () => {
      unmounted.abort();
      stop();
      document.removeEventListener("visibilitychange", visibility);
    };
  }, [collected]);
  return poll;
}

export function Stats() {
  const [collected] = useState(() => new Collected(GRAPHS));
  const poll = usePolls(collected);
  const names = useNames();
  const views = GRAPHS.map((graph, index) => {
    const series = collected.series[index] ?? new Map<string, Series>();
    const drawn = shown(series).map((one) => ({ one, lines: runs(one.values, collected.at, graph.counter).filter((run) => run.length > 1) }));
    return { graph, series, drawn: drawn.some(({ lines }) => lines.length > 0) ? drawn : undefined };
  });
  return (
    <section>
      <PageHead title="Stats" summary={poll.failed && <span className="trouble">{POLL_FAILED}</span>} />
      {poll.off ? (
        <p className="metrics-off">
          {METRICS_OFF} ·{" "}
          <Link to={METRICS_SWITCH}>
            <code>observability.metrics</code>
          </Link>
        </p>
      ) : (
        <div className="stats-graphs">
          {views.map((view) => (
            <GraphView
              key={view.graph.title}
              graph={view.graph}
              drawn={view.drawn}
              empty={view.series.size === 0 && collected.at.length > 1 ? STATS_NONE : STATS_WAITING}
              at={collected.at}
              names={names}
            />
          ))}
        </div>
      )}
    </section>
  );
}

const WIDTH = 600;
const HEIGHT = 120;
/** Series told apart by dash and label, so they read with color off. */
const DASHES = ["", "6 4", "2 3", "8 3 2 3"];
const STROKES = ["var(--ink)", "var(--dim)", "var(--faint)", "var(--ink)"];

/**
 * The stretches of a series with a value at each poll and no gap between polls. A counter's rate is its mean
 * since the poll before, so it is drawn flat across that interval: two polls already draw a line.
 */
function runs(values: (number | null)[], at: number[], counter: boolean): [number, number][][] {
  const found: [number, number][][] = [];
  let run: [number, number][] = [];
  values.forEach((value, i) => {
    const joined = i > 0 && (at[i] as number) - (at[i - 1] as number) <= GAP_SECONDS;
    if (value === null || !joined) {
      if (run.length > 0) found.push(run);
      run = [];
    }
    if (value !== null && counter && joined) run.push([at[i - 1] as number, value]);
    if (value !== null) run.push([at[i] as number, value]);
  });
  if (run.length > 0) found.push(run);
  return found;
}

type Drawn = { one: Series; lines: [number, number][][] }[];

/**
 * Every graph keeps its place. Before two polls, `empty` shows where the line goes; after them, a graph with nothing to
 * count draws its axes at zero with `empty` as its legend, as a graph of nothing.
 */
function GraphView({ graph, drawn, empty, at, names }: { graph: Graph; drawn: Drawn | undefined; empty: string; at: number[]; names: Names }) {
  const none = !drawn && empty === STATS_NONE;
  if (!drawn && !none) {
    return (
      <figure className="stats-graph" data-metric={graph.metric}>
        <figcaption>
          <h2>{graph.title}</h2>
        </figcaption>
        <div className="stats-chart">
          <div className="stats-scale" />
          <div className="stats-empty">{empty}</div>
          <div className="stats-time" />
        </div>
        <ul className="stats-legend" />
      </figure>
    );
  }
  const lines = drawn ?? [];
  const peak = Math.max(0, ...lines.flatMap(({ one }) => one.values.map((v) => v ?? 0)));
  const top = scaleTop(graph, peak);
  const start = at[0] as number;
  const end = at[at.length - 1] as number;
  const x = (t: number) => (((t - start) / (end - start)) * WIDTH).toFixed(1);
  const y = (v: number) => (HEIGHT - (v / top) * HEIGHT).toFixed(1);
  const moment = (t: number) => momentLabel(new Date(t * 1000).toISOString(), end * 1000);
  const name = (key: string) => (graph.name ? graph.name(key, names) : graph.title);
  return (
    <figure className="stats-graph" data-metric={graph.metric}>
      <figcaption>
        <h2>{graph.title}</h2>
      </figcaption>
      <div className="stats-chart">
        <div className="stats-scale">
          <span data-scale="top">{valueLabel(graph, top)}</span>
          <span data-scale="zero">0</span>
        </div>
        <svg className="stats-plot" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
          <line className="stats-base" x1="0" x2={WIDTH} y1={HEIGHT} y2={HEIGHT} />
          {lines.map(({ one, lines }, i) =>
            lines.map((run) => (
              <polyline
                key={`${one.key}-${run[0]?.[0]}`}
                data-series={one.key}
                points={run.map(([t, v]) => `${x(t)},${y(v)}`).join(" ")}
                stroke={STROKES[i]}
                strokeDasharray={DASHES[i] || undefined}
              />
            )),
          )}
        </svg>
        <div className="stats-time">
          <span data-time="start">{moment(start)}</span>
          <span data-time="end">{momentLabel(new Date(end * 1000).toISOString(), end * 1000, true)}</span>
        </div>
      </div>
      <ul className="stats-legend">
        {none && <li className="muted">{empty}</li>}
        {lines.map(({ one }, i) => {
          const value = latest(one);
          return (
            <li key={one.key} data-series={one.key}>
              <svg className="stats-swatch" viewBox="0 0 24 4" aria-hidden="true">
                <line x1="0" x2="24" y1="2" y2="2" stroke={STROKES[i]} strokeDasharray={DASHES[i] || undefined} />
              </svg>
              <span>{name(one.key)}</span>{" "}
              <span className="figure">{value === undefined ? "" : valueLabel(graph, value)}</span>
              {graph.counter && one.raw !== undefined && (
                <>
                  {" "}
                  <span className="figure muted">
                    {graph.bytes ? sizeLabel(one.raw) : figure(one.raw)} {STATS_TOTAL}
                  </span>
                </>
              )}
            </li>
          );
        })}
      </ul>
    </figure>
  );
}
