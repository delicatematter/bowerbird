// pnpm test
// #2939: every list of connections has one Secrets column right after Name. A row names each Secret stored for it,
// one to a line; a row with none has an empty cell; no list says Set or Unset or draws dots.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: true, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: null, ...more }) as Field;
const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;

const connection = (source: string) =>
  field(`compare.${source}`, "group", { fields: [field(`compare.${source}.api_key`, "secret"), field(`compare.${source}.url`, "text")] });
const COMPARE = [field("compare", "group", { fields: [connection("radarr"), connection("sonarr")] })];
const ADAPTER = { id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } };

/** The stored Secrets, each used by one place. */
const secret = (name: string, used_by: object) => ({ name, set: true, used_by: [used_by] });
const SECRETS = [
  secret("compare.sonarr.api_key", { by: "settings", field: "compare.sonarr.api_key" }),
  secret("jellyfin_sink.den.api_key", { by: "jellyfin_sink", id: "den", field: "api_key" }),
  secret("plex_server.den.token", { by: "plex_server", id: "den", field: "token" }),
  secret("tracker.lanternhall.access.api_key", { by: "tracker", id: "lanternhall", field: "site.access.api_key" }),
];

/** Each row's Secrets cell: row key to the names it lists. */
const cells = (page: Page, rows: string): Record<string, string[]> =>
  Object.fromEntries(
    page.findAll((element) => element.matches(rows)).map((row) => {
      const cell = row.querySelector<HTMLElement>('[data-label="Secrets"]');
      assert.ok(cell, `${row.getAttribute("data-item") ?? row.getAttribute("data-connection")} has a Secrets cell`);
      return [row.getAttribute("data-item") ?? (row.getAttribute("data-connection") as string), [...cell.querySelectorAll("code")].map(words)];
    }),
  );
const heads = (page: Page, table: number) => [...page.findAll((element) => element.tagName === "TABLE")[table]!.querySelectorAll("th")].map(words);

const connections: Answers = {
  settings_get: {
    fields: COMPARE,
    values: { compare: { sonarr: { url: "http://sonarr.example:8989", api_key: "compare.sonarr.api_key" }, radarr: { url: "http://radarr.example:7878", api_key: null } } },
    origins: {},
  },
  secret_list: { secrets: SECRETS },
  compare_test: { sonarr: "ready", radarr: null },
  config_list: ({ kind }: { kind: string }) => ({
    kinds: [{ kind, folder: `${kind}s`, items: ["den", "attic"].map((id) => ({ id, errors: [], item: { url: `http://${id}.example/` } })) }],
  }),
  config_schema: { fields: { jellyfin_sink: [], plex_server: [] }, kinds: {} },
  jellyfin_test: { sinks: { den: "ready", attic: "ready" } },
  plex_test: { servers: { den: "ready", attic: "ready" } },
};

test("Compare, Jellyfin and Plex rows name their stored Secrets under the same column; none shows Set or dots", async () => {
  const page = await mount(() => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} }), "/settings/connections", connections);
  assert.deepEqual(cells(page, "[data-connection]"), { sonarr: ["compare.sonarr.api_key"], radarr: [] });
  assert.deepEqual(cells(page, '[data-item^="jellyfin_sink/"]'), { "jellyfin_sink/den": ["jellyfin_sink.den.api_key"], "jellyfin_sink/attic": [] });
  assert.deepEqual(cells(page, '[data-item^="plex_server/"]'), { "plex_server/den": ["plex_server.den.token"], "plex_server/attic": [] });
  assert.deepEqual(heads(page, 0).slice(0, 2), ["Name", "Secrets"]);
  assert.deepEqual(heads(page, 1).slice(0, 2), ["Name", "Secrets"]);
  assert.deepEqual(heads(page, 2).slice(0, 2), ["Name", "Secrets"]);
  assert.doesNotMatch(page.text(), /\bSet\b|\bUnset\b|•/);
});

const trackers = (secrets: object[]): Answers => ({
  adapter_list: { adapters: [ADAPTER] },
  tracker_list: { trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: ADAPTER.rate_limit, seeding: { managed: false }, standing: "none" }] },
  config_list: ({ kind }: { kind: string }) => ({
    kinds: [
      {
        kind,
        folder: "trackers",
        items: kind === "tracker" ? ["lanternhall", "quietarchive"].map((id) => ({ id, errors: [], item: { adapter: "lanternhall", site: { url: ADAPTER.url } } })) : [],
      },
    ],
  }),
  feed_list: { feeds: [] },
  secret_list: { secrets },
});

test("Tracker rows name their stored Secrets right after Name", async () => {
  const page = await mount(Trackers, "/settings/trackers", trackers(SECRETS));
  assert.deepEqual(cells(page, '[data-item^="tracker/"]'), { "tracker/lanternhall": ["tracker.lanternhall.access.api_key"], "tracker/quietarchive": [] });
  assert.deepEqual(heads(page, 0).slice(0, 2), ["Name", "Secrets"]);
  assert.doesNotMatch(page.text(), /\bSet\b|\bUnset\b|•/);
});

test("the Tracker step of Onboarding lists them the same way", async () => {
  const given = {
    ...trackers(SECRETS),
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    config_schema: { fields: { library: [], tracker: [] }, kinds: {} },
    settings_get: { fields: [], values: {}, origins: {} },
    download_list: { client: "off", error: null, items: [], total: 0, next_offset: null },
    import_get: { finished_at: null, error: null },
    token_list: { tokens: [], mcp_url: null },
    onboarding_get: { unfinished: true, trackers: 2 },
  };
  const page = await mount(Onboarding, "/start?step=tracker", given);
  const rows = page.findAll((element) => element.tagName === "TR" && element.querySelector('[data-label="Secrets"]') !== null);
  assert.deepEqual(
    rows.map((row) => [...row.querySelectorAll("code")].map(words)),
    [["tracker.lanternhall.access.api_key"], []],
  );
  assert.deepEqual(heads(page, 0).slice(0, 2), ["Name", "Secrets"]);
});
