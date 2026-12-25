// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { STATES } from "../src/states.ts";
import { changesOf, draftedWords, looksInput, needsProfile, newEpisodesOn, partlyWanted, pending, refusedKeys, saveInput, searchLine, seasonDeleted, seasonEdited, seasonNote, seasonPicked, seasonSelected, seasonUndone, seasonWanted, settingsOf, tagAdded, tagRemoved, unsent, wantedAfter, type TitleEdits } from "../src/title-draft.ts";
import type { SaveLooks, TitleReadOutput, TitleUpdateOutput, TitleSeason } from "../src/types.ts";
import { numbersIn } from "./numbers-in.ts";

const season = (n: number, more: Partial<TitleSeason> = {}) => ({ season: n, wanted: true, airing: false, parts_available: 30, parts_out_all: 30, parts_total: 30, ...more }) as TitleSeason;

// Season 13 airs, 12 is half held, 11 is not wanted.
const show = {
  title: { id: "title_x", kind: "show", name: "Last Week Tonight with John Oliver", year: 2014, tags: ["latenight"], profile_id: "1080p", locked: false },
  want: { state: "searching", scope: { future: true, selection: { seasons: [12, 13] } } },
  seasons: [season(13, { airing: true, parts_total: 34 }), season(12, { parts_available: 15 }), season(11, { wanted: false })],
  media_files: [],
  downloads: [],
} as unknown as TitleReadOutput;

const film = {
  title: { id: "title_f", kind: "film", name: "Digger", year: 2026, tags: [], profile_id: "2160p", locked: false },
  want: null,
  seasons: [{ season: null, wanted: false }],
  media_files: [],
} as unknown as TitleReadOutput;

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

