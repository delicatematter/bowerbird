// What setup's Download client and Trackers steps offer from Radarr and Sonarr. Kept apart from the page so node --test can import it.
import { SOURCES } from "./compare-connection.ts";
import { CLIENT_KEY, clientIn } from "./download-client.ts";
import { PROWLARR, PROWLARR_KEYS, prowlarrUrl } from "./prowlarr.ts";
import { newTracker } from "./tracker-add.ts";
import { at } from "./tree.ts";
import type { ImportOffers, ImportSource, ListedAdapter, SettingsSaveInput, TrackerOffer } from "./types";

/** The Adapter an offered Tracker takes. */
export const TORZNAB = "torznab";

const nameOf = (source: ImportSource) => SOURCES.find((one) => one.source === source)?.name ?? source;

export const sourcesWords = (from: ImportSource[]) => from.map(nameOf).join(" and ");

/** The download client's settings to fill in; none once one is saved. */
export function clientFilled(offers: ImportOffers | null | undefined, settings: unknown): Record<string, unknown> | undefined {
  const client = offers?.client;
  if (!client || at(settings, `${clientIn(settings)}.url`)) return undefined;
  const { kind, url, username } = client;
  return { ...(kind !== clientIn(settings) && { [CLIENT_KEY]: kind }), [`${kind}.url`]: url, ...(username && { [`${kind}.username`]: username }) };
}

/** A row to add or remove: a Prowlarr, or with `tracker` one site. */
export type OfferRow = { key: string; name: string; url: string; from: ImportSource[]; tracker?: TrackerOffer };

/** Those not added yet and not removed, a Prowlarr first. `saved`: the Trackers' items, and those tested in the form. `kept`: tested on their lines, which stay. */
export function offerRows(offers: ImportOffers | null | undefined, settings: unknown, saved: unknown[], removed: string[], kept: string[] = []): OfferRow[] {
  if (!offers) return [];
  const bare = (url: unknown) => String(url ?? "").replace(/\/+$/, "");
  const held = ({ url, path }: TrackerOffer) => saved.some((item) => bare(at(item, "url")) === url && (at(item, "variables.path") ?? path) === path);
  const { prowlarr, trackers } = offers;
  const rows: OfferRow[] = [
    ...(prowlarr ? [{ key: `prowlarr ${prowlarr.url}`, name: PROWLARR, url: prowlarr.url, from: prowlarr.from }] : []),
    ...trackers.map((tracker) => ({ key: `${tracker.url} ${tracker.path}`, name: tracker.name, url: tracker.url, from: tracker.from, tracker })),
  ];
  return rows.filter(({ key, tracker }) => kept.includes(key) || (!removed.includes(key) && !(tracker ? held(tracker) : prowlarrUrl(settings) !== undefined)));
}

/** What a person typed in a row: its address is the offer's until then, and so is whether it has no key. */
export type OfferTyped = { url?: string; api_key?: string; no_key?: boolean };

/** Many Torznab sites do without a key; a Prowlarr never does. */
export const hasNoKey = ({ tracker }: OfferRow, typed: OfferTyped | undefined) => !!tracker && (typed?.no_key ?? !tracker.has_key);

export const urlOf = (row: OfferRow, typed: OfferTyped | undefined) => (typed?.url ?? row.url).trim();

/** Whether the row can be tested and saved: it has its address, and its key or that it has none. */
export const isComplete = (row: OfferRow, typed: OfferTyped | undefined) => urlOf(row, typed) !== "" && (hasNoKey(row, typed) || !!typed?.api_key);

/** Whether a found line's Connect presses itself: it was found with all it needs, nobody typed in it, and it was not tested yet. */
export const connectsItself = (row: OfferRow, typed: OfferTyped | undefined, tested: boolean) => !tested && typed === undefined && isComplete(row, undefined);

/** The save of a complete row; an offered site becomes the Tracker `id`. */
export function offerSave(row: OfferRow, typed: OfferTyped | undefined, id: string, torznab: ListedAdapter): SettingsSaveInput {
  const url = urlOf(row, typed);
  const secret = row.tracker ? `tracker.${id}.api_key` : PROWLARR_KEYS[1];
  const keyed = !hasNoKey(row, typed);
  const secrets = keyed ? { [secret]: typed?.api_key ?? "" } : {};
  if (!row.tracker) return { values: { [PROWLARR_KEYS[0]]: url, [PROWLARR_KEYS[1]]: secret }, secrets };
  const item = { ...(newTracker(torznab, row.name) as object), url, variables: { path: row.tracker.path }, ...(keyed && { api_key: secret }) };
  return { config: [{ kind: "tracker", id, item }], secrets };
}

/** What setup's Trackers step tested and has not saved: a Tracker by its id, or the Prowlarr. `line`: the found line it is on; without one it came from the form. */
export type Unsaved = { id: string; input: SettingsSaveInput; line?: string; typed?: OfferTyped };

/** The one save of the whole list. */
export const saveOfAll = (list: Unsaved[]): SettingsSaveInput => ({
  values: Object.assign({}, ...list.map(({ input }) => input.values)),
  config: list.flatMap(({ input }) => input.config ?? []),
  secrets: Object.assign({}, ...list.map(({ input }) => input.secrets)),
});

/** `list` with `one`, in place of what had its id or its line. */
export const listedWith = (list: Unsaved[], one: Unsaved): Unsaved[] => [...list.filter(({ id, line }) => id !== one.id && (line === undefined || line !== one.line)), one];
