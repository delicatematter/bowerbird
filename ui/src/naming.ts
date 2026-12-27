// A file or folder name as Bowerbird writes it from a format, `{title} ({year})`: for the example under each name
// setting and rule, and what setup brings in of Radarr's and Sonarr's.
// node --test runs this file, and node needs the extension on a runtime import.
import { same } from "./draft.ts";
import { ruleChanges } from "./rule-changes.ts";
import type { SaveWords } from "./save-confirm";
import type { Arr } from "./setup-arr";
import type { TagCondition } from "./tag-rules";
import type { ImportCheckOutput, Kind, SettingsGetOutput, SettingsSaveInput, SettingsSaveOutput, SourceName } from "./types";

const FILM: Record<string, string> = {
  title: "Dune - Part Two",
  year: "2024",
  id: "[tmdbid-693134]",
  plex_id: "{tmdb-693134}",
  quality: "Remux-2160p",
  revision: "Proper",
  hdr: "DV HDR10",
  codec: "HEVC",
  audio: "TrueHD",
  edition: "IMAX",
  plex_edition: "{edition-IMAX}",
  group: "GROUP",
};
const EPISODE: Record<string, string> = {
  title: "Severance",
  year: "2022",
  id: "[tvdbid-371980]",
  plex_id: "{tvdb-371980}",
  quality: "WEBDL-2160p",
  revision: "Proper",
  hdr: "HDR10",
  codec: "HEVC",
  audio: "E-AC-3",
  group: "GROUP",
  season: "02",
  season_short: "2",
  episode: "05",
  episode_name: "Trojan's Horse",
  air_date: "2025-02-14",
  absolute: "014",
};
/** What a rule for a Tag shows in the place of `EPISODE`. */
const TAGGED: Record<string, Record<string, string>> = {
  daily: {
    ...EPISODE,
    title: "Last Week Tonight with John Oliver",
    year: "2014",
    id: "[tvdbid-278518]",
    plex_id: "{tvdb-278518}",
    quality: "WEBDL-1080p",
    season: "11",
    season_short: "11",
    episode: "01",
    episode_name: "Supreme Court",
    air_date: "2024-02-18",
  },
  anime: {
    ...EPISODE,
    title: "Frieren - Beyond Journey's End",
    year: "2023",
    id: "[tvdbid-424536]",
    plex_id: "{tvdb-424536}",
    quality: "WEBDL-1080p",
    revision: "v2",
    season: "01",
    season_short: "1",
    episode: "05",
    episode_name: "Phantoms of the Dead",
    air_date: "2023-10-06",
    absolute: "005",
  },
};
/** The values of a folder's name. */
const FOLDER = ["title", "year", "id", "plex_id"];
const only = (sample: Record<string, string>, values: string[]) => Object.fromEntries(values.map((value) => [value, sample[value]]));

/** By name setting, each value it can hold. */
const SAMPLES: Record<string, Record<string, string>> = {
  film_folder: only(FILM, FOLDER),
  film_file: FILM,
  show_folder: only(EPISODE, FOLDER),
  season_folder: only(EPISODE, ["season", "season_short"]),
  specials_folder: {},
  episode_file: EPISODE,
};

/** The values `naming.<name>` can hold, as they are written in it. */
export const nameValues = (name: string): string[] => Object.keys(SAMPLES[name] ?? {}).map((value) => `{${value}}`);

/** Kept in step with `naming::placed_path` by naming-example.cases.json. What `naming.<name>` set to `format` gives a sample film or episode; undefined where that reads the same, and while it holds a value unknown or half typed. `tag`: of a show with it. */
export function nameExample(name: string, format: string, tag?: string): string | undefined {
  const sample = (name === "episode_file" && tag && TAGGED[tag]) || SAMPLES[name];
  if (!sample) return undefined;
  const parts = format.split(/(\{[^{}]*\})/).filter(Boolean);
  const written = parts.map((part) => (/^\{.*\}$/.test(part) ? sample[part.slice(1, -1)] : /[{}]/.test(part) ? undefined : part));
  if (written.length === 0 || written.includes(undefined)) return undefined;
  const example = written.join("").split(/\s+/).join(" ").replace(/^[. ]+|[. ]+$/g, "");
  if (example === "" || example === format) return undefined;
  return name.endsWith("_file") ? `${example}.mkv` : example;
}

/** A rule of `naming.rules`: the name of the files of the films or shows its conditions hold for. */
export type NameRule = { kind: Kind; match?: "all" | "any"; conditions: TagCondition[]; format: string };

export const NAME_RULES = "naming.rules";

/** The setting that names a kind's files where no rule does. */
export const fileName = (kind: Kind) => (kind === "film" ? "film_file" : "episode_file");

const tagKey = (tag: string) => tag.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

/** Whether `rule` holds for every show with `tag`. */
const isFor = ({ kind, match, conditions }: NameRule, tag: string) =>
  kind === "show" && (match === "any" || conditions.length === 1) && conditions.some(({ test, values }) => test === "is" && values.some((value) => tagKey(value) === tag));

/** What a file named by `rule` is called, of a show the rule is about where one is known. */
export const ruleExample = (rule: NameRule) =>
  nameExample(
    fileName(rule.kind),
    rule.format,
    Object.keys(TAGGED).find((tag) => isFor(rule, tag)),
  );

/** `rules` with the one at `at` a place up or down. */
export function ruleMoved(rules: NameRule[], at: number, by: -1 | 1): NameRule[] | undefined {
  if (at + by < 0 || at + by >= rules.length) return undefined;
  const next = [...rules];
  [next[at], next[at + by]] = [next[at + by], next[at]];
  return next;
}

