// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { kindSwitched, lacking, libraryChanges, movedPast, put, ruleOf, shares, hasTag, tagSuggestions, tagsOf, tagsText, takes, withRulesOf } from "../src/placement-rules.ts";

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

const MOVIES = { id: "movies", path: "/movies" };
const TV = { id: "tv", path: "/tv" };
const KIDS = { id: "kids", path: "/kids", placement: [{ kind: "show", tags: ["kids"] }, { kind: "film", tags: ["family"] }] };
const LIBRARY = { media_paths: [MOVIES, TV, KIDS], default_for_films: "movies", default_for_shows: "tv" };

test("a rule changed or added under one Kind leaves the other Kind's rules as they are", () => {
  const [show, film] = KIDS.placement as { kind: "film" | "show"; tags: string[] }[];
  const anime = { kind: "show" as const, tags: ["anime"] };
  assert.deepEqual(withRulesOf([show, film], "show", [show, anime]), [show, film, anime]);
  assert.deepEqual(withRulesOf([show, film], "show", [anime]), [anime, film]);
  assert.deepEqual(withRulesOf([show, film], "film", []), [show]);
});

test("a Media path put to use for both Kinds has a rule to fill in for each", () => {
  const plain = { id: "new", path: "/new" };
  const library = { ...LIBRARY, media_paths: [...LIBRARY.media_paths, plain] };
  const films = kindSwitched(library, library, plain, "film", true);
  const both = kindSwitched(library, library, films.mediaPath, "show", true);
  assert.deepEqual(both, { mediaPath: { ...plain, placement: [{ kind: "film" }, { kind: "show" }] }, defaults: {} });
  assert.ok(takes(library, both.mediaPath, "film") && takes(library, both.mediaPath, "show"));
});

test("a Kind switched off drops only its own rules, and both off leaves none", () => {
  const films = kindSwitched(LIBRARY, LIBRARY, KIDS, "show", false).mediaPath;
  assert.deepEqual(films, { ...KIDS, placement: [{ kind: "film", tags: ["family"] }] });
  assert.deepEqual(kindSwitched(LIBRARY, LIBRARY, films, "film", false), { mediaPath: { id: "kids", path: "/kids" }, defaults: {} });
});

test("a Kind switched off and on again is as saved", () => {
  const off = kindSwitched(LIBRARY, LIBRARY, KIDS, "show", false).mediaPath;
  assert.deepEqual(kindSwitched(LIBRARY, LIBRARY, off, "show", true), { mediaPath: KIDS, defaults: {} });
});

test("a Default switched off goes to the first other Media path, and comes back when switched on", () => {
  const off = kindSwitched(LIBRARY, LIBRARY, MOVIES, "film", false);
  assert.deepEqual(off, { mediaPath: MOVIES, defaults: { default_for_films: "tv" } });
  const edited = { ...LIBRARY, ...off.defaults };
  assert.ok(!takes(edited, MOVIES, "film"));
  assert.deepEqual(kindSwitched(edited, LIBRARY, MOVIES, "film", true), { mediaPath: MOVIES, defaults: { default_for_films: "movies" } });
});

test("a Kind switched on again takes the rules it is given, also for a Default with none", () => {
  const typed = [{ kind: "show" as const, tags: ["anime"] }];
  const off = kindSwitched(LIBRARY, LIBRARY, KIDS, "show", false).mediaPath;
  assert.deepEqual(kindSwitched(LIBRARY, LIBRARY, off, "show", true, typed).mediaPath.placement, [KIDS.placement[1], ...typed]);
  assert.deepEqual(kindSwitched(LIBRARY, LIBRARY, MOVIES, "film", true, []).mediaPath, MOVIES);
});

test("a Media path needs a Kind, a Tag for each that is not its Default, and a download folder with a client", () => {
  const library = { default_for_films: "movies", default_for_shows: "tv" };
  const film = { kind: "film" as const, tags: ["4k"] };
  const cases: [string, Parameters<typeof lacking>, ReturnType<typeof lacking>][] = [
    ["takes nothing", [library, { id: "a" }, false], ["placement"]],
    ["a Tag", [library, { id: "a", placement: [film] }, false], []],
    ["one Kind of two with no Tag", [library, { id: "a", placement: [film, { kind: "show" }] }, false], ["placement"]],
    ["a Default needs none", [library, { id: "movies" }, false], []],
    ["made the Default with its row still empty", [library, { id: "movies", placement: [{ kind: "film" }] }, false], []],
    ["a Default, on for the other Kind too", [library, { id: "movies", placement: [{ kind: "show" }] }, false], ["placement"]],
    ["no download folder", [library, { id: "movies", download_folder: " " }, true], ["download_folder"]],
    ["all given", [library, { id: "movies", download_folder: "/dl" }, true], []],
  ];
  for (const [name, given, lacks] of cases) assert.deepEqual(lacking(...given), lacks, name);
});

test("a Kind asks for Tags once two Media paths take it, whichever is its Default", () => {
  const anime = { id: "anime", placement: [{ kind: "show" as const, tags: ["anime"] }] };
  const [movies, tv] = [{ id: "movies" }, { id: "tv" }];
  const library = (media_paths: object[], films: string, shows: string) => ({ media_paths, default_for_films: films, default_for_shows: shows });
  const cases: [string, ReturnType<typeof library>, string, string[]][] = [
    ["one path", library([movies], "movies", "movies"), "movies", []],
    ["one path a Kind", library([movies, tv], "movies", "tv"), "tv", []],
    ["the Default of two", library([movies, tv, anime], "movies", "tv"), "tv", ["show"]],
    ["the other of two", library([movies, tv, anime], "movies", "tv"), "anime", ["show"]],
    ["the Default handed on", library([movies, tv, anime], "movies", "anime"), "anime", []],
    ["a new one beside the first", library([movies, { ...anime, id: "added" }], "movies", "movies"), "added", ["show"]],
  ];
  for (const [name, of, id, kinds] of cases) {
    const own = of.media_paths.find((one) => (one as { id: string }).id === id) ?? {};
    assert.deepEqual((["film", "show"] as const).filter((kind) => takes(of, own, kind) && shares(of, id, kind)), kinds, name);
  }
});
