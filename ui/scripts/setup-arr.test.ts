// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { libraryWithout } from "../src/placement-rules.ts";
import { NO_ARR, allScanned, answerRefused, arrInput, carriesArr, folderNames, folderRows, foldersConfirmed, foldersPlaced, foldersWithout, libraryWith, missingHere, muchMore, unseenAnswers, unseenDrafts, unseenKey, unseenTyped, usualFolder, type Arr } from "../src/setup-arr.ts";

const folder = (path: string, titles: number, media_path_id: string | null = null) => ({ path, titles, media_path_id });
const source = (root_folders: ReturnType<typeof folder>[]) => ({ titles: 0, files: 0, wanted: 0, locked: 0, outside: 0, absent: 0, root_folders, profiles: [{ name: "4K", titles: 3, profile_id: "2160p-compressed" }] });
const arr: Arr = {
  ...NO_ARR,
  given: { radarr: { url: "http://radarr:7878", api_key: "k" }, sonarr: { url: " ", api_key: "" } },
  found: { radarr: source([folder("/data/docs/", 4), folder("/data/movies", 90)]), sonarr: source([folder("/data/tv", 20)]) },
};

test("an import confirms every Profile shown, and names only the sources given", () => {
  assert.deepEqual(arrInput({ ...arr, folders: { radarr: { "/data/movies": "movies" }, sonarr: {} } }, "any"), {
    radarr_url: "http://radarr:7878",
    radarr_api_key: "k",
    radarr_root_folders: { "/data/movies": "movies" },
    radarr_profiles: { "4K": "2160p-compressed" },
    profile_id: "any",
  });
  const changed = arrInput({ ...arr, profiles: { radarr: { "4K": "any" }, sonarr: {} } }, "any");
  assert.deepEqual(changed.radarr_profiles, { "4K": "any" });
});

test("setup carries what is typed until Check, and what Check found until the Media paths are saved", () => {
  const typed: Arr = { ...arr, found: undefined, given: { ...NO_ARR.given, sonarr: { url: "", api_key: "k" } } };
  const rows: [string, Arr, boolean, boolean][] = [
    ["nothing typed", NO_ARR, false, false],
    ["typed", typed, false, true],
    ["typed again after the Media paths", typed, true, true],
    ["typed, then cleared", { ...NO_ARR, edited: { "sonarr.api_key": true } }, false, false],
    ["checked", arr, false, true],
    ["checked, Media paths saved", { ...typed, found: arr.found }, true, false],
  ];
  for (const [name, held, saved, carried] of rows) assert.equal(carriesArr(held, saved), carried, name);
});

test("each root folder starts at its own path, or at the Media path it goes to", () => {
  const saved = [{ id: "films", path: "/media/films" }, { id: "kids", path: "/media/kids" }];
  assert.deepEqual(
    folderRows(arr, []).map((row) => row.folder),
    ["/data/docs", "/data/movies", "/data/tv"],
  );
  const again = folderRows({ ...arr, folders: { radarr: { "/data/movies": "films" }, sonarr: {} } }, saved);
  assert.deepEqual(
    again.map((row) => [row.from?.path, row.folder]),
    [["/data/docs/", "/data/docs"], ["/data/movies", "/media/films"], ["/data/tv", "/data/tv"], [undefined, "/media/kids"]],
  );
});

test("no two folders share a name, and a saved one keeps its own", () => {
  const names = folderNames(["/a/Movies", "/b/movies", "/c/b/movies", "/media/tv", ""], [{ id: "shows", path: "/media/tv" }]);
  assert.deepEqual([...names], [["/media/tv", "shows"], ["/a/Movies", "movies"], ["/b/movies", "b-movies"], ["/c/b/movies", "b-movies-2"]]);
});

