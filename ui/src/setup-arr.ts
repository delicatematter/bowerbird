// What setup read from Radarr and Sonarr, kept while the page is open, and the Media paths it fills in.
import type { Given, Source } from "./compare-connection";
import { lastPriority, TAG_RULE_SET, type SetOf, type TagRuleSet } from "./tag-rules.ts";
import { doneOf } from "./scan-progress.ts";
import { RULE_KINDS, kindSwitched, takes, withEveryKind } from "./placement-rules.ts";
import type { DownloadFolderListOutput, FolderAnswer, ImportCheckOutput, ImportRunInput, Kind, LibraryCompared, MediaPathStatus, ScanProgress, SettingsSaveInput, SourceTagRule, UnseenFolder } from "./types";
import { SCANNED_LABEL, typedName, wholeCountOf } from "./words.ts";

type ConfigItemSave = NonNullable<SettingsSaveInput["config"]>[number];

/** The addresses and keys as typed, what Connect found, and what a person confirmed: a source's root folder to a Media path, its quality profile to a Profile. */
export type Arr = {
  given: Given;
  /** Typed over what the settings keep, and not saved yet. */
  edited?: Partial<Record<`${Source}.${"url" | "api_key"}`, boolean>>;
  found?: ImportCheckOutput;
  folders: Record<Source, Record<string, string>>;
  profiles: Record<Source, Record<string, string>>;
  /** Their Tag rules a person ticked or unticked, by name. */
  rules?: Partial<Record<Source, Record<string, boolean>>>;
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

const APP_NAME: Record<Source, string> = { radarr: "Radarr", sonarr: "Sonarr" };

/** Whether one of an app's Tag rules comes in: as ticked, else as an earlier import left it, else yes. */
export function ruleTicked({ rules }: Pick<Arr, "rules">, sets: SetOf[], source: Source, { rule, left_out }: SourceTagRule): boolean {
  if (left_out) return false;
  const held = sets.find((one) => one.id === source);
  return rules?.[source]?.[rule.name] ?? (!held || (held.set.rules ?? []).some(({ name }) => name === rule.name));
}

/** The rule sets an import saves, one for each app: the ticked rules are added, the unticked ones go, and what a person changed since stays. */
export function ruleSetsSave(arr: Pick<Arr, "rules">, found: Arr["found"] | null, sets: SetOf[]): ConfigItemSave[] {
  return SOURCES.flatMap((source) => {
    const theirs = found?.[source]?.tag_rules ?? [];
    const held = sets.find((one) => one.id === source)?.set;
    const before = held?.rules ?? [];
    const ticked = theirs.filter((one) => ruleTicked(arr, sets, source, one));
    const gone = theirs.filter((one) => !one.left_out && !ticked.includes(one));
    const kept = before.filter(({ name }) => !gone.some(({ rule }) => rule.name === name));
    const added = ticked.filter(({ rule }) => !before.some(({ name }) => name === rule.name)).map(({ rule }) => rule);
    if (added.length === 0 && kept.length === before.length) return [];
    // Each after every set there is, Radarr's first.
    const set: TagRuleSet = held ?? { name: APP_NAME[source], priority: lastPriority(sets) + SOURCES.indexOf(source) };
    return [{ kind: TAG_RULE_SET, id: source, item: { ...set, rules: [...kept, ...added] }, ...(held && { was: held }) }];
  });
}

/** Whether both an app's fields are typed. */
export const isFilled = ({ url, api_key }: Given[Source]) => url.trim() !== "" && api_key !== "";

/** Whether Connect asks an app: both its fields are typed, or it is kept with its key and not typed over. */
export const isAsked = (arr: Pick<Arr, "given" | "edited">, source: Source, keySet: boolean): boolean => isFilled(arr.given[source]) || (keySet && !isEdited(arr, source));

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

/** What an app's fields still need: one typed asks for the other, and a kept app's address is changed, never emptied. */
export function connectionLacks({ given, edited }: Pick<Arr, "given" | "edited">, source: Source, kept: boolean): { url: boolean; api_key: boolean } {
  const { url, api_key } = given[source];
  const none = url.trim() === "";
  return { url: none && isEdited({ edited }, source) && (api_key !== "" || kept), api_key: !none && api_key === "" };
}

/** Whether an app's fields hold what Connect has yet to read. Both emptied again hold nothing, unless they emptied what is kept. */
export const typedOver = ({ given, edited }: Pick<Arr, "given" | "edited">, source: Source, kept: boolean): boolean =>
  isEdited({ edited }, source) && (kept || given[source].url.trim() !== "" || given[source].api_key !== "");

/**
 * What a card shows as connected: what Connect found, else what the last import read, over a reload or a restart. None
 * once either field is typed over.
 */
export const shownFound = ({ found, edited }: Pick<Arr, "found" | "edited">, read: Arr["found"] | null, source: Source): ImportCheckOutput[Source] =>
  found?.[source] ?? (isEdited({ edited }, source) ? null : (read?.[source] ?? null));

/** What Connect found, and for an app not connected again what the import that waits read. */
export const withRead = (found: Arr["found"], read: Arr["found"]): Arr["found"] =>
  SOURCES.reduce((all: Arr["found"], source) => (all?.[source] ? all : foundWith(all, source, read?.[source] ?? null)), found);

/** `import_run`'s input for the import that waits for a Media path: what a person confirmed, and no address. */
export const goesOnInput = ({ folders, profiles }: Arr): ImportRunInput => ({
  radarr_root_folders: folders.radarr,
  radarr_profiles: profiles.radarr,
  sonarr_root_folders: folders.sonarr,
  sonarr_profiles: profiles.sonarr,
});

export type SavedPath = { id: string; path: string; downloads?: string };

/** The Media paths a Library item has. */
export const entriesOf = (item: Record<string, unknown>): SavedPath[] =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).flatMap((entry: unknown) => {
    const { id, path, download_folder: downloads } = (entry ?? {}) as Record<string, unknown>;
    return typeof id === "string" && typeof path === "string" ? [{ id, path, ...(typeof downloads === "string" && downloads !== "" && { downloads }) }] : [];
  });

