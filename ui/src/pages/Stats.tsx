// Settings > Stats: Bowerbird's own `/metrics`, polled while the page is open and drawn here (#1519).
import { useEffect, useState } from "react";
import { Loading } from "../common";
import { PageHead } from "../page-head";
import { Link } from "../router";
import {
  Collected,
  GAP_SECONDS,
  METRICS_PATH,
  METRICS_SWITCH,
  POINTS,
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
import { DIRECTION_WORDS, JOB_OUTCOME_LABEL, JOB_STATE_LABEL, METADATA_ANSWER_WORDS, METRICS_OFF, POLL_FAILED, speedLabel } from "../words";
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
  return graph.counter ? `${figure(value * 60)}/m` : figure(value);
}

type Poll = { off: boolean; failed: boolean };

/** Polls `/metrics` every `POLL_SECONDS` while the tab shows, into `collected`. */
function usePolls(collected: Collected): Poll {
  const [poll, setPoll] = useState<Poll>({ off: false, failed: false });
  useEffect(() => {
    const unmounted = new AbortController();
    let timer: ReturnType<typeof setInterval> | undefined;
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
      timer = setInterval(() => void once(), POLL_SECONDS * 1000);
    };
    const stop = () => {
      clearInterval(timer);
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
      ) : collected.at.length === 0 ? (
        <Loading />
      ) : (
        <div className="stats-graphs">
          {GRAPHS.map((graph, index) => (
            <GraphView key={graph.title} graph={graph} series={collected.series[index] ?? new Map()} at={collected.at} names={names} />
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
const STROKES = ["var(--ink)", "var(--dim)", "var(--mute)", "var(--ink)"];

/** The stretches of a series with a value at each poll and no gap between polls. */
function runs(values: (number | null)[], at: number[]): [number, number][][] {
  const found: [number, number][][] = [];
  let run: [number, number][] = [];
  values.forEach((value, i) => {
    const joined = i > 0 && (at[i] as number) - (at[i - 1] as number) <= GAP_SECONDS;
    if (value === null || !joined) {
      if (run.length > 0) found.push(run);
      run = [];
    }
    if (value !== null) run.push([at[i] as number, value]);
  });
  if (run.length > 0) found.push(run);
  return found;
}

function GraphView({ graph, series, at, names }: { graph: Graph; series: Map<string, Series>; at: number[]; names: Names }) {
  const drawn = shown(series);
  const peak = Math.max(0, ...drawn.flatMap((one) => one.values.map((v) => v ?? 0)));
  const top = peak > 0 ? peak : 1;
  const start = at[0] as number;
  // A window not yet full keeps its length, so the line grows from the left.
  const end = Math.max(at[at.length - 1] as number, start + (POINTS - 1) * POLL_SECONDS);
  const x = (t: number) => (((t - start) / (end - start)) * WIDTH).toFixed(1);
  const y = (v: number) => (HEIGHT - (v / top) * HEIGHT).toFixed(1);
  const name = (key: string) => (graph.name ? graph.name(key, names) : graph.title);
  return (
    <figure className="stats-graph" data-metric={graph.metric}>
      <figcaption>
        <h2>{graph.title}</h2>
      </figcaption>
      <svg className="stats-plot" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
        <line className="stats-base" x1="0" x2={WIDTH} y1={HEIGHT} y2={HEIGHT} />
        {drawn.map((one, i) =>
          runs(one.values, at).map((run) => (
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
      <ul className="stats-legend">
        {drawn.map((one, i) => {
          const value = latest(one);
          return (
            <li key={one.key} data-series={one.key}>
              <svg className="stats-swatch" viewBox="0 0 24 4" aria-hidden="true">
                <line x1="0" x2="24" y1="2" y2="2" stroke={STROKES[i]} strokeDasharray={DASHES[i] || undefined} />
              </svg>
              <span>{name(one.key)}</span>{" "}
              <span className="figure">{value === undefined ? "" : valueLabel(graph, value)}</span>
            </li>
          );
        })}
      </ul>
    </figure>
  );
}
