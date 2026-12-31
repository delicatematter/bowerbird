// What setup's Download client and Trackers steps offer from Radarr and Sonarr. Kept apart from the page so node --test can import it.
import { SOURCES } from "./compare-connection.ts";
import { CLIENT_KEY, clientIn } from "./download-client.ts";
import { PROWLARR, PROWLARR_KEYS, prowlarrUrl } from "./prowlarr.ts";
import { askedKeys, newTracker } from "./tracker-add.ts";
import { at } from "./tree.ts";
import type { ImportOffers, ImportSource, ListedAdapter, NamedDirectSite, OtherSite, ProwlarrTestInput, SettingsSaveInput, TrackerOffer, Variable } from "./types";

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

/** A row to add or remove: a Prowlarr, or one site with the Adapter that reads it. `tracker`: a Torznab site's own. */
export type OfferRow = { key: string; name: string; url: string; from: ImportSource[]; adapter?: ListedAdapter; tracker?: TrackerOffer };

/** Those that no Tracker reads yet and that were not removed, a Prowlarr first. `kept`: tested on their lines, which stay. */
export function offerRows(offers: ImportOffers | null | undefined, settings: unknown, adapters: ListedAdapter[], removed: string[], kept: string[] = []): OfferRow[] {
  if (!offers) return [];
  const { prowlarr, trackers, direct } = offers;
  const readBy = (id: string) => adapters.find((adapter) => adapter.id === id);
  const torznab = readBy(TORZNAB);
  const rows: (OfferRow & { here: boolean })[] = [
    ...(prowlarr ? [{ key: `prowlarr ${prowlarr.url}`, name: PROWLARR, url: prowlarr.url, from: prowlarr.from, here: prowlarrUrl(settings) !== undefined }] : []),
    ...(torznab ? trackers : []).map((tracker) => ({ key: `${tracker.url} ${tracker.path}`, name: tracker.name, url: tracker.url, from: tracker.from, here: tracker.here, adapter: torznab, tracker })),
    ...direct.flatMap(({ name, from, here, ...site }) => {
      const adapter = readBy(site.adapter);
      return adapter ? [{ key: `${site.adapter} ${site.url} ${name}`, name, url: adapter.url ?? site.url, from, here, adapter }] : [];
    }),
  ];
  return rows.filter(({ key, here }) => kept.includes(key) || (!removed.includes(key) && !here));
}

/** A site the Prowlarr tested brings in, which Move to Bowerbird fills the form with. */
export type DirectRow = NamedDirectSite & { adapter: ListedAdapter };

/** Those an Adapter here can read. */
export const directRows = (sites: NamedDirectSite[], adapters: ListedAdapter[]): DirectRow[] =>
  sites.flatMap((site) => {
    const adapter = adapters.find(({ id }) => id === site.direct.adapter);
    return adapter ? [{ ...site, direct: { ...site.direct, url: adapter.url ?? site.direct.url }, adapter }] : [];
  });

/** Those that come through Prowlarr alone, or not at all. `names`: the Trackers of now, as one deleted since reads no site. */
export const otherRows = (sites: NamedDirectSite[], others: OtherSite[], adapters: ListedAdapter[], names: string[]): OtherSite[] => [
  ...sites.filter(({ direct }) => !adapters.some(({ id }) => id === direct.adapter)).map(({ name, direct }) => ({ name, url: direct.url, left_out: null })),
  ...others.map((site) => (site.tracker && !names.includes(site.tracker) ? { ...site, left_out: null } : site)),
];

/** What a person typed in a row: its address is the offer's until then, and so is whether it has no key. */
export type OfferTyped = { url?: string; /** By the name of each. */ keys?: Record<string, string>; no_key?: boolean };

const PROWLARRS_KEY = "api_key";

/** The keys a row has a box for. */
export const keysOf = ({ adapter }: OfferRow): Pick<Variable, "name" | "label" | "help">[] => (adapter ? askedKeys(adapter.variables) : [{ name: PROWLARRS_KEY, label: "API key" }]);

