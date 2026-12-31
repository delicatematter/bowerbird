// pnpm check
// BEHAVIORS.md 8.12: setup's Download client and Trackers steps start with what Radarr and Sonarr use.
import assert from "node:assert/strict";
import { test } from "node:test";
import { clientFilled, connectsItself, isComplete, listedWith, offerRows, offerSave, saveOfAll, type OfferTyped, type Unsaved } from "../src/import-offers.ts";
import { PICKED_PROWLARR, prowlarrTyped } from "../src/prowlarr.ts";
import type { ImportOffers, ListedAdapter } from "../src/types.ts";

const OFFERS: ImportOffers = {
  client: { kind: "qbittorrent", url: "http://qbittorrent:8080", username: "someone", from: ["radarr", "sonarr"] },
  prowlarr: { url: "http://prowlarr:9696", from: ["radarr"] },
  trackers: [
    { name: "Quay", url: "https://quay.example/torznab", path: "api", has_key: true, from: ["radarr"] },
    { name: "Lantern", url: "https://lantern.example", path: "feed", has_key: false, from: ["sonarr"] },
  ],
  left_out: [],
};
const TORZNAB = { id: "torznab", url: null, variables: [{ name: "api_key", label: "API Key", secret: true, optional: true }] } as unknown as ListedAdapter;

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

test("an offer goes once it is added or removed, but stays on the page that added it", () => {
  const names = (settings: unknown, saved: unknown[], dismissed: string[] = []) => offerRows(OFFERS, settings, saved, dismissed).map(({ name }) => name);
  assert.deepEqual(names({}, []), ["Prowlarr", "Quay", "Lantern"]);
  assert.deepEqual(names({ prowlarr: { url: "http://other:9696" } }, []), ["Quay", "Lantern"]);
  assert.deepEqual(names({}, [{ url: "https://quay.example/torznab/" }]), ["Prowlarr", "Lantern"]);
  assert.deepEqual(names({}, [{ url: "https://lantern.example", variables: { path: "other" } }]), ["Prowlarr", "Quay", "Lantern"]);
  const [prowlarr, quay] = offerRows(OFFERS, {}, [], []);
  assert.deepEqual(names({}, [], [prowlarr.key, quay.key]), ["Lantern"]);
  const added = offerRows(OFFERS, { prowlarr: { url: "http://other:9696" } }, [{ url: "https://quay.example/torznab" }], [prowlarr.key, quay.key], [prowlarr.key, quay.key]);
  assert.deepEqual(added.map(({ name }) => name), ["Prowlarr", "Quay", "Lantern"]);
  assert.deepEqual(offerRows(null, {}, [], []), []);
});

test("a found line is complete with its key, or once it says it has none, and keeps its address as typed", () => {
  const [prowlarr, quay, lantern] = offerRows(OFFERS, {}, [], []);
  const cases: [string, typeof quay, OfferTyped | undefined, boolean][] = [
    ["nothing typed", quay, undefined, false],
    ["only an address", quay, { url: "https://other.example" }, false],
    ["a key", quay, { api_key: "k" }, true],
    ["a key and no address", quay, { url: " ", api_key: "k" }, false],
    ["no key, said by hand", quay, { no_key: true }, true],
    ["Prowlarr without its key", prowlarr, { no_key: true }, false],
    ["a site listed with no key", lantern, undefined, true],
    ["one that has a key after all", lantern, { no_key: false }, false],
  ];
  for (const [name, row, typed, saved] of cases) assert.equal(isComplete(row, typed), saved, name);
  assert.deepEqual(offerSave(prowlarr, { url: "http://other:9696 ", api_key: "k" }, "", TORZNAB), {
    values: { "prowlarr.url": "http://other:9696", "prowlarr.api_key": "prowlarr.api_key" },
    secrets: { "prowlarr.api_key": "k" },
  });
  const common = { adapter: "torznab", name: "Quay", url: "https://quay.example/torznab", variables: { path: "api" } };
  assert.deepEqual(offerSave(quay, { api_key: "k" }, "quay", TORZNAB), {
    config: [{ kind: "tracker", id: "quay", item: { ...common, api_key: "tracker.quay.api_key" } }],
    secrets: { "tracker.quay.api_key": "k" },
  });
  assert.deepEqual(offerSave(quay, { api_key: "", no_key: true }, "quay", TORZNAB), { config: [{ kind: "tracker", id: "quay", item: common }], secrets: {} });
  assert.deepEqual(offerSave(lantern, undefined, "lantern", TORZNAB), {
    config: [{ kind: "tracker", id: "lantern", item: { ...common, name: "Lantern", url: "https://lantern.example", variables: { path: "feed" } } }],
    secrets: {},
  });
});

test("a found line connects by itself while it has all it needs as found, and never once typed in or tested", () => {
  const [prowlarr, quay, lantern] = offerRows(OFFERS, {}, [], []);
  const cases: [string, typeof quay, OfferTyped | undefined, boolean, boolean][] = [
    ["a site with no key", lantern, undefined, false, true],
    ["a site whose key is to type", quay, undefined, false, false],
    ["a Prowlarr, whose key is to type", prowlarr, undefined, false, false],
    ["its key was typed", quay, { api_key: "k" }, false, false],
    ["its address was changed", lantern, { url: "https://other.example" }, false, false],
    ["tested, whatever it answered", lantern, undefined, true, false],
  ];
  for (const [name, row, typed, saved, itself] of cases) assert.equal(connectsItself(row, typed, saved), itself, name);
});

test("one save takes the whole list, and what is tested again replaces itself", () => {
  const [prowlarr, quay, lantern] = offerRows(OFFERS, {}, [], []);
  const tested = (row: typeof quay, id: string, api_key?: string) => ({ id, line: row.key, input: offerSave(row, api_key ? { api_key } : undefined, id, TORZNAB) });
  const all = [tested(prowlarr, PICKED_PROWLARR, "p"), tested(quay, "quay", "wrong"), tested(lantern, "lantern"), tested(quay, "quay", "k")].reduce(listedWith, [] as Unsaved[]);
  const save = saveOfAll(all);
  assert.deepEqual(save.config?.map(({ id }) => id), ["lantern", "quay"]);
  assert.deepEqual(save.secrets, { "prowlarr.api_key": "p", "tracker.quay.api_key": "k" });
  assert.deepEqual(save.values, { "prowlarr.url": prowlarr.url, "prowlarr.api_key": "prowlarr.api_key" });
  assert.deepEqual(prowlarrTyped(save), { url: prowlarr.url, api_key: "p" });
  const other = { id: PICKED_PROWLARR, input: {} };
  assert.deepEqual(listedWith(all, other).filter(({ id }) => id === PICKED_PROWLARR), [other], "one Prowlarr, from a line or the form");
});
