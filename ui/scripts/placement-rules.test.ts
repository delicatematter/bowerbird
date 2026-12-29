// pnpm check
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { addedId, hasTag, kindSwitched, lacking, lastFor, libraryChanges, libraryWithout, movedPast, put, stepPast, TAG_MAX_CHARS, tagOf, tagSuggestions, tagTooLong, tagsFitting, tagsOf, tagsText } from "../src/placement-rules.ts";

/** A Media path that takes the Kinds of its letters: `f` films, `s` shows. */
const path = (id: string, kinds: string, ...tags: string[]) => ({
  id,
  ...(kinds.includes("f") && { films: true }),
  ...(kinds.includes("s") && { shows: true }),
  ...(tags.length > 0 && { tags: tags.map((tag) => [tag]) }),
});
const ids = (list: { id: string }[]) => list.map((entry) => entry.id);

test("a tag has the form and the limit Rust gives it", () => {
  const cases = JSON.parse(readFileSync(new URL("../../crates/bowerbird-core/src/tag_forms.json", import.meta.url), "utf8")) as { max_chars: number; forms: [string, string | null][] };
  for (const [raw, form] of cases.forms) assert.equal(tagOf(raw), form ?? "", raw);
  assert.equal(TAG_MAX_CHARS, cases.max_chars);
  // Characters, not UTF-16 units: each of these is two.
  assert.deepEqual([0, 1].map((more) => tagTooLong("𠮷".repeat(cases.max_chars + more))), [false, true]);
});

test("a media path moved past another lands just before or just after it", () => {
  const order = ["standup", "series", "movies", "kids"];
  assert.deepEqual(movedPast(order, "movies", "standup", -1), ["movies", "standup", "series", "kids"]);
  assert.deepEqual(movedPast(order, "standup", "movies", 1), ["series", "movies", "standup", "kids"]);
});

test("an arrow moves a media path past the next one whatever it takes, and is off only at the ends", () => {
  const list = [path("4k", "f", "4k"), path("anime", "s", "anime"), path("kids", "fs", "kids"), path("movies", "f"), path("series", "s"), path("concerts", "")];
  const cases: [string, -1 | 1, string | undefined][] = [
    ["4k", -1, undefined],
    ["4k", 1, "anime"],
    ["anime", -1, "4k"],
    ["anime", 1, "kids"],
    ["kids", -1, "anime"],
    ["kids", 1, "movies"],
    ["movies", 1, "series"],
    ["series", -1, "movies"],
    ["series", 1, "concerts"],
    ["concerts", -1, "series"],
    ["concerts", 1, undefined],
  ];
  for (const [id, by, past] of cases) assert.equal(stepPast(list, list.find((one) => one.id === id)!, by)?.past.id, past, `${id} ${by}`);
});

test("a move that leaves a media path with no tag above another asks for one on it", () => {
  const list = [path("kids", "fs", "kids"), path("4k", "f", "4k"), path("movies", "f")];
  const [kids, uhd, movies] = list;
  assert.equal(stepPast(list, uhd, 1)?.asks, movies, "the last passed from above");
  assert.equal(stepPast(list, movies, -1)?.asks, movies, "the last moved up");
  assert.equal(stepPast(list, kids, 1)?.asks, undefined);
});

test("a move past a media path that shares no kind asks for no tag", () => {
  const list = [path("movies", "f"), path("series", "s"), path("concerts", "")];
  const [movies, series, concerts] = list;
  assert.deepEqual(stepPast(list, series, -1), { past: movies, asks: undefined });
  assert.deepEqual(stepPast(list, movies, 1), { past: series, asks: undefined });
  assert.deepEqual(stepPast(list, series, 1), { past: concerts, asks: undefined });
});

test("a line shows every tag that fits, and keeps room for the count and what follows", () => {
  const tags = [50, 50, 50, 50];
  const line = { gap: 10, more: 40, after: 0 };
  assert.equal(tagsFitting(tags, { ...line, room: 230 }), 4, "all fit, so no count takes room");
  assert.equal(tagsFitting(tags, { ...line, room: 229 }), 3);
  assert.equal(tagsFitting(tags, { ...line, room: 219 }), 2);
  assert.equal(tagsFitting(tags, { ...line, room: 230, after: 20 }), 2);
  assert.equal(tagsFitting(tags, { ...line, room: 0 }), 0);
  const long = [300, 40];
  assert.equal(tagsFitting(long, { ...line, room: 106 }), 1, "cut to 56, beside the count");
  assert.equal(tagsFitting(long, { ...line, room: 105 }), 0, "too little of it is left");
  assert.equal(tagsFitting([300], { ...line, room: 56 }), 1);
  assert.equal(tagsFitting([40, 300], { ...line, room: 90 }), 1, "a short one stands whole");
  assert.equal(tagsFitting([40, 300], { ...line, room: 89 }), 0);
  assert.equal(tagsFitting([], { ...line, room: 100, after: 20 }), 0);
});

