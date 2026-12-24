// What setup read from Radarr and Sonarr, kept while the page is open, and the Media paths it fills in.
import type { Given, Source } from "./compare-connection";
import { defaultKey } from "./placement-rules.ts";
import type { BroughtIn, FolderAnswer, ImportCheckOutput, ImportRunInput, Kind, LibraryCompared, MediaPathStatus, ScanProgress, UnseenFolder } from "./types";
import { SCANNED_LABEL, typedName, wholeCountOf, wholeNumber } from "./words.ts";

/** The addresses and keys as typed, what Connect found, and what a person confirmed: a source's root folder to a Media path, its quality profile to a Profile. */
export type Arr = {
  given: Given;
  /** Typed over what the settings keep, and not saved yet. */
  edited?: Partial<Record<`${Source}.${"url" | "api_key"}`, boolean>>;
  found?: ImportCheckOutput;
  folders: Record<Source, Record<string, string>>;
  profiles: Record<Source, Record<string, string>>;
};

export const NO_ARR: Arr = {
  given: { radarr: { url: "", api_key: "" }, sonarr: { url: "", api_key: "" } },
  folders: { radarr: {}, sonarr: {} },
  profiles: { radarr: {}, sonarr: {} },
};

const SOURCES = ["radarr", "sonarr"] as const;
const KIND_OF: Record<Source, Kind> = { radarr: "film", sonarr: "show" };

/** Whether setup still holds values no save has: a connection typed and not connected, or what Connect found before the Media paths are saved. */
export const carriesArr = ({ given, found }: Arr, pathsSaved: boolean): boolean => (found ? !pathsSaved : SOURCES.some((source) => given[source].url !== "" || given[source].api_key !== ""));

/** `import_check`'s and `import_run`'s input. Every Profile shown goes along, changed or not: Import confirms them all. */
export function arrInput({ given, found, folders, profiles }: Arr, usual: string): ImportRunInput {
  const access = (source: Source) =>
    given[source].url.trim()
      ? {
          [`${source}_url`]: given[source].url,
          [`${source}_api_key`]: given[source].api_key,
          [`${source}_root_folders`]: folders[source],
          [`${source}_profiles`]: { ...Object.fromEntries((found?.[source]?.profiles ?? []).map((theirs) => [theirs.name, theirs.profile_id])), ...profiles[source] },
        }
      : {};
  return { ...access("radarr"), ...access("sonarr"), profile_id: usual };
}

const filled = ({ url, api_key }: Given[Source]) => url.trim() !== "" && api_key !== "";

/** What Connect tries: each app with both fields filled that is not connected yet, so a second press asks only the one that failed. */
export const toConnect = ({ given, found }: Arr): Source[] => SOURCES.filter((source) => filled(given[source]) && !found?.[source]);

/** One app's part alone, so one that does not answer refuses nothing of the other. */
export const onlyOf = (arr: Arr, sources: Source[]): Arr => {
  const given = (source: Source) => (sources.includes(source) ? arr.given[source] : NO_ARR.given[source]);
  return { ...arr, given: { radarr: given("radarr"), sonarr: given("sonarr") } };
};

/** The apps Connect found. */
export const connected = ({ found }: Pick<Arr, "found">): Source[] => SOURCES.filter((source) => !!found?.[source]);

/** `found` with one app's answer set, or taken out. */
export const foundWith = (found: Arr["found"], source: Source, answer: ImportCheckOutput[Source]): Arr["found"] => {
  const next = { radarr: null, sonarr: null, ...found, [source]: answer };
  return next.radarr || next.sonarr ? next : undefined;
};

/** Typed over what is kept, and not imported since. */
export const isEdited = ({ edited }: Pick<Arr, "edited">, source: Source): boolean => !!(edited?.[`${source}.url`] || edited?.[`${source}.api_key`]);

/**
 * What a card shows as connected: what Connect found, else what the last import read, over a reload or a restart. None
 * once either field is typed over.
 */
export const shownFound = ({ found, edited }: Pick<Arr, "found" | "edited">, read: Arr["found"] | null, source: Source): ImportCheckOutput[Source] =>
  found?.[source] ?? (isEdited({ edited }, source) ? null : (read?.[source] ?? null));

/** `import_run`'s input for the import that waits for a Media path: what a person confirmed, and no address. */
export const goesOnInput = ({ folders, profiles }: Arr): ImportRunInput => ({
  radarr_root_folders: folders.radarr,
  radarr_profiles: profiles.radarr,
  sonarr_root_folders: folders.sonarr,
  sonarr_profiles: profiles.sonarr,
});

export type SavedPath = { id: string; path: string };

/** One row of the Media paths table: a root folder there with the same folder here, or one a person added. */
export type FolderRow = { from?: { source: Source; path: string; titles: number }; folder: string };

