// pnpm check
// BEHAVIORS.md 8.12: setup's Download client and Trackers steps start with what Radarr and Sonarr use.
import assert from "node:assert/strict";
import { test } from "node:test";
import { clientFilled, connectsItself, directRows, isComplete, listedWith, offerRows, offerSave, otherRows, saveOfAll, unsavedTrackers, type OfferTyped, type Unsaved } from "../src/import-offers.ts";
import { PICKED_PROWLARR, prowlarrTyped } from "../src/prowlarr.ts";
import type { ImportOffers, ListedAdapter, NamedDirectSite } from "../src/types.ts";

const OFFERS: ImportOffers = {
  client: { kind: "qbittorrent", url: "http://qbittorrent:8080", username: "someone", from: ["radarr", "sonarr"] },
  prowlarr: { url: "http://prowlarr:9696", from: ["radarr"] },
  trackers: [
    { name: "Quay", url: "https://quay.example/torznab", path: "api", has_key: true, here: false, from: ["radarr"] },
    { name: "Lantern", url: "https://lantern.example", path: "feed", has_key: false, here: false, from: ["sonarr"] },
  ],
  direct: [{ name: "Harbor", adapter: "unit3d", url: "https://harbor.example", here: false, from: ["radarr", "sonarr"] }],
  left_out: [],
};
const UNIT3D = {
  id: "unit3d",
  name: "UNIT3D",
  url: null,
  variables: [
    { name: "api_key", label: "API Key", secret: true },
    { name: "rss_key", label: "RSS Key", secret: true },
    { name: "show_categories", label: "Show Categories", default: "2" },
  ],
} as unknown as ListedAdapter;
const TORZNAB = { id: "torznab", url: null, variables: [{ name: "api_key", label: "API Key", secret: true, optional: true }] } as unknown as ListedAdapter;
const ALL = [TORZNAB, UNIT3D];

test("the client's address and user name are filled in, until one is saved", () => {
  const url = { "qbittorrent.url": "http://qbittorrent:8080" };
  assert.deepEqual(clientFilled(OFFERS, {}), { ...url, "qbittorrent.username": "someone" });
  assert.deepEqual(clientFilled({ ...OFFERS, client: { ...OFFERS.client!, username: null } }, {}), url);
  const other = { ...OFFERS, client: { ...OFFERS.client!, kind: "transmission" as const, url: "http://transmission:9091" } };
  assert.deepEqual(clientFilled(other, {}), { "downloads.client": "transmission", "transmission.url": "http://transmission:9091", "transmission.username": "someone" });
  // Deluge signs in with a password alone.
  const deluge = { ...OFFERS, client: { ...OFFERS.client!, kind: "deluge" as const, url: "http://deluge:8112", username: null } };
  assert.deepEqual(clientFilled(deluge, {}), { "downloads.client": "deluge", "deluge.url": "http://deluge:8112" });
  const rtorrent = { ...OFFERS, client: { ...OFFERS.client!, kind: "rtorrent" as const, url: "http://rtorrent:8000/RPC2", username: "me" } };
  assert.deepEqual(clientFilled(rtorrent, {}), { "downloads.client": "rtorrent", "rtorrent.url": "http://rtorrent:8000/RPC2", "rtorrent.username": "me" });
  for (const offers of [OFFERS, other, deluge, rtorrent]) assert.equal(clientFilled(offers, { qbittorrent: { url: "http://mine:8080" } }), undefined);
  for (const none of [undefined, null, { ...OFFERS, client: null }]) assert.equal(clientFilled(none, {}), undefined);
});

