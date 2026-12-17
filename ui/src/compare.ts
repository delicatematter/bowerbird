// The Compare page's logic, apart from its JSX so node --test can import it.
import type {
  BowerbirdLine,
  ChoiceKind,
  ChoiceKindCounts,
  CompareConnected,
  CompareCounts,
  CompareDiff,
  CompareFirst,
  CompareOutcome,
  CompareReads,
  CompareRow,
  CompareSide,
  CompareVerdictCounts,
  Hdr,
  ImportSource,
  TheirLine,
  TheirNothing,
} from "./types";
import {
  CHOICE_KIND_WORDS,
  COMPARE_DIFF_WORDS,
  COMPARE_VERDICT_WORDS,
  GRABBED_FROM_WORDS,
  hdrLabel,
  SDR_WORD,
  THEIR_NOTHING_WORDS,
  momentLabel,
  sizeLabel,
  spanLabel,
} from "./words.ts";

export const COMPARE_SIDE_WORDS: Record<CompareSide, string> = {
  bowerbird: "Bowerbird",
  sonarr: "Sonarr",
  radarr: "Radarr",
};

export const COMPARE_PATH = "/compare";

/** Go Active lands on the field that switches the mode. */
export const GO_ACTIVE = "/settings/advanced?key=serve.mode";

export const OUTCOMES: CompareOutcome[] = ["matched", "differed"];

export const DIFFS: CompareDiff[] = [
  "release",
  "quality",
  "hdr",
  "tracker",
  "size",
  "bowerbird_nothing",
  "their_nothing",
];

/** `since` is a local day, `YYYY-MM-DD`; none is compare_list's default, a week back. */
export type CompareFilter = { since: string | null; outcome: CompareOutcome | null; differs: CompareDiff | null };

const DAY = /^\d{4}-\d{2}-\d{2}$/;

export function filterOf(query: URLSearchParams): CompareFilter {
  const since = query.get("since");
  return {
    since: since && DAY.test(since) && !Number.isNaN(new Date(`${since}T00:00:00`).getTime()) ? since : null,
    outcome: OUTCOMES.find((outcome) => outcome === query.get("outcome")) ?? null,
    differs: DIFFS.find((diff) => diff === query.get("differs")) ?? null,
  };
}

/** The first page's address; defaults stay out of it. */
export function addressOf(filter: CompareFilter): string {
  const query = new URLSearchParams();
  if (filter.since) query.set("since", filter.since);
  if (filter.outcome) query.set("outcome", filter.outcome);
  if (filter.differs) query.set("differs", filter.differs);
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
export type LinePair = { theirs?: TheirLine; bowerbird?: BowerbirdLine };

const WITHIN_MS = 3_600_000;

/** Both sides' lines in time order; a line of each within an hour shares a row. */
export function pairLines(theirs: TheirLine[], bowerbird: BowerbirdLine[]): LinePair[] {
  const time = (line: { at: string }) => new Date(line.at).getTime();
  const left = [...theirs].sort((a, b) => time(a) - time(b));
  const right = [...bowerbird].sort((a, b) => time(a) - time(b));
  const pairs: LinePair[] = [];
  let i = 0;
  let j = 0;
  while (i < left.length || j < right.length) {
    const a = left[i];
    const b = right[j];
    if (a && b && Math.abs(time(a) - time(b)) <= WITHIN_MS) {
      pairs.push({ theirs: a, bowerbird: b });
      i++;
      j++;
    } else if (a && (!b || time(a) < time(b))) {
      pairs.push({ theirs: a });
      i++;
    } else {
      pairs.push({ bowerbird: b });
      j++;
    }
  }
  return pairs;
}

/** The lines the row's outcome compares: Bowerbird's latest choice and their latest grab. */
export function comparedLines(row: CompareRow): { theirs?: TheirLine; bowerbird?: BowerbirdLine } {
  const grabs = row.theirs.lines.filter((line) => line.event === "grabbed");
  return { theirs: grabs[grabs.length - 1], bowerbird: row.bowerbird.lines[row.bowerbird.lines.length - 1] };
}

const SOURCES: ImportSource[] = ["sonarr", "radarr"];

/** Their column's head: each source stored, or Not connected. */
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
        ? `read to ${momentLabel(read.read_to, now)}, ${momentLabel(read.read_at, now)}`
        : "Not read";
    return [{ source: COMPARE_SIDE_WORDS[source], words, late }];
  });
}