/** A root folder of Radarr's or Sonarr's, and the Media path that is the same folder here. */
export type RootFolder = { source: Source; kind: Kind; path: string; titles: number; id: string };

/**
 * The Library with each root folder a Media path: the one it goes to already, else a new one at its own path. A kind
 * no Media path takes goes to the one most of its Titles are in, else the first. `filled`: some are new, for a person to
 * confirm. Once a source's folders were confirmed, one left out stays out. `downloads` fills in each `download_folder`
 * not set.
 */
export function libraryFilled({ found, folders }: Pick<Arr, "found" | "folders">, item: Record<string, unknown>, downloads?: DownloadFolderListOutput): { item: Record<string, unknown>; roots: RootFolder[]; filled: boolean } {
  const saved = entriesOf(item);
  const theirs = SOURCES.flatMap((source) =>
    (found?.[source]?.root_folders ?? []).flatMap(({ path, titles, media_path_id }) => {
      const own = path.replace(/(?<=.)\/+$/, "");
      const to = folders[source][path] ?? media_path_id;
      const at = saved.find((one) => one.id === to) ?? saved.find((one) => one.path === own);
      if (!at && Object.keys(folders[source]).length > 0) return [];
      return [{ source, kind: KIND_OF[source], path, titles, folder: at?.path ?? own }];
    }),
  );
  const names = folderNames(theirs.map((one) => one.folder), saved);
  const roots = theirs.map(({ folder, ...one }) => ({ ...one, id: names.get(folder) ?? "" }));
  const added = [...names].filter(([, id]) => !saved.some((one) => one.id === id)).map(([path, id]) => ({ id, path }));
  const has = Array.isArray(item.media_paths) ? item.media_paths : [];
  const paths = withDownloads([...has, ...added], roots, downloads);
  if (added.length === 0) return paths.every((one, at) => one === has[at]) ? { item, roots, filled: false } : { item: { ...item, media_paths: paths }, roots, filled: true };
  const most = (kind: Kind) => roots.filter((one) => one.kind === kind).sort((a, b) => b.titles - a.titles)[0]?.id;
  // The others wait for a person to say what they take.
  const none = RULE_KINDS.filter((kind) => !paths.some((one) => takes(one, kind)));
  const usual = (kind: Kind) => most(kind) ?? paths[0]?.id;
  const given = paths.map((one) => {
    const own = none.filter((kind) => usual(kind) === one.id);
    return own.length === 0 ? one : own.reduce((to, kind) => kindSwitched(to, kind, true), one);
  });
  return { item: { ...item, media_paths: given.length === 1 ? given.map(withEveryKind) : given }, roots, filled: true };
}

/** Each Media path with a `download_folder`: the one the apps with a root folder there use, else the default. Where two use different ones, it is the person's to pick. */
function withDownloads(paths: Record<string, unknown>[], roots: RootFolder[], downloads?: DownloadFolderListOutput): Record<string, unknown>[] {
  return paths.map((one) => {
    if (one.download_folder || !downloads) return one;
    const used = roots.filter((root) => root.id === one.id).map((root) => downloads[root.source] ?? downloads.default);
    const [folder, ...others] = new Set(used.length > 0 ? used : [downloads.default]);
    return folder && others.length === 0 ? { ...one, download_folder: folder } : one;
  });
}

