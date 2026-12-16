// node --test scripts/
// #1435, #917. The Tracker pages say each script's origin, and for a Config script who saved it and when.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Page, words } from "./page.ts";
import type { ConfigListOutput, ConfigSchemaOutput, FeedListOutput, Field, ListedScript, TrackerListOutput } from "../src/types.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { momentLabel } = await load<{ momentLabel: (rfc3339: string, now: number) => string }>("words.ts");

const SAVED_AT = "2026-12-12T09:30:00Z";
const script = (id: string, origin: ListedScript["origin"], by?: string): ListedScript => ({
  id,
  name: `Site ${id}`,
  origin,
  access: [],
  sign_in: [],
  url: null,
  rate_limit: { calls: "10/m", burst: 5 },
  ...(by && { by: { name: by, removed: false }, saved_at: SAVED_AT }),
});
// One Tracker on each kind of script; the two Config scripts saved by different Callers.
const SCRIPTS = [script("lanternhall", "builtin"), script("quietarchive", "added", "agent-one"), script("paperdocks", "replaces_builtin", "Ada")];
const trackerList: TrackerListOutput = {
  scripts: SCRIPTS,
  trackers: SCRIPTS.map((s) => ({ id: s.id, name: s.name ?? s.id, rate_limit: s.rate_limit, seeding: { managed: false }, standing: "none" })),
};
const configList = (kind: string, ids: string[]): ConfigListOutput => ({
  kinds: [{ kind, folder: `${kind}s`, items: ids.map((id) => ({ id, errors: [], item: kind === "tracker" ? { script: id } : { source: "" } })) }],
});
const SCRIPT_FIELD: Field = {
  key: "script", shape: "text", nullable: false, required: true, default: null, choices: [], fields: [], item: null, locked: null, restarts: null,
  expects: "text", description: null, example: null, maximum: null, minimum: null, pattern: null,
};
const answers = {
  tracker_list: trackerList,
  config_list: ({ kind }: Record<string, unknown>) =>
    configList(String(kind), { tracker: ["lanternhall", "quietarchive", "paperdocks"], tracker_script: ["quietarchive", "paperdocks"] }[String(kind)] ?? []),
  feed_list: { feeds: [] } satisfies FeedListOutput,
  config_schema: { fields: { tracker: [SCRIPT_FIELD] }, kinds: {} } satisfies ConfigSchemaOutput,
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

test("the Tracker list marks an added script and a replacing one, and a built-in one not at all", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.doesNotMatch(words(item(page, "tracker/lanternhall")), /Added|Replaces built-in|Built in/);
  assert.match(words(item(page, "tracker/quietarchive")), /quietarchive Added/);
  assert.match(words(item(page, "tracker/paperdocks")), /paperdocks Replaces built-in/);
});

test("the list's Scripts say each Config script's word, who saved it and when", async () => {
  const page = await mount(Trackers, "/settings/trackers", answers);
  assert.deepEqual(parts(item(page, "tracker_script/quietarchive")), ["Site quietarchive", "Added", saver("agent-one"), "Remove"]);
  assert.deepEqual(parts(item(page, "tracker_script/paperdocks")), ["Site paperdocks", "Replaces built-in", saver("Ada"), "Reset"]);
  assert.equal(page.findAll((e) => e.dataset.item === "tracker_script/lanternhall").length, 0, "a built-in script is no Config item");
});

test("a Tracker's page says its script's word, and for a Config script who saved it and when", async () => {
  const origin = async (id: string) => {
    const page = await mount(() => createElement(TrackerPage, { id }), `/settings/trackers/${id}`, answers);
    const [line] = page.findAll((e) => e.classList.contains("tracker-script-origin"));
    assert.ok(line, `${id}: the script's origin is drawn`);
    return parts(line);
  };
  assert.deepEqual(await origin("lanternhall"), ["Built in"]);
  assert.deepEqual(await origin("quietarchive"), ["Added", saver("agent-one")]);
  assert.deepEqual(await origin("paperdocks"), ["Replaces built-in", saver("Ada")]);
});

// #1810. Mutation: the origin dropped from the script row: this fails.
test("a Tracker's script origin sits on the script key's own row", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "quietarchive" }), "/settings/trackers/quietarchive", answers);
  const [row] = page.findAll((e) => e.dataset.key === "script");
  assert.ok(row, "the script key is drawn");
  assert.match(words(row), /^script.*Added/);
});