/** Each root folder at its own path, or at the Media path it goes to already; then the Media paths none of them is. */
export function folderRows({ found, folders }: Arr, saved: SavedPath[]): FolderRow[] {
  const rows: FolderRow[] = SOURCES.flatMap((source) =>
    (found?.[source]?.root_folders ?? []).map(({ path, titles, media_path_id }) => {
      const id = folders[source][path] ?? media_path_id;
      return { from: { source, path, titles }, folder: saved.find((one) => one.id === id)?.path ?? path.replace(/(?<=.)\/+$/, "") };
    }),
  );
  return [...rows, ...saved.filter((one) => !rows.some((row) => row.folder === one.path)).map((one) => ({ folder: one.path }))];
}

/** Each folder's Media path name: the saved one's, else its last part, with its parent's before it where two would read the same. */
export function folderNames(folders: string[], saved: SavedPath[]): Map<string, string> {
  const names = new Map(saved.map((one) => [one.path, one.id]));
  const taken = new Set(saved.map((one) => one.id));
  for (const folder of folders) {
    if (folder === "" || names.has(folder)) continue;
    const parts = folder.split("/").filter(Boolean);
    const last = typedName(parts.at(-1) ?? "");
    const wider = typedName(parts.slice(-2).join("-"));
    let name = taken.has(last) ? wider : last;
    for (let next = 2; taken.has(name); next++) name = `${wider}-${next}`;
    names.set(folder, name);
    taken.add(name);
  }
  return names;
}

/** The kind's default until a person picks one: the saved one, else the folder most of its Titles are in, else the first. */
export function usualFolder(kind: Kind, rows: FolderRow[], item: Record<string, unknown>, saved: SavedPath[]): string | undefined {
  const held = saved.find((one) => one.id === item[defaultKey(kind)])?.path;
  if (held) return held;
  const theirs = rows.filter((row) => row.from && KIND_OF[row.from.source] === kind).sort((a, b) => (b.from?.titles ?? 0) - (a.from?.titles ?? 0));
  return (theirs[0] ?? rows[0])?.folder;
}

/** The Library as it is saved: the Media paths it has, then each new folder once. */
export function libraryWith(item: Record<string, unknown>, folders: string[], names: Map<string, string>, defaults: Record<Kind, string>): Record<string, unknown> {
  const has = (Array.isArray(item.media_paths) ? item.media_paths : []) as { path?: unknown }[];
  const added = [...new Set(folders)].filter((path) => path !== "" && !has.some((one) => one.path === path)).map((path) => ({ id: names.get(path), path }));
  const usual = Object.fromEntries((["film", "show"] as const).map((kind) => [defaultKey(kind), names.get(defaults[kind])]));
  return { ...item, media_paths: [...has, ...added], ...usual };
}

/** What a person confirmed with the table: each root folder to its row's Media path. */
export function foldersConfirmed(rows: FolderRow[], names: Map<string, string>): Arr["folders"] {
  const folders: Arr["folders"] = { radarr: {}, sonarr: {} };
  for (const { from, folder } of rows) {
    const id = names.get(folder);
    if (from && id) folders[from.source][from.path] = id;
  }
  return folders;
}

/** The confirmed root folders once a Media path is removed: an import that still named it would be refused. */
export function foldersWithout(folders: Arr["folders"], id: string): Arr["folders"] {
  const kept = (source: Source) => Object.fromEntries(Object.entries(folders[source]).filter(([, to]) => to !== id));
  return { radarr: kept("radarr"), sonarr: kept("sonarr") };
}

/** What a person typed for each folder Bowerbird cannot see, by `unseenKey`; `out` leaves its files out. */
export type UnseenTyped = Record<string, { path?: string; out?: boolean }>;

export const unseenKey = ({ source, folder }: Pick<UnseenFolder, "source" | "folder">) => `${source} ${folder}`;

/** What Bowerbird kept as typed, under what this page typed since. */
export const unseenTyped = (unseen: UnseenFolder[], typed: UnseenTyped): UnseenTyped =>
  Object.fromEntries(unseen.map((one) => [unseenKey(one), { path: one.typed ?? undefined, out: one.left_out, ...typed[unseenKey(one)] }]));

/** What this page typed that Bowerbird does not keep yet. */
export function unseenDrafts(unseen: UnseenFolder[], typed: UnseenTyped): FolderAnswer[] {
  const all = unseenTyped(unseen, typed);
  return unseen.flatMap((one): FolderAnswer[] => {
    const { path = one.suggested?.path ?? "", out = false } = all[unseenKey(one)] ?? {};
    const same = out ? one.left_out : !one.left_out && path === (one.typed ?? one.suggested?.path ?? "");
    return same ? [] : [{ source: one.source, folder: one.folder, path: out ? null : path }];
  });
}

/** What Next answers: each folder left out, or at the typed folder, else the suggested one. One with neither is only looked for again. */
export function unseenAnswers(unseen: UnseenFolder[], typed: UnseenTyped): FolderAnswer[] {
  return unseen.flatMap((one): FolderAnswer[] => {
    const { source, folder } = one;
    const { path = one.suggested?.path ?? "", out = false } = typed[unseenKey(one)] ?? {};
    return out ? [{ source, folder, path: null }] : path.trim() ? [{ source, folder, path: path.trim() }] : [];
  });
}