test("a kind goes by default where most of its Titles are", () => {
  const rows = folderRows(arr, []);
  assert.equal(usualFolder("film", rows, {}, []), "/data/movies");
  assert.equal(usualFolder("show", rows, {}, []), "/data/tv");
  assert.equal(usualFolder("show", rows.slice(0, 2), {}, []), "/data/docs", "no show folder: the first");
  assert.equal(usualFolder("show", rows, { default_for_shows: "kids" }, [{ id: "kids", path: "/media/kids" }]), "/media/kids", "a saved one stays");
});

test("a folder two rows name is one Media path, and what the Library has stays", () => {
  const rows = folderRows(arr, []).map((row) => ({ ...row, folder: row.from?.source === "radarr" ? "/media/films" : row.folder }));
  const folders = rows.map((row) => row.folder);
  const names = folderNames(folders, []);
  const kids = { id: "kids", path: "/media/kids", placement: [{ tags: ["kids"] }] };
  assert.deepEqual(libraryWith({ media_paths: [kids], keep: 1 }, folders, names, { film: "/media/films", show: "/data/tv" }), {
    keep: 1,
    media_paths: [kids, { id: "films", path: "/media/films" }, { id: "tv", path: "/data/tv" }],
    default_for_films: "films",
    default_for_shows: "tv",
  });
  assert.deepEqual(foldersConfirmed(rows, names), { radarr: { "/data/docs/": "films", "/data/movies": "films" }, sonarr: { "/data/tv": "tv" } });
});

test("what is missing is summed over the Media paths, and a large difference stands out", () => {
  const row = (theirs: number, found: number, missing: number, missing_there: number) => ({ media_path_id: null, theirs, found, missing, missing_there, only_here: [], only_here_titles: 0 });
  assert.deepEqual(missingHere({ media_paths: [row(6, 0, 0, 0), row(5, 4, 3, 2)], not_matched: 2, read: true }), { missing: 3, there: 2, notFound: 7 });
  assert.deepEqual([[12, 2], [13, 2], [1100, 1000], [1101, 1000]].map(([here, there]) => muchMore(here ?? 0, there ?? 0)), [false, true, false, true]);
});

test("Next on the scans waits until every Media path's scan succeeded", () => {
  const at = "2026-12-23T10:00:00Z";
  const last_scan = { at, adopted: 0, known: 0, unmatched: 0, gone: 0 };
  const refused = { cause: "unreadable" as const, reason: "permission denied", at };
  const films = { media_path_id: "films", scanning: false, last_scan };
  const shows = { media_path_id: "shows", scanning: false };
  const cases: [string, Parameters<typeof allScanned>, boolean][] = [
    ["all succeeded", [[films, { ...shows, last_scan }], ["films", "shows"]], true],
    ["one refused", [[films, { ...shows, refused }], ["films", "shows"]], false],
    ["one refused after a good scan", [[films, { ...shows, last_scan, refused }], ["films", "shows"]], false],
    ["the refused one removed", [[films], ["films"]], true],
    ["one scanning again", [[films, { ...shows, last_scan, scanning: true }], ["films", "shows"]], false],
    ["one not scanned yet", [[films, shows], ["films", "shows"]], false],
    ["one just saved, not listed yet", [[films], ["films", "shows"]], false],
    ["no Media path", [[], []], false],
  ];
  for (const [name, given, next] of cases) assert.equal(allScanned(...given), next, name);
});

test("a removed Media path leaves the Library and the confirmed root folders", () => {
  const item = { media_paths: [{ id: "films", path: "/a" }, { id: "shows", path: "/b" }], default_for_films: "films", default_for_shows: "shows", keep: 1 };
  assert.deepEqual(libraryWithout(item, "shows", { default_for_shows: "films" }), { media_paths: [{ id: "films", path: "/a" }], default_for_films: "films", default_for_shows: "films", keep: 1 });
  assert.deepEqual(foldersWithout({ radarr: { "/data/movies": "films", "/data/docs": "shows" }, sonarr: { "/data/tv": "shows" } }, "shows"), { radarr: { "/data/movies": "films" }, sonarr: {} });
});

