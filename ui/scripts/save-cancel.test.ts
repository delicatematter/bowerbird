// pnpm test
// #1822, statement 9.14: Cancel beside every Save, a Secret is one masked field, a required value is marked.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { act, createElement, type ComponentType } from "react";
import { parseSync } from "vite";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node, inside: Node[]) => void, inside: Node[] = []) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit, inside));
  const here = node as Node;
  if (typeof here.type === "string") visit(here, inside);
  const deeper = here.type === "JSXElement" ? [...inside, here] : inside;
  for (const value of Object.values(here)) walk(value, visit, deeper);
}

const tagOf = (element: Node) => ((element.openingElement as Node).name as Node).name;

/** Every Save on the page has a Cancel beside it, and there is at least one. */
function saveHasCancel(page: Page) {
  const saves = page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save");
  assert.ok(saves.length > 0, "a Save on the page");
  for (const save of saves) {
    const beside = [...(save.parentElement?.children ?? [])].filter((element) => element.tagName === "BUTTON" && element.textContent === "Cancel");
    assert.equal(beside.length, 1, `Cancel beside Save in ${save.parentElement?.outerHTML}`);
  }
}

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { SECRET_MASK } = await load<{ SECRET_MASK: string }>("secret-box.tsx");

test("no file but save-cancel.tsx draws a Save button", () => {
  const faults: string[] = [];
  for (const file of readdirSync(src, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".tsx"))) {
    if (file === "save-cancel.tsx") continue;
    walk(parseSync(file, readFileSync(join(src, file), "utf8")).program, (node, inside) => {
      const text = node.type === "JSXText" || node.type === "Literal" ? String(node.value).trim() : undefined;
      if (text === "Save" && inside.some((element) => tagOf(element) === "button")) faults.push(file);
    });
  }
  assert.deepEqual(faults, []);
});

const FIELDS = [
  field("metadata", "group", { fields: [field("metadata.films", "choice", { choices: ["tmdb", "relay"], default: "relay" }), field("metadata.shows", "choice", { choices: ["skyhook", "relay"], default: "relay" })] }),
  field("relay", "group", { fields: [field("relay.address", "text", { default: "https://relay.example.net" })] }),
  field("tmdb", "group", { fields: [field("tmdb.api_key", "secret", { nullable: true, expects: "a Secret's name" })] }),
  field("tvdb", "group", { fields: [field("tvdb.api_key", "secret", { nullable: true, expects: "a Secret's name" })] }),
];
const ADDRESS = "relay.address";
const HOME = "https://relay.example.net";
const OWN = "https://relay.example.org";

/** The Metadata page: with the Relay switch on it holds the address, with it off the two keys. */
const metadata = (stored: boolean, relayed: boolean) => ({
  settings_get: {
    fields: FIELDS,
    values: { metadata: relayed ? { films: "relay", shows: "relay" } : { films: "tmdb", shows: "skyhook" }, relay: { address: HOME }, tmdb: { api_key: stored ? "tmdb-key" : null }, tvdb: { api_key: null } },
    origins: {},
    restarting: false,
  },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: stored ? [{ name: "tmdb-key", set: true, used_by: [] }] : [] },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const mountMetadata = (stored = true, relayed = false) => mount(() => createElement(SettingsSubpage, { page: "metadata", user: USER, onChanged: () => {} }), "/settings/metadata", metadata(stored, relayed));

const saved = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args);

