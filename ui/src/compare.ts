// The Compare page's logic, apart from its JSX so node --test can import it.
import type {
  CompareConnected,
  CompareFirst,
  CompareOursCounts,
  CompareOutcome,
  CompareReads,
  CompareRow,
  CompareSide,
  CompareVerdictCounts,
  ImportSource,
  OurLine,
  OursKind,
  TheirCutoff,
  TheirLine,
} from "./types";
import {
  COMPARE_VERDICT_WORDS,
  OURS_KIND_WORDS,
  THEIR_CUTOFF_WORDS,
  agoLabel,
  shortTimeLabel,
  sizeLabel,
} from "./words.ts";

export const COMPARE_SIDE_WORDS: Record<CompareSide, string> = {
  bowerbird: "Bowerbird",
  sonarr: "Sonarr",
  radarr: "Radarr",
};

export const COMPARE_PATH = "/compare";

/** Go Active lands on the field that switches the mode. */
export const GO_ACTIVE = "/settings/advanced?key=serve.mode";

export const OUTCOMES: CompareOutcome[] = ["same", "different", "missed", "ours"];

/** `since` is a local day, `YYYY-MM-DD`; none is compare_list's default, a week back. */
export type CompareFilter = { since: string | null; outcome: CompareOutcome | null };

const DAY = /^\d{4}-\d{2}-\d{2}$/;

export function filterOf(query: URLSearchParams): CompareFilter {
  const since = query.get("since");
  return {
    since: since && DAY.test(since) && !Number.isNaN(new Date(`${since}T00:00:00`).getTime()) ? since : null,
    outcome: OUTCOMES.find((outcome) => outcome === query.get("outcome")) ?? null,
  };
}

