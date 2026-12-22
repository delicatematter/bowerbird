// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { changesOf, draftedWords, editName, needsProfile, newEpisodesOn, pending, refusedKeys, saveInput, searchLine, seasonEdited, seasonNote, seasonSelected, settingsOf, tagAdded, tagRemoved, unsent, wantedAfter, type TitleEdits } from "../src/title-draft.ts";
import type { TitleGetOutput, TitleSaveOutput, TitleSeason } from "../src/types.ts";

const season = (n: number, more: Partial<TitleSeason> = {}) => ({ season: n, wanted: true, airing: false, parts_available: 30, parts_out_all: 30, parts_total: 30, ...more }) as TitleSeason;

// Season 13 airs, 12 is half held, 11 is not wanted.
const show = {
  title: { id: "title_x", kind: "show", name: "Last Week Tonight with John Oliver", year: 2014, tags: ["latenight"], profile_id: "1080p", locked: false },
  want: { state: "searching", scope: { future: true, selection: { seasons: [12, 13] } } },
  seasons: [season(13, { airing: true, parts_total: 34 }), season(12, { parts_available: 15 }), season(11, { wanted: false })],
  media_files: [],
  downloads: [],
} as unknown as TitleGetOutput;

const film = {
  title: { id: "title_f", kind: "film", name: "Digger", year: 2026, tags: [], profile_id: "2160p", locked: false },
  want: null,
  seasons: [{ season: null, wanted: false }],
  media_files: [],
} as unknown as TitleGetOutput;

const [airing, half] = show.seasons;

test("a value put back as it is saved is no edit", () => {
  const edits: TitleEdits = { profile: "1080p", locked: false, newEpisodes: true, tags: { added: ["latenight"], removed: ["gone"] }, seasons: { 12: { wanted: true }, 11: { wanted: true } } };
  assert.deepEqual(pending(show, edits), { seasons: { 11: { wanted: true } } });
  assert.deepEqual(changesOf(pending(show, edits)), ["season.11"]);
});

test("a season taken off while it airs turns New episodes off, and back on gives them back", () => {
  const taken = seasonSelected(show, {}, airing, false);
  assert.equal(newEpisodesOn(show, taken), false);
  assert.deepEqual(changesOf(pending(show, taken)), ["newEpisodes", "season.13"]);
  assert.deepEqual(changesOf(pending(show, seasonSelected(show, taken, airing, true))), []);
});

test("a finished season taken off leaves New episodes", () => {
  assert.deepEqual(changesOf(seasonSelected(show, {}, half, false)), ["season.12"]);
});

test("a season selected again is not deleted, and one taken off takes no Release", () => {
  const deleted = seasonEdited(seasonSelected(show, {}, half, false), 12, { delete: true });
  assert.equal(seasonSelected(show, deleted, half, true).seasons?.[12].delete, undefined);
  const picked = seasonEdited({}, 12, { release: { name: "Pack", sizeText: "9 GB" } });
  assert.equal(seasonSelected(show, picked, half, false).seasons?.[12].release, undefined);
});

test("a save sends only the edits, each season in its own list", () => {
  const edits: TitleEdits = { profile: "", tags: { added: ["a"], removed: [] }, seasons: { 13: { release: { name: "Pack", sizeText: "9 GB" } }, 12: { wanted: false, delete: true }, 11: { wanted: true } } };
  assert.deepEqual(saveInput(show.title, edits), {
    title_id: "title_x",
    profile_id: null,
    tags_added: ["a"],
    tags_removed: [],
    seasons_wanted: [11],
    seasons_unwanted: [12],
    seasons_deleted: [12],
    release_names: ["Pack"],
  });
  assert.deepEqual(refusedKeys(edits, "delete"), ["season.12"]);
  assert.deepEqual(refusedKeys(edits, "wanted"), ["season.11", "season.12"]);
  assert.deepEqual(refusedKeys(edits, "tags"), ["tags"]);
});

test("an edit made while a save ran stays", () => {
  const sent: TitleEdits = { locked: true, seasons: { 11: { wanted: true }, 12: { wanted: false } } };
  assert.deepEqual(unsent({ ...sent, seasons: { ...sent.seasons, 12: { wanted: false, delete: true } } }, sent), { seasons: { 12: { wanted: false, delete: true } } });
});

test("a Tag added then removed is no edit", () => {
  const added = tagAdded(show.title, undefined, "comedy");
  assert.deepEqual(tagRemoved(show.title, added, "comedy"), { added: [], removed: [] });
  assert.deepEqual(tagAdded(show.title, tagRemoved(show.title, undefined, "latenight"), "latenight"), { added: [], removed: [] });
});

