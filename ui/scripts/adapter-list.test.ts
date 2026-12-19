// pnpm test
// #1820, #2659. Settings > Trackers, Adapters headline: every Adapter in the same rows, Remove on an added one no Tracker uses.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, type Page, words } from "./page.ts";
import type { AdapterListOutput, ConfigListOutput, ListedAdapter, TrackerListOutput } from "../src/types.ts";

after(done);

const { SETTINGS } = await load<{ SETTINGS: { page: string }[] }>("pages/Settings.tsx");

const { TrackersAndAdapters } = await load<{ TrackersAndAdapters: ComponentType }>("pages/Adapters.tsx");

const adapter = (id: string, origin: ListedAdapter["origin"], more: Partial<ListedAdapter> = {}): ListedAdapter => ({
  id,
  name: `Site ${id}`,
  origin,
  access: [],
  sign_in: [],
  url: null,
  rate_limit: { calls: "10/m", burst: 5 },
  used_by: [],
  used_for: [],
  check: { passes: true, total: 0 },
  built_in_changed: false,
  ...more,
});
const ADAPTERS = [
  adapter("lanternhall", "builtin"),
  adapter("quietarchive", "added", { used_by: ["quiet-one"] }),
  adapter("lanternhall-own", "added", { check: { passes: false, total: 3 }, built_in_changed: true }),
];
const trackerList: TrackerListOutput = {
  trackers: [{ id: "quiet-one", name: "Quiet One", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
};
const configList: ConfigListOutput = {
  kinds: [{ kind: "adapter", folder: "adapters", items: ["quietarchive", "lanternhall-own"].map((id) => ({ id, errors: [], item: { source: "" } })) }],
};
const answers = {
  adapter_list: { adapters: ADAPTERS } satisfies AdapterListOutput,
  tracker_list: trackerList,
  config_list: configList,
};

function row(page: Page, id: string): HTMLElement {
  const [found] = page.findAll((e) => e.dataset.item === `adapter/${id}`);
  assert.ok(found, `${id} is drawn`);
  return found;
}
const cell = (page: Page, id: string, label: string) => {
  const [found] = [...row(page, id).children].filter((e) => (e as HTMLElement).dataset.label === label);
  assert.ok(found, `${id}: ${label}`);
  return words(found);
};
const removes = (page: Page, id: string) => [...row(page, id).querySelectorAll("button")].some((b) => b.getAttribute("aria-label")?.startsWith("Remove "));

// Mutation: Remove shown on a built-in, or on a used one: this fails.
test("a built-in and an added Adapter share the rows; Remove shows only on the added one no Tracker uses", async () => {
  const page = await mount(TrackersAndAdapters, "/settings/trackers", answers);
  const rows = page.findAll((e) => e.tagName === "TR" && !!e.dataset.item?.startsWith("adapter/"));
  assert.equal(new Set(rows.map((e) => e.closest("table"))).size, 1, "one table");
  assert.deepEqual(rows.map((e) => e.dataset.item), ["adapter/lanternhall", "adapter/quietarchive", "adapter/lanternhall-own"]);
  assert.equal(cell(page, "lanternhall", "Origin"), "Built in");
  assert.equal(removes(page, "lanternhall"), false, "a built-in");
  assert.equal(removes(page, "quietarchive"), false, "used by a Tracker");
  assert.equal(removes(page, "lanternhall-own"), true, "added and unused");
  // #2816. Mutation: RemoveItem draws a text button again: this fails.
  assert.equal(row(page, "lanternhall-own").querySelectorAll("button.bin-button").length, 1, "the bin");
});

// Mutation: the Check cell reads `origin`: this fails.
test("Check reads adapter_list's check: Passes, or Fails with its count", async () => {
  const page = await mount(TrackersAndAdapters, "/settings/trackers", answers);
  assert.equal(cell(page, "quietarchive", "Check"), "Passes");
  assert.equal(cell(page, "lanternhall-own", "Check"), "Fails 3");
});

test("Used by names each Tracker, and a changed built-in shows on its copy", async () => {
  const page = await mount(TrackersAndAdapters, "/settings/trackers", answers);
  assert.equal(cell(page, "quietarchive", "Used by"), "Quiet One");
  assert.equal(cell(page, "lanternhall-own", "Origin"), "Added Built-in changed");
  assert.equal(cell(page, "quietarchive", "Origin"), "Added");
});

// #2618, mutation: both columns always drawn: Used by and Saved head an empty column.
test("a column empty for every row is not drawn", async () => {
  const heads = (page: Page) => page.findAll((e) => e.tagName === "TH" && !!e.closest("#adapters")).map(words);
  const none = await mount(TrackersAndAdapters, "/settings/trackers", { ...answers, adapter_list: { adapters: [adapter("lanternhall", "builtin")] } });
  assert.deepEqual(heads(none), ["Name", "Origin", "Check", ""]);
  const used = await mount(TrackersAndAdapters, "/settings/trackers", answers);
  assert.deepEqual(heads(used), ["Name", "Origin", "Used by", "Check", ""]);
  const saved = await mount(TrackersAndAdapters, "/settings/trackers", {
    ...answers,
    adapter_list: { adapters: [adapter("lanternhall", "added", { by: { id: "u", name: "Root" }, saved_at: "2026-12-10T05:43:00Z" })] },
  });
  assert.deepEqual(heads(saved), ["Name", "Origin", "Check", "Saved", ""]);
});

// Mutation: the redirect removed, or the menu entry put back: this fails.
test("the old Adapters address opens the Trackers page at the Adapters headline, and the menu has no entry", async () => {
  const { AdaptersAddress } = await load<{ AdaptersAddress: ComponentType }>("pages/Adapters.tsx");
  const page = await mount(AdaptersAddress, "/settings/adapters", answers);
  assert.equal(page.address(), "/settings/trackers");
  assert.equal(location.hash, "#adapters");
  assert.equal(SETTINGS.some((entry) => entry.page === "adapters"), false);
});