test("a media path given a kind goes just above the last of it, so that one still takes the rest", () => {
  const list = [path("standup", "f", "standup"), path("movies", "f"), path("anime", "s", "anime"), path("series", "s")];
  assert.deepEqual(ids(put(list, path("new", "f", "new"))), ["standup", "new", "movies", "anime", "series"]);
  assert.deepEqual(ids(put(list, path("tv", ""))), ["standup", "movies", "anime", "series", "tv"]);
  assert.equal(addedId(list, put(list, path("new", "f", "new"))), "new", "the one added, not the last");
  assert.equal(addedId([], [path("films", "fs")]), "films");
  const last = [path("series", "s"), path("anime", "f", "anime"), path("movies", "f")];
  const both = put(last, path("anime", "fs", "anime"));
  assert.deepEqual([lastFor(both, "show")?.id, lastFor(both, "film")?.id], ["series", "movies"]);
});

test("typed tags are split, normalized and kept once", () => {
  assert.deepEqual(tagsOf(" comedy, Horror , comedy"), ["comedy", "horror"]);
  assert.deepEqual(tagsOf(" , "), []);
});

test("suggestions keep what is typed and skip tags already in it", () => {
  assert.deepEqual(tagSuggestions("comedy, h", ["comedy", "horror", "history", "film"]), ["comedy, horror", "comedy, history"]);
  assert.deepEqual(tagSuggestions("sh", ["film", "show"]), ["show"], "a kind a rule gave is a tag like any other");
  assert.deepEqual(tagSuggestions("talk s", ["talk-show", "comedy"]), ["talk show"]);
});

test("a tag typed with a space is one tag, and reads back as one", () => {
  assert.deepEqual(tagsOf("talk show"), ["talk-show"]);
  assert.deepEqual(tagsOf("Stand-Up Comedy, late-night show"), ["stand-up-comedy", "late-night-show"]);
  assert.deepEqual(tagsOf(tagsText(["talk-show", "comedy"])), ["talk-show", "comedy"]);
});

test("stand-up, standup and stand up are one tag, the first spelling kept", () => {
  for (const typed of ["stand-up", "standup", "stand up"]) assert.ok(hasTag(["standup"], typed) && hasTag(["stand-up"], typed), typed);
  assert.deepEqual(tagsOf("stand up, standup, stand-up"), ["stand-up"]);
});

test("an edited library counts each media path edited, added, moved or removed", () => {
  const from = { media_paths: [{ id: "a", path: "/a" }, { id: "b", path: "/b" }, { id: "c", path: "/c" }] };
  const [a, b, c] = from.media_paths;
  assert.deepEqual(libraryChanges(from, { ...from }), { paths: [], count: 0 });
  assert.deepEqual(libraryChanges(from, { media_paths: [a, { ...b, path: "/other" }, c, { id: "d", path: "/d" }] }), { paths: ["b", "d"], count: 2 });
  assert.deepEqual(libraryChanges(from, { media_paths: [a, b] }), { paths: [], count: 1 });
  assert.deepEqual(libraryChanges(from, { media_paths: [b, a, c] }), { paths: ["b", "a"], count: 2 });
});

test("a kind switched off keeps the tags, and switched on again is as saved", () => {
  const kids = path("kids", "fs", "kids");
  const off = kindSwitched(kids, "show", false);
  assert.deepEqual(off, path("kids", "f", "kids"));
  assert.deepEqual(kindSwitched(off, "show", true), kids);
});

test("a media path needs a kind, a tag unless it is the last for all it takes, and a download folder", () => {
  const above = [path("4k", "f", "4k")];
  const cases: [string, object[], { id: string; download_folder?: string }, ReturnType<typeof lacking>][] = [
    ["takes nothing", [path("a", "")], path("a", ""), ["kind"]],
    ["the last for both", [...above, path("a", "fs")], path("a", "fs"), []],
    ["the last for films alone", [path("a", "fs"), path("series", "s")], path("a", "fs"), ["tags"]],
    ["the last for films alone, with a tag", [path("a", "fs", "x"), path("series", "s")], path("a", "fs", "x"), []],
    ["a blank download folder", [path("a", "f")], { ...path("a", "f"), download_folder: " " }, ["download_folder"]],
    ["no download folder", [path("a", "f")], { ...path("a", "f"), download_folder: undefined }, ["download_folder"]],
  ];
  for (const [name, media_paths, one, lacks] of cases) assert.deepEqual(lacking({ media_paths }, { download_folder: "/dl", ...one }), lacks, name);
});

test("with a media path removed the next last takes the rest, and one left alone takes both", () => {
  const list = [path("4k", "f", "4k"), path("movies", "f"), path("series", "s")];
  const left = libraryWithout({ media_paths: list, keep: 1 }, "movies");
  assert.deepEqual(left, { media_paths: [list[0], list[2]], keep: 1 });
  assert.equal(lastFor(left.media_paths as typeof list, "film"), list[0]);
  assert.deepEqual(libraryWithout({ media_paths: list.slice(0, 2) }, "movies"), { media_paths: [path("4k", "fs", "4k")] });
});
