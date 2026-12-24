// What setup's last step but one offers from Radarr and Sonarr. Kept apart from the page so node --test can import it.
import { SOURCES } from "./compare-connection.ts";
import { PROWLARR, prowlarrUrl } from "./prowlarr.ts";
import { newTracker } from "./tracker-add.ts";
import { at } from "./tree.ts";
import type { ImportOffers, ImportSource, ListedAdapter, TrackerOffer } from "./types";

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

/** `adapter` asking for the key its Tracker has in Radarr or Sonarr, which many Torznab sites do without. */
export const askingForKey = (adapter: ListedAdapter): ListedAdapter => ({
  ...adapter,
  variables: adapter.variables.map((variable) => (variable.name === "api_key" ? { ...variable, optional: false } : variable)),
});

/** An offered Tracker as a new one, its key left to fill in. */
export const offeredTracker = ({ name, url, path, has_key }: TrackerOffer, adapter: ListedAdapter): unknown => ({
  ...(newTracker(has_key ? askingForKey(adapter) : adapter, name) as object),
  url,
  variables: { path },
});