test("an offer goes once a tracker reads it or it is removed, but stays on the page that added it", () => {
  const names = (settings: unknown, offers = OFFERS, removed: string[] = []) => offerRows(offers, settings, ALL, removed).map(({ name }) => name);
  assert.deepEqual(names({}), ["Prowlarr", "Quay", "Lantern", "Harbor"]);
  assert.deepEqual(names({ prowlarr: { url: "http://other:9696" } }), ["Quay", "Lantern", "Harbor"]);
  const [quay, lantern] = OFFERS.trackers;
  const here = { ...OFFERS, trackers: [{ ...quay, here: true }, lantern], direct: [{ ...OFFERS.direct[0], here: true }] };
  assert.deepEqual(names({}, here), ["Prowlarr", "Lantern"]);
  assert.deepEqual(offerRows(OFFERS, {}, [], []).map(({ name }) => name), ["Prowlarr"], "no Adapter to read them");
  const read = { name: "Harbor", left_out: "tracker" as const, tracker: "Cedar" };
  assert.deepEqual(otherRows([], [read], [], ["Cedar"]), [read]);
  assert.deepEqual(otherRows([], [read], [], []), [{ ...read, left_out: null }], "Cedar was deleted since");
  const keys = offerRows(OFFERS, {}, ALL, []).map(({ key }) => key);
  assert.deepEqual(names({}, OFFERS, [keys[0], keys[1], keys[3]]), ["Lantern"]);
  const added = offerRows(here, { prowlarr: { url: "http://other:9696" } }, ALL, keys, [keys[0], keys[1]]);
  assert.deepEqual(added.map(({ name }) => name), ["Prowlarr", "Quay"]);
  // One site's own Adapter has its address.
  const own = { ...UNIT3D, url: "https://api.harbor.example/" };
  assert.equal(offerRows(OFFERS, {}, [own], []).at(-1)?.url, own.url);
  assert.deepEqual(offerRows(null, {}, ALL, []), []);
});

test("a found line is complete with its key, or once it says it has none, and keeps its address as typed", () => {
  const [prowlarr, quay, lantern, harbor] = offerRows(OFFERS, {}, ALL, []);
  const cases: [string, typeof quay, OfferTyped | undefined, boolean][] = [
    ["nothing typed", quay, undefined, false],
    ["only an address", quay, { url: "https://other.example" }, false],
    ["a key", quay, { keys: { api_key: "k" } }, true],
    ["a key and no address", quay, { url: " ", keys: { api_key: "k" } }, false],
    ["no key, said by hand", quay, { no_key: true }, true],
    ["one key of two", harbor, { keys: { api_key: "k" } }, false],
    ["both keys", harbor, { keys: { api_key: "k", rss_key: "r" } }, true],
    ["Prowlarr without its key", prowlarr, { no_key: true }, false],
    ["a site listed with no key", lantern, undefined, true],
    ["one that has a key after all", lantern, { no_key: false }, false],
  ];
  for (const [name, row, typed, saved] of cases) assert.equal(isComplete(row, typed), saved, name);
  assert.deepEqual(offerSave(prowlarr, { url: "http://other:9696 ", keys: { api_key: "k" } }, ""), {
    values: { "prowlarr.url": "http://other:9696", "prowlarr.api_key": "prowlarr.api_key" },
    secrets: { "prowlarr.api_key": "k" },
  });
  const common = { adapter: "torznab", name: "Quay", url: "https://quay.example/torznab", variables: { path: "api" } };
  assert.deepEqual(offerSave(quay, { keys: { api_key: "k" } }, "quay"), {
    config: [{ kind: "tracker", id: "quay", item: { ...common, api_key: "tracker.quay.api_key" } }],
    secrets: { "tracker.quay.api_key": "k" },
  });
  assert.deepEqual(offerSave(harbor, { keys: { api_key: "k", rss_key: "r" } }, "harbor"), {
    config: [{ kind: "tracker", id: "harbor", item: { adapter: "unit3d", name: "Harbor", url: "https://harbor.example", api_key: "tracker.harbor.api_key", rss_key: "tracker.harbor.rss_key" } }],
    secrets: { "tracker.harbor.api_key": "k", "tracker.harbor.rss_key": "r" },
  });
  assert.deepEqual(offerSave(quay, { keys: {}, no_key: true }, "quay"), { config: [{ kind: "tracker", id: "quay", item: common }], secrets: {} });
  assert.deepEqual(offerSave(lantern, undefined, "lantern"), {
    config: [{ kind: "tracker", id: "lantern", item: { ...common, name: "Lantern", url: "https://lantern.example", variables: { path: "feed" } } }],
    secrets: {},
  });
});

