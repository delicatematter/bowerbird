// The Compare page's logic, apart from its JSX so node --test can import it.
import type {
  BowerbirdLine,
  ChoiceKind,
  CompareConnected,
  CompareFirst,
  CompareOutcome,
  CompareReads,
  CompareRow,
  CompareSide,
  Hdr,
  ImportSource,
  PlannedChoice,
  ShadowPlanOutput,
  TheirLine,
} from "./types";
import {
  CHOICE_KIND_WORDS,
  GRABBED_FROM_WORDS,
  hdrLabel,
  SDR_WORD,
  clockLabel,
  countOf,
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

export const OUTCOMES: CompareOutcome[] = ["matched", "differed"];

/** The page's only filter (#3080). The rows go as far back as compare_list's default, a week. */
export type CompareFilter = { outcome: CompareOutcome | null };

export function filterOf(query: URLSearchParams): CompareFilter {
  return { outcome: OUTCOMES.find((outcome) => outcome === query.get("outcome")) ?? null };
}

/** The first page's address; defaults stay out of it. */
export function addressOf(filter: CompareFilter): string {
  return filter.outcome ? `${COMPARE_PATH}?outcome=${filter.outcome}` : COMPARE_PATH;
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

/** What a list with no row shows. A filter comes first: rows may stand behind it, connected or not. */
export function emptyOf(connected: CompareConnected, filter: CompareFilter): "no_matches" | "not_connected" | "no_rows" {
  if (filter.outcome) return "no_matches";
  return SOURCES.some((source) => connected[source]) ? "no_rows" : "not_connected";
}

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
        ? `read to ${clockLabel(read.read_to, now)}, ${momentLabel(read.read_at, now)}`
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

/** "named S03E01": a line's name gives another episode than the row's. */
export const namedWords = (line: TheirLine) =>
  line.named_differs && line.named ? `Named ${line.named}` : undefined;

/** A line's HDR word, and SDR for a line with none where the row differs by HDR. */
export const hdrWords = (hdr: Hdr | null, differs: boolean) =>
  hdrLabel(hdr) ?? (differs ? SDR_WORD : undefined);

const KINDS: ChoiceKind[] = ["missing", "higher_level", "same_level"];

/** One group of Go Active's list: its head, its figures, and a line per choice. */
export type PlanGroup = { kind: ChoiceKind; head: string; figures: string[]; choices: PlannedChoice[] };

/** Go Active's groups by kind, each with its count, the bytes it adds and those it replaces; an empty kind left out. */
export function planGroups(plan: ShadowPlanOutput): PlanGroup[] {
  return KINDS.filter((kind) => plan[kind].count > 0).map((kind) => {
    const { count, bytes, replaced_bytes } = plan[kind];
    return {
      kind,
      head: CHOICE_KIND_WORDS[kind],
      figures: [countOf(count, "download"), sizeLabel(bytes), ...(replaced_bytes > 0 ? [`${REPLACES} ${sizeLabel(replaced_bytes)}`] : [])],
      choices: plan.choices.filter((choice) => choice.kind === kind),
    };
  });
}

export const REPLACES = "replaces";

/** Every download's bytes less every replaced file's: what the library grows by. */
export function storageChange(plan: ShadowPlanOutput): number {
  return KINDS.reduce((sum, kind) => sum + plan[kind].bytes - plan[kind].replaced_bytes, 0);
}

/** "Bowerbird 38 min": who chose first, and by how much. */
export const firstWords = (first: CompareFirst) => `${COMPARE_SIDE_WORDS[first.side]} ${spanLabel(first.by)}`;

/** What found a grab, and its score when not 0: their history's why. */
export function theirWhy(line: TheirLine): string[] {
  return [
    line.grabbed_from ? GRABBED_FROM_WORDS[line.grabbed_from] : undefined,
    line.score ? `Score ${line.score}` : undefined,
  ].filter((word): word is string => word != null);
}

/** What opening a row shows: the Job behind why Bowerbird chose nothing, else behind its latest choice. */
export function openedJob(row: CompareRow): string | undefined {
  const nothing = row.bowerbird.nothing;
  if (nothing?.cause === "choosing") return nothing.job_id;
  if (nothing?.cause === "same_as_their_file") return nothing.job_id;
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
