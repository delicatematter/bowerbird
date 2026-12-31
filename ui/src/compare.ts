// The Compare page's logic, apart from its JSX so node --test can import it.
import type {
  BowerbirdLine,
  CompareConnected,
  CompareFirst,
  CompareOutcome,
  CompareReads,
  CompareRow,
  CompareSide,
  Hdr,
  ImportSource,
  TheirLine,
} from "./types";
import {
  GRABBED_FROM_WORDS,
  hdrLabel,
  SDR_WORD,
  clockLabel,
  momentLabel,
  capitalized,
  chosenWords,
  factCell,
  spanLabel,
  targetLabel,
  type Rival,
} from "./words.ts";

export const COMPARE_SIDE_WORDS: Record<CompareSide, string> = {
  bowerbird: "Bowerbird",
  sonarr: "Sonarr",
  radarr: "Radarr",
};

export const COMPARE_PATH = "/compare";

/** Switch to Active: a page of Compare, there only in Shadow. */
export const SWITCH_PATH = "/compare/switch";
/** In that address when setup opened it, whose end it then is. */
export const FROM_SETUP = "setup";

export const OUTCOMES: CompareOutcome[] = ["matched", "differed"];

/** The page's only filter. The rows go as far back as compare_list's default, a week. */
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

/** Both sides' lines in time order; a line of each within an hour shares a row. A search answers the grab before it, however late it ran. */
export function pairLines(theirs: TheirLine[], bowerbird: BowerbirdLine[]): LinePair[] {
  const at = (line: { at: string }) => new Date(line.at).getTime();
  const time = (line: TheirLine | BowerbirdLine) => {
    const searched = "job_id" in line && line.job_id == null;
    const grabs = searched ? theirs.filter((their) => their.event === "grabbed" && at(their) <= at(line)).map(at) : [];
    return grabs.length ? Math.max(...grabs) : at(line);
  };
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

/** What one line of a row holds: theirs that follow each other stand together, so a tall choice beside the first opens no gap. */
export type LineSlot = { theirs: TheirLine[]; bowerbird?: BowerbirdLine };

export function stacked(pairs: LinePair[]): LineSlot[] {
  const slots: LineSlot[] = [];
  for (const { theirs, bowerbird } of pairs) {
    const last = slots[slots.length - 1];
    if (theirs && !bowerbird && last?.theirs.length) last.theirs.push(theirs);
    else slots.push({ theirs: theirs ? [theirs] : [], bowerbird });
  }
  return slots;
}

/** Why a choice that replaces no file was made, and its size per hour against its target. */
export function choiceWords({ why, facts }: BowerbirdLine): string {
  const size = facts?.bytes_per_hour != null && [factCell("size", facts), facts.target && targetLabel(facts.target)].filter(Boolean).join(", ");
  return [why && capitalized(chosenWords(why)), size].filter(Boolean).join(" · ");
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

/** "Bowerbird first by 38 mins": who chose first, and by how much. */
export const firstWords = (first: CompareFirst) => `${COMPARE_SIDE_WORDS[first.side]} first by ${spanLabel(first.by)}`;

/** What found a grab, and its score when not 0: their history's why. */
export function theirWhy(line: TheirLine): string[] {
  return [
    line.grabbed_from ? GRABBED_FROM_WORDS[line.grabbed_from] : undefined,
    line.score ? `Score ${line.score}` : undefined,
  ].filter((word): word is string => word != null);
}

/** Letters and digits: `Ray Gunn 2026` and `Ray.Gunn.2026` are one release. */
const plain = (name: string) => name.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

/** The release was named by their grab already, so its import need not name it again. */
export const namedBefore = (line: TheirLine, lines: TheirLine[]): boolean =>
  line.event === "imported" && lines.some((other) => other.event === "grabbed" && Date.parse(other.at) <= Date.parse(line.at) && plain(other.release) === plain(line.release));

/** Their name of a quality as every page writes it: `WEBDL-2160p` reads "WEB-DL 2160p", `Remux-2160p` "Blu-ray 2160p remux". Any other name stays. */
export function theirQuality(name: string): string {
  const [, source, height, remux] = /^(WEBDL|WEBRip|Bluray|HDTV|Remux)-(\d+p)( Remux)?$/.exec(name) ?? [];
  if (!source) return name;
  const word = { WEBDL: "WEB-DL", Bluray: "Blu-ray", HDTV: "TV", Remux: "Blu-ray" }[source] ?? source;
  return [word, height, (remux || source === "Remux") && "remux"].filter(Boolean).join(" ");
}

/** What set the row's choice above their latest grab, for the table of the two; none where Bowerbird did not judge theirs or its facts do not say. */
export function rivalOf(line: BowerbirdLine, their: TheirLine | undefined): Rival | undefined {
  const { facts, decided_by: decided } = line.theirs ?? {};
  return their && facts && decided ? { name: COMPARE_SIDE_WORDS[their.source], facts, decided } : undefined;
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
