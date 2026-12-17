// pnpm test
// #2051: forced colors drop backgrounds, gradients and shadows, which drew every bar. Each part of a bar
// carries a `data-mark`, and style.css redraws each mark in system colors under `forced-colors`, by shape.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const { Profiles } = await load<{ Profiles: ComponentType }>("pages/Profiles.tsx");
const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const SYSTEM_COLORS = /\b(Canvas|CanvasText|GrayText|Highlight|HighlightText|transparent)\b/g;

/** Each mark's declarations inside `@media (forced-colors: active)`, comments and `!important` gone. */
function forcedRules(): Map<string, string> {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const start = css.indexOf("@media (forced-colors: active)");
  assert.ok(start >= 0, "style.css has a forced-colors block");
  let depth = 0;
  let end = css.indexOf("{", start);
  for (let at = end; at < css.length; at++) {
    if (css[at] === "{") depth++;
    if (css[at] === "}" && --depth === 0) {
      end = at;
      break;
    }
  }
  const block = css.slice(css.indexOf("{", start) + 1, end);
  const rules = new Map<string, string>();
  for (const [, selectors, body] of block.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const [, mark] of selectors.matchAll(/\[data-mark="([\w-]+)"\]/g)) {
      rules.set(mark, ((rules.get(mark) ?? "") + body).replace(/!important/g, "").replace(/\s+/g, " ").trim());
    }
  }
  return rules;
}

const now = new Date().toISOString();
const download = (progress: number, state = "downloading") => ({
  bytes: 4e9, bytes_done: 4e9 * progress, bytes_downloaded: null, bytes_per_second: null, bytes_uploaded: null,
  client_download_id: `d${progress}`, leechers: null, message: null, part_ids: ["p1", "p2"], progress, ratio: null,
  reported_at: now, reported_state: null, seconds_left: null, seeders: null, seeding: null, seeding_since: null, state,
  upload_bytes_per_second: null,
});

const summary = (id: string, kind: "film" | "show", out: number, held: number, more: Record<string, unknown> = {}) => ({
  title: {
    id, kind, name: id, year: 2019, ids: { tmdb_id: null, imdb_id: null, tvdb_id: null }, profile_id: null,
    never_upgrade: false, removed: false, needs_pick: false, tags: [],
  },
  bytes: 2e9, downloads: [], held: true, not_found: 0, parts_available: held, parts_missing: out - held, parts_needs_help: 0,
  parts_out: out, parts_out_all: out, parts_processing: 0, parts_unreleased: 0, resolution: "1080p", unchecked: null,
  upgrading: false, want_state: "missing", ...more,
});

const library: Answers = {
  title_list: {
    all: 2, total: 2, next_offset: null, media_paths: [],
    items: [
      // Frames: held, fetching and wanted.
      summary("title_frames", "show", 12, 7, { downloads: [download(0.4)], want_state: "downloading" }),
      // Past MAX_FRAMES: the plain bar, held and fetching.
      summary("title_bar", "show", 120, 70, { downloads: [download(0.5)], want_state: "downloading" }),
      // Frames with nothing wanted: empty.
      summary("title_empty", "show", 6, 2, { want_state: null }),
    ],
  },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
};

const level = (min: string | null, target: string | null, max: string | null) => ({
  resolution: "1080p",
  two_hours: { min, target, max, on_target_min: null, on_target_max: null },
});

const profiles: Answers = {
  profile_list: {
    profiles: [{ id: "made-up-hd", origin: "builtin", levels: [level("4GB", "10GB", "20GB")], item: { levels: [] }, choose_after: "1h", tolerance: "20%", description: null }],
    new_want_profile_id: "made-up-hd",
    titles: {},
    remove_refused: {},
  },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [] }] },
};

const want = (id: string) => ({
  added_at: now, best_seen: [], choosing: [], id, last_attempt: null, matched: true, missed: [], not_searched: null, picked: [],
  progress: { available: 0, choosing: 0, downloading: 1, missing: 0, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, shadowed: 0, unreleased: 0, wants_better: 0 },
  refusals: 0, released: "2021-12-01", scope: { selection: "all", future: false }, search_at: null, searched_at: null,
  state: "downloading",
  title: { id: `title_${id}`, ids: {}, kind: "film", name: id, needs_pick: false, never_upgrade: false, poster: null, profile_id: null, removed: false, tags: [], year: 2021 },
  summary: summary(`title_${id}`, "film", 1, 0, { downloads: [download(0.3)], held: false, want_state: "downloading" }),
});

const wants: Answers = {
  want_list: { items: [want("want_a")], total: 1, next_offset: null, by_state: [{ state: "downloading", wants: 1 }], open: 1 },
};

const PAGES: [string, ComponentType, string, Answers, string[]][] = [
  ["Profiles", Profiles, "/settings/profiles", profiles, ["tick", "range", "target"]],
  ["Library", Library, "/", library, ["held", "fetching", "wanted", "empty"]],
  ["Wants", Wants, "/wants", wants, ["fetching"]],
];

for (const [name, page, address, answers, expected] of PAGES) {
  // Mutations, each failing one page: a tick's or a frame's `data-mark` dropped; the `held` rule removed;
  // `fetching` filled solid like held; a tick filled like the range.
  test(`${name}: every part of a bar has a mark, each mark a forced-colors rule, and marks differ by shape`, async () => {
    const drawn = await mount(page, address, answers);
    const tracks = drawn.findAll((element) => element.dataset.mark === "track");
    assert.ok(tracks.length > 0, "a bar is drawn");
    const rules = forcedRules();
    assert.ok(rules.has("track"));
    const seen = new Set<string>();
    for (const track of tracks) {
      const marks = [...track.children].map((part) => (part as HTMLElement).dataset.mark);
      assert.ok(marks.every((mark) => mark != null), `every part of a bar has a mark: ${track.outerHTML}`);
      const shapes = new Map<string, string>();
      for (const mark of new Set(marks as string[])) {
        seen.add(mark);
        const rule = rules.get(mark);
        assert.ok(rule != null, `a rule each: ${mark}`);
        assert.doesNotMatch(rule, /#[0-9a-f]{3,8}\b|var\(|rgb/i, `${mark} draws in system colors only`);
        const shape = rule.replace(SYSTEM_COLORS, "");
        const twin = [...shapes].find(([, other]) => other === shape);
        assert.equal(twin, undefined, `by shape: ${mark} and ${twin?.[0]} differ only in color`);
        shapes.set(mark, shape);
      }
    }
    for (const mark of expected) assert.ok(seen.has(mark), `the page draws ${mark}`);
  });
}