test("it stays wanted while a season or new episodes are", () => {
  assert.equal(wantedAfter(film, {}), false);
  assert.equal(wantedAfter(film, { wanted: true }), true);
  const none = { 12: { wanted: false }, 13: { wanted: false } };
  assert.equal(wantedAfter(show, { seasons: none }), true);
  assert.equal(wantedAfter(show, { seasons: none, newEpisodes: false }), false);
  assert.equal(wantedAfter(show, { profile: "" }), false);
});

test("a season says what its edit does to its files", () => {
  assert.equal(seasonNote(half, { wanted: false }), "Its 15 files stay");
  assert.equal(seasonNote(half, { wanted: false, delete: true }), "Its 15 files are deleted");
  assert.equal(seasonNote(half, { wanted: true }), "Searches 15 missing episodes");
});

test("wanting something takes a Profile, saved or drafted", () => {
  const bare = { profile_id: null };
  const ticked: TitleEdits = { seasons: { 11: { wanted: true } } };
  assert.equal(needsProfile(bare, ticked), true);
  assert.equal(needsProfile(bare, { ...ticked, profile: "1080p" }), false);
  assert.equal(needsProfile(show.title, ticked), false);
  assert.equal(needsProfile(show.title, { ...ticked, profile: "" }), true);
  assert.equal(needsProfile(bare, { seasons: { 11: { wanted: false, delete: true } }, locked: true }), false);
  assert.equal(seasonNote(half, { wanted: true }, false), "Needs a Profile");
});

test("Preview says what is searched in one line", () => {
  const line = (seasons: number[]) => searchLine({ search: { seasons, waits: null }, title: film.title } as TitleSaveOutput);
  assert.equal(line([12]), "Will search for season 12");
  assert.equal(line([12, 11]), "Will search for seasons 11 and 12");
  assert.equal(line([1, 2, 3, 4, 5, 6, 7]), "Will search for 7 seasons");
  assert.equal(line([]), "Will search for Digger (2026)");
  assert.equal(searchLine({ search: null, title: film.title }), undefined);
});

test("Preview's settings show each as it is and as it will be", () => {
  const edits: TitleEdits = { newEpisodes: false, tags: { added: ["comedy"], removed: ["latenight"] }, seasons: { 12: { wanted: false, delete: true }, 11: { wanted: true }, 13: { release: { name: "Pack", sizeText: "9 GB" } } } };
  assert.deepEqual(settingsOf(show, edits, { tags: ["comedy"] }), [
    { name: "Tags", now: "Has latenight", after: "No latenight, has comedy" },
    { name: "Season 12", now: "Wanted, 15 of 30", after: "Not wanted, 0 of 30" },
    { name: "Season 11", now: "Not wanted, 30 of 30", after: "Wanted, 30 of 30" },
    { name: "New episodes", now: "On", after: "Off" },
  ]);
});

test("Preview lists the Tags a new match brings, and counts a season not out yet whole", () => {
  const match = { name: "Juror #2", year: 2024 } as TitleEdits["match"];
  assert.deepEqual(settingsOf(film, { match }, { tags: ["thriller", "2020s"] }), [
    { name: "Match", now: "Digger (2026)", after: "Juror #2 (2024)" },
    { name: "Tags", now: "No 2020s, thriller", after: "Has 2020s, thriller" },
  ]);
  const silo = { ...show, seasons: [season(4, { wanted: false, parts_available: 0, parts_out_all: 0, parts_total: 10 })] };
  assert.deepEqual(settingsOf(silo, { seasons: { 4: { wanted: true } } }, show.title), [{ name: "Season 4", now: "Not wanted, 0 of 10", after: "Wanted, 0 of 10" }]);
});

test("Preview names the size a Profile aims for", () => {
  const aim = (id: string) => ({ "2160p": "17.8 GB", "1080p": "5.35 GB" })[id];
  assert.deepEqual(settingsOf(film, { profile: "1080p" }, film.title, aim), [{ name: "Profile", now: "2160p, near 17.8 GB", after: "1080p, near 5.35 GB" }]);
});

test("the Release line follows a drafted Profile, Locked and Wanted", () => {
  const held = { ...film, media_files: [{}] } as unknown as TitleGetOutput;
  assert.equal(draftedWords(held, { profile: "1080p" }, "over"), "Looks for a smaller file once saved");
  assert.equal(draftedWords(held, { profile: "1080p" }, "on"), "On target once saved, not looking");
  assert.equal(draftedWords(held, { profile: "1080p", locked: true }, "over"), "Locked once saved, not looking");
  assert.equal(draftedWords(film, { wanted: false }, undefined), "Not looking once saved");
  assert.equal(draftedWords(held, { tags: { added: ["x"], removed: [] } }, "over"), undefined);
});

test("a refused edit is named as its line is", () => {
  const edits: TitleEdits = { seasons: { 12: { wanted: false, delete: true }, 13: { wanted: false } } };
  assert.deepEqual(["season.12", "season.13", "move"].map((key) => editName(edits, key as Parameters<typeof editName>[1])), ["Delete season 12", "Season 13", "Media path"]);
});
