// A show's comparisons read as one per season, averaged over the whole season, and a
// comparison table shows only the facts that differ.
import { freeText, readToday } from "./free-text.ts";
import type { Comparison, Fact, Facts } from "./types";
import { FACTS, factCell } from "./words.ts";

/** Episodes a Parts label covers: `S03E07–E09, S03E11` is 4; none for a film. */
export function episodesIn(parts: string | null): number {
  if (!parts) return 1;
  let count = 0;
  for (const run of parts.split(", ")) {
    const range = /^S\d+E(\d+)(?:–(?:S\d+)?E(\d+))?$/.exec(run.trim());
    count += range ? (range[2] ? Number(range[2]) - Number(range[1]) + 1 : 1) : 1;
  }
  return Math.max(count, 1);
}

/** `S03`, or `S01–S02` for a pack across seasons; null for a film. */
export function seasonsOf(parts: string | null): string | null {
  if (!parts) return null;
  const seasons = [...new Set([...parts.matchAll(/S(\d+)/g)].map((match) => match[1]))].sort();
  if (seasons.length === 0) return null;
  return seasons.length === 1 ? `S${seasons[0]}` : `S${seasons[0]}–S${seasons[seasons.length - 1]}`;
}

type Weighted<T> = { value: T; weight: number };

/** The value most episodes have; the first seen wins a tie. */
function most<T>(items: Weighted<T>[], same: (a: T, b: T) => boolean = (a, b) => a === b): T {
  const tallies: Weighted<T>[] = [];
  for (const item of items) {
    const known = tallies.find((tally) => same(tally.value, item.value));
    if (known) known.weight += item.weight;
    else tallies.push({ ...item });
  }
  return tallies.reduce((best, tally) => (tally.weight > best.weight ? tally : best)).value;
}

/** The episode-weighted mean, rounded; null when no episode has a value. */
function mean(items: Weighted<number | null | undefined>[]): number | null {
  const known = items.filter((item): item is Weighted<number> => item.value != null);
  const weight = known.reduce((sum, item) => sum + item.weight, 0);
  return weight === 0 ? null : Math.round(known.reduce((sum, item) => sum + item.value * item.weight, 0) / weight);
}

/** A held range reads as its middle. */
const sizeOf = (facts: Facts) =>
  facts.bytes_per_hour != null && facts.bytes_per_hour_up_to != null
    ? (facts.bytes_per_hour + facts.bytes_per_hour_up_to) / 2
    : facts.bytes_per_hour;

/** One side over many episodes: sizes and scores averaged, everything else as most episodes have it. */
function averaged(sides: Weighted<Facts>[]): Facts {
  const base = most(sides, (a, b) => a.level === b.level && a.resolution === b.resolution);
  const pick = <K extends keyof Facts>(key: K): Facts[K] => most(sides.map(({ value, weight }) => ({ value: value[key], weight })));
  const score = mean(sides.map(({ value, weight }) => ({ value: value.score?.total, weight })));
  return {
    ...base,
    source: pick("source"),
    upscaled: pick("upscaled"),
    hdr: pick("hdr"),
    language: pick("language"),
    beside_another: pick("beside_another"),
    incomplete: pick("incomplete"),
    over_max: pick("over_max"),
    bytes_per_hour: mean(sides.map(({ value, weight }) => ({ value: sizeOf(value), weight }))),
    bytes_per_hour_up_to: null,
    score: score == null ? null : { total: score, parts: [] },
  };
}

/**
 * A film's comparisons as they are; a show's merged to one per season, weighted by the episodes each covers. The line's
 * reason is the one most episodes have. A shared file keeps its own line: it names another file.
 */
export function bySeason(compared: Comparison[]): Comparison[] {
  const seasons = new Map<string, Comparison[]>();
  const kept: (Comparison | string)[] = [];
  for (const comparison of compared) {
    const season = comparison.reason === "file_shared" ? null : seasonsOf(readToday(comparison.parts));
    if (season == null) {
      kept.push(comparison);
      continue;
    }
    if (!seasons.has(season)) kept.push(season);
    seasons.set(season, [...(seasons.get(season) ?? []), comparison]);
  }
  return kept.map((item) => {
    if (typeof item !== "string") return item;
    const members = seasons.get(item) ?? [];
    if (members.length === 1) return members[0];
    const weighted = members.map((member) => ({ value: member, weight: episodesIn(readToday(member.parts)) }));
    const reason = most(weighted.map(({ value, weight }) => ({ value: value.reason, weight })));
    const leading = members.find((member) => member.reason === reason) ?? members[0];
    return {
      ...leading,
      // Its numbers are no one episode's.
      parts: freeText(`${item} average`),
      held: averaged(weighted.map(({ value, weight }) => ({ value: value.held, weight }))),
      release: averaged(weighted.map(({ value, weight }) => ({ value: value.release, weight }))),
    };
  });
}

/** The rows a comparison's table shows: the deciding one, and each other fact the two sides differ on. Never the Tracker. */
export function shownFacts(comparison: Pick<Comparison, "decided" | "held" | "release">): Fact[] {
  return FACTS.filter(
    (fact) =>
      fact !== "tracker" &&
      (fact === comparison.decided || factCell(fact, comparison.held) !== factCell(fact, comparison.release)),
  );
}