test("a found line connects by itself while it has all it needs as found, and never once typed in or tested", () => {
  const [prowlarr, quay, lantern, harbor] = offerRows(OFFERS, {}, ALL, []);
  const cases: [string, typeof quay, OfferTyped | undefined, boolean, boolean][] = [
    ["a site with no key", lantern, undefined, false, true],
    ["a site whose key is to type", quay, undefined, false, false],
    ["a site read by its own Adapter", harbor, undefined, false, false],
    ["a Prowlarr, whose key is to type", prowlarr, undefined, false, false],
    ["its key was typed", quay, { keys: { api_key: "k" } }, false, false],
    ["its address was changed", lantern, { url: "https://other.example" }, false, false],
    ["tested, whatever it answered", lantern, undefined, true, false],
  ];
  for (const [name, row, typed, saved, itself] of cases) assert.equal(connectsItself(row, typed, saved), itself, name);
});

test("one save takes the whole list, and what is tested again replaces itself", () => {
  const [prowlarr, quay, lantern] = offerRows(OFFERS, {}, ALL, []);
  const tested = (row: typeof quay, id: string, api_key?: string) => ({ id, line: row.key, input: offerSave(row, api_key ? { keys: { api_key } } : undefined, id) });
  const all = [tested(prowlarr, PICKED_PROWLARR, "p"), tested(quay, "quay", "wrong"), tested(lantern, "lantern"), tested(quay, "quay", "k")].reduce(listedWith, [] as Unsaved[]);
  const save = saveOfAll(all);
  assert.deepEqual(save.config?.map(({ id }) => id), ["lantern", "quay"]);
  assert.deepEqual(save.secrets, { "prowlarr.api_key": "p", "tracker.quay.api_key": "k" });
  assert.deepEqual(save.values, { "prowlarr.url": prowlarr.url, "prowlarr.api_key": "prowlarr.api_key" });
  assert.deepEqual(prowlarrTyped(save), { url: prowlarr.url, api_key: "p" });
  const other = { id: PICKED_PROWLARR, input: {} };
  assert.deepEqual(listedWith(all, other).filter(({ id }) => id === PICKED_PROWLARR), [other], "one Prowlarr, from a line or the form");
});

test("each site of Prowlarr is drawn once, with an Adapter here or without", () => {
  const site = (prowlarr: number, name: string): NamedDirectSite => ({ prowlarr, name, search_for: [], direct: { adapter: "unit3d", url: "https://harbor.example/" } });
  const sites = [site(1, "Harbor"), site(2, "Harbor again")];
  const lantern = { name: "Lantern", url: null, left_out: null };
  assert.deepEqual(directRows(sites, [UNIT3D]).map(({ name }) => name), ["Harbor", "Harbor again"]);
  assert.deepEqual(otherRows(sites, [lantern], [UNIT3D], []), [lantern]);
  assert.deepEqual(directRows(sites, [TORZNAB]), []);
  assert.deepEqual(otherRows(sites, [lantern], [TORZNAB], []).map(({ name }) => name), ["Harbor", "Harbor again", "Lantern"], "no Adapter to read them");
});

test("Prowlarr's list counts what Next would save, and each line still to connect", () => {
  const rows = offerRows(OFFERS, {}, ALL, []);
  const [prowlarr, quay, , harbor] = rows;
  const list: Unsaved[] = [
    { id: PICKED_PROWLARR, line: prowlarr.key, input: offerSave(prowlarr, { keys: { api_key: "p" } }, "") },
    { id: "quay", line: quay.key, input: offerSave(quay, { url: "https://quay.example/other", keys: { api_key: "k" } }, "quay") },
    { id: "buoy", input: { config: [{ kind: "tracker", id: "buoy", item: { adapter: "rss", url: "https://buoy.example/" } }], secrets: { "tracker.buoy.feed": "rss?films", "tracker.buoy.key": { prowlarr: 4 } } } },
  ];
  const { trackers, secrets } = unsavedTrackers(list, rows);
  assert.deepEqual((trackers as { url: string }[]).map(({ url }) => url), ["https://quay.example/other", "https://buoy.example/", "https://lantern.example", harbor.url]);
  assert.deepEqual(secrets, { "tracker.quay.api_key": "k", "tracker.buoy.feed": "rss?films" });
  const saved = unsavedTrackers(list.map((one) => ({ ...one, saved: true })), rows);
  assert.deepEqual((saved.trackers as { url: string }[]).map(({ url }) => url), ["https://lantern.example", harbor.url], "a saved one is not counted twice, nor as still to connect");
});
