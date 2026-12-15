// node --test scripts/
// #1435, #917. The real pages render here from loaded answers, as they draw before any re-read.
import assert from "node:assert/strict";
import { test } from "node:test";
import { createElement, type FunctionComponent } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";
import type { ConfigListOutput, ConfigSchemaOutput, FeedListOutput, ListedScript, TrackerListOutput } from "../src/types.ts";

// The browser globals the pages' modules touch as they load. Nothing here runs an effect.
Object.assign(globalThis, {
  window: globalThis,
  addEventListener: () => {},
  history: { scrollRestoration: "auto", pushState: () => {}, replaceState: () => {} },
  location: { pathname: "/settings/trackers", search: "" },
  localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
});

const vite = await createServer({ configFile: false, logLevel: "error", server: { middlewareMode: true }, appType: "custom" });
const load = (path: string) => vite.ssrLoadModule(path) as Promise<Record<string, unknown>>;
const { remember } = (await load("/src/common.tsx")) as { remember: (key: string, value: unknown) => void };
const { Trackers } = (await load("/src/pages/Trackers.tsx")) as { Trackers: FunctionComponent };
const { TrackerPage } = (await load("/src/pages/TrackerPage.tsx")) as { TrackerPage: FunctionComponent<{ id: string }> };
const { shortTimeLabel } = (await load("/src/words.ts")) as {
  shortTimeLabel: (rfc3339: string, now: number) => string;
};
await vite.close();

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
remember("tracker_list", trackerList);
remember("config_list:tracker", configList("tracker", ["lanternhall", "quietarchive", "paperdocks"]));
remember("config_list:tracker_script", configList("tracker_script", ["quietarchive", "paperdocks"]));
remember("feed_list", { feeds: [] } satisfies FeedListOutput);
remember("config_schema", { fields: { tracker: [] }, kinds: {} } satisfies ConfigSchemaOutput);

const text = (html: string) =>
  html
    .replace(/<[^>]+>/g, " ")
    .replace(/&#x27;/g, "'")
    .replace(/\s+/g, " ")
    .trim();
/** The row marked `data-item="<kind>/<id>"`, as text. */
function itemText(html: string, item: string): string {
  const start = html.lastIndexOf("<", html.indexOf(`data-item="${item}"`));
  assert.ok(html.includes(`data-item="${item}"`), `${item} is drawn`);
  return text(html.slice(start, html.indexOf("</tr>", start)));
}
/** Who saved it and when, as #1217's page draws it: `agent-1 · 12 Dec`. */
const saver = (name: string) => `${name} · ${shortTimeLabel(SAVED_AT, Date.now())}`;

test("the Tracker list marks an added script and a replacing one, and a built-in one not at all", () => {
  const html = renderToStaticMarkup(createElement(Trackers));
  assert.doesNotMatch(itemText(html, "tracker/lanternhall"), /Added|Replaces built-in|Built in/);
  assert.match(itemText(html, "tracker/quietarchive"), /quietarchive Added/);
  assert.match(itemText(html, "tracker/paperdocks"), /paperdocks Replaces built-in/);
});

test("the list's Scripts say each Config script's word, who saved it and when", () => {
  const html = renderToStaticMarkup(createElement(Trackers));
  const added = itemText(html, "tracker_script/quietarchive");
  assert.equal(added, `Site quietarchive Added ${saver("agent-one")} Remove…`);
  const replacing = itemText(html, "tracker_script/paperdocks");
  assert.equal(replacing, `Site paperdocks Replaces built-in ${saver("Ada")} Remove…`);
  assert.equal(html.includes('data-item="tracker_script/lanternhall"'), false, "a built-in script is no Config item");
});

test("a Tracker's page says its script's word, and for a Config script who saved it and when", () => {
  const origin = (id: string) => {
    const html = renderToStaticMarkup(createElement(TrackerPage, { id }));
    assert.ok(html.includes('class="tracker-script-origin"'), `${id}: the script's origin is drawn`);
    const start = html.lastIndexOf("<", html.indexOf('class="tracker-script-origin"'));
    return text(html.slice(start, html.indexOf("</p>", start)));
  };
  assert.equal(origin("lanternhall"), "Built in");
  assert.equal(origin("quietarchive"), `Added ${saver("agent-one")}`);
  assert.equal(origin("paperdocks"), `Replaces built-in ${saver("Ada")}`);
});
