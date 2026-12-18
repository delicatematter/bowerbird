// pnpm test
// BEHAVIORS.md 3.8 (#1819): a Tracker's page picks its Adapter from every Adapter, a used one too.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { ConfigSchemaOutput, Field, ListedAdapter } from "../src/types.ts";
import { done, load, mount, words, type Answers } from "./page.ts";

after(done);

const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const SCHEMA = {
  fields: {
    tracker: [
      field("adapter", "text", { required: true }),
      field("site", "group", {
        required: true,
        fields: [
          field("site.url", "text", { required: true }),
          field("site.access", "map", { expects: "keys and values", item: field("", "secret", { expects: "a Secret's name" }) }),
        ],
      }),
    ],
  },
  kinds: {},
} as unknown as ConfigSchemaOutput;

const adapter = (id: string, name: string, origin: ListedAdapter["origin"], access: string[]) =>
  ({ id, name, origin, access, sign_in: [], url: `https://${id}.example/`, rate_limit: { calls: "10/m", burst: 5 }, used_for: [] }) as unknown as ListedAdapter;

// `lanternhall` is used by the other Tracker; `cinderpost` asks for a key the page's Tracker lacks.
const ADAPTERS = [
  adapter("quietarchive", "Quiet Archive", "builtin", ["username", "password"]),
  adapter("lanternhall", "Lantern Hall", "builtin", ["api_key"]),
  adapter("cinderpost", "Cinder Post", "added", ["username", "password", "passkey"]),
];

const ACCESS = { username: "tracker.quietarchive.site.access.username", password: "tracker.quietarchive.site.access.password" };

const answers: Answers = {
  tracker_list: { trackers: [] },
  adapter_list: { adapters: ADAPTERS },
  config_list: ({ kind }: Record<string, unknown>) => ({
    kinds: [
      {
        kind,
        folder: `${kind}s`,
        items:
          kind === "tracker"
            ? [
                { id: "quietarchive", errors: [], item: { adapter: "quietarchive", site: { url: "https://quietarchive.example/", access: ACCESS } } },
                { id: "lanternhall", errors: [], item: { adapter: "lanternhall", site: { url: "https://lanternhall.example/", access: { api_key: "x" } } } },
              ]
            : [],
      },
    ],
  }),
  config_schema: SCHEMA,
  feed_list: { feeds: [] },
  media_path_list: { media_paths: [], tags: [] },
  secret_list: { secrets: [] },
};

const page = () => mount(() => createElement(TrackerPage, { id: "quietarchive" }), "/settings/trackers/quietarchive", answers);

// Mutation: offer only the Adapters no Tracker uses (`offeredAdapters`): this fails.
test("the Site panel's Adapter select lists every Adapter, one another Tracker uses too", async () => {
  const shown = await page();
  const [site] = shown.findAll((e) => e.dataset.section === "site");
  assert.ok(site, "the Site panel is drawn");
  const select = site.querySelector<HTMLSelectElement>('select[aria-label="adapter"]');
  assert.ok(select, "the Site panel holds the Adapter select");
  assert.deepEqual([...select.options].map(words), ["Quiet Archive · Built in", "Lantern Hall · Built in", "Cinder Post · Added"]);
  assert.equal(select.value, "quietarchive");
  assert.equal(shown.findAll((e) => e.dataset.section === "adapter").length, 0, "no Adapter section of its own");
});

// Mutation: a switch writes only `adapter`, leaving `site.access` as it was: this fails.
test("switching shows the new Adapter's Access names, a new one empty and an unread one gone", async () => {
  const shown = await page();
  const names = () => shown.findAll((e) => e.matches(".access-row > code")).map(words);
  assert.deepEqual(names(), ["username", "password"]);
  await shown.choose(shown.find<HTMLSelectElement>("adapter", "select"), "cinderpost");
  assert.deepEqual(names(), ["username", "password", "passkey"]);
  const passkey = shown.find<HTMLInputElement>("site.access.passkey", "input");
  assert.equal(passkey.value, "");
  assert.equal(passkey.className, "", "no Secret is set for it");
  await shown.choose(shown.find<HTMLSelectElement>("adapter", "select"), "lanternhall");
  assert.deepEqual(names(), ["api_key"], "the names it does not read go");
});

// #2617. Mutation: `top` back to true on the new Tracker's page: two Adds and two Cancels.
test("Add Tracker has one Add and one Cancel, as Add Profile has, and an edited Tracker keeps Save at its head", async () => {
  const adding = await mount(() => createElement(TrackerPage, { id: "new" }), "/settings/trackers/new", answers);
  const names = (shown: typeof adding) => shown.findAll((e) => e.tagName === "BUTTON" && ["Add", "Save", "Cancel"].includes(words(e))).map(words);
  assert.deepEqual(names(adding), ["Add", "Cancel"]);
  const editing = await page();
  assert.deepEqual(names(editing), ["Save", "Cancel", "Save", "Cancel"]);
});
