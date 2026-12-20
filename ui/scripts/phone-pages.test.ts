// pnpm test
// #456: at a phone's width (390 px) the Library with its filters open, the search bar's results, the add dialog,
// the Choosing table, Warnings and every Settings page are no wider than the window, and every control on them
// is inside it. narrow.mjs checks the same on a running instance; this holds it without one. happy-dom draws
// the page; headless Chrome lays it out with style.css.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { OVERFLOW } from "./overflow.mjs";
import { done, load, mount, type Answers, type Page } from "./page.ts";

after(done);

const PHONE = { width: 390, height: 844 };
const BOUNDED = { timeout: 30_000, skip: noChrome };
const AT = "2026-12-14T10:00:00Z";

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { SETTINGS } = await load<{ SETTINGS: { page: string; label: string }[] }>("pages/Settings.tsx");
const { ChoosingTable } = await load<{ ChoosingTable: ComponentType<Record<string, unknown>> }>("choosing.tsx");

const USER = { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true };
const NONE = { items: [], total: 0, next_offset: null };

const card = (id: string, name: string) => ({
  title: { id, kind: "film", name, year: 2019, ids: {}, profile_id: null, locked: false, removed: false, needs_pick: false, tags: [] },
  bytes: 2_000_000_000,
  downloads: [],
  held: true,
  not_found: 0,
  parts_available: 1,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: "1080p",
  unchecked: null,
  upgrading: false,
  want_state: null,
});
const cards = [card("title_a", "Quiet Orchard"), card("title_b", "Copper Harbor"), card("title_c", "The Long and Winding Lantern Road")];

const ids = { tmdb_id: 7, tvdb_id: null, imdb_id: "tt0000001" };
const found = {
  title: {
    kind: "film",
    name: "Harbor Lights",
    year: 2016,
    ids,
    parts: [{ season: null, number: null, name: null, release_dates: {}, running_minutes: 128 }],
    facts: { countries: [], genres: [], keywords: [], original_language: null, show_type: null, studios: [] },
    status: null,
  },
  known: null,
};

const warning = (id: string, name: string, kind: string, answers: string[]) => ({
  answers,
  dismissed: null,
  id,
  kind,
  message: "",
  parts: [],
  paths: [],
  raised_at: AT,
  reason: null,
  title: { id: `title_${id}`, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, name, year: 2019 },
  titles: [],
  want_id: null,
});

const field = (key: string) => ({
  key, shape: "text", nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: "A key.",
});
const group = (key: string, keys: string[]) => ({ ...field(key), shape: "group", fields: keys.map(field) });

const answers: Answers = {
  "/auth/session": { oidc: null, setup: false, password_sign_in: true, by_oidc: false, user: USER },
  system_info: { hard_errors: [], mode: "live", started_at: AT, version: "0.1.0", commit: "unknown" },
  onboarding_get: { media_paths: 3, metadata: null, skipped: false, unfinished: false },
  media_path_list: { held: { bytes: 6_000_000_000, files: 3, titles: 3 }, media_paths: [], tags: [] },
  title_list: {
    all: cards.length,
    items: cards,
    media_paths: [
      { media_path_id: "standup", titles: 1 },
      { media_path_id: "movies", titles: 2 },
    ],
    total: cards.length,
    next_offset: null,
  },
  title_search: (args: Record<string, unknown>) => ({ titles: args.local ? [found] : [] }),
  title_lookup: {
    known: null,
    media_path_choice: null,
    media_paths: [],
    out: [true],
    out_dates: ["2016-03-01"],
    suggested_tags: [],
    tags: [],
    title: { kind: "film", name: "Harbor Lights", year: 2016, ids, parts: [{ season: null, number: null, running_minutes: 128 }] },
  },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: AT, media_paths: [] },
  warning_list: (args: Record<string, unknown>) => {
    const items = [
      warning("warning_gone", "The Paper Lantern", "file_gone", ["want", "remove"]),
      warning("warning_short", "Copper Fields of the Northern Reach", "file_incomplete", []),
    ];
    return args.dismissed === true ? NONE : { items, total: items.length, next_offset: null };
  },
  settings_get: {
    fields: [group("engine", ["engine.languages"]), group("qbittorrent", ["qbittorrent.url"]), group("metadata", ["metadata.films"]), group("auth", ["auth.token_lifetime"]), group("observability", ["observability.level"])],
    values: {},
    origins: {},
  },
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: "x", items: [] }] }),
  config_schema: { fields: {}, kinds: {} },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  adapter_list: { adapters: [] },
  tracker_list: { trackers: [] },
  feed_list: { feeds: [] },
  download_list: { client: "ready", error: null, items: [], total: 0, next_offset: null },
  secret_list: { secrets: [] },
  compare_test: { radarr: null, sonarr: null },
  schedule_list: { schedules: [] },
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: null },
  want_list: { items: [], total: 0, next_offset: null, by_state: [], open: 0 },
  job_list: NONE,
};