/** What an edit changes in `rules`: one is known by whose files it names, or by its name. */
export const nameChanges = (rules: NameRule[], from: NameRule[]) =>
  ruleChanges(rules, from, [same, (a, b) => same({ ...a, format: "" }, { ...b, format: "" }), (a, b) => a.kind === b.kind && a.format === b.format]);

/** What is asked before a save that changes a name; undefined for one that changes none. */
export const namesWords = ({ settings }: Pick<SettingsSaveOutput, "settings">): SaveWords | undefined =>
  settings.some((key) => key === "naming" || key.startsWith("naming."))
    ? { title: "Save the new names?", text: "Existing files and folders keep their names", action: "Save", removes: false }
    : undefined;

/** What a rule needs before the server is asked. */
export const isWholeName = ({ conditions, format }: NameRule) => conditions.length > 0 && conditions.every((one) => one.values.length > 0) && format.trim() !== "";

type Source = "radarr" | "sonarr";
type Shown = Pick<SettingsGetOutput, "values" | "origins" | "fields">;

/** The Tag whose rule takes this name; the others are a setting each. */
const TAG_OF: Partial<Record<SourceName["name"], string>> = { daily_episode_file: "daily", anime_episode_file: "anime" };

const key = (one: SourceName) => (TAG_OF[one.name] ? NAME_RULES : `naming.${one.name}`);
const naming = ({ values }: Shown) => (values as Record<string, Record<string, unknown> | undefined>).naming;
const rulesNow = (settings: Shown) => (naming(settings)?.rules ?? []) as NameRule[];
const rulesShipped = ({ fields }: Shown) => (fields.find((field) => field.key === "naming")?.fields.find((field) => field.key === NAME_RULES)?.default ?? []) as NameRule[];
const formatOf = (rules: NameRule[], tag: string) => rules.find((rule) => isFor(rule, tag))?.format;
const now = (settings: Shown, one: SourceName) => {
  const tag = TAG_OF[one.name];
  return tag ? formatOf(rulesNow(settings), tag) : naming(settings)?.[one.name];
};

/** `rules` with the shows tagged `tag` named by `format`; a rule of theirs that is gone comes first. */
const named = (rules: NameRule[], tag: string, format: string): NameRule[] =>
  formatOf(rules, tag) === undefined
    ? [{ kind: "show", match: "all", conditions: [{ fact: "tag", test: "is", values: [tag] }], format }, ...rules]
    : rules.map((rule, at) => (at === rules.findIndex((one) => isFor(one, tag)) ? { ...rule, format } : rule));

/** What one of an app's names gives here, as an example. */
export const sourceExample = (one: SourceName) => (TAG_OF[one.name] ? nameExample("episode_file", one.format ?? "", TAG_OF[one.name]) : nameExample(one.name, one.format ?? ""));

/** For a name that stays out: an example of what files or folders are called in its place. */
export function usedInstead(settings: Shown, one: SourceName): string {
  if (one.fixed) return one.fixed;
  const tag = TAG_OF[one.name];
  const format = String(now(settings, one) ?? naming(settings)?.episode_file ?? "");
  return nameExample(tag ? "episode_file" : one.name, format, tag) ?? format;
}

/** Whether one of an app's names can be ticked: it can be written here, and no environment variable pins the setting. */
export const canTickName = ({ origins }: Shown, one: SourceName): boolean => !!one.format && !origins[key(one)]?.startsWith("environment ");

/** Whether one of an app's names comes in: as ticked, else as it is here once a person set it or an import before (`read`) offered it, else yes. */
export function nameTicked({ names }: Pick<Arr, "names">, settings: Shown, source: Source, one: SourceName, read?: Arr["found"] | null): boolean {
  const is = !!one.format && now(settings, one) === one.format;
  if (!canTickName(settings, one)) return is;
  const settled = !!settings.origins[key(one)] || !!read?.[source]?.names?.some(({ name }) => name === one.name);
  return names?.[source]?.[one.name] ?? (is || !settled);
}

/** The settings an import saves for the names: a ticked one is set, and one unticked again goes back to its default. */
export function namesSave(arr: Pick<Arr, "names">, found: ImportCheckOutput | null | undefined, settings: Shown, read?: Arr["found"] | null): Pick<SettingsSaveInput, "values" | "reset"> {
  const values: Record<string, unknown> = {};
  const reset: string[] = [];
  const shipped = rulesShipped(settings);
  let rules = rulesNow(settings);
  for (const source of ["radarr", "sonarr"] as const) {
    for (const one of found?.[source]?.names ?? []) {
      if (!one.format || !canTickName(settings, one)) continue;
      const is = now(settings, one) === one.format;
      const tag = TAG_OF[one.name];
      const ticked = nameTicked(arr, settings, source, one, read);
      if (tag) {
        const format = ticked ? one.format : is ? formatOf(shipped, tag) : undefined;
        if (format !== undefined) rules = named(rules, tag, format);
      } else if (ticked) {
        if (!is) values[key(one)] = one.format;
      } else if (is && settings.origins[key(one)]) reset.push(key(one));
    }
  }
  if (!same(rules, rulesNow(settings))) {
    if (same(rules, shipped)) reset.push(NAME_RULES);
    else values[NAME_RULES] = rules;
  }
  return { ...(Object.keys(values).length > 0 && { values }), ...(reset.length > 0 && { reset }) };
}
