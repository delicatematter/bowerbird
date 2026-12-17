// pnpm test
// #2198: each route draws one h1, the browser title follows it and differs from every other page's, and the header
// marks one link `aria-current="page"`.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { done, load, mount, type Answers, type Page } from "./page.ts";

after(done);

const BOUNDED = { timeout: 60_000 };

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { SETTINGS } = await load<{ SETTINGS: { page: string }[] }>("pages/Settings.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE_ID = "title_wrenfield00000000";
const WANT_ID = "want_wrenfield00000000";

const field = (key: string, shape: Field["shape"]): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text" }) as Field;
const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Wrenfield", needs_pick: false,
  never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2021,
};
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: "2021-06-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part], parts_total: 1, season: null };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = { added_at: AT, id: WANT_ID, matched: true, progress, scope: { selection: "all", specials: false, future: false }, state: "missing", title };
const empty = { items: [], total: 0, next_offset: null };
const user = { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true };

const answers: Answers = {
  "/auth/session": { oidc: null, setup: false, user },
  system_info: { commit: "0123456789abcdef", hard_errors: [], mode: "live", started_at: AT, version: "0.1.0" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  title_list: { all: 0, items: [], media_paths: [], total: 0, next_offset: null },
  title_get: {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
  },
  want_get: { needs_help: [], want: { ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0, missed: [] }, seasons: [season] },
  want_list: { ...empty, by_state: [], open: 0 },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  release_list: { out: true, releases: [], running_release: null, terms: [], unsearched: [] },
  tag_list: { tags: [] },
  refusal_list: { refusals: [], seeding: [] },
  warning_list: empty,
  job_list: empty,
  download_list: { client: "ready", error: null, ...empty },
  event_list: { callers: {}, items: [], next_offset: null, oldest_at: null, total: 0 },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd", item: {}, levels: [], origin: "builtin" }], remove_refused: {}, titles: {} },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: `${String(args.kind)}s`, items: [] }] }),
  config_schema: { fields: { profile: [field("levels", "list")] }, kinds: {} },
  feed_list: { feeds: [] },
  settings_get: { fields: [], values: {}, origins: {} },
  secret_list: { secrets: [] },
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: "http://bowerbird.example/mcp" },
  schedule_list: { schedules: [] },
  sink_list: { sinks: [] },
  compare_list: empty,
};

const ROUTES = [
  "/",
  "/wants",
  "/downloads",
  "/activity",
  ...SETTINGS.map(({ page }) => `/settings/${page}`),
  "/settings/profiles/hd",
  `/titles/${TITLE_ID}`,
  `/wants/${WANT_ID}`,
];

const named = (page: Page) => ({
  headings: page.findAll((element) => element.tagName === "H1").length,
  current: page.findAll((element) => element.matches('.site-header nav a[aria-current="page"]')).length,
  title: document.title,
});

// Mutation: drop `current` from the header's Settings link, or `followPageName` from App.
test("every page draws one h1, its own browser title and one current header link", BOUNDED, async () => {
  const seen = new Map<string, string>();
  for (const route of ROUTES) {
    const { headings, current, title } = named(await mount(App, route, answers));
    assert.equal(headings, 1, `${route}: one h1`);
    assert.equal(current, 1, `${route}: one current header link`);
    assert.match(title, / · Bowerbird$/, `${route}: named`);
    assert.equal(seen.get(title), undefined, `${route} and ${seen.get(title)} are both "${title}"`);
    seen.set(title, route);
  }
});

// Mutation: `NotFound` draws its words as an `Empty` again, or ignores `back`.
test("Not found has an h1 and leads back to the list it was in", BOUNDED, async () => {
  for (const [route, current, title, back] of [
    ["/nowhere", 0, "Not found · Bowerbird", "/"],
    ["/settings/profiles/made-up-none", 1, "Not found · Settings · Bowerbird", "/settings/profiles"],
    ["/settings/trackers/made-up-none", 1, "Not found · Settings · Bowerbird", "/settings/trackers"],
    ["/settings/warnings/warning_wrenfield00000000", 1, "Not found · Settings · Bowerbird", "/settings/warnings"],
    [`/wants/${WANT_ID}`, 1, "Not found · Wants · Bowerbird", "/wants"],
  ] as const) {
    const { want_get: _, ...missing } = answers;
    const page = await mount(App, route, missing);
    assert.deepEqual(named(page), { headings: 1, current, title });
    const links = page.findAll((element) => element.matches(".form-page-back a"));
    assert.deepEqual(links.map((link) => link.getAttribute("href")), [back], route);
  }
});
