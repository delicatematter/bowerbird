// pnpm test
// #2927: the Organizer's head is one fixed row; the Profile and Media path names stand upright in a band above it,
// each over its column of dots.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

/** Names of usual lengths. */
const PROFILES = ["1080p-bluray", "2160p-remux", "720p-web", "any", "documentaries", "animated-shows"];
const PATHS = ["movies", "series", "standup", "documentaries", "animated-shows", "kids", "archive"];

const counts = { parts_available: 1, parts_missing: 0, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const row = (id: string, name: string, profile: string, path: string) => ({
  ...counts,
  title: { id, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, kind: "film", name, genre: "Drama", needs_pick: false, locked: false, profile_id: profile, removed: false, tags: [], year: 2001, rating: 7.1 },
  bytes: 10e9, downloads: [], held: true, not_found: 0, resolution: "1080p", unchecked: null, upgrading: false, want_state: "available",
  media_path_id: path, added_at: "2026-01-01T00:00:00Z", hdr: "sdr", per_hour: 5e9, target: 4e9, findings: [],
});
const mediaPath = (id: string) => ({
  covered_by: [], default_for: [], effective_methods: [], free: "1TB", held: { bytes: 0, files: 0, titles: 0 }, media_path_id: id,
  path: `/srv/${id}`, placement: [], remove_refused: [], scanning: false, storage: {}, takes_untagged: [], total: "4TB",
});

/** The Organizer's card, drawn with these Profiles and Media paths. */
async function drawn(profiles: string[], paths = PATHS): Promise<string> {
  const rows = [row("title_amber", "Amber Coast", profiles[0], paths[0]), row("title_birch", "Birch Lane", profiles.at(-1) ?? "", paths.at(-1) ?? "")];
  await mount(Library, "/?organize", {
    title_list: { items: rows, total: rows.length, next_offset: null, all: rows.length, media_paths: [] },
    profile_list: {
      new_want_profile_id: profiles[0], remove_refused: {}, titles: {},
      profiles: profiles.map((id) => ({ id, tolerance: "10%", levels: [], item: { levels: [] }, choose_after: "1h", description: null, origin: "builtin" })),
    },
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, tags: [], media_paths: paths.map(mediaPath) },
    task_list: { items: [], total: 0, next_offset: null, queued: 0, running: null, done: 0, failed: 0, canceled: 0, titles: [] },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    warning_list: { items: [], total: 0, next_offset: null },
    settings_get: { fields: [], origins: {}, restarting: false, values: { engine: { delete_removed_files: true } } },
  });
  return (document.querySelector(".organizer-card") as HTMLElement).outerHTML;
}

/** Per group: each name's center less its dot column's, and how far any name runs past the group's edges. */
const PLACED = `[...document.querySelectorAll(".organizer-band [data-box]")].map((box) => {
  const group = box.getBoundingClientRect();
  const dots = [...document.querySelectorAll('[data-row="0"] [data-box="' + box.dataset.box + '"] .dot')].map((dot) => dot.getBoundingClientRect());
  const names = [...box.querySelectorAll(".upright-name")].map((name) => name.getBoundingClientRect());
  return {
    box: box.dataset.box,
    names: names.length,
    dots: dots.length,
    off: Math.max(...names.map((name, i) => Math.abs((name.left + name.right) / 2 - (dots[i].left + dots[i].right) / 2))),
    past: Math.max(0, ...names.map((name) => Math.max(group.left - name.left, name.right - group.right))),
  };
})`;

// Mutation: `.upright`'s `justify-content: center` dropped: each name sits at its column's left, 8px off center.
test("each name stands centered over its column of dots, inside its group", { skip: noChrome }, async () => {
  const body = await drawn(PROFILES);
  const seen = await measureAll<{ box: string; names: number; dots: number; off: number; past: number }[][]>(
    [1400, 1800].map((width) => ({ body, width, height: 900, expression: PLACED })),
  );
  for (const groups of seen) {
    assert.deepEqual(
      groups.map(({ box, names, dots }) => [box, names, dots]),
      [
        ["profile", 6, 6],
        ["mediaPath", 7, 7],
      ],
    );
    for (const { box, off, past } of groups) {
      assert.ok(off <= 2, `${box}: a name sits ${off}px off its dots`);
      assert.equal(past, 0, `${box}: a name runs ${past}px past its group`);
    }
  }
});

const HEIGHTS = `({ head: document.querySelector(".organizer-head").getBoundingClientRect().height,
  band: document.querySelector(".organizer-band").getBoundingClientRect().height })`;

// Mutation: `.organizer-row.organizer-head`'s 36px removed: the head is 40px. Or `.upright-name`'s `max-height`
// removed: the band grows past 120px.
test("the head row is 36px with any name length, and the band is never taller than 120px", { skip: noChrome }, async () => {
  const short = await drawn(["any", "hd"]);
  const long = await drawn(["a-profile-name-of-thirty-chars", "hd"], ["a-media-path-named-at-length-of-forty-xx"]);
  const [a, b] = await measureAll<{ head: number; band: number }[]>([short, long].map((body) => ({ body, width: 1400, expression: HEIGHTS })));
  assert.equal(a.head, 36);
  assert.equal(b.head, 36);
  assert.ok(a.band < b.band, `the band is ${a.band}px for short names and ${b.band}px for long ones`);
  assert.ok(b.band <= 120, `the band is ${b.band}px`);
});

const CUT = `[...document.querySelectorAll(".upright-name")].map((name) => ({
  title: name.title, cut: name.scrollHeight > name.clientHeight, ellipsis: getComputedStyle(name).textOverflow }))`;

// Mutation: `.upright-name`'s `text-overflow: ellipsis` dropped: the long name is cut with no ellipsis.
test("a name longer than the band ends in an ellipsis and carries its whole name as its title", { skip: noChrome }, async () => {
  const name = "a-media-path-named-at-length-of-forty-xx";
  const body = await drawn(["hd"], [name, "kids"]);
  const [names] = await measureAll<{ title: string; cut: boolean; ellipsis: string }[][]>([{ body, width: 1400, expression: CUT }]);
  assert.deepEqual(names, [
    { title: "hd", cut: false, ellipsis: "ellipsis" },
    { title: name, cut: true, ellipsis: "ellipsis" },
    { title: "kids", cut: false, ellipsis: "ellipsis" },
  ]);
});