const key = async (input: HTMLElement, name: string) => {
  await act(async () => input.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
};

test("a changed setting shows Save with Cancel, and Cancel puts it back unsaved", async () => {
  const page = await mountMetadata(true, true);
  assert.equal(page.findAll((element) => element.textContent === "Cancel").length, 0, "nothing to cancel yet");
  await page.type(page.find<HTMLInputElement>(ADDRESS, "input"), OWN);
  saveHasCancel(page);
  await page.click(page.find("Cancel", "button"));
  assert.equal(page.find<HTMLInputElement>(ADDRESS, "input").value, HOME);
  assert.doesNotMatch(page.text(), /changed/);
  assert.deepEqual(saved(), []);
});

test("Escape in a field cancels where Enter saves", async () => {
  const page = await mountMetadata(true, true);
  await page.type(page.find<HTMLInputElement>(ADDRESS, "input"), OWN);
  await key(page.find(ADDRESS, "input"), "Escape");
  assert.equal(page.find<HTMLInputElement>(ADDRESS, "input").value, HOME);
  await page.type(page.find<HTMLInputElement>(ADDRESS, "input"), OWN);
  await key(page.find(ADDRESS, "input"), "Enter");
  assert.deepEqual(saved().map((args) => args.values), [{ [ADDRESS]: OWN }]);
});

test("a stored Secret is one field holding the mask, which a click empties and leaving brings back", async () => {
  const page = await mountMetadata();
  const input = page.find<HTMLInputElement>("tmdb.api_key", "input");
  assert.equal(input.value, SECRET_MASK);
  assert.doesNotMatch(page.text(), /Replace|Remove|Set\b|Unset|Missing/);
  await act(async () => input.dispatchEvent(new FocusEvent("focusin", { bubbles: true })));
  assert.equal(page.find<HTMLInputElement>("tmdb.api_key", "input").value, "");
  await page.leave(page.find("tmdb.api_key", "input"));
  assert.equal(page.find<HTMLInputElement>("tmdb.api_key", "input").value, SECRET_MASK);
  assert.deepEqual(saved(), []);
});

test("a Secret left untouched keeps its value; one typed is sent under its name", async () => {
  const page = await mountMetadata();
  await page.type(page.find<HTMLInputElement>("tvdb.api_key", "input"), "made-up-other");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved()[0]?.secrets, { "tvdb.api_key": "made-up-other" });
  await page.type(page.find<HTMLInputElement>("tmdb.api_key", "input"), "made-up-value");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved()[1]?.secrets, { "tmdb-key": "made-up-value" });
  assert.deepEqual(saved()[1]?.values, {});
});

test("one control clears a stored Secret, and Cancel brings it back", async () => {
  const page = await mountMetadata();
  await page.click(page.find("Remove tmdb.api_key", "button"));
  assert.equal(page.find<HTMLInputElement>("tmdb.api_key", "input").value, "");
  await page.click(page.find("Cancel", "button"));
  assert.equal(page.find<HTMLInputElement>("tmdb.api_key", "input").value, SECRET_MASK);
  await page.click(page.find("Remove tmdb.api_key", "button"));
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved()[0]?.values, { "tmdb.api_key": null });
});

test("a Secret never stored shows no mask", async () => {
  const page = await mountMetadata(false);
  assert.equal(page.find<HTMLInputElement>("tmdb.api_key", "input").placeholder, "");
});

const TRACKER = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" }, rate_limit: { calls: "10/m", burst: 5 } };
const tracker = {
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
  tracker_list: {
    trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
  },
  config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item: TRACKER }] }] },
  config_schema: {
    fields: {
      tracker: [
        field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] }),
        field("searching", "group", { fields: [field("searching.priority", "integer", { default: 25 })] }),
      ],
    },
    kinds: {},
  },
  feed_list: { feeds: [] },
  media_path_list: { media_paths: [], tags: [] },
  settings_save: {
    change: null,
    config: [],
    errors: [{ kind: "tracker", id: "lanternhall", field: "site.url", message: "required" }],
    restarting: false,
    secrets: [],
    settings: [],
  },
};

test("a Tracker's page has Cancel beside both Saves; a required key is marked, an optional one is not", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", tracker);
  saveHasCancel(page);
  assert.equal(page.findAll((element) => element.textContent === "Save").length, 2);
  const marked = (key: string) => !!page.findAll((element) => element.dataset.key === key)[0]?.querySelector(".required-mark");
  assert.equal(marked("site.url"), true);
  assert.equal(marked("searching.priority"), false);
});

test("Save stops at an emptied required text, saying required at the field", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", tracker);
  const input = page.find<HTMLInputElement>("site.url", "input");
  await page.type(input, "");
  const error = () => page.findAll((element) => element.dataset.key === "site.url")[0]?.querySelector(".field-error")?.textContent;
  await page.leave(input);
  assert.equal(error(), "Required");
  await page.click(page.findAll((element) => element.textContent === "Save")[0] as HTMLElement);
  assert.equal(error(), "Required");
  assert.equal(document.activeElement?.getAttribute("aria-label"), "site.url", "focus at the refused field");
});
