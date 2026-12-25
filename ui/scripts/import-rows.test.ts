import assert from "node:assert/strict";
import { test } from "node:test";
import { adoptInput, asked, heldAt, heldFiles, importNameOf, inOrder, isTicked, keptOrder, matchOf, noneUnticks, rowId, saysSeasons, seasonAsked, seasonAsks, shortPaths, unsureWords, withImportName, withSeason, type Ask, type Listed, type Match, type Order, type SeasonAsk } from "../src/import-rows.ts";
import type { TitleMetadata, MetadataSearchOutput, Unmatchable } from "../src/types.ts";
import { UNMATCHABLE_SHORT } from "../src/words.ts";

const title = (kind: TitleMetadata["kind"], name: string, year: number, tmdb_id: number) => ({ kind, name, year, ids: { tmdb_id }, parts: [] }) as unknown as TitleMetadata;
const answer = (...titles: TitleMetadata[]) => titles.map((one) => ({ title: one })) as MetadataSearchOutput["titles"];
const row = (name: string, year?: number): Listed => ({
  media_path_id: "films",
  path: `${name}/${name}.mkv`,
  reason: "not_imported",
  found: { kind: "film", name, year: year ?? null, ids: {}, files: 1, bytes: 1, resolutions: [], seasons: {} } as unknown as Listed["found"],
});
const heat = title("film", "Heat", 1995, 949);
const other = title("film", "The Heat", 2013, 136795);

test("a row with one match starts ticked, sure or not; several or none do not", () => {
  const sure = matchOf({ titles: answer(other, heat), fit: { sure: "yes", ids: [{ tmdb_id: 949 }] } });
  assert.equal(sure.title, heat, "the one that fits, not the first");
  const unsure = matchOf({ titles: answer(heat), fit: { sure: "no", ids: [{ tmdb_id: 949 }] } });
  const several = matchOf({ titles: answer(heat, other), fit: { sure: "several", ids: [{ tmdb_id: 949 }, { tmdb_id: 136795 }] } });
  const none = matchOf({ titles: answer(), fit: { sure: "none", ids: [] } });
  assert.deepEqual([sure, unsure, several, none].map((one) => isTicked(one)), [true, true, false, false]);
  assert.equal(isTicked({}), false, "not answered yet");
  assert.equal(several.title, undefined, "nothing is taken as the first of several");
});

test("a match a person gives ticks the row, unless they unticked it by hand", () => {
  const given: Match = { sure: "picked", title: heat };
  const without: Match[] = [{ sure: "several", several: 2 }, { sure: "none" }];
  assert.deepEqual(without.map((one) => isTicked(one, true)), [false, false], "nothing to import it as");
  assert.equal(isTicked(given), true);
  assert.equal(isTicked(given, false), false);
  assert.deepEqual(without.map(noneUnticks), [false, false], "None leaves them to tick once matched");
  assert.deepEqual([given, {}].map(noneUnticks), [true, true], "None holds for one not answered yet");
});

test("no row moves as matches arrive, a new one goes to the end, and another view puts those with no match after the rest", () => {
  const rows = ["A", "B", "C", "D", "E"].map((name) => row(name));
  let suggested: Record<string, Match> = {};
  let kept: Order | undefined;
  const names = (view: string, listed = rows) => {
    kept = keptOrder(kept, view, listed, (one) => suggested[one.path[0] ?? ""] ?? {});
    return inOrder(kept, listed).map((one) => one.path[0]).join("");
  };
  assert.equal(names("asked"), "ABCDE", "none answered yet");
  suggested = { A: { sure: "yes", title: heat }, B: { sure: "none" }, C: { sure: "yes", title: heat }, D: { sure: "several" }, E: { sure: "no", title: heat } };
  assert.equal(names("asked"), "ABCDE");
  assert.equal(names("asked", [row("0"), ...rows.slice(1)]), "BCDE0", "one gone, one a later scan found");
  assert.equal(names("answered"), "ACEBD");
});

test("the list has every path the server counts, once each, those that cannot be imported last", () => {
  const reasons = Object.keys(UNMATCHABLE_SHORT) as Unmatchable[];
  const rows = reasons.map((reason) => ({ ...row(reason), reason }));
  const none = (one: Listed): Match => (one.reason === "no_title" ? { sure: "none" } : { sure: "yes", title: heat });
  const first = keptOrder(undefined, "answered", rows, none);
  const shown = inOrder(first, rows);
  assert.deepEqual(shown.map(rowId).sort(), rows.map(rowId).sort());
  const cannot = ["no_video", "titles_below", "disc_folder", "extra_video", "not_utf8", "unreadable", "leads_outside", "removed"];
  assert.deepEqual(shown.slice(-cannot.length).map(({ reason }) => reason), cannot);
  assert.equal(shown.at(-cannot.length - 1)?.reason, "no_title", "no match, after those with one");
  const late = { ...row("late"), reason: "no_year" as const };
  const more = [...rows, late];
  const later = inOrder(keptOrder(first, "answered", more, none), more);
  assert.equal(later.length, more.length);
  assert.equal(later.at(-cannot.length - 1), late, "found later, still before those that cannot be imported");
});