export const keyOf = (typed: OfferTyped | undefined, name: string) => typed?.keys?.[name] ?? "";

/** Many Torznab sites do without a key; no other row does. */
export const hasNoKey = ({ tracker }: OfferRow, typed: OfferTyped | undefined) => !!tracker && (typed?.no_key ?? !tracker.has_key);

export const urlOf = (row: OfferRow, typed: OfferTyped | undefined) => (typed?.url ?? row.url).trim();

/** Whether the row can be tested and saved: it has its address, and its keys or that it has none. */
export const isComplete = (row: OfferRow, typed: OfferTyped | undefined) => urlOf(row, typed) !== "" && (hasNoKey(row, typed) || keysOf(row).every(({ name }) => keyOf(typed, name) !== ""));

/** Whether a found line's Connect presses itself: it was found with all it needs, nobody typed in it, and it was not tested yet. */
export const connectsItself = (row: OfferRow, typed: OfferTyped | undefined, tested: boolean) => !tested && typed === undefined && isComplete(row, undefined);

/** The save of a complete row; an offered site becomes the Tracker `id`. */
export function offerSave(row: OfferRow, typed: OfferTyped | undefined, id: string): SettingsSaveInput {
  const url = urlOf(row, typed);
  if (!row.adapter) {
    const [address, secret] = PROWLARR_KEYS;
    return { values: { [address]: url, [secret]: secret }, secrets: { [secret]: keyOf(typed, PROWLARRS_KEY) } };
  }
  const keys = hasNoKey(row, typed) ? [] : keysOf(row).map(({ name }) => ({ name, secret: `tracker.${id}.${name}` }));
  const item = {
    ...(newTracker(row.adapter, row.name) as object),
    url,
    ...(row.tracker && { variables: { path: row.tracker.path } }),
    ...Object.fromEntries(keys.map(({ name, secret }) => [name, secret])),
  };
  return { config: [{ kind: "tracker", id, item }], secrets: Object.fromEntries(keys.map(({ name, secret }) => [secret, keyOf(typed, name)])) };
}

/** What setup's Trackers step tested and has not saved: a Tracker by its id, or the Prowlarr. `line`: the found line it is on; without one it came from the form. `saved`: a Next saved it, and then could not read the Prowlarr. */
export type Unsaved = { id: string; input: SettingsSaveInput; line?: string; typed?: OfferTyped; saved?: boolean };

/** The one save of the whole list. */
export const saveOfAll = (list: Unsaved[]): SettingsSaveInput => ({
  values: Object.assign({}, ...list.map(({ input }) => input.values)),
  config: list.flatMap(({ input }) => input.config ?? []),
  secrets: Object.assign({}, ...list.map(({ input }) => input.secrets)),
});

/** `list` with `one`, in place of what had its id or its line. */
export const listedWith = (list: Unsaved[], one: Unsaved): Unsaved[] => [...list.filter(({ id, line }) => id !== one.id && (line === undefined || line !== one.line)), one];

/** What `prowlarr_test` counts as saved: the Trackers of `list`, and each line that Next still waits for as it was found. */
export function unsavedTrackers(list: Unsaved[], rows: OfferRow[]): Pick<ProwlarrTestInput, "trackers" | "secrets"> {
  const waiting = rows.filter(({ key, adapter }) => adapter && !list.some(({ line }) => line === key));
  const { config, secrets } = saveOfAll([...list.filter((one) => !one.saved), ...waiting.map((row, n) => ({ id: "", input: offerSave(row, undefined, `line-${n}`) }))]);
  return {
    trackers: config?.map(({ item }) => item),
    secrets: Object.fromEntries(Object.entries(secrets ?? {}).filter((one): one is [string, string] => typeof one[1] === "string" && one[1] !== "" && one[0].startsWith("tracker."))),
  };
}
