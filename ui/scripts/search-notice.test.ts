// pnpm test
// #2220: a Profile choice and a Take say in the Notice what they started: the Want made, Searching, the episodes widened.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, Fragment, type ComponentType } from "react";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_brackwater0000000";

const part = (state: string) => (number: number) => ({
  absolute: null, choosing: false, id: `part_s1e${number}`, name: null, number, out: true, out_date: "2021-03-02",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" }, season: 1,
  shadowed: false, state, title_id: TITLE_ID, running: "1h",
});

/** Brackwater, one season of eight episodes, each in `state`. */
const titleGet = (state: string, title: object = {}) => {
  const held = state === "available" ? 8 : 0;
  const counts = { parts_available: held, parts_missing: 8 - held, parts_needs_help: 0, parts_out: 8, parts_out_all: 8, parts_processing: 0, parts_unreleased: 0 };
  return {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: held > 0, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [{ ...counts, bytes: 0, first_out_date: "2021-03-02", last_out_date: "2021-03-02", parts: [1, 2, 3, 4, 5, 6, 7, 8].map(part(state)), parts_total: 8, season: 1 }],
    title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "show", name: "Brackwater", needs_pick: false, never_upgrade: false, profile_id: null, removed: false, tags: [], year: 2021, ...title },
    unchecked: null, upgrades: [], upgrading: false, want: null,
  };
};
const profile = (id: string) => ({ choose_after: "1d", description: null, id, item: {}, levels: [], origin: "builtin", tolerance: "10%" });
const profile_list = { new_want_profile_id: "hd", new_want_users: {}, profiles: [profile("hd"), profile("4k")], titles: {} };

const withNotice = () => createElement(Fragment, null, createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), createElement(Notice));

const notice = (page: Page) => {
  const said = page.findAll((element) => element.classList.contains("action-notice"))[0];
  return said && { text: words(said), to: said.querySelector("a")?.getAttribute("href") ?? null };
};

/** The Title page, its Profile set to `to`, `title_set` answering `answer`. */
async function chose(title: ReturnType<typeof titleGet>, to: string, answer: object) {
  const page = await mount(withNotice, `/titles/${TITLE_ID}`, {
    title_get: title,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    profile_list,
    title_set: { title: { ...title.title, profile_id: to }, change: `profile → ${to}`, jobs: [], not_searched: null, searching: false, want_added: null, ...answer },
  });
  await page.choose(page.find<HTMLSelectElement>("Profile", "select"), to);
  return page;
}

// Mutation: `sayChanged` ignoring `want_added`: it reads Saved and links the Title.
test("a Profile given to a held show with no Want says Wanted, links the Want, and says it searches", async () => {
  const page = await chose(titleGet("available"), "hd", { searching: true, want_added: "want_9" });
  assert.deepEqual(notice(page), { text: "Wanted Brackwater (2021) · Searching", to: "/wants/want_9" });
});

// Mutations: `searching` not read: the first reads Saved alone; `not_searched` not read: the second does.
test("a Profile changed on a Title with a Want says Saved, then Searching or why not", async () => {
  const wanted = titleGet("missing", { profile_id: "hd" });
  const searching = await chose(wanted, "4k", { searching: true });
  assert.deepEqual(notice(searching), { text: "Saved Brackwater (2021) · Searching", to: `/titles/${TITLE_ID}` });
  const refused = await chose(wanted, "4k", { not_searched: "no_tracker" });
  assert.deepEqual(notice(refused), { text: "Saved Brackwater (2021) · No Tracker", to: `/titles/${TITLE_ID}` });
});

const PACK = "Brackwater.S01.1080p.WEB-DL-Fernbrook";

// Mutation: `onTaken` back to `onClose`: no notice.
test("a season pack taken for one episode names the episodes it widened the Want by", async () => {
  const widened = [2, 3, 4, 5, 6, 7, 8].map((number) => ({ season: 1, number }));
  const page = await mount(withNotice, `/titles/${TITLE_ID}`, {
    title_get: titleGet("missing", { profile_id: "hd" }),
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    release_list: {
      out: true, terms: [], unsearched: [], running_release: null,
      releases: [{ best: true, held: false, indexer_id: "juniperbay", name: PACK, pickable: true, per_hour: null, quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, reason: null, seeders: 9, size: "24GB" }],
    },
    want_search: { jobs: [{ id: "job_1" }], part_ids: [], not_searched: null, widened },
  });
  await page.click(page.findAll((element) => element.matches("summary button.season-pick"))[0] ?? assert.fail("Season 1's Pick Release"));
  await page.click(page.find("Take", "button"));
  assert.deepEqual(notice(page), { text: "Taken Brackwater (2021) · Wanted S01E02–E08", to: `/titles/${TITLE_ID}` });
});
