// What setup's last step but one offers from Radarr and Sonarr. Kept apart from the page so node --test can import it.
import { SOURCES } from "./compare-connection.ts";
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
  const client = offers?.qbittorrent;
  if (!client || at(settings, "qbittorrent.url")) return undefined;
  return { "qbittorrent.url": client.url, ...(client.username && { "qbittorrent.username": client.username }) };
}

/** A row to add or dismiss: a Prowlarr, or with `tracker` one site. */
export type OfferRow = { key: string; name: string; url: string; from: ImportSource[]; tracker?: TrackerOffer };

/** Those not added yet and not dismissed, a Prowlarr first. `saved`: the Trackers' items. */
export function offerRows(offers: ImportOffers | null | undefined, settings: unknown, saved: unknown[], dismissed: string[]): OfferRow[] {
  if (!offers) return [];
  const bare = (url: unknown) => String(url ?? "").replace(/\/+$/, "");
  const held = ({ url, path }: TrackerOffer) => saved.some((item) => bare(at(item, "url")) === url && (at(item, "variables.path") ?? path) === path);
  const { prowlarr, trackers } = offers;
  const rows: OfferRow[] = [
    ...(prowlarr && prowlarrUrl(settings) === undefined ? [{ key: `prowlarr ${prowlarr.url}`, name: PROWLARR, url: prowlarr.url, from: prowlarr.from }] : []),
    ...trackers.filter((one) => !held(one)).map((tracker) => ({ key: `${tracker.url} ${tracker.path}`, name: tracker.name, url: tracker.url, from: tracker.from, tracker })),
  ];
  return rows.filter(({ key }) => !dismissed.includes(key));
}

/** What a person typed in a row: its address is the offer's until then. */
export type OfferTyped = { url?: string; api_key?: string };

/** Many Torznab sites do without a key. */
export const needsKey = ({ tracker }: OfferRow) => tracker?.has_key ?? true;

const urlOf = (row: OfferRow, typed: OfferTyped | undefined) => (typed?.url ?? row.url).trim();

/** Whether Next saves the row: one that lacks its key is left out. */
export const isComplete = (row: OfferRow, typed: OfferTyped | undefined) => urlOf(row, typed) !== "" && (!needsKey(row) || !!typed?.api_key);

/** The save of a complete row; an offered site becomes the Tracker `id`. */
export function offerSave(row: OfferRow, typed: OfferTyped | undefined, id: string, torznab: ListedAdapter): SettingsSaveInput {
  const url = urlOf(row, typed);
  const secret = row.tracker ? `tracker.${id}.api_key` : PROWLARR_KEYS[1];
  const secrets = needsKey(row) ? { [secret]: typed?.api_key ?? "" } : {};
  if (!row.tracker) return { values: { [PROWLARR_KEYS[0]]: url, [PROWLARR_KEYS[1]]: secret }, secrets };
  const item = { ...(newTracker(torznab, row.name) as object), url, variables: { path: row.tracker.path }, ...(needsKey(row) && { api_key: secret }) };
  return { config: [{ kind: "tracker", id, item }], secrets };
}