test("an unsure match says what differs from disk", () => {
  assert.equal(unsureWords(row("Heat"), heat), "No year");
  assert.equal(unsureWords(row("Heat", 1996), heat), "1996 on disk");
  assert.equal(unsureWords(row("Heatt", 1995), heat), "Other name");
});

test("a row is imported as its match with its Profile, and an episode goes only to a show", () => {
  const episode = { season: 1, number: 2 };
  assert.equal(adoptInput(row("Heat", 1995), { sure: "several", several: 2 }, "any"), undefined);
  const film = adoptInput(row("Heat", 1995), { sure: "picked", title: heat, episode }, "any");
  assert.deepEqual([film?.profile_id, film?.ids, film?.episode], ["any", { tmdb_id: 949 }, undefined]);
  assert.deepEqual(adoptInput(row("Dark"), { sure: "picked", title: title("show", "Dark", 2017, 70523), episode }, "any")?.episode, episode);
});

test("rows that read the same are asked once, and one with nothing to read never", () => {
  assert.equal(asked({ ...row("Heat", 1995), media_path_id: "films-4k" }), asked(row("Heat", 1995)));
  assert.notEqual(asked(row("Heat", 1995)), asked(row("Heat")));
  assert.equal(asked({ ...row("Heat"), found: undefined }), undefined);
  assert.notEqual(asked({ ...row("Heat"), reason: "no_year", found: undefined }), undefined, "a film with no year is asked by its name");
});

test("a row reads as its folder only while no other row lies in it", () => {
  const rows = ["Heat (1995)/heat.mkv", "Box/one.mkv", "Box/two.mkv", "loose.mkv", "Severance (2022)"].map((path) => ({ media_path_id: "films", path }));
  const read = shortPaths([...rows, { media_path_id: "films-4k", path: "Heat (1995)/heat.mkv" }]);
  assert.deepEqual(rows.map(read), ["Heat (1995)", "Box/one.mkv", "Box/two.mkv", "loose.mkv", "Severance (2022)"]);
});

const part = (season: number | null, number: number, air?: string, absolute?: number) => ({ season, number, absolute, release_dates: { air } }) as unknown as TitleMetadata["parts"][number];
const show = (found: object) => ({ ...row("Dark"), found: { ...row("Dark").found, kind: "show", ...found } }) as Listed;
const matched: Match = { sure: "yes", title: title("show", "Dark", 2017, 70523) };
const parts = [part(0, 1, "2016-05-01"), part(1, 1), part(1, 2, "2017-12-01"), part(2, 1, "2026-12-01"), part(2, 2, "2026-12-30")];
const running = { title: { parts, status: "continuing" as const }, out: [true, true, true, true, false] };

test("each season on disk starts wanted, the specials like any other, and one with no file does not", () => {
  const held = show({ seasons: { 0: { episodes: 1 }, 1: { episodes: 1 } } });
  const wanted = (known?: typeof running) => seasonAsks(held, matched, known).map((one) => [one.season, seasonAsked({}, one)]);
  assert.deepEqual(wanted(running), [[2, false], [1, true], [0, true]]);
  assert.deepEqual(wanted(), [[1, true], [0, true]], "not looked up yet: those on disk");
  assert.deepEqual(seasonAsks(held, matched, running).map(({ out, year }) => [out, year]), [[1, "2026"], [2, "2017"], [1, "2016"]]);
});

test("files named by air date, Absolute number or a lone video's name put their season on disk", () => {
  const held = (one: Listed, match = matched, known = running) => seasonAsks(one, match, known).filter((season) => season.held > 0).map(({ season }) => season);
  assert.deepEqual(held(show({ aired: ["2026-12-01"] })), [2]);
  assert.deepEqual(held(show({ absolute: [3] })), [2], "counted without the specials");
  const own = { ...running, title: { ...running.title, parts: [part(1, 1, undefined, 7), part(2, 1, undefined, 3)] } };
  assert.deepEqual(held(show({ absolute: [7] }), matched, own), [1], "the source's own number");
  const lone = { ...row("Dark"), path: "Dark.S01E02.mkv", found: undefined };
  assert.deepEqual([held(lone), held(lone, { ...matched, episode: { season: 2, number: 1 } })], [[1], [2]]);
  assert.deepEqual([saysSeasons(lone, matched), saysSeasons({ ...lone, path: "Dark.mkv" }, matched), saysSeasons(row("Heat"), matched)], [true, false, false]);
});

