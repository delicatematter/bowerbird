// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { libraryChanges, movedPast, put, ruleOf, hasTag, tagSuggestions, tagsOf, tagsText } from "../src/placement-rules.ts";

// A card moves past its neighbor in its column; Media paths of other columns between them stay put.
test("a Media path moved past another lands just before or just after it", () => {
  const order = ["standup", "series", "movies", "kids"];
  assert.deepEqual(movedPast(order, "movies", "standup", -1), ["movies", "standup", "series", "kids"]);
  assert.deepEqual(movedPast(order, "standup", "movies", 1), ["series", "movies", "standup", "kids"]);
});

test("a Media path given its first show rule lands last among shows and keeps its place among films", () => {
  const path = (id: string, ...kinds: string[]) => ({ id, placement: kinds.map((kind) => ({ kind, tags: [id] })) });
  const ids = (list: { id: string }[]) => list.map((entry) => entry.id);
  const list = [path("standup", "film"), path("kids", "film"), path("anime", "show"), path("news", "show")];
  assert.deepEqual(ids(put(list, path("standup", "film", "show"))), ["anime", "news", "standup", "kids"]);
  assert.deepEqual(ids(put(list, path("anime", "show"))), ["standup", "kids", "anime", "news"]);
  assert.deepEqual(ids(put(list, path("tv"))), ["standup", "kids", "anime", "news", "tv"]);
  const mixed = [path("standup", "film"), path("anime", "show"), path("docs", "film", "show"), path("news", "show")];
  assert.deepEqual(ids(put(mixed, path("standup", "film", "show"))), ["anime", "standup", "docs", "news"]);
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

test("an edited Library counts each Media path edited, added, moved or removed, and each Default", () => {
  const from = { media_paths: [{ id: "a", path: "/a" }, { id: "b", path: "/b" }, { id: "c", path: "/c" }], default_for_films: "a", default_for_shows: "b" };
  const [a, b, c] = from.media_paths;
  const none = { paths: [], defaults: [], count: 0 };
  assert.deepEqual(libraryChanges(from, { ...from }), none);
  assert.deepEqual(libraryChanges(from, { ...from, media_paths: [a, { ...b, path: "/other" }, c, { id: "d", path: "/d" }] }), { paths: ["b", "d"], defaults: [], count: 2 });
  assert.deepEqual(libraryChanges(from, { ...from, media_paths: [a, b], default_for_shows: "a" }), { paths: [], defaults: ["show"], count: 2 });
  assert.deepEqual(libraryChanges(from, { ...from, media_paths: [b, a, c] }), { ...none, paths: ["b", "a"], count: 2 });
});