/** The sources a row's lines of theirs came from, for the row's label at 390 px. */
export function theirSides(row: CompareRow): string {
  return SOURCES.filter((source) => row.theirs.lines.some((line) => line.source === source))
    .map((source) => COMPARE_SIDE_WORDS[source])
    .join(" · ");
}

/** The Not seen rows by verdict; Turned down's question mark counts what turned them down. */
export function verdictCounts(counts: CompareVerdictCounts): { word: string; count: number; help?: string }[] {
  const by = counts.turned_down_by.map(({ words, count }) => `${words} ${count}`).join(" · ");
  return [
    { word: COMPARE_VERDICT_WORDS.takes, count: counts.takes },
    { word: COMPARE_VERDICT_WORDS.turned_down, count: counts.turned_down, help: by || undefined },
    { word: COMPARE_VERDICT_WORDS.other_title, count: counts.other_title },
    { word: COMPARE_VERDICT_WORDS.other_part, count: counts.other_part },
    { word: COMPARE_VERDICT_WORDS.size_unknown, count: counts.size_unknown },
  ];
}

/** "named S03E01": a line's name gives another episode than the row's. */
export const namedWords = (line: TheirLine) =>
  line.named_differs && line.named ? `named ${line.named}` : undefined;

/** A line's HDR word, and SDR for a line with none where the row differs by HDR. */
export const hdrWords = (hdr: Hdr | null, differs: boolean) =>
  hdrLabel(hdr) ?? (differs ? SDR_WORD : undefined);

/** A choice's Levels: "Level 2, 720p → Level 1, 1080p" over a held file, else its own. */
export function choiceLevels(line: BowerbirdLine): string | undefined {
  if (line.held_level && line.level) return `${line.held_level} → ${line.level}`;
  return line.level ?? undefined;
}

/** Each thing that differs and its count, none left out: each is a filter. */
export function diffCounts(counts: CompareCounts): { differs: CompareDiff; label: string; count: number }[] {
  return DIFFS.map((differs) => ({ differs, label: COMPARE_DIFF_WORDS[differs], count: counts.differed_by[differs] }));
}

/** The counts of why they chose nothing, each word with none left out. */
export function theirNothingCounts(by: Record<TheirNothing, number>): { label: string; count: string }[] {
  return (Object.keys(THEIR_NOTHING_WORDS) as TheirNothing[])
    .filter((word) => by[word] > 0)
    .map((word) => ({ label: THEIR_NOTHING_WORDS[word], count: String(by[word]) }));
}

/** What Bowerbird's choices do where they chose nothing, each kind with none left out, and the bytes. */
export function choiceCounts(by: ChoiceKindCounts): { label: string; count: string }[] {
  return (Object.keys(CHOICE_KIND_WORDS) as ChoiceKind[])
    .filter((kind) => by[kind] > 0)
    .map((kind) => ({ label: CHOICE_KIND_WORDS[kind], count: String(by[kind]) }))
    .concat(by.bytes > 0 ? [{ label: "Size", count: sizeLabel(by.bytes) }] : []);
}

/** "Bowerbird 38 min": who chose first, and by how much. */
export const firstWords = (first: CompareFirst) => `${COMPARE_SIDE_WORDS[first.side]} ${spanLabel(first.by)}`;

/** What found a grab, and its score when not 0: their history's why. */
export function theirWhy(line: TheirLine): string[] {
  return [
    line.grabbed_from ? GRABBED_FROM_WORDS[line.grabbed_from] : undefined,
    line.score ? `score ${line.score}` : undefined,
  ].filter((word): word is string => word != null);
}

/** What opening a row shows: the Job behind why Bowerbird chose nothing, else behind its latest choice. */
export function openedJob(row: CompareRow): string | undefined {
  const nothing = row.bowerbird.nothing;
  if (nothing?.cause === "choosing") return nothing.job_id;
  if (nothing?.cause === "ruled_out" && nothing.by.kind === "job") return nothing.by.job_id;
  return [...row.bowerbird.lines].reverse().find((line) => line.job_id)?.job_id ?? undefined;
}

/** A row by what it is, not where it sits: a new row on top keeps the opened one open. */
export const rowKey = (row: CompareRow) =>
  JSON.stringify([
    row.ids,
    row.parts,
    row.ids ? null : (row.theirs.lines[0] ?? row.bowerbird.lines[0])?.release,
  ]);