/** Each new folder's Media path name: its last part, with its parent's before it where two would read the same. */
function folderNames(folders: string[], saved: SavedPath[]): Map<string, string> {
  const names = new Map(saved.map((one) => [one.path, one.id]));
  const taken = new Set(saved.map((one) => one.id));
  for (const folder of folders) {
    if (names.has(folder)) continue;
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

/** What Next confirms: each root folder to its Media path, but for one whose Media path was removed. */
export function foldersConfirmed(roots: RootFolder[], ids: string[]): Arr["folders"] {
  const of = (source: Source) => Object.fromEntries(roots.filter((one) => one.source === source && ids.includes(one.id)).map((one) => [one.path, one.id]));
  return { radarr: of("radarr"), sonarr: of("sonarr") };
}

/** The confirmed root folders once a Media path is removed: an import that still named it would be refused. */
export function foldersWithout(folders: Arr["folders"], id: string): Arr["folders"] {
  const kept = (source: Source) => Object.fromEntries(Object.entries(folders[source]).filter(([, to]) => to !== id));
  return { radarr: kept("radarr"), sonarr: kept("sonarr") };
}

/** What a person typed for each folder Bowerbird cannot see, by `unseenKey`; `out` leaves its files out. */
export type UnseenTyped = Record<string, { path?: string; out?: boolean }>;

export const unseenKey = ({ source, folder }: Pick<UnseenFolder, "source" | "folder">) => `${source} ${folder}`;

/** Whether a folder to confirm has its answer: a folder here, typed or suggested, or that its files are left out. */
export const unseenAnswered = (one: UnseenFolder, typed: UnseenTyped): boolean => unseenAnswers([one], typed).length > 0;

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
export const titlesNotFound = ({ media_paths }: LibraryCompared): number => media_paths.reduce((total, row) => total + row.titles_not_found, 0);

/** Up to `most` posters, films and shows in turn as each list has them. One kind makes up what the other lacks. */
export function posterMix<T>(films: T[], shows: T[], most: number): T[] {
  const ofFilms = Math.min(films.length, Math.max(Math.ceil(most / 2), most - shows.length));
  const [some, others] = [films.slice(0, ofFilms), shows.slice(0, most - ofFilms)];
  return Array.from({ length: Math.max(some.length, others.length) }, (_, at) => [some[at], others[at]]).flat().filter((one) => one !== undefined);
}

/** What the Library holds once the scans and the import ended, a kind it has none of left out; what the scans found while it holds nothing. */
export function broughtIn({ found, films, shows }: { found: number; films: number; shows: number }): string {
  if (films + shows === 0) return `Found ${wholeCountOf(found, "file")}`;
  return `Imported ${[films > 0 && wholeCountOf(films, "film"), shows > 0 && wholeCountOf(shows, "show")].filter(Boolean).join(" · ")}`;
}

/** How far a Media path's scan is; `live` is newer than its own numbers. `value` is absent until it starts, and 0 with no total known. */
export function scanShown(path: Scan & Pick<MediaPathStatus, "progress" | "held">, live?: ScanProgress): Partial<Far> & Pick<Far, "label"> {
  if (scanSucceeded(path)) return { value: 1, total: 1, label: `${SCANNED_LABEL} · ${wholeCountOf(path.last_scan?.files ?? path.held.files, "file")}` };
  if (!path.scanning) return { label: "Queued" };
  const { files, done } = live ?? path.progress ?? { files: 0 };
  if (done === undefined || done === null) return { value: 0, total: 1, label: files > 0 ? `${wholeCountOf(files, "file")} so far` : "Scanning" };
  return scanFar(files, done);
}

/** As `Progress` takes it. */
export type Far = { value: number; total: number; label: string };

/** How far a scan that has listed its folders is. */
export const scanFar = (files: number, done: number): Far => ({ value: done, total: files, label: doneOf(done, files, "file") });

type Scan = Pick<MediaPathStatus, "media_path_id" | "scanning" | "last_scan" | "refused">;

/** Whether a Media path's last scan succeeded. A refusal is kept beside the last good scan. */
export const scanSucceeded = ({ scanning, last_scan, refused }: Scan) => !scanning && !!last_scan && !refused;

/** The scans Scan starts by itself when it opens: never one that ended, well or refused. */
export const scansToStart = (paths: Scan[]): string[] => paths.filter(({ scanning, last_scan, refused }) => !scanning && !last_scan && !refused).map((path) => path.media_path_id);

/** The Media paths Next asks to scan: each refused, and each whose first call failed. */
export const scansToAsk = (paths: Scan[]): { refused: string[]; first: string[] } => ({
  refused: paths.filter((one) => one.refused && !one.scanning).map((one) => one.media_path_id),
  first: scansToStart(paths),
});

/** Whether each Media path asked to scan at `since` has its answer. One queued is not `scanning` yet: it shows its last refusal, or nothing. */
export const scannedSince = (paths: Scan[], since: string): boolean => paths.every(({ scanning, last_scan, refused }) => !scanning && (refused ? refused.at >= since : !!last_scan));

/** Whether every Media path's scan succeeded. One of `saved` not listed yet is waited for; with none at all nothing was scanned. */
export const allScanned = (paths: Scan[], saved: string[] = []) =>
  paths.length > 0 && paths.every(scanSucceeded) && saved.every((id) => paths.some((one) => one.media_path_id === id));
