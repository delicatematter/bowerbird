// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { hasTag, kindSwitched, lacking, lastFor, libraryChanges, libraryWithout, movedPast, put, ruleOf, stepPast, tagSuggestions, tagsOf, tagsText } from "../src/placement-rules.ts";

/** A Media path that takes the Kinds of its letters: `f` films, `s` shows. */
const path = (id: string, kinds: string, ...tags: string[]) => ({
  id,
  ...(kinds.includes("f") && { films: true }),
  ...(kinds.includes("s") && { shows: true }),
  ...(tags.length > 0 && { tags: tags.map((tag) => [tag]) }),
});
const ids = (list: { id: string }[]) => list.map((entry) => entry.id);

test("a Media path moved past another lands just before or just after it", () => {
  const order = ["standup", "series", "movies", "kids"];
  assert.deepEqual(movedPast(order, "movies", "standup", -1), ["movies", "standup", "series", "kids"]);
  assert.deepEqual(movedPast(order, "standup", "movies", 1), ["series", "movies", "standup", "kids"]);
});

test("an arrow moves a Media path past the next that shares a Kind with it, and is off with none that way", () => {
  const list = [path("4k", "f", "4k"), path("anime", "s", "anime"), path("kids", "fs", "kids"), path("movies", "f"), path("series", "s"), path("concerts", "")];
  const cases: [string, -1 | 1, string | undefined][] = [
    ["4k", -1, undefined],
    ["4k", 1, "kids"],
    ["anime", -1, undefined],
    ["anime", 1, "kids"],
    ["kids", -1, "anime"],
    ["kids", 1, "movies"],
    ["movies", 1, undefined],
    ["series", -1, "kids"],
    ["concerts", -1, undefined],
  ];
  for (const [id, by, past] of cases) assert.equal(stepPast(list, list.find((one) => one.id === id)!, by)?.past.id, past, `${id} ${by}`);
});

test("a move that leaves a Media path with no Tag above another asks for one on it", () => {
  const list = [path("kids", "fs", "kids"), path("4k", "f", "4k"), path("movies", "f")];
  const [kids, uhd, movies] = list;
  assert.equal(stepPast(list, uhd, 1)?.asks, movies, "the last passed from above");
  assert.equal(stepPast(list, movies, -1)?.asks, movies, "the last moved up");
  assert.equal(stepPast(list, kids, 1)?.asks, undefined);
});

test("a Media path given a Kind goes just above the last of it, so that one still takes the rest", () => {
  const list = [path("standup", "f", "standup"), path("movies", "f"), path("anime", "s", "anime"), path("series", "s")];
  assert.deepEqual(ids(put(list, path("new", "f", "new"))), ["standup", "new", "movies", "anime", "series"]);
  assert.deepEqual(ids(put(list, path("tv", ""))), ["standup", "movies", "anime", "series", "tv"]);
  const last = [path("series", "s"), path("anime", "f", "anime"), path("movies", "f")];
  const both = put(last, path("anime", "fs", "anime"));
  assert.deepEqual([lastFor(both, "show")?.id, lastFor(both, "film")?.id], ["series", "movies"]);
});

test("a rule of film and comedy saves as Config writes it", () => {
  assert.deepEqual(ruleOf("film", "Comedy"), { kind: "film", tags: ["comedy"] });
});

test("typed Tags are split, normalized and kept once", () => {
  assert.deepEqual(ruleOf("film", " comedy, Horror , comedy"), { kind: "film", tags: ["comedy", "horror"] });
  assert.deepEqual(ruleOf("show", " , "), { kind: "show" });
});

test("suggestions keep what is typed and skip Tags already in it", () => {
  assert.deepEqual(tagSuggestions("comedy, h", ["comedy", "horror", "history", "film"]), ["comedy, horror", "comedy, history"]);
  assert.deepEqual(tagSuggestions("talk s", ["talk-show", "comedy"]), ["talk show"]);
});

test("a Tag typed with a space is one Tag, and reads back as one", () => {
  assert.deepEqual(ruleOf("show", "talk show"), { kind: "show", tags: ["talk-show"] });
  assert.deepEqual(tagsOf("Stand-Up Comedy, late-night show"), ["stand-up-comedy", "late-night-show"]);
  assert.deepEqual(tagsOf(tagsText(["talk-show", "comedy"])), ["talk-show", "comedy"]);
});

test("stand-up, standup and stand up are one Tag, the first spelling kept", () => {
  for (const typed of ["stand-up", "standup", "stand up"]) assert.ok(hasTag(["standup"], typed) && hasTag(["stand-up"], typed), typed);
  assert.deepEqual(tagsOf("stand up, standup, stand-up"), ["stand-up"]);
});

test("an edited Library counts each Media path edited, added, moved or removed", () => {
  const from = { media_paths: [{ id: "a", path: "/a" }, { id: "b", path: "/b" }, { id: "c", path: "/c" }] };
  const [a, b, c] = from.media_paths;
  assert.deepEqual(libraryChanges(from, { ...from }), { paths: [], count: 0 });
  assert.deepEqual(libraryChanges(from, { media_paths: [a, { ...b, path: "/other" }, c, { id: "d", path: "/d" }] }), { paths: ["b", "d"], count: 2 });
  assert.deepEqual(libraryChanges(from, { media_paths: [a, b] }), { paths: [], count: 1 });
  assert.deepEqual(libraryChanges(from, { media_paths: [b, a, c] }), { paths: ["b", "a"], count: 2 });
});

test("a Kind switched off keeps the Tags, and switched on again is as saved", () => {
  const kids = path("kids", "fs", "kids");
  const off = kindSwitched(kids, "show", false);
  assert.deepEqual(off, path("kids", "f", "kids"));
  assert.deepEqual(kindSwitched(off, "show", true), kids);
});

test("a Media path needs a Kind, a Tag unless it is the last for all it takes, and a download folder with a client", () => {
  const above = [path("4k", "f", "4k")];
  const cases: [string, object[], { id: string; download_folder?: string }, boolean, ReturnType<typeof lacking>][] = [
    ["takes nothing", [path("a", "")], path("a", ""), false, ["kind"]],
    ["the last for both", [...above, path("a", "fs")], path("a", "fs"), false, []],
    ["the last for films alone", [path("a", "fs"), path("series", "s")], path("a", "fs"), false, ["tags"]],
    ["the last for films alone, with a Tag", [path("a", "fs", "x"), path("series", "s")], path("a", "fs", "x"), false, []],
    ["no download folder", [path("a", "f")], { ...path("a", "f"), download_folder: " " }, true, ["download_folder"]],
    ["all given", [path("a", "f")], { ...path("a", "f"), download_folder: "/dl" }, true, []],
  ];
  for (const [name, media_paths, one, asked, lacks] of cases) assert.deepEqual(lacking({ media_paths }, one, asked), lacks, name);
});

test("with a Media path removed the next last takes the rest, and one left alone takes both", () => {
  const list = [path("4k", "f", "4k"), path("movies", "f"), path("series", "s")];
  const left = libraryWithout({ media_paths: list, keep: 1 }, "movies");
  assert.deepEqual(left, { media_paths: [list[0], list[2]], keep: 1 });
  assert.equal(lastFor(left.media_paths as typeof list, "film"), list[0]);
  assert.deepEqual(libraryWithout({ media_paths: list.slice(0, 2) }, "movies"), { media_paths: [path("4k", "fs", "4k")] });
});
