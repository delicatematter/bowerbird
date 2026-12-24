// pnpm check
// BEHAVIORS.md 8.12: setup's last step but one starts with what Radarr and Sonarr use.
import assert from "node:assert/strict";
import { test } from "node:test";
import { askingForKey, clientFilled, offerRows, offeredTracker } from "../src/import-offers.ts";
import type { ImportOffers, ListedAdapter } from "../src/types.ts";

const OFFERS: ImportOffers = {
  qbittorrent: { url: "http://qbittorrent:8080", username: "someone", from: ["radarr", "sonarr"] },
  prowlarr: { url: "http://prowlarr:9696", from: ["radarr"] },
  trackers: [
    { name: "Quay", url: "https://quay.example/torznab", path: "api", has_key: true, from: ["radarr"] },
    { name: "Lantern", url: "https://lantern.example", path: "feed", has_key: false, from: ["sonarr"] },
  ],
};
const TORZNAB = { id: "torznab", url: null, variables: [{ name: "api_key", label: "API Key", secret: true, optional: true }] } as unknown as ListedAdapter;

test("the client's address and user name are filled in, until one is saved", () => {
  const url = { "qbittorrent.url": "http://qbittorrent:8080" };
  assert.deepEqual(clientFilled(OFFERS, {}), { ...url, "qbittorrent.username": "someone" });
  assert.deepEqual(clientFilled({ ...OFFERS, qbittorrent: { ...OFFERS.qbittorrent!, username: null } }, {}), url);
  assert.equal(clientFilled(OFFERS, { qbittorrent: { url: "http://mine:8080" } }), undefined);
  for (const none of [undefined, null, { ...OFFERS, qbittorrent: null }]) assert.equal(clientFilled(none, {}), undefined);
});

test("an offer goes once it is added or dismissed", () => {
  const names = (settings: unknown, saved: unknown[], dismissed: string[] = []) => offerRows(OFFERS, settings, saved, dismissed).map(({ name }) => name);
  assert.deepEqual(names({}, []), ["Prowlarr", "Quay", "Lantern"]);
  assert.deepEqual(names({ prowlarr: { url: "http://other:9696" } }, []), ["Quay", "Lantern"]);
  assert.deepEqual(names({}, [{ url: "https://quay.example/torznab/" }]), ["Prowlarr", "Lantern"]);
  assert.deepEqual(names({}, [{ url: "https://lantern.example", variables: { path: "other" } }]), ["Prowlarr", "Quay", "Lantern"]);
  const [prowlarr, quay] = offerRows(OFFERS, {}, [], []);
  assert.deepEqual(names({}, [], [prowlarr.key, quay.key]), ["Lantern"]);
  assert.deepEqual(offerRows(null, {}, [], []), []);
});

test("an offered Tracker asks for its key only where Radarr or Sonarr has one", () => {
  const [keyed, open] = OFFERS.trackers;
  const common = { adapter: "torznab", name: "Quay", url: "https://quay.example/torznab", variables: { path: "api" } };
  assert.deepEqual(offeredTracker(keyed, TORZNAB), { ...common, api_key: "" });
  assert.deepEqual(offeredTracker(open, TORZNAB), { ...common, name: "Lantern", url: "https://lantern.example", variables: { path: "feed" } });
  assert.equal(askingForKey(TORZNAB).variables[0].optional, false);
});