/** The first page's address; defaults stay out of it. */
export function addressOf(filter: CompareFilter): string {
  const query = new URLSearchParams();
  if (filter.since) query.set("since", filter.since);
  if (filter.outcome) query.set("outcome", filter.outcome);
  const search = query.toString();
  return search ? `${COMPARE_PATH}?${search}` : COMPARE_PATH;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** The day the window starts, as the date field shows it. */
export function sinceDay(filter: CompareFilter, now: number): string {
  if (filter.since) return filter.since;
  const day = new Date(now - 7 * 86_400_000);
  return `${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())}`;
}

/** compare_list's `since`: the local day's midnight in UTC. */
export function sinceInput(since: string | null): string | undefined {
  if (!since) return undefined;
  return new Date(`${since}T00:00:00`).toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** A line of each side, either absent. */
export type LinePair = { ours?: OurLine; theirs?: TheirLine };

const WITHIN_MS = 3_600_000;

/** Both sides' lines in time order; a line of each within an hour shares a row. */
export function pairLines(ours: OurLine[], theirs: TheirLine[]): LinePair[] {
  const time = (line: { at: string }) => new Date(line.at).getTime();
  const left = [...ours].sort((a, b) => time(a) - time(b));
  const right = [...theirs].sort((a, b) => time(a) - time(b));
  const pairs: LinePair[] = [];
  let i = 0;
  let j = 0;
  while (i < left.length || j < right.length) {
    const a = left[i];
    const b = right[j];
    if (a && b && Math.abs(time(a) - time(b)) <= WITHIN_MS) {
      pairs.push({ ours: a, theirs: b });
      i++;
      j++;
    } else if (a && (!b || time(a) < time(b))) {
      pairs.push({ ours: a });
      i++;
    } else {
      pairs.push({ theirs: b });
      j++;
    }
  }
  return pairs;
}

const SOURCES: ImportSource[] = ["sonarr", "radarr"];

/** The right column's head: each source stored, or Not connected. */
export function theirHead(connected: CompareConnected): string {
  const stored = SOURCES.filter((source) => connected[source]);
  return stored.length ? stored.map((source) => COMPARE_SIDE_WORDS[source]).join(" · ") : NOT_CONNECTED;
}

export const NOT_CONNECTED = "Not connected";

export const LATE = "Late";

/** Two polls, as the server's `late`: an open page turns Late without a re-read. */
const LATE_AFTER_MS = 30 * 60_000;

/** Each stored source and how far its history is read: "read to 06:30, 4 min ago", or `LATE`. */
export function readLines(reads: CompareReads, now: number): { source: string; words: string; late: boolean }[] {
  return SOURCES.flatMap((source) => {
    const read = reads[source];
    if (!read) return [];
    const since = read.read_at ?? read.read_to;
    const late = read.late || (since != null && now - Date.parse(since) > LATE_AFTER_MS);
    const words = late
      ? LATE
      : read.read_at && read.read_to
        ? `read to ${shortTimeLabel(read.read_to, now)}, ${agoLabel(read.read_at, now)}`
        : "Not read";
    return [{ source: COMPARE_SIDE_WORDS[source], words, late }];
  });
}

/** The sources a row's lines of theirs came from, for the row's label at 390 px. */
export function theirSides(row: CompareRow): string {
  return SOURCES.filter((source) => row.theirs.some((line) => line.source === source))
    .map((source) => COMPARE_SIDE_WORDS[source])
    .join(" · ");
}

/** The Not seen rows by verdict; Turned down's question mark counts what turned them down. */
export function verdictCounts(counts: CompareVerdictCounts): { word: string; count: number; help?: string }[] {
  const by = Object.entries(counts.turned_down_by)
    .map(([rule, count]) => `${rule} ${count}`)
    .join(" · ");
  return [
    { word: COMPARE_VERDICT_WORDS.takes, count: counts.takes },
    { word: COMPARE_VERDICT_WORDS.turned_down, count: counts.turned_down, help: by || undefined },
    { word: COMPARE_VERDICT_WORDS.other_title, count: counts.other_title },
    { word: COMPARE_VERDICT_WORDS.other_part, count: counts.other_part },
  ];
}

/** "named S03E01": a line's name gives another episode than the row's. */
export const namedWords = (line: TheirLine) =>
  line.named_differs && line.named ? `named ${line.named}` : undefined;

/** A choice's Levels: "level 2, 720p → level 1, 1080p" over a held file, else its own. */
export function oursLevels(line: OurLine): string | undefined {
  if (line.held_level && line.level) return `${line.held_level} → ${line.level}`;
  return line.level ?? undefined;
}

/** The Ours counts by kind, by their cutoff, and the bytes, each kind or word with none left out. */
export function oursCounts(by: CompareOursCounts): { label: string; count: string }[] {
  const kinds = (Object.keys(OURS_KIND_WORDS) as OursKind[]).map((kind) => ({
    label: OURS_KIND_WORDS[kind],
    count: by[kind],
  }));
  const cutoffs = (Object.keys(THEIR_CUTOFF_WORDS) as TheirCutoff[]).map((cutoff) => ({
    label: THEIR_CUTOFF_WORDS[cutoff],
    count: by[cutoff],
  }));
  return [...kinds, ...cutoffs]
    .filter(({ count }) => count > 0)
    .map(({ label, count }) => ({ label, count: String(count) }))
    .concat(by.bytes > 0 ? [{ label: "Size", count: sizeLabel(by.bytes) }] : []);
}

/** "Bowerbird 38m": who chose first, and by how much. */
export const firstWords = (first: CompareFirst) => `${COMPARE_SIDE_WORDS[first.side]} ${first.by}`;

/** What opening a row shows: the Job behind the cause of a miss, else behind Bowerbird's latest choice. */
export function openedJob(row: CompareRow): string | undefined {
  const missed = row.missed;
  if (missed?.cause === "choosing") return missed.job_id;
  if (missed?.cause === "ruled_out" && missed.by.kind === "job") return missed.by.job_id;
  return [...row.ours].reverse().find((line) => line.job_id)?.job_id ?? undefined;
}

/** A row by what it is, not where it sits: a new row on top keeps the opened one open. */
export const rowKey = (row: CompareRow) =>
  JSON.stringify([row.ids, row.parts, row.ids ? null : (row.theirs[0] ?? row.ours[0])?.release]);
