// Tidy as its page draws it (BEHAVIORS 8.50 to 8.53): rules, what they list, and Make room.
// node --test runs this file, and node needs the extension on a runtime import.
import { timeAmount } from "./units.ts";
import { countOf, dateLabel, dayLabel, sizeLabel, sizeTextLabel } from "./words.ts";
import type { TagCondition } from "./tag-rules.ts";
import type { ConfigListOutput, Disk, LeftOutTitle, RoomTitle, RuleFact, TidyDelete, TidyGetOutput, TidyRule, TidySettings, ToDelete } from "./types.ts";

export const TIDY_RULE = "tidy_rule";
export const TIDY_PATH = "/tidy";
export const TIDY_WORD = "Tidy";
/** The Tag that keeps a Title off every list. */
export const KEEP_TAG = "keep";

export const TIDY_TABS = ["delete", "room", "rules"] as const;
export type TidyTab = (typeof TIDY_TABS)[number];
export const tidyTab = (query: URLSearchParams): TidyTab => TIDY_TABS.find((tab) => tab === query.get("tab")) ?? "delete";
export const tidyAddress = (tab: TidyTab) => (tab === "delete" ? TIDY_PATH : `${TIDY_PATH}?tab=${tab}`);

export const DELETES_WORDS: Record<TidyDelete, string> = {
  asks_first: "Asks first",
  by_itself: "Deletes by itself",
  when_space_runs_low: "Deletes when space runs low",
};

/** What every list says of a Title. */
export type TidyTitle = Omit<RoomTitle, "recommended">;

export type TidyRuleOf = { id: string; rule: TidyRule };

export const NEW_TIDY_RULE: TidyRule = { name: "", enabled: true, match: "all", conditions: [{ fact: "" as RuleFact, test: "is", values: [] }], delete: "asks_first", delete_after: "7d" };

/** A rule as its file holds it. The server leaves a refused value out, so each one the page reads gets a blank. */
export function filledRule(item: object): TidyRule {
  const { conditions, ...rest } = item as Partial<TidyRule>;
  return { ...NEW_TIDY_RULE, ...rest, conditions: (conditions ?? []).map((one: Partial<TagCondition> | null) => ({ fact: one?.fact ?? "", test: one?.test ?? "is", values: one?.values ?? [] }) as TidyRule["conditions"][number]) };
}

export const rulesOf = (kept: ConfigListOutput): TidyRuleOf[] => (kept.kinds[0]?.items ?? []).flatMap(({ id, item }) => (item !== null && typeof item === "object" ? [{ id, rule: filledRule(item) }] : []));

/** What a rule needs before the server is asked what it matches. */
export const isWholeRule = ({ conditions }: TidyRule) => conditions.length > 0 && conditions.every((one) => (one.fact as string) !== "" && one.values.length > 0);

const DAY = 86_400_000;

/** How long ago in one unit: days, weeks from two of them, months from two of them, years from two of them. */
export function agoWords(at: string, now: number): string {
  const days = Math.max(0, Math.floor((now - Date.parse(at)) / DAY));
  if (days === 0) return "today";
  const [size, letter] = ([[730, "y"], [60, "o"], [14, "w"]] as const).find(([least]) => days >= least) ?? [1, "d"];
  const per = { y: 365, o: 30, w: 7, d: 1 }[letter];
  return size === 1 ? `${timeAmount(days, "d")} ago` : `${timeAmount(Math.floor(days / per), letter)} ago`;
}

/** A Title's last play in Make room: "16 months ago", "Never, added 21 months ago". */
export function unusedWords(title: TidyTitle, now: number): string {
  if (title.watched_at) return agoWords(title.watched_at, now);
  const added = title.arrived_at && `added ${agoWords(title.arrived_at, now)}`;
  if (title.watched === null) return added ? added.charAt(0).toUpperCase() + added.slice(1) : "";
  return added ? `Never, ${added}` : "Never";
}

/** Whether deleting it gives its space back yet, in words. */
const FREES_WORDS: Record<Exclude<ToDelete["frees"], "space">, string> = {
  seeding: "Still seeding: frees nothing yet",
  linked: "Also elsewhere on disk: frees nothing",
};

export function leftOutWords({ reason, watched_at, arrived_at }: Pick<LeftOutTitle, "reason" | "watched_at" | "arrived_at">, now: number): string {
  switch (reason) {
    case "keep":
      return `Tagged ${KEEP_TAG}`;
    case "downloading":
      return "Downloading";
    case "watching":
      return watched_at ? `Half watched, last ${agoWords(watched_at, now)}` : "Half watched";
    case "played":
      return watched_at ? `Watched ${agoWords(watched_at, now)}` : "Watched";
    case "new":
      return arrived_at ? `Added ${agoWords(arrived_at, now)}` : "New";
    case "seeding":
    case "linked":
      return FREES_WORDS[reason];
  }
}

const hasNoLimit = (limit: TidySettings) => limit.limit_size === null && limit.limit_titles === null;

/** When a listed Title goes, or why it does not. `info`: said quietly, since nothing is to do. */
export function goesWords(title: ToDelete, deletes: TidyDelete, limit: TidySettings): { words: string; info?: boolean } {
  if (title.frees !== "space") return { words: FREES_WORDS[title.frees], info: true };
  if (deletes !== "by_itself") return { words: "" };
  if (title.over_limit) return { words: `Waits for you: over ${sizeTextLabel(limit.limit_size)}` };
  if (title.deletes_at) return { words: dayLabel(title.deletes_at) };
  return { words: hasNoLimit(limit) ? "Waits for you: limit not set" : "" };
}

/** The Titles listed by any rule, each once. */
export function listedTitles({ rules }: Pick<TidyGetOutput, "rules">): Map<string, ToDelete> {
  return new Map(rules.flatMap((list) => list.titles.map((title) => [title.title_id, title] as const)));
}

/** A play's day, with its year once that is over. */
export const listedDay = (at: string, now: number) => (new Date(at).getFullYear() === new Date(now).getFullYear() ? dayLabel(at) : dateLabel(at));

export const bytesOf = (titles: { bytes: number }[]) => titles.reduce((sum, { bytes }) => sum + bytes, 0);

/** "8 Titles · 237 GB". */
export const titlesAndSize = (titles: number, bytes: number) => `${countOf(titles, "Title")} · ${sizeLabel(bytes)}`;

/** Make room's rows, the recommended first, each ticked one with what all to it free. */
export function roomRows(titles: RoomTitle[], ticked: (title: RoomTitle) => boolean): { title: RoomTitle; on: boolean; adds?: number }[] {
  let sum = 0;
  return [...titles]
    .sort((a, b) => Number(b.recommended) - Number(a.recommended))
    .map((title) => {
      const on = ticked(title);
      if (on) sum += title.bytes;
      return { title, on, ...(on && { adds: sum }) };
    });
}

/** "1.2 TB free of 12 TB · 1.52 TB after". */
export function diskWords({ free_bytes, total_bytes }: Pick<Disk, "free_bytes" | "total_bytes">, frees: number): string {
  if (free_bytes === null) return "";
  const free = `${sizeLabel(free_bytes)} free${total_bytes === null ? "" : ` of ${sizeLabel(total_bytes)}`}`;
  return frees > 0 ? `${free} · ${sizeLabel(free_bytes + frees)} after` : free;
}