/** The folder a refused answer names, by `unseenKey`, and why. */
export function answerRefused(message: string | undefined, sent: FolderAnswer[]): { key: string; why: string } | undefined {
  const [, at, why] = /^folders\.(\d+)\.path: (.+)$/.exec(message ?? "") ?? [];
  const answer = at === undefined ? undefined : sent[Number(at)];
  return answer && why !== undefined ? { key: unseenKey(answer), why } : undefined;
}

/** The confirmed root folders with those just placed, each at the Media path that holds it: a later import names them again. */
export function foldersPlaced(folders: Arr["folders"], placed: { source: Source; folder: string; path: string }[], saved: SavedPath[]): Arr["folders"] {
  const next = { radarr: { ...folders.radarr }, sonarr: { ...folders.sonarr } };
  for (const { source, folder, path } of placed) {
    const holder = saved.find((one) => `${path}/`.startsWith(`${one.path}/`));
    if (holder) next[source][folder] = holder.id;
  }
  return next;
}

/** How many files Radarr and Sonarr have that are not found here. */
export const filesNotFound = ({ media_paths }: LibraryCompared): number => media_paths.reduce((total, row) => total + row.theirs - row.found, 0);

/** What came from Radarr and Sonarr, and why the disk is scanned as well; nothing when nothing did. One that brought nothing in is left out: it may still be coming. */
export function broughtWords({ films, shows }: BroughtIn): string | undefined {
  const from = [films && `${wholeCountOf(films, "film")} from Radarr`, shows && `${wholeCountOf(shows, "show")} from Sonarr`].filter(Boolean);
  if (from.length === 0) return undefined;
  const [unknown, known] = from.length > 1 ? ["they do not know", "they know"] : ["it does not know", "it knows"];
  return `Imported ${from.join(" and ")}. The disk is scanned too, to find files ${unknown} and check that the ones ${known} are there.`;
}

/** Up to `most` posters, films and shows in turn as each list has them. One kind makes up what the other lacks. */
export function posterMix<T>(films: T[], shows: T[], most: number): T[] {
  const ofFilms = Math.min(films.length, Math.max(Math.ceil(most / 2), most - shows.length));
  const [some, others] = [films.slice(0, ofFilms), shows.slice(0, most - ofFilms)];
  return Array.from({ length: Math.max(some.length, others.length) }, (_, at) => [some[at], others[at]]).flat().filter((one) => one !== undefined);
}

/** What the Library holds once the scans and the import ended, a kind it has none of left out; what the scans found while it holds nothing. */
export function broughtIn({ held, found, films, shows }: { held: number; found: number; films: number; shows: number }): string {
  if (held === 0) return `Found ${wholeCountOf(found, "file")}`;
  return [`Imported ${wholeCountOf(held, "file")}`, films > 0 && wholeCountOf(films, "film"), shows > 0 && wholeCountOf(shows, "show")].filter(Boolean).join(" · ");
}

/** How far a Media path's scan is; `live` is newer than its own numbers. `share` is absent until it starts, and 0 with no total known. */
export function scanShown(path: Scan & Pick<MediaPathStatus, "progress" | "held">, live?: ScanProgress): { share?: number; words: string } {
  if (scanSucceeded(path)) return { share: 1, words: `${SCANNED_LABEL} · ${wholeCountOf(path.last_scan?.files ?? path.held.files, "file")}` };
  if (!path.scanning) return { words: "Queued" };
  const { files, done } = live ?? path.progress ?? { files: 0 };
  if (done === undefined || done === null) return { share: 0, words: files > 0 ? `${wholeCountOf(files, "file")} so far` : "Scanning" };
  return { share: files > 0 ? done / files : 0, words: `${wholeNumber(done)} of ${wholeCountOf(files, "file")}` };
}

type Scan = Pick<MediaPathStatus, "media_path_id" | "scanning" | "last_scan" | "refused">;

/** Whether a Media path's last scan succeeded. A refusal is kept beside the last good scan. */
export const scanSucceeded = ({ scanning, last_scan, refused }: Scan) => !scanning && !!last_scan && !refused;

/** The scans Scan starts by itself when it opens: never one that ended, well or refused. */
export const scansToStart = (paths: Scan[]): string[] => paths.filter(({ scanning, last_scan, refused }) => !scanning && !last_scan && !refused).map((path) => path.media_path_id);

/** Whether every Media path's scan succeeded. One of `saved` not listed yet is waited for; with none at all nothing was scanned. */
export const allScanned = (paths: Scan[], saved: string[] = []) =>
  paths.length > 0 && paths.every(scanSucceeded) && saved.every((id) => paths.some((one) => one.media_path_id === id));
