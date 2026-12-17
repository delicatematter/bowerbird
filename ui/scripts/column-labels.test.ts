// pnpm test
// #1946, #2371: a stacked list's columns read the same labels at every width: a header on a desktop, the cell's
// `data-label` on a phone.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import type { Field, ListedAdapter, User } from "../src/types.ts";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;
const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const subpage = (page: string) => () => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} });

const PATHS = [
  { id: "films", path: "/srv/media/films", placement: [{ kind: "film" }] },
  { id: "shows", path: "/srv/media/shows", placement: [] },
];
const HELD = { bytes: 0, files: 0, titles: 0 };
const LIBRARY: Answers = {
  media_path_list: {
    held: HELD,
    media_paths: PATHS.map(({ id, path, placement }) => ({
      media_path_id: id,
      path,
      placement,
      covered_by: [],
      default_for: [],
      takes_untagged: placement.map((rule) => rule.kind),
      effective_methods: ["hardlink"],
      storage: { filesystem: null },
      probe: { found: "hardlink" },
      held: HELD,
    })),
    tags: [],
  },
  config_list: { kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: PATHS } }] }] },
  config_schema: {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
    kinds: {},
  },
  settings_get: { fields: [], values: {}, origins: {} },
};

const connection = (source: string) =>
  field(`compare.${source}`, "group", { fields: [field(`compare.${source}.api_key`, "secret"), field(`compare.${source}.url`, "text")] });
const CONNECTIONS: Answers = {
  settings_get: {
    fields: [field("compare", "group", { fields: [connection("radarr"), connection("sonarr")] })],
    values: { compare: { sonarr: { url: "http://sonarr.example:8989", api_key: "compare.sonarr.api_key" } } },
    origins: {},
  },
  secret_list: { secrets: [{ name: "compare.sonarr.api_key", set: true, used_by: [] }] },
  compare_test: { sonarr: "ready", radarr: null },
  config_list: {
    kinds: [
      {
        kind: "jellyfin_sink",
        folder: "jellyfin_sinks",
        items: ["den", "attic"].map((id) => ({ id, errors: [], item: { url: `http://${id}.example:8096/`, api_key: `jellyfin_sink.${id}.api_key` } })),
      },
    ],
  },
  config_schema: { fields: { jellyfin_sink: [field("url", "text")] }, kinds: {} },
  jellyfin_test: { sinks: { den: "ready", attic: "down" } },
};

const adapter = (id: string, origin: ListedAdapter["origin"]): ListedAdapter => ({
  id,
  name: `Site ${id}`,
  origin,
  access: [],
  sign_in: [],
  url: null,
  rate_limit: { calls: "10/m", burst: 5 },
  ...(origin !== "builtin" && { by: { name: "agent-one", removed: false }, saved_at: "2026-12-12T09:30:00Z" }),
});
const ADAPTERS = [adapter("lanternhall", "builtin"), adapter("quietarchive", "added"), adapter("paperdocks", "replaces_builtin")];
const TRACKERS: Answers = {
  tracker_list: { trackers: ADAPTERS.map((s) => ({ id: s.id, name: s.name, rate_limit: s.rate_limit, seeding: { managed: false }, standing: "none" })) },
  adapter_list: { adapters: ADAPTERS },
  config_list: ({ kind }: Record<string, unknown>) => ({
    kinds: [
      {
        kind,
        folder: `${String(kind)}s`,
        items: ({ tracker: ["lanternhall", "quietarchive", "paperdocks"], adapter: ["quietarchive", "paperdocks"] }[String(kind)] ?? []).map((id) => ({
          id,
          errors: [],
          item: kind === "tracker" ? { adapter: id } : { source: "" },
        })),
      },
    ],
  }),
  feed_list: { feeds: [] },
  config_schema: { fields: { tracker: [field("adapter", "text")] }, kinds: {} },
};

const TRACKER_ROW = ["State", "Adapter", "Seeding", "Feed", "On"];

const PAGES: { name: string; page: ComponentType; address: string; answers: Answers; labels: string[] }[] = [
  { name: "Media paths", page: subpage("library"), address: "/settings/library", answers: LIBRARY, labels: ["Order", "Placement", "Method", "Order", "Placement", "Method"] },
  { name: "Connections", page: subpage("connections"), address: "/settings/connections", answers: CONNECTIONS, labels: ["Address", "State", "State", "State"] },
  { name: "Trackers", page: Trackers, address: "/settings/trackers", answers: TRACKERS, labels: [...TRACKER_ROW, ...TRACKER_ROW, ...TRACKER_ROW, "Origin", "Saved", "Origin", "Saved"] },
];

const WIDTHS = [390, 1024, 1440];

/**
 * Each labeled cell of each `.stack` table: its label, and what a reader sees label it: the shown header above it,
 * or else the text its `::before` draws.
 */
const READ = `(() => [...document.querySelectorAll("table.stack")].flatMap((table) => {
  const heads = [...table.querySelectorAll(":scope > thead th")].filter((th) => th.getBoundingClientRect().width > 0);
  return [...table.querySelectorAll(":scope > tbody > tr > td[data-label]")].map((cell) => {
    const box = cell.getBoundingClientRect();
    const middle = box.left + box.width / 2;
    const head = heads.find((th) => { const at = th.getBoundingClientRect(); return at.left <= middle && middle < at.right; });
    const before = getComputedStyle(cell, "::before").content;
    const drawn = before === "none" || before === "normal" ? "" : before.replace(/^"|"$/g, "");
    return [cell.getAttribute("data-label"), head ? head.textContent.trim() : drawn];
  });
}))()`;

// Mutation: the Compare connection table's `thead` removed: settle() fails each mount, and in Chrome Address and
// State read nothing at 1024 and 1440. The Adapter table's Origin and Saved headers swapped: both pairs differ.
test("every stacked list's labeled column reads its label at 390, 1024 and 1440", async (t) => {
  const bodies: string[] = [];
  for (const { name, page, address, answers, labels } of PAGES) {
    await mount(page, address, answers);
    const labeled = [...document.querySelectorAll("table.stack td[data-label]")].map((cell) => cell.getAttribute("data-label"));
    assert.deepEqual(labeled, labels, name);
    bodies.push(document.body.innerHTML);
  }
  if (noChrome) return t.skip(noChrome);
  const seen = await measureAll<[string, string][][]>(bodies.flatMap((body) => WIDTHS.map((width) => ({ body, width, expression: READ }))));
  const expected = PAGES.flatMap(({ labels }) => WIDTHS.map(() => labels.map((label) => [label, label])));
  assert.deepEqual(seen, expected);
});
