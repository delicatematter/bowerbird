// pnpm test
// #1435, #917. The Tracker pages say each Adapter's origin, and for a Config one who saved it and when.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Page, words } from "./page.ts";
import type { AdapterListOutput, ConfigListOutput, ConfigSchemaOutput, FeedListOutput, Field, ListedAdapter, TrackerListOutput } from "../src/types.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { momentLabel } = await load<{ momentLabel: (rfc3339: string, now: number) => string }>("words.ts");

const SAVED_AT = "2026-12-12T09:30:00Z";
const adapter = (id: string, origin: ListedAdapter["origin"], by?: string): ListedAdapter => ({
  id,
  name: `Site ${id}`,
  origin,
  access: [],
  sign_in: [],
  url: null,
  rate_limit: { calls: "10/m", burst: 5 },
  ...(by && { by: { name: by, removed: false }, saved_at: SAVED_AT }),
});
// One Tracker on each origin of Adapter; the two Config ones saved by different Callers.
const ADAPTERS = [adapter("lanternhall", "builtin"), adapter("quietarchive", "added", "agent-one"), adapter("paperdocks", "replaces_builtin", "Ada")];
const trackerList: TrackerListOutput = {
  trackers: ADAPTERS.map((s) => ({ id: s.id, name: s.name ?? s.id, rate_limit: s.rate_limit, seeding: { managed: false }, standing: "none" })),
};
const configList = (kind: string, ids: string[]): ConfigListOutput => ({
  kinds: [{ kind, folder: `${kind}s`, items: ids.map((id) => ({ id, errors: [], item: kind === "tracker" ? { adapter: id } : { source: "" } })) }],
});
const ADAPTER_FIELD: Field = {
  key: "adapter", shape: "text", nullable: false, required: true, default: null, choices: [], fields: [], item: null, locked: null, restarts: null,
  expects: "text", description: null, example: null, maximum: null, minimum: null, pattern: null,
};
const answers = {
  tracker_list: trackerList,
  adapter_list: { adapters: ADAPTERS } satisfies AdapterListOutput,
  config_list: ({ kind }: Record<string, unknown>) =>
    configList(String(kind), { tracker: ["lanternhall", "quietarchive", "paperdocks"], adapter: ["quietarchive", "paperdocks"] }[String(kind)] ?? []),
  feed_list: { feeds: [] } satisfies FeedListOutput,
  config_schema: { fields: { tracker: [ADAPTER_FIELD] }, kinds: {} } satisfies ConfigSchemaOutput,
};

/** The row marked `data-item="<kind>/<id>"`. */
function item(page: Page, id: string): HTMLElement {
  const [row] = page.findAll((e) => e.dataset.item === id);
  assert.ok(row, `${id} is drawn`);
  return row;
}
/** The text of each child: textContent runs adjacent cells together. */
const parts = (element: Element) => [...element.children].map(words);
/** Who saved it and when, as #1217's page draws it: `agent-1 · 12 Dec`. */
const saver = (name: string) => `${name} · ${momentLabel(SAVED_AT, Date.now())}`;

test("the Tracker list marks an added Adapter and a replacing one, and a built-in one not at all", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.doesNotMatch(words(item(page, "tracker/lanternhall")), /Added|Replaces built-in|Built in/);
  assert.match(words(item(page, "tracker/quietarchive")), /quietarchive Added/);
  assert.match(words(item(page, "tracker/paperdocks")), /paperdocks Replaces built-in/);
});

test("the list's Adapters say each Config Adapter's word, who saved it and when", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.deepEqual(parts(item(page, "adapter/quietarchive")), ["Site quietarchive", "Added", saver("agent-one"), "Remove"]);
  assert.deepEqual(parts(item(page, "adapter/paperdocks")), ["Site paperdocks", "Replaces built-in", saver("Ada"), "Reset"]);
  assert.equal(page.findAll((e) => e.dataset.item === "adapter/lanternhall").length, 0, "a built-in Adapter is no Config item");
});

test("a Tracker's page says its Adapter's word, and for a Config Adapter who saved it and when", async () => {
  const origin = async (id: string) => {
    const page = await mount(() => createElement(TrackerPage, { id }), `/settings/trackers/${id}`, answers);
    const [select] = page.findAll((e) => e.tagName === "SELECT" && e.getAttribute("aria-label") === "adapter") as HTMLSelectElement[];
    assert.ok(select, `${id}: the Adapter is drawn`);
    const picked = select.selectedOptions[0];
    assert.ok(picked, `${id}: its Adapter is picked`);
    return [words(picked), ...page.findAll((e) => e.classList.contains("adapter-saved")).map(words)];
  };
  assert.deepEqual(await origin("lanternhall"), ["Site lanternhall · Built in"]);
  assert.deepEqual(await origin("quietarchive"), ["Site quietarchive · Added", saver("agent-one")]);
  assert.deepEqual(await origin("paperdocks"), ["Site paperdocks · Replaces built-in", saver("Ada")]);
});

// #1810. Mutation: the origin dropped from the adapter row: this fails.
test("a Tracker's Adapter origin sits on the adapter key's own row", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "quietarchive" }), "/settings/trackers/quietarchive", answers);
  const [row] = page.findAll((e) => e.dataset.key === "adapter");
  assert.ok(row, "the adapter key is drawn");
  const select = row.querySelector("select");
  assert.ok(select, "the adapter row holds the select");
  assert.match(words(select.selectedOptions[0] as HTMLElement), /Added/);
});
