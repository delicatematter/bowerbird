// pnpm test
// #1435, #917. The Tracker pages say each Adapter's origin, and for a Config one who saved it and when.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Page, words } from "./page.ts";
import type { AdapterListOutput, ConfigListOutput, ConfigSchemaOutput, FeedListOutput, Field, ListedAdapter, TrackerListOutput } from "../src/types.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackersAndAdapters: Adapters } = await load<{ TrackersAndAdapters: ComponentType }>("pages/Adapters.tsx");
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
  used_by: [],
  used_for: [],
  check: { passes: true, total: 0 },
  built_in_changed: false,
  ...(by && { by: { name: by, removed: false }, saved_at: SAVED_AT }),
});
// One Tracker on each origin of Adapter.
const ADAPTERS = [adapter("lanternhall", "builtin"), adapter("quietarchive", "added", "agent-one")];
const trackerList: TrackerListOutput = {
  trackers: ADAPTERS.map((s) => ({ id: s.id, name: s.name ?? s.id, rate_limit: s.rate_limit, seeding: { managed: false }, standing: "none" })),
};
// #1815: an older build's file under a built-in's id, which Config refuses.
const REFUSED = { field: "", message: "lanternhall is built in: save the copy under another id" };
const configList = (kind: string, ids: string[]): ConfigListOutput => ({
  kinds: [
    {
      kind,
      folder: `${kind}s`,
      items: ids.map((id) =>
        kind === "tracker" ? { id, errors: [], item: { adapter: id } } : { id, errors: id === "lanternhall" ? [REFUSED] : [], item: { source: "" } },
      ),
    },
  ],
});
const ADAPTER_FIELD: Field = {
  key: "adapter", shape: "text", nullable: false, required: true, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null,
  expects: "text", description: null, example: null, maximum: null, minimum: null, pattern: null,
};
const answers = {
  tracker_list: trackerList,
  adapter_list: { adapters: ADAPTERS } satisfies AdapterListOutput,
  config_list: ({ kind }: Record<string, unknown>) =>
    configList(String(kind), { tracker: ["lanternhall", "quietarchive"], adapter: ["quietarchive", "lanternhall"] }[String(kind)] ?? []),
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

test("the Tracker list marks an added Adapter, and a built-in one not at all", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.doesNotMatch(words(item(page, "tracker/lanternhall")), /Added|Built in/);
  assert.match(words(item(page, "tracker/quietarchive")), /quietarchive Added/);
});

test("The Adapters on Settings > Trackers say each added Adapter's word, who saved it and when", async () => {
  const page = await mount(Adapters, "/settings/trackers", answers);
  const shown = parts(item(page, "adapter/quietarchive"));
  assert.ok(shown.includes("Added") && shown.includes(saver("agent-one")), String(shown));
});

// #1815. Mutation: the row's Remove given `reset` for a built-in's id: it reads Reset.
test("a refused file under a built-in's id reads Remove, as deleting it brings nothing back", async () => {
  const page = await mount(Adapters, "/settings/trackers", answers);
  item(page, "adapter/lanternhall");
  const row = item(page, "file/lanternhall");
  const labels = [...row.querySelectorAll("button")].map((b) => b.getAttribute("aria-label"));
  assert.ok(labels.some((label) => label?.startsWith("Remove ")), String(labels));
  assert.ok(!parts(row).includes("Built in"), String(parts(row)));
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
