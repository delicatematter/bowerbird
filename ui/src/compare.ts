// The Compare page's logic, apart from its JSX so node --test can import it.
import { readToday } from "./free-text.ts";
import type {
  BowerbirdNothing,
  CompareConnected,
  CompareOutcome,
  CompareReads,
  CompareRow,
  Facts,
  FailedTracker,
  ImportSource,
  Point,
  TheirLine,
} from "./types";
import {
  COMPARE_WHY,
  COMPARISON_WORDS,
  GRABBED_FROM_WORDS,
  NOTHING,
  NOTHING_YET,
  NOT_SCORED,
  SEARCH_FAILURE_WORDS,
  YOUR_FILE,
  YOUR_FILES,
  capitalized,
  chosenWords,
  countOf,
  dotJoined,
  gapWords,
  momentLabel,
  ruledOutWords,
} from "./words.ts";

export const COMPARE_SOURCE_WORDS: Record<ImportSource, string> = {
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

const SOURCES: ImportSource[] = ["sonarr", "radarr"];

/** Their column's head: each source stored, or that none is. */
export function theirHead(connected: CompareConnected): string {
  const stored = SOURCES.filter((source) => connected[source]);
  return stored.length ? stored.map((source) => COMPARE_SOURCE_WORDS[source]).join(" · ") : NOT_CONNECTED;
}

export const NOT_CONNECTED = "Sonarr and Radarr not connected";

/** What a list with no row shows. A filter comes first: rows may stand behind it, connected or not. */
export function emptyOf(connected: CompareConnected, filter: CompareFilter): "no_matches" | "not_connected" | "no_rows" {
  if (filter.outcome) return "no_matches";
  return SOURCES.some((source) => connected[source]) ? "no_rows" : "not_connected";
}

/** Two polls, as the server's `late`: an open page turns Late without a re-read. */
const LATE_AFTER_MS = 30 * 60_000;

/** Each stored source and when its history was last read: "2 mins ago", "48 mins ago, late", "not yet". */
export function readLines(reads: CompareReads, now: number): { source: string; words: string; late: boolean }[] {
  return SOURCES.flatMap((source) => {
    const read = reads[source];
    if (!read) return [];
    const since = read.read_at ?? read.read_to;
    const late = read.late || (since != null && now - Date.parse(since) > LATE_AFTER_MS);
    const last = read.read_at ? momentLabel(read.read_at, now) : late ? "never" : "not yet";
    return [{ source: COMPARE_SOURCE_WORDS[source], words: late ? `${last}, late` : last, late }];
  });
}

/** The grab a row's score is of. */
export function latestGrab(row: CompareRow): TheirLine | undefined {
  const grabs = row.theirs.lines.filter((line) => line.event === "grabbed");
  return grabs[grabs.length - 1];
}

/** Sonarr or Radarr: whichever of the two the row is about. */
export function appOf(row: CompareRow): string {
  const source = row.theirs.lines[0]?.source ?? (row.ids ? (row.ids.kind === "film" ? "radarr" : "sonarr") : row.parts ? "sonarr" : "radarr");
  return COMPARE_SOURCE_WORDS[source];
}

/** The row covers several episodes, so several files. */
export const yourFileWords = (row: CompareRow) => (/[–,]/.test(readToday(row.parts) ?? "") ? YOUR_FILES : YOUR_FILE);

/** What a row shows of one side: its score, or its file's where it took nothing. */
export type Side = { facts?: Facts | null; score?: number; /** Its file's, the side having taken nothing. */ kept: boolean; words: string };

function sideOf(row: CompareRow, took: boolean, facts: Facts | null, nothing: string): Side {
  const shown = took ? facts : row.your_file;
  const score = shown?.score?.total;
  // A file held that nothing scores is still a file held.
  const kept = !took && shown != null && (score != null || !shown.incomplete);
  return { facts: shown, score, kept, words: score != null ? `${score}` : took || kept ? NOT_SCORED : nothing };
}

/** Bowerbird is not done with it: its nothing is not its answer yet. */
const PENDING: BowerbirdNothing["cause"][] = ["choosing", "not_matched", "not_listed"];
const pending = (row: CompareRow) => row.bowerbird.nothing != null && PENDING.includes(row.bowerbird.nothing.cause);

/** The two sides of a row, and Bowerbird's score less theirs where both have one. */
export function sidesOf(row: CompareRow): { theirs: Side; bowerbird: Side; diff?: number } {
  const theirs = sideOf(row, latestGrab(row) != null, row.theirs.facts, row.theirs.nothing === "not_met" ? NOTHING_YET : NOTHING);
  const bowerbird = sideOf(row, row.bowerbird.lines.length > 0, row.bowerbird.facts, pending(row) ? NOTHING_YET : NOTHING);
  const diff = theirs.score != null && bowerbird.score != null ? bowerbird.score - theirs.score : undefined;
  return { theirs, bowerbird, diff };
}

/** Why Bowerbird would not take their release at any score. */
function ruledOut(nothing: BowerbirdNothing | null): string | undefined {
  switch (nothing?.cause) {
    case "refused":
      return COMPARE_WHY.refused;
    case "ruled_out":
      return nothing.reason != null ? ruledOutWords(readToday(nothing.reason)) : undefined;
    case "not_seen": {
      const { verdict } = nothing;
      switch (verdict?.verdict) {
        case "turned_down":
          return verdict.by === "upgrade" ? undefined : ruledOutWords(readToday(verdict.reason));
        case "other_title":
          return ruledOutWords(readToday(verdict.reason));
        case "other_part":
          return COMPARE_WHY.otherPart(readToday(verdict.named));
        case "size_unknown":
          return COMPARE_WHY.sizeUnknown;
      }
    }
  }
  return undefined;
}

/** Bowerbird did worse: it scores lower than they do, or it took nothing and holds no file or ruled theirs out. Such a row is red and starts open. */
export function unexpected(row: CompareRow): boolean {
  if (row.outcome === "matched" || pending(row)) return false;
  const { bowerbird, diff } = sidesOf(row);
  if (diff != null && diff < 0) return true;
  if (row.bowerbird.lines.length > 0) return false;
  return bowerbird.score == null || ruledOut(row.bowerbird.nothing) != null;
}

/** What sets one score above another: of the points only one side has, or has more of, the largest. */
function gap(ours: Facts | null | undefined, theirs: Facts | null | undefined): string | undefined {
  if (!ours?.score || !theirs?.score || ours.score.total === theirs.score.total) return undefined;
  const higher = ours.score.total > theirs.score.total;
  const of = (facts: Facts, point: Point) => (facts.score?.parts ?? []).filter((part) => part.point === point).reduce((sum, part) => sum + part.points, 0);
  const points = new Set([...ours.score.parts, ...theirs.score.parts].map((part) => part.point));
  let most: { point?: Point; by: number } = { by: 0 };
  for (const point of points) {
    const by = (of(ours, point) - of(theirs, point)) * (higher ? 1 : -1);
    if (by > most.by) most = { point, by };
  }
  const has = most.point != null && of(ours, most.point) !== 0;
  return gapWords(most.point, higher, has, (higher ? ours : theirs).target);
}

/** Why the side with no score has none: Bowerbird's first, as its choice is what the page judges. */
function notScored(row: CompareRow): string {
  const why = row.bowerbird.not_scored ?? row.theirs.not_scored;
  return why ? ruledOutWords(readToday(why)) : row.title_id ? COMPARE_WHY.noProfile : COMPARE_WHY.notInBowerbird;
}

/** The one Tracker that failed and why, or how many did, so the row stays one line. */
function failedLine(failed: FailedTracker[], tracker: (id: string) => string): string {
  const [one, ...others] = failed;
  if (!one) return "";
  return others.length > 0 ? `${countOf(failed.length, "tracker")} failed` : `${tracker(one.tracker_id)}: ${SEARCH_FAILURE_WORDS[one.failed]}`;
}

/** The row's reason, in one line; empty where the scores say it all. `tracker` names one by its id. */
export function whyOf(row: CompareRow, tracker: (id: string) => string): string {
  const { theirs, bowerbird } = sidesOf(row);
  const { nothing, lines } = row.bowerbird;
  const app = appOf(row);
  const neverSaw = () => dotJoined([COMPARE_WHY.neverSaw(app), nothing?.cause === "not_seen" && failedLine(nothing.failed, tracker)]);
  if (latestGrab(row) == null) {
    const line = lines[lines.length - 1];
    const over = line?.compared.find((comparison) => comparison.better)?.reason;
    // A file with no score has none to hold against the choice.
    const why = gap(bowerbird.facts, theirs.facts) ?? (over ? COMPARISON_WORDS[over] : line?.why ? capitalized(chosenWords(line.why)) : undefined);
    return dotJoined([COMPARE_WHY.onlyBowerbird, why]);
  }
  const out = ruledOut(nothing);
  if (out) return dotJoined([COMPARE_WHY.ruledOut(app), out]);
  if (lines.length > 0) {
    if (row.outcome === "matched") return "";
    const lower = bowerbird.score == null || theirs.score == null || bowerbird.score < theirs.score;
    return lower && nothing?.cause === "not_seen" ? neverSaw() : (gap(bowerbird.facts, theirs.facts) ?? notScored(row));
  }
  switch (nothing?.cause) {
    case "not_matched":
      return COMPARE_WHY.notMatched;
    case "not_listed":
      return COMPARE_WHY.notListed;
    case "choosing":
      return COMPARE_WHY.choosing;
    case "same_as_their_file":
      return COMPARE_WHY.notBetter;
    case "not_wanted":
      return row.title_id ? COMPARE_WHY.notWanted : COMPARE_WHY.notInBowerbird;
    case "ruled_out":
      return nothing.beaten_by ? COMPARE_WHY.lost : dotJoined([COMPARE_WHY.ruledOut(app), COMPARE_WHY.notKept]);
    case "not_seen":
      return nothing.verdict?.verdict === "turned_down" ? COMPARE_WHY.notBetter : neverSaw();
  }
  return "";
}

/** "Another episode in its name: S03E01": a line's name gives another episode than the row's. */
export const namedWords = (line: TheirLine) => (line.named_differs && line.named ? COMPARE_WHY.otherPart(readToday(line.named)) : undefined);

/** What found a grab, and its score when not 0: their history's why. */
export function theirWhy(line: TheirLine): string[] {
  return [
    line.grabbed_from ? GRABBED_FROM_WORDS[line.grabbed_from] : undefined,
    line.score ? `${COMPARE_SOURCE_WORDS[line.source]}'s own score ${line.score}` : undefined,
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

/** Their lines, oldest first, each with the time its release was imported; an import with no grab before it stands alone. */
export function theirLines(lines: TheirLine[]): { line: TheirLine; imported?: string }[] {
  return lines
    .filter((line) => !namedBefore(line, lines))
    .map((line) => ({
      line,
      imported: line.event === "grabbed" ? lines.find((other) => plain(other.release) === plain(line.release) && namedBefore(other, [line]))?.at : undefined,
    }));
}

/** The Job whose steps an opened row holds: the one behind its latest choice, else behind why it chose nothing. */
export function openedJob(row: CompareRow): string | undefined {
  const { lines, nothing } = row.bowerbird;
  if (lines.length > 0) return [...lines].reverse().find((line) => line.job_id)?.job_id ?? undefined;
  if (nothing?.cause === "choosing" || nothing?.cause === "same_as_their_file") return nothing.job_id ?? undefined;
  return nothing?.cause === "ruled_out" && nothing.by.kind === "job" ? nothing.by.job_id : undefined;
}

/** A row by what it is, not where it sits: a new row on top keeps the opened one open. */
export const rowKey = (row: CompareRow) =>
  JSON.stringify([
    row.ids,
    row.parts,
    row.ids ? null : (row.theirs.lines[0] ?? row.bowerbird.lines[0])?.release,
  ]);