test("Rescan answers with what was typed, else the suggestion, and leaves an empty row waiting", () => {
  const one = (folder: string, suggested?: string) => ({
    source: "radarr" as const, folder, titles: 2, files: 2,
    suggested: suggested === undefined ? null : { path: suggested, files_found: 2, files_differ: 0, refused: null },
    typed: null, left_out: false,
  });
  const unseen = [one("/a", "/media/a"), one("/b", "/media/b"), one("/c"), one("/d", "/media/d"), one("/e", "/media/e")];
  const at = (folder: string) => unseenKey({ source: "radarr", folder });
  const typed = { [at("/b")]: { path: " /media/other " }, [at("/d")]: { path: "/media/d", out: true }, [at("/e")]: { path: "" } };
  assert.deepEqual(unseenAnswers(unseen, typed), [
    { source: "radarr", folder: "/a", path: "/media/a" },
    { source: "radarr", folder: "/b", path: "/media/other" },
    { source: "radarr", folder: "/d", path: null },
  ]);
});

test("what was typed is kept once, and comes back after a restart under what is typed since", () => {
  const one = (folder: string, kept: { typed?: string; left_out?: boolean } = {}) => ({
    source: "radarr" as const, folder, titles: 2, files: 2, typed: null, left_out: false, ...kept,
    suggested: { path: "/media/a", files_found: 2, files_differ: 0, refused: null },
  });
  const at = (folder: string) => unseenKey({ source: "radarr", folder });
  const typed = { [at("/b")]: { path: "/media/b" }, [at("/c")]: { out: true }, [at("/d")]: { path: "" }, [at("/e")]: { path: "/media/a" } };
  const drafts = unseenDrafts(["/a", "/b", "/c", "/d", "/e"].map((folder) => one(folder)), typed);
  assert.deepEqual(drafts, [
    { source: "radarr", folder: "/b", path: "/media/b" },
    { source: "radarr", folder: "/c", path: null },
    { source: "radarr", folder: "/d", path: "" },
  ]);
  const kept = [one("/a"), one("/b", { typed: "/media/b" }), one("/c", { left_out: true }), one("/d", { typed: "" })];
  assert.deepEqual(unseenDrafts(kept, typed), [], "all kept");
  assert.deepEqual(unseenAnswers(kept, unseenTyped(kept, {})), [
    { source: "radarr", folder: "/a", path: "/media/a" },
    { source: "radarr", folder: "/b", path: "/media/b" },
    { source: "radarr", folder: "/c", path: null },
  ]);
  assert.deepEqual(unseenDrafts(kept, { [at("/c")]: { out: false } }), [{ source: "radarr", folder: "/c", path: "/media/a" }], "ticked off again");
});

test("a placed folder goes to the Media path that holds it, and to no other with a like name", () => {
  const saved = [{ id: "movies", path: "/media/movies" }, { id: "old", path: "/media/movies-old" }];
  const placed = [{ source: "radarr" as const, folder: "/data/films", path: "/media/movies-old/a" }, { source: "sonarr" as const, folder: "/data/tv", path: "/elsewhere" }];
  assert.deepEqual(foldersPlaced({ radarr: { "/data/movies": "movies" }, sonarr: {} }, placed, saved), { radarr: { "/data/movies": "movies", "/data/films": "old" }, sonarr: {} });
});

test("a refused Rescan names the row it was sent for, and any other error names none", () => {
  const sent = [{ source: "radarr" as const, folder: "/a", path: "/x" }, { source: "sonarr" as const, folder: "/b", path: "/x" }];
  assert.deepEqual(answerRefused("folders.1.path: no such folder", sent), { key: unseenKey({ source: "sonarr", folder: "/b" }), why: "no such folder" });
  for (const message of [undefined, "no import waits for a folder", "folders.2.path: no such folder"]) assert.equal(answerRefused(message, sent), undefined);
});
