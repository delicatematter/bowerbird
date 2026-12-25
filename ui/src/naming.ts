// A file or folder name as Bowerbird writes it from a format, `{title} ({year})`: for the example under each name
// setting, and what setup brings in of Radarr's and Sonarr's.
import type { Arr } from "./setup-arr";
import type { ImportCheckOutput, SettingsGetOutput, SettingsSaveInput, SourceName } from "./types";

const FILM: Record<string, string> = {
  title: "Dune - Part Two",
  year: "2024",
  id: "[tmdbid-693134]",
  plex_id: "{tmdb-693134}",
  quality: "Remux-2160p",
  revision: "Repack",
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

/** Kept in step with `naming::placed_path` by naming-example.cases.json. What `naming.<name>` set to `format` gives a sample film or episode; undefined where that reads the same, and while it holds a value unknown or half typed. */
export function nameExample(name: string, format: string): string | undefined {
  const sample = SAMPLES[name];
  if (!sample) return undefined;
  const parts = format.split(/(\{[^{}]*\})/).filter(Boolean);
  const written = parts.map((part) => (/^\{.*\}$/.test(part) ? sample[part.slice(1, -1)] : /[{}]/.test(part) ? undefined : part));
  if (written.length === 0 || written.includes(undefined)) return undefined;
  const example = written.join("").split(/\s+/).join(" ").replace(/^[. ]+|[. ]+$/g, "");
  if (example === "" || example === format) return undefined;
  return name.endsWith("_file") ? `${example}.mkv` : example;
}

type Source = "radarr" | "sonarr";
type Shown = Pick<SettingsGetOutput, "values" | "origins">;

const key = (one: SourceName) => `naming.${one.name}`;
const now = ({ values }: Shown, name: string) => (values as Record<string, Record<string, unknown> | undefined>).naming?.[name];

/** Whether one of an app's names can be ticked: it can be written here, and no environment variable pins the setting. */
export const canTickName = ({ origins }: Shown, one: SourceName): boolean => !!one.format && !origins[key(one)]?.startsWith("environment ");

/** Whether one of an app's names comes in: as ticked, else unless a person set another here. */
export function nameTicked({ names }: Pick<Arr, "names">, settings: Shown, source: Source, one: SourceName): boolean {
  if (!canTickName(settings, one)) return !!one.format && now(settings, one.name) === one.format;
  return names?.[source]?.[one.name] ?? (!settings.origins[key(one)] || now(settings, one.name) === one.format);
}

/** The settings an import saves for the names: a ticked one is set, and one unticked again goes back to its default. */
export function namesSave(arr: Pick<Arr, "names">, found: ImportCheckOutput | null | undefined, settings: Shown): Pick<SettingsSaveInput, "values" | "reset"> {
  const values: Record<string, string> = {};
  const reset: string[] = [];
  for (const source of ["radarr", "sonarr"] as const) {
    for (const one of found?.[source]?.names ?? []) {
      if (!one.format || !canTickName(settings, one)) continue;
      const same = now(settings, one.name) === one.format;
      if (nameTicked(arr, settings, source, one)) {
        if (!same) values[key(one)] = one.format;
      } else if (same && settings.origins[key(one)]) reset.push(key(one));
    }
  }
  return { ...(Object.keys(values).length > 0 && { values }), ...(reset.length > 0 && { reset }) };
}
