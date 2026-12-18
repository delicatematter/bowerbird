// pnpm test
// #2193: the Add dialog's Pick Release keeps the person's choice when it lists nothing to pick, says why, shows
// one word while it loads, and a link in it opens a new tab.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { calls, done, load, mount, settle, words } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const ids = { tmdb_id: 7, tvdb_id: null, imdb_id: "tt0000001" };
const title_lookup = {
  known: null,
  media_path_choice: null,
  media_paths: [],
  out: [true],
  out_dates: ["2019-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids, parts: [{ season: null, number: null, running_minutes: 110 }] },
};
const terms = [{ indexer_id: "juniperbay", terms: "tt0000001", releases: 0 }];
const release = {
  best: false, held: false, indexer_id: "juniperbay", name: "Quillmere.2019.1080p.WEB-DL-X", pickable: false,
  quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, reason: null, seeders: 9, size: "4GB",
};

async function open(release_list: unknown) {
  const added: unknown[][] = [];
  await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "film", name: "Quillmere", year: 2019, ids },
        onAdd: (...args: unknown[]) => {
          added.push(args);
          return Promise.resolve(false);
        },
        onClose: () => {},
        adding: false,
      }),
    "/",
    { title_lookup, release_list, adapter_list: { adapters: [] }, tracker_list: { trackers: [] }, profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } },
  );
  const dialog = () => document.querySelector<HTMLElement>("[role=dialog]")!;
  const button = (name: string) =>
    [...dialog().querySelectorAll<HTMLButtonElement>("button")].find((b) => words(b) === name) ?? assert.fail(`no ${name}`);
  const click = async (name: string) => {
    await act(async () => button(name).click());
    await settle();
  };
  return { added, dialog, button, click, text: () => words(dialog()) };
}

// Mutations: the radio checked by `releaseChoice` (Best Release reads checked); Pick Release disabled on a list
// of nothing (the second click finds it disabled); the release name sent as picked (`added` names one).
test("Pick Release with nothing listed stays chosen, says Nothing found and what was asked, and Add sends Best Release", async () => {
  const at = await open({ out: true, releases: [], unsearched: [], terms, running_release: null });
  await at.click("Pick Release");
  assert.equal(at.button("Pick Release").getAttribute("aria-checked"), "true");
  assert.match(at.text(), /Nothing found/);
  assert.match(at.text(), /Asked/);
  assert.equal(at.button("Add").disabled, false);
  await at.click("Best Release");
  assert.equal(at.button("Pick Release").disabled, false, "it can be asked again");
  await at.click("Pick Release");
  await at.click("Add");
  assert.equal(at.added.length, 1);
  assert.equal(at.added[0]![5], undefined, "no Release named: Best Release");
});

// Mutation: `headWords` back to "any not ruled out" (no word shows).
test("Pick Release whose Releases may none be picked says None fits", async () => {
  const at = await open({ out: true, releases: [release], unsearched: [], terms: [], running_release: null });
  await at.click("Pick Release");
  assert.match(at.text(), /None fits/);
  assert.equal(at.button("Add").disabled, false);
});

// Mutation: the body's `<Loading />` put back (Loading… shows beside Searching).
test("Pick Release shows one word while its list loads", async () => {
  let answer: (value: unknown) => void = () => {};
  const at = await open(() => new Promise((resolve) => (answer = resolve)));
  await at.click("Pick Release");
  assert.match(at.text(), /Searching/);
  assert.doesNotMatch(at.text(), /Loading/);
  await act(async () => answer({ out: true, releases: [], unsearched: [], terms, running_release: null }));
  await settle();
  assert.doesNotMatch(at.text(), /Searching/);
  assert.equal(calls.filter((call) => call.name === "release_list").length, 1);
});

// Mutation: `Link` ignoring `InDialog` (the Profiles link has no target).
test("a link in the dialog opens a new tab, so the dialog keeps its choices", async () => {
  const at = await open({ out: true, releases: [], unsearched: [], terms, running_release: null });
  const profiles = [...at.dialog().querySelectorAll("a")].find((a) => words(a) === "Profiles") ?? assert.fail("no Profiles link");
  assert.equal(profiles.getAttribute("target"), "_blank");
  assert.equal(profiles.getAttribute("href"), "/settings/profiles");
});

// One episode out (aired 2 Nov, out the day after) and one airing 28 Dec.
const SHOW_ID = "title_saltmarsh00000000";
const showIds = { imdb_id: null, tmdb_id: 7, tvdb_id: null };
const dated = [
  { number: 1, air: "2026-11-02", out_date: "2026-11-03", out: true, state: "missing" },
  { number: 2, air: "2026-12-28", out_date: "2026-12-29", out: false, state: "unreleased" },
];
const release_dates = (air: string) => ({ cinema: null, digital: null, physical: null, air });
const showCounts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 1 };
const title_get = {
  ...showCounts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{
    ...showCounts, bytes: 0, first_out_date: "2026-11-03", last_out_date: "2026-12-29", parts_total: 2, season: 1,
    parts: dated.map(({ number, air, out_date, out, state }) => ({
      absolute: null, choosing: false, id: `part_s1e${number}`, name: `Chapter ${number}`, number, out, out_date, queued: false,
      release_dates: release_dates(air), season: 1, shadowed: false, state, title_id: SHOW_ID,
    })),
  }],
  title: { id: SHOW_ID, ids: showIds, kind: "show", name: "Saltmarsh Lane", needs_pick: false, never_upgrade: false, profile_id: null, removed: false, tags: [], year: 2026 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
};
const showLookup = {
  known: null, media_path_choice: null, media_paths: [], suggested_tags: [], tags: ["show"],
  out: dated.map((part) => part.out),
  out_dates: dated.map((part) => part.out_date),
  title: {
    kind: "show", name: "Saltmarsh Lane", year: 2026, ids: showIds, status: "continuing",
    parts: dated.map(({ number, air }) => ({ season: 1, number, name: `Chapter ${number}`, running_minutes: 30, release_dates: release_dates(air) })),
  },
};
const datesIn = (text: string) => [...text.matchAll(/(Out|Airs) \d+ \w+ \d{4}/g)].map((found) => found[0]);

// Mutation: `EpisodeName` printing `air` alone (the chooser reads 2 Nov 2026 with no word).
test("an episode's date reads the same in the episode chooser as on the Title page", async () => {
  const shown = await mount(() => createElement(TitlePage, { titleId: SHOW_ID, onTab: () => {} }), `/titles/${SHOW_ID}`, {
    title_get,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  });
  const onTitlePage = datesIn(shown.text());
  assert.deepEqual(onTitlePage, ["Out 3 Nov 2026", "Airs 28 Dec 2026"]);

  await mount(
    () => createElement(AddDialog, { pick: { kind: "show", name: "Saltmarsh Lane", year: 2026, ids: showIds }, onAdd: () => {}, onClose: () => {}, adding: false }),
    "/",
    { title_lookup: showLookup, profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } },
  );
  const dialog = document.querySelector<HTMLElement>("[role=dialog]")!;
  const choose = [...dialog.querySelectorAll<HTMLButtonElement>("button")].find((b) => words(b) === "Choose seasons or episodes")!;
  await act(async () => choose.click());
  await settle();
  assert.deepEqual(datesIn(words(dialog)), onTitlePage);
});
