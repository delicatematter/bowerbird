import assert from "node:assert/strict";
import { test } from "node:test";
import { adoptInput, asked, matchOf, needsMatch, seasonAired, shortPaths, startsTicked, unsureWords, type Listed } from "../src/import-rows.ts";
import type { TitleMetadata, TitleSearchOutput } from "../src/types.ts";

const title = (kind: TitleMetadata["kind"], name: string, year: number, tmdb_id: number) => ({ kind, name, year, ids: { tmdb_id }, parts: [] }) as unknown as TitleMetadata;
const answer = (...titles: TitleMetadata[]) => titles.map((one) => ({ title: one })) as TitleSearchOutput["titles"];
const row = (name: string, year?: number): Listed => ({
  media_path_id: "films",
  path: `${name}/${name}.mkv`,
  reason: "not_imported",
  found: { kind: "film", name, year: year ?? null, ids: {}, files: 1, bytes: 1, resolutions: [], seasons: {} } as unknown as Listed["found"],
});
const heat = title("film", "Heat", 1995, 949);
const other = title("film", "The Heat", 2013, 136795);

test("only a sure match starts ticked; an unsure one, several or none wait on a person", () => {
  const sure = matchOf({ titles: answer(other, heat), fit: { sure: "yes", ids: [{ tmdb_id: 949 }] } });
  assert.equal(sure.title, heat, "the one that fits, not the first");
  const unsure = matchOf({ titles: answer(heat), fit: { sure: "no", ids: [{ tmdb_id: 949 }] } });
  const several = matchOf({ titles: answer(heat, other), fit: { sure: "several", ids: [{ tmdb_id: 949 }, { tmdb_id: 136795 }] } });
  const none = matchOf({ titles: answer(), fit: { sure: "none", ids: [] } });
  assert.deepEqual([sure, unsure, several, none].map(startsTicked), [true, false, false, false]);
  assert.deepEqual([sure, unsure, several, none].map(needsMatch), [false, true, true, true]);
  assert.deepEqual([startsTicked({}), needsMatch({})], [false, false], "not answered yet");
  assert.equal(several.title, undefined, "nothing is taken as the first of several");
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

test("a season counts what is out by now, from its own first air date", () => {
  const part = (season: number, air?: string) => ({ season, release_dates: { air } }) as unknown as TitleMetadata["parts"][number];
  const parts = [part(0, "2016-05-01"), part(1), part(1, "2017-12-01"), part(2, "2026-12-30")];
  assert.deepEqual(seasonAired(parts, [true, true, true, false], 1), { out: 2, year: "2017" });
  assert.deepEqual(seasonAired(parts, [true, true, true, false], 2), { out: 0, year: "2026" });
});