test("a person's seasons and New episodes are what the import asks for", () => {
  const held = show({ seasons: { 0: { episodes: 1 }, 1: { episodes: 1 } } });
  const seasons = seasonAsks(held, matched, running);
  const [second, first] = seasons as [SeasonAsk, SeasonAsk];
  const asks = (ask: Ask) => {
    const input = adoptInput(held, matched, "any", ask);
    return [input?.seasons, input?.new_episodes];
  };
  assert.deepEqual(asks({}), [undefined, undefined], "untouched: the server's own, each season on disk and New episodes");
  assert.deepEqual(asks({ newEpisodes: false }), [undefined, false]);
  const added = withSeason({}, seasons, second, true);
  assert.deepEqual(asks(added), [[2, 1, 0], undefined]);
  assert.deepEqual(asks(withSeason(added, seasons, first, false)), [[2, 0], undefined], "a finished season leaves New episodes");
  const without = withSeason(added, seasons, second, false);
  assert.deepEqual(asks(without), [[1, 0], false], "one still airing takes New episodes with it");
  assert.deepEqual(asks(withSeason(without, seasons, second, true)), [[2, 1, 0], undefined]);
  const film = adoptInput(row("Heat", 1995), { sure: "yes", title: heat }, "any", { seasons: [1], newEpisodes: true });
  assert.deepEqual([film?.seasons, film?.new_episodes], [undefined, undefined]);
});

const inLibrary = (episodes: [number | null, number | null][], files: [at: number, path: string][]) =>
  ({
    seasons: [{ parts: episodes.map(([season, number], at) => ({ id: `part_${at}`, season, number })) }],
    media_files: files.map(([at, path]) => ({ part_id: `part_${at}`, media_path_id: "films", path })),
  }) as unknown as Parameters<typeof heldFiles>[2];

test("a film the Library holds names its file; one it only wants does not", () => {
  assert.deepEqual(heldFiles(row("Heat", 1995), undefined, inLibrary([[null, null]], [[0, "Heat/a.mkv"]])), ["films/Heat/a.mkv"]);
  assert.equal(heldFiles(row("Heat", 1995), undefined, inLibrary([[null, null]], [])), undefined);
});

test("a show's folder is held only when each episode in it is", () => {
  const folder = (...numbers: number[]) => show({ aired: [], absolute: [], seasons: { 1: { numbers } } });
  const held = inLibrary([[1, 1], [1, 2], [1, 3]], [[0, "Dark/1.mkv"], [1, "Dark/2.mkv"]]);
  assert.deepEqual(heldFiles(folder(1, 2), undefined, held), ["films/Dark/1.mkv", "films/Dark/2.mkv"]);
  assert.equal(heldFiles(folder(2, 3), undefined, held), undefined, "one of them is new");
  assert.equal(heldFiles(folder(1, 9), undefined, held), undefined, "one the show does not have");
  assert.equal(heldFiles(show({ aired: ["2017-12-01"], absolute: [], seasons: { 1: { numbers: [1] } } }), undefined, held), undefined, "one only an air date names");
});

test("a lone episode is the one a person gave, else the one its name gives", () => {
  const lone = (path: string): Listed => ({ media_path_id: "films", path, reason: "no_show_folder" });
  const held = inLibrary([[1, 1], [1, 2]], [[1, "Dark/2.mkv"]]);
  assert.deepEqual(heldFiles(lone("Dark.S01E02.mkv"), undefined, held), ["films/Dark/2.mkv"]);
  assert.equal(heldFiles(lone("Dark.S01E02.mkv"), { season: 1, number: 1 }, held), undefined);
  assert.equal(heldFiles(lone("Dark.mkv"), undefined, held), undefined);
});

test("a row the Library holds already starts unticked, and a person's tick stands", () => {
  const held: Match = { sure: "yes", title: heat, held: ["films/Heat/a.mkv"] };
  assert.deepEqual([isTicked(held), isTicked(held, true)], [false, true]);
  const known = (files: boolean) => matchOf({ titles: [{ title: heat, known: { held: files, title_id: "title_1" } }] as unknown as MetadataSearchOutput["titles"], fit: { sure: "yes", ids: [{ tmdb_id: 949 }] } }).titleId;
  assert.deepEqual([known(true), known(false)], ["title_1", undefined], "only one that holds a file is asked for its files");
});

test("several held files read as the folder they share", () => {
  assert.equal(heldAt(["tv/Dark/1.mkv"]), "tv/Dark/1.mkv");
  assert.equal(heldAt(["tv/Dark/S1/1.mkv", "tv/Dark/S2/1.mkv"]), "tv/Dark");
  assert.equal(heldAt(["tv/Dark/S1/1.mkv", "tv/Dark/S1/2.mkv"]), "tv/Dark/S1");
  assert.equal(heldAt(["tv/Dark/1.mkv", "tv/Dark 2/1.mkv"]), "tv");
});

test("a reload keeps Import's name filter, and the rest of the address", () => {
  const written = (address: string, name: string) => withImportName(new URLSearchParams(address), name);
  assert.equal(written("unmatched", "wild harbor"), "unmatched&path=wild+harbor");
  assert.equal(importNameOf(new URLSearchParams("unmatched&path=wild+harbor")), "wild harbor");
  assert.equal(written("unmatched&path=wild", ""), "unmatched", "the Library still opens its Import tab");
  assert.equal(written("step=import", "wild"), "step=import&path=wild", "setup stays on its step");
});
