// What the Stats page collects from `/metrics`, in memory only (observability.md, "The Stats page"). No JSX.

/** Where the page reads, and where the switch that turns it off lives. */
export const METRICS_PATH = "/metrics";
export const METRICS_SWITCH = "/settings/advanced?key=observability.metrics";

/** The server reads its gauges at most every 10 s, so polling faster shows nothing new. */
export const POLL_SECONDS = 10;
/** Half an hour of polls per series. */
export const POINTS = 180;
/** Series kept per graph; more are left out until one goes. */
export const MOST_SERIES = 8;
/** Series drawn per graph, the highest peaks. */
export const SHOWN_SERIES = 4;
/** A poll further than this from the one before breaks the line: the tab was hidden or a poll failed. */
export const GAP_SECONDS = POLL_SECONDS * 2.5;

/** One line of the Prometheus text. */
export type Sample = { name: string; labels: Record<string, string>; value: number };

const LINE = /^([a-zA-Z_:][a-zA-Z0-9_:]*)(?:\{(.*)\})?\s+(\S+)/;
const LABEL = /([a-zA-Z_][a-zA-Z0-9_]*)="((?:[^"\\]|\\.)*)"/g;

/** Every sample line; comments, histogram infinities and unreadable lines are skipped. */
export function parseMetrics(text: string): Sample[] {
  const samples: Sample[] = [];
  for (const line of text.split("\n")) {
    if (line.startsWith("#")) continue;
    const found = LINE.exec(line);
    if (!found) continue;
    const value = Number(found[3]);
    if (!Number.isFinite(value)) continue;
    const labels: Record<string, string> = {};
    for (const [, key, raw] of (found[2] ?? "").matchAll(LABEL)) {
      labels[key as string] = (raw as string).replace(/\\(.)/g, (_, c: string) => (c === "n" ? "\n" : c));
    }
    samples.push({ name: found[1] as string, labels, value });
  }
  return samples;
}

/**
 * One graph: a metric, the label that names its series (none: one series, the sum), and the samples it keeps.
 * A counter is drawn as its rate per second.
 */
export type GraphSpec = {
  metric: string;
  counter: boolean;
  by?: string;
  keep?: (labels: Record<string, string>) => boolean;
};

export type Series = { key: string; values: (number | null)[]; raw?: number };

/** The polls since the page opened, at most `POINTS`, and each graph's series over them. */
export class Collected {
  readonly at: number[] = [];
  readonly series: Map<string, Series>[];

  constructor(readonly specs: GraphSpec[]) {
    this.series = specs.map(() => new Map());
  }

  /** One poll's samples at `at` (seconds); `undefined` for a poll that failed. */
  add(at: number, samples: Sample[] | undefined) {
    const before = this.at.at(-1);
    const seconds = before === undefined ? undefined : at - before;
    const joined = seconds !== undefined && seconds > 0 && seconds <= GAP_SECONDS;
    this.at.push(at);
    if (this.at.length > POINTS) this.at.shift();
    this.specs.forEach((spec, index) => {
      const series = this.series[index] as Map<string, Series>;
      const sums = samples && sumsOf(spec, samples);
      for (const key of sums?.keys() ?? []) {
        if (!series.has(key) && series.size < MOST_SERIES) {
          series.set(key, { key, values: Array<number | null>(this.at.length - 1).fill(null) });
        }
      }
      for (const [key, one] of series) {
        const raw = sums?.get(key);
        let value: number | null = raw ?? null;
        if (spec.counter) {
          // A counter that fell started again with a restart.
          value = raw !== undefined && one.raw !== undefined && joined && raw >= one.raw ? (raw - one.raw) / (seconds as number) : null;
          one.raw = raw;
        }
        one.values.push(value);
        if (one.values.length > this.at.length) one.values.shift();
        if (raw === undefined && one.values.every((v) => v === null)) series.delete(key);
      }
    });
  }
}

function sumsOf(spec: GraphSpec, samples: Sample[]): Map<string, number> {
  const sums = new Map<string, number>();
  if (!spec.by) sums.set("", 0);
  for (const { name, labels, value } of samples) {
    if (name !== spec.metric || (spec.keep && !spec.keep(labels))) continue;
    const key = spec.by ? (labels[spec.by] ?? "") : "";
    sums.set(key, (sums.get(key) ?? 0) + value);
  }
  return sums;
}

/** The series to draw: the `SHOWN_SERIES` with the highest peak, ties by key. */
export function shown(series: Map<string, Series>): Series[] {
  const peak = (one: Series) => Math.max(0, ...one.values.map((v) => v ?? 0));
  return [...series.values()]
    .sort((a, b) => peak(b) - peak(a) || a.key.localeCompare(b.key))
    .slice(0, SHOWN_SERIES);
}

/** The newest value a series has, if any. */
export function latest(one: Series): number | undefined {
  for (let i = one.values.length - 1; i >= 0; i--) {
    const value = one.values[i];
    if (value != null) return value;
  }
  return undefined;
}