test("a season wanted in part says how much, and is changed both ways", () => {
  const part = season(11, { wanted: false, parts_wanted: 5, parts_total: 10 });
  const got = { ...show, seasons: [half, part] } as TitleReadOutput;
  assert.deepEqual(numbersIn(partlyWanted(part)), ["5", "10"]);
  assert.equal(partlyWanted(season(11, { wanted: false, parts_wanted: 0 })), undefined);
  assert.equal(partlyWanted(season(12, { parts_wanted: 30 })), undefined);
  for (const wanted of [true, false]) assert.deepEqual(pending(got, { seasons: { 11: { wanted } } }), { seasons: { 11: { wanted } } });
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

test("a Release chosen for a season wants it, over a drafted untick or deletion", () => {
  const pack = { name: "Pack", sizeText: "9 GB" };
  const fresh = pending(show, seasonPicked(show, {}, 11, pack));
  assert.deepEqual(saveInput(show.title, fresh), { title_id: "title_x", release_names: ["Pack"] }, "the pick itself wants its season");
  assert.equal(seasonWanted(show, fresh, 11), true);
  assert.equal(settingsOf(show, fresh, { title: show.title, looks: null })[0].after, "Wanted, 30 of 30");
  const deleted = seasonEdited(seasonSelected(show, {}, half, false), 12, { delete: true });
  assert.deepEqual(pending(show, seasonPicked(show, deleted, 12, pack)).seasons, { 12: { release: pack } });
  assert.deepEqual(pending(show, seasonPicked(show, { seasons: { 11: { delete: true } } }, 11, pack)).seasons, { 11: { release: pack } });
  assert.deepEqual(changesOf(pending(show, seasonPicked(show, seasonSelected(show, {}, airing, false), 13, pack))), ["season.13"], "New episodes come back with it");
});

test("Delete on a wanted season takes its tick out, and Undo puts back the season and New episodes", () => {
  const deleted = pending(show, seasonDeleted(show, {}, airing));
  assert.deepEqual(deleted, { newEpisodes: false, seasons: { 13: { wanted: false, delete: true } } });
  assert.deepEqual(pending(show, seasonUndone(deleted, airing)), {});
  assert.deepEqual(pending(show, seasonDeleted(show, {}, show.seasons[2])).seasons, { 11: { delete: true } }, "one not wanted is only deleted");
  assert.equal(pending(show, seasonUndone({ newEpisodes: false, seasons: { 13: { release: { name: "Pack", sizeText: "9 GB" } } } }, airing)).newEpisodes, false, "New episodes turned off by hand stay off");
});

test("a save sends only the edits, each season in its own list", () => {
  const edits: TitleEdits = { profile: "1080p", tags: { added: ["a"], removed: [] }, seasons: { 13: { release: { name: "Pack", sizeText: "9 GB" } }, 12: { wanted: false, delete: true }, 11: { wanted: true } } };
  assert.deepEqual(saveInput(show.title, edits), {
    title_id: "title_x",
    profile_id: "1080p",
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
  const respelled = tagAdded(show.title, undefined, "late-night");
  assert.deepEqual(respelled, { added: [], removed: [] }, "one Tag, spelled another way");
  assert.deepEqual(tagRemoved(show.title, tagAdded(show.title, undefined, "stand-up"), "standup"), { added: [], removed: [] });
  assert.equal(pending(show, { tags: { added: ["late-night"], removed: [] } }).tags, undefined);
});

test("it stays wanted while a season or new episodes are", () => {
  assert.equal(wantedAfter(film, {}), false);
  assert.equal(wantedAfter(film, { wanted: true }), true);
  const none = { 12: { wanted: false }, 13: { wanted: false } };
  assert.equal(wantedAfter(show, { seasons: none }), true);
  assert.equal(wantedAfter(show, { seasons: none, newEpisodes: false }), false);
});

test("a season says what its edit does to its files", () => {
  const stay = seasonNote(half, { wanted: false });
  const gone = seasonNote(half, { wanted: false, delete: true });
  assert.deepEqual([stay, gone].map(numbersIn), [["15"], ["15"]]);
  assert.notEqual(stay, gone);
  assert.deepEqual(numbersIn(seasonNote({ ...half, parts_available: 10 }, { wanted: true })), ["20"], "what is missing");
});

test("wanting something takes a Profile, saved or drafted", () => {
  const bare = { profile_id: null };
  const ticked: TitleEdits = { seasons: { 11: { wanted: true } } };
  assert.equal(needsProfile(bare, ticked), true);
  assert.equal(needsProfile(bare, { ...ticked, profile: "1080p" }), false);
  assert.equal(needsProfile(show.title, ticked), false);
  assert.equal(needsProfile(bare, { seasons: { 11: { wanted: false, delete: true } }, locked: true }), false);
  assert.notEqual(seasonNote(half, { wanted: true }, false), seasonNote(half, { wanted: true }));
});

test("Preview says what is searched in one line", () => {
  const line = (seasons: number[]) => searchLine({ search: { seasons, waits: null }, title: film.title } as TitleUpdateOutput);
  assert.deepEqual(numbersIn(line([12, 11])), ["11", "12"]);
  assert.deepEqual(numbersIn(line([11, 12, 13, 14, 15, 16, 17])), ["7"], "many are counted, not listed");
  assert.match(line([]) ?? "", /Digger \(2026\)$/);
  assert.equal(searchLine({ search: null, title: film.title }), undefined);
});

test("Preview's settings show each as it is and as it will be", () => {
  const edits: TitleEdits = { newEpisodes: false, tags: { added: ["comedy"], removed: ["latenight"] }, seasons: { 12: { wanted: false, delete: true }, 11: { wanted: true }, 13: { release: { name: "Pack", sizeText: "9 GB" } } } };
  assert.deepEqual(settingsOf(show, edits, { title: { tags: ["comedy"] }, looks: null }), [
    { name: "Tags", tags: { removed: ["latenight"], added: ["comedy"], kept: [] } },
    { name: "Season 12", now: "Wanted, 15 of 30", after: `Not wanted, 0 of 30 · ${seasonNote(half, { delete: true })}` },
    { name: "Season 11", now: "Not wanted, 30 of 30", after: "Wanted, 30 of 30" },
    { name: "New episodes", now: "On", after: "Off" },
  ]);
});

test("Preview lists the Tags a new match brings, and counts a season not out yet whole", () => {
  const match = { name: "Juror #2", year: 2024 } as TitleEdits["match"];
  assert.deepEqual(settingsOf(film, { match }, { title: { tags: ["thriller", "2020s"] }, looks: null }), [
    { name: "Match", now: "Digger (2026)", after: "Juror #2 (2024)" },
    { name: "Tags", tags: { removed: [], added: ["thriller", "2020s"], kept: [] } },
  ]);
  const silo = { ...show, seasons: [season(4, { wanted: false, parts_available: 0, parts_out_all: 0, parts_total: 10 })] };
  const after = (group: TitleSeason, wanted: boolean) => settingsOf({ ...silo, seasons: [group] }, { seasons: { 4: { wanted } } }, { title: show.title, looks: null })[0].after;
  assert.equal(after(silo.seasons[0], true), `Wanted, 0 of 10 · ${seasonNote(silo.seasons[0], { wanted: true })}`);
  assert.equal(after(season(4, { parts_available: 0, parts_total: 10 }), false), "Not wanted, 0 of 30", "said once");
});

test("Preview names the size a Profile aims for", () => {
  const aim = (id: string) => ({ "2160p": "17.8 GB", "1080p": "5.35 GB" })[id];
  assert.deepEqual(settingsOf(film, { profile: "1080p" }, { title: film.title, looks: null }, aim), [{ name: "Profile", now: "2160p, near 17.8 GB", after: "1080p, near 5.35 GB" }]);
});

const looks = (more: Partial<SaveLooks> = {}): SaveLooks => ({ missing: 0, better: 0, better_seasons: [], seeks: null, not_searched: null, ...more });

test("the Download line promises only what the save's plan looks for", () => {
  const held = { ...film, media_files: [{}] } as unknown as TitleReadOutput;
  const heldShow = { ...show, media_files: [{}] } as unknown as TitleReadOutput;
  const said = (edits: TitleEdits, plan?: SaveLooks, got = held) => draftedWords(got, edits, plan);
  const profile = { profile: "1080p" };
  assert.equal(new Set((["better", "smaller", "larger"] as const).map((seeks) => said(profile, looks({ better: 1, seeks })))).size, 3);
  const notLooking = said({ wanted: false }, undefined, film);
  const unwanted = { ...heldShow, want: null, seasons: [show.seasons[2]] } as TitleReadOutput;
  assert.equal(said(profile, looks(), unwanted), notLooking, "a held season not wanted is not looked at, whatever its size");
  assert.notEqual(said(profile, looks(), heldShow), notLooking);
  assert.deepEqual(numbersIn(said(profile, looks({ missing: 8, better: 3, seeks: "better" }), heldShow)), ["8", "3"]);
  assert.equal(said({ ...profile, locked: true }, looks()), said({ locked: true }, looks()));
  assert.equal(said(profile), undefined, "nothing is said before the plan answers");
  assert.equal(said({ tags: { added: ["x"], removed: [] } }, looks({ better: 1 })), undefined);
  const barred = said(profile, looks({ better: 1, seeks: "better", not_searched: "no_tracker" }));
  assert.ok(barred?.includes(STATES.no_tracker.word) && barred !== said(profile, looks({ better: 1, seeks: "better" })));
  assert.equal(said({ wanted: true }, looks({ missing: 1 }), film), said({ wanted: true }, looks(), film), "one not out yet is asked for too");
});

test("a season's note promises no search that cannot start, nor better files while Locked", () => {
  const ticked = { wanted: true };
  const whole = show.seasons[2];
  const better = { better: 1, better_seasons: [whole.season ?? 0] };
  const barred = looks({ not_searched: "no_tracker", ...better });
  assert.ok(seasonNote(half, ticked, true, barred)?.endsWith(STATES.no_tracker.word));
  assert.deepEqual(numbersIn(seasonNote(half, ticked, true, barred)), numbersIn(seasonNote(half, ticked)));
  assert.equal(seasonNote(whole, ticked, true, barred), STATES.no_tracker.word);
  assert.equal(seasonNote(whole, ticked, true, undefined), undefined, "nothing before the plan answers");
  const notes = [seasonNote(whole, ticked, true, looks()), seasonNote(whole, ticked, true, looks(better)), seasonNote(whole, ticked, true, looks(better), true)];
  assert.equal(new Set(notes).size, 3, "on target, off target, and Locked");
  assert.ok(notes.every(Boolean));
});

test("only what decides the search is asked of its plan", () => {
  assert.equal(looksInput(show.title, { tags: { added: ["x"], removed: [] }, seasons: { 12: { delete: true } } }), undefined);
  assert.deepEqual(looksInput(show.title, { profile: "1080p", tags: { added: ["x"], removed: [] }, seasons: { 12: { wanted: false, delete: true } } }), { title_id: show.title.id, profile_id: "1080p", seasons_unwanted: [12], plan: true });
});