type Seen = { width: number; culprits: string[]; controls: number; outside: string[] };

/** OVERFLOW's answer, and each visible control (button, link, field) not wholly inside the window. */
const SEEN = `(() => {
  const overflow = ${OVERFLOW(PHONE.width)};
  const controls = [...document.querySelectorAll("button, a[href], input, select, textarea")].filter((el) => {
    const box = el.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && getComputedStyle(el).visibility !== "hidden";
  });
  const outside = controls
    .filter((el) => { const box = el.getBoundingClientRect(); return box.left < -0.5 || box.right > ${PHONE.width} + 0.5; })
    .map((el) => el.tagName.toLowerCase() + ' "' + (el.getAttribute("aria-label") ?? el.textContent ?? "").trim().slice(0, 40) + '"');
  return { ...overflow, controls: controls.length, outside };
})()`;

async function fits(markup: string, least: number) {
  const seen = await measure<Seen>(markup, PHONE.width, SEEN, { height: PHONE.height, whole: true });
  // The page's width, as narrow.mjs judges it: `culprits` also names decorations that spill on purpose.
  assert.ok(seen.width <= PHONE.width, `${seen.width} px wide: ${seen.culprits.join("; ")}`);
  assert.deepEqual(seen.outside, []);
  assert.ok(seen.controls >= least, `${seen.controls} controls in sight, at least ${least}`);
}

const searchFor = async (page: Page) => page.type(page.find<HTMLInputElement>("Search films and shows", "input"), "harbor lights 2016");

// Mutation: `.toolbar-row` at `nowrap`: the open filters run past the window (the search and add dialog fail too).
test("at 390 px the Library with its filters open fits the window", BOUNDED, async () => {
  const page = await mount(App, "/", answers);
  await page.click(page.find("Filters", "button"));
  await fits(document.body.innerHTML, 10);
});

// Mutation: `.search-panel` at `width: 40rem`: its results start left of the window.
test("at 390 px the search bar's results fit the window", BOUNDED, async () => {
  const page = await mount(App, "/", answers);
  await searchFor(page);
  assert.equal(page.findAll((element) => element.getAttribute("role") === "option").length, 1);
  await fits(document.body.innerHTML, 10);
});

// Mutation: the narrow `.dialog` at `width: 30rem`.
test("at 390 px the add dialog fits the window", BOUNDED, async () => {
  const page = await mount(App, "/", answers);
  await searchFor(page);
  await page.press(page.find<HTMLInputElement>("Search films and shows", "input"), "Enter");
  assert.ok(document.querySelector("[role=dialog]"), "the add dialog is open");
  await fits(document.body.innerHTML, 10);
});

const release = (name: string, level: number) => ({
  indexers: ["juniperbay"],
  info_hashes: [],
  level,
  name,
  on_target: level === 1,
  published_at: AT,
  quality: { audio: "truehd", codec: "h265", hdr: "dolby_vision_hdr10_plus", interlaced: false, modifier: "remux", resolution: "2160p", size: 58_000_000_000, source: "blu_ray", three_d: false },
  rate: "21.4GB/h",
});

// Mutation: the narrow `.stack tr` at `grid-template-columns: 30rem`.
test("at 390 px the Choosing table fits the window", BOUNDED, async () => {
  const choosing = {
    best: "Harbor.Lights.2016.2160p.UHD.BluRay.REMUX.DV.HDR10Plus.HEVC.TrueHD.7.1.Atmos-Fernbrook.Kestrel.Edition",
    choose_at: AT,
    collected: [
      release("Harbor.Lights.2016.2160p.UHD.BluRay.REMUX.DV.HDR10Plus.HEVC.TrueHD.7.1.Atmos-Fernbrook.Kestrel.Edition", 1),
      release("Harbor.Lights.2016.2160p.WEB-DL.DV.HDR10Plus.DDP5.1.Atmos.H.265-Juniper", 2),
    ],
    job_id: "job_1",
    level: 1,
    on_target: true,
    releases: 2,
  };
  const page = await mount(() => createElement("section", null, createElement(ChoosingTable, { choosing, profileId: null })), "/", answers);
  assert.equal(page.findAll((element) => element.matches("table.releases tbody tr")).length, 2);
  await fits(document.body.innerHTML, 0);
});

const POINTS = { full_season: 1000, upscaled: -1000, multilanguage: -500, recorded_from_tv: -300, hdr: 200, dolby_vision: 50, hdr10_plus: 10, dolby_vision_alone: -100, on_target: 1000 };
const quality = { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: 5e9, source: "web_dl" };
const ranked = (name: string, total: number, best: boolean) => ({
  name, indexer_id: "made-up-tracker", level: 1, bytes: 8e9, per_hour: 4e9, quality, ruled_out: null, cause: null, held: false, best, score: { total, parts: [{ point: "on_target", points: total }] },
});
/** What the Tuner reads besides the common answers: the engine's points, one Profile, one Tracker, a film to rank. */
const tuner: Answers = {
  settings_get: {
    fields: [{ ...group("engine", []), fields: [{ ...group("engine.points", Object.keys(POINTS).map((key) => `engine.points.${key}`)) }] }],
    values: { engine: { points: POINTS, min_increase: { film: 100, show: 100 }, languages: ["original"], upgrade_language_when_done: true } },
    origins: {},
  },
  config_schema: { fields: { profile: [{ ...field("tolerance"), default: "25%" }] }, kinds: {} },
  config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "made-up-tracker", errors: [], item: { adapter: "made-up" } }] }] },
  profile_list: {
    new_want_profile_id: "hd", remove_refused: {}, titles: {},
    profiles: [{ id: "hd", origin: "builtin", item: { levels: [{ resolution: "1080p", min: "1GB/h", target: "3GB/h", max: "10GB/h" }] }, levels: [], choose_after: "1h", tolerance: "10%", description: null }],
  },
  tracker_list: { trackers: [{ id: "made-up-tracker", name: "Made Up" }] },
  title_list: { all: 1, items: [{ title: cards[2]!.title }], media_paths: [], next_offset: null, total: 1 },
  release_rank: {
    profile_id: "hd", searched_at: AT, searching: false, saved_best: "Made.Up.HDTV",
    releases: [ranked("The.Long.and.Winding.Lantern.Road.2019.1080p.WEB-DL.DDP5.1.H.264-Juniper", 700, true), ranked("Made.Up.HDTV", 400, false)],
  },
};

// Mutation: the narrow `.settings-side ul` at `nowrap`: the side list runs past the window on every page.
for (const { page: name, label } of SETTINGS) {
  test(`at 390 px Settings > ${label} fits the window`, BOUNDED, async () => {
    const page = await mount(App, `/settings/${name}`, name === "tuner" ? { ...answers, ...tuner } : answers);
    if (name === "tuner") {
      await page.click(page.findAll((element) => element.matches("button.tuner-title-name"))[0]);
      assert.match(page.text(), /Made\.Up\.HDTV/);
    }
    if (name === "warnings") assert.match(page.text(), /The Paper Lantern/);
    await fits(document.body.innerHTML, 10);
  });
}
