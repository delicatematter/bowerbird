// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_ARR, allScanned, answerRefused, arrInput, broughtIn, connected, connectionLacks, carriesArr, foldersConfirmed, foldersPlaced, foldersWithout, foundWith, isAsked, isFilled, libraryFilled, onlyOf, posterMix, scanShown, scannedSince, scansToAsk, scansToStart, shownFound, titlesNotFound, typedOver, unseenAnswered, unseenAnswers, unseenDrafts, unseenKey, unseenTyped, withRead, type Arr } from "../src/setup-arr.ts";

const folder = (path: string, titles: number, media_path_id: string | null = null) => ({ path, titles, media_path_id });
const source = (root_folders: ReturnType<typeof folder>[]) => ({ titles: 0, files: 0, wanted: 0, locked: 0, root_folders, profiles: [{ name: "4K", titles: 3, profile_id: "2160p-compressed" }] });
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

test("setup carries what is typed until Connect, and what Connect found until the Media paths are saved", () => {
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

const pathsOf = (item: Record<string, unknown>) => (item.media_paths as { id: string; path: string }[]).map(({ id, path }) => `${id} ${path}`);

test("each root folder is filled in at its own path, and a kind goes where most of its Titles are", () => {
  const { item, roots, filled } = libraryFilled(arr, {});
  assert.deepEqual(item, {
    media_paths: [{ id: "docs", path: "/data/docs" }, { id: "movies", path: "/data/movies", films: true }, { id: "tv", path: "/data/tv", shows: true }],
  });
  assert.equal(filled, true);
  assert.deepEqual(roots.map(({ kind, id, titles }) => [kind, id, titles]), [["film", "docs", 4], ["film", "movies", 90], ["show", "tv", 20]]);
  const films = libraryFilled({ ...arr, found: { radarr: arr.found?.radarr ?? null, sonarr: null } }, {});
  assert.deepEqual(films.item.media_paths, [{ id: "docs", path: "/data/docs", shows: true }, { id: "movies", path: "/data/movies", films: true }], "no show folder: the first");
});

test("what the Library has stays, and a root folder of a Media path adds none", () => {
  const kids = { id: "kids", path: "/media/kids", films: true, tags: [["kids"]] };
  const saved = { media_paths: [kids, { id: "films", path: "/media/films", films: true }], keep: 1 };
  const { item, roots } = libraryFilled({ found: { radarr: source([folder("/data/movies", 90, "films")]), sonarr: arr.found?.sonarr ?? null }, folders: NO_ARR.folders }, saved);
  assert.deepEqual(item, { ...saved, media_paths: [...saved.media_paths, { id: "tv", path: "/data/tv", shows: true }] });
  assert.deepEqual(roots.map((one) => one.id), ["films", "tv"]);
});

test("with every root folder a Media path nothing is filled in, and one left out once stays out", () => {
  const saved = { media_paths: [{ id: "films", path: "/media/films", films: true }, { id: "tv", path: "/data/tv", shows: true }] };
  const again = libraryFilled({ ...arr, folders: { radarr: { "/data/movies": "films" }, sonarr: {} } }, saved);
  assert.equal(again.filled, false);
  assert.equal(again.item, saved);
  assert.deepEqual(again.roots.map(({ path, id }) => [path, id]), [["/data/movies", "films"], ["/data/tv", "tv"]]);
});

test("a Media path takes the download folder of the app it came from, and none where two differ", () => {
  const from = (radarr: string[], sonarr: string[]) => ({ found: { radarr: source(radarr.map((path) => folder(path, 1))), sonarr: source(sonarr.map((path) => folder(path, 1))) }, folders: NO_ARR.folders });
  const both = { default: "/dl", radarr: "/dl/movies", sonarr: "/dl/tv" };
  const cases: [string, Parameters<typeof libraryFilled>, Record<string, string | undefined>][] = [
    ["each its own", [from(["/films"], ["/shows"]), {}, both], { films: "/dl/movies", shows: "/dl/tv" }],
    ["two that differ", [from(["/all"], ["/all"]), {}, both], { all: undefined }],
    ["two alike", [from(["/all"], ["/all"]), {}, { ...both, sonarr: "/dl/movies" }], { all: "/dl/movies" }],
    ["no folder of its own", [from(["/films"], []), {}, { ...both, radarr: null }], { films: "/dl" }],
    ["no app", [from([], []), { media_paths: [{ id: "a", path: "/a" }, { id: "b", path: "/b", download_folder: "/mine" }] }, both], { a: "/dl", b: "/mine" }],
    ["no client", [from(["/films"], []), {}, { default: null, radarr: null, sonarr: null }], { films: undefined }],
  ];
  for (const [name, given, folders] of cases) {
    const { item, filled } = libraryFilled(...given);
    const paths = item.media_paths as { id: string; download_folder?: string }[];
    assert.deepEqual(Object.fromEntries(paths.map((one) => [one.id, one.download_folder])), folders, name);
    assert.equal(filled, true, name);
  }
});

test("no two Media paths filled in share a name, and one folder both apps use is one", () => {
  const { item, roots } = libraryFilled({ found: { radarr: source([folder("/a/Movies", 1), folder("/b/movies", 1), folder("/c/b/movies/", 1)]), sonarr: source([folder("/a/Movies/", 1)]) }, folders: NO_ARR.folders }, {});
  assert.deepEqual(pathsOf(item), ["movies /a/Movies", "b-movies /b/movies", "b-movies-2 /c/b/movies"]);
  assert.equal(roots.at(-1)?.id, "movies");
});

test("Next confirms each root folder's Media path, but for one removed", () => {
  const { roots } = libraryFilled(arr, {});
  assert.deepEqual(foldersConfirmed(roots, ["movies", "tv", "added"]), { radarr: { "/data/movies": "movies" }, sonarr: { "/data/tv": "tv" } });
});

test("the Titles Radarr and Sonarr have files of that Bowerbird does not find are summed over the Media paths", () => {
  const row = (theirs: number, titles_not_found: number) => ({ media_path_id: null, theirs, found: 0, missing: 0, titles_not_found });
  assert.equal(titlesNotFound({ media_paths: [row(60, 2), row(5, 1)], not_matched: 2, read: true }), 3);
});

test("the row of posters takes films and shows in turn, and one kind makes up for the other", () => {
  const few = (letter: string, count: number) => Array.from({ length: count }, (_, at) => `${letter}${at}`);
  const mix = (films: number, shows: number) => posterMix(few("f", films), few("s", shows), 8).join(" ");
  assert.equal(mix(20, 20), "f0 s0 f1 s1 f2 s2 f3 s3");
  assert.equal(mix(20, 1), "f0 s0 f1 f2 f3 f4 f5 f6");
  assert.equal(mix(2, 20), "f0 s0 f1 s1 s2 s3 s4 s5");
  assert.equal(mix(3, 2), "f0 s0 f1 s1 f2");
  assert.equal(mix(0, 0), "");
});

test("the ended scans say what the Library holds, or what they found while it holds nothing", () => {
  const numbers = (of: Parameters<typeof broughtIn>[0]) => broughtIn(of).match(/\d[\d,]*/g);
  assert.deepEqual(numbers({ found: 6200, films: 1346, shows: 44 }), ["1,346", "44"]);
  assert.deepEqual(numbers({ found: 9, films: 5, shows: 0 }), ["5"], "no show");
  assert.deepEqual(numbers({ found: 12, films: 0, shows: 0 }), ["12"]);
});

test("a scan's reels wind only against a known total, and stand once it starts", () => {
  const path = { media_path_id: "films", held: { bytes: 0, files: 3, titles: 0 }, scanning: true };
  const last_scan = { at: "2026-12-23T10:00:00Z", adopted: 0, known: 0, unmatched: 0, gone: 0 };
  const cases: [string, Parameters<typeof scanShown>, number | undefined, number[]][] = [
    ["folders still listed", [{ ...path, progress: { files: 412 } }], 0, [412]],
    ["the total known", [{ ...path, progress: { files: 1300, done: 325 } }], 0.25, [325, 1300]],
    ["the stream is newer", [{ ...path, progress: { files: 10, done: 1 } }, { files: 10, done: 5 }], 0.5, [5, 10]],
    ["an empty folder", [{ ...path, progress: { files: 0, done: 0 } }], 0, [0, 0]],
    ["ended", [{ ...path, scanning: false, last_scan: { ...last_scan, files: 116 } }], 1, [116]],
    ["ended, by an older build", [{ ...path, scanning: false, last_scan }], 1, [3]],
    ["not started", [{ ...path, scanning: false }], undefined, []],
  ];
  for (const [name, given, share, numbers] of cases) {
    const shown = scanShown(...given);
    assert.equal(shown.value !== undefined && shown.total ? shown.value / shown.total : shown.value, share, name);
    assert.deepEqual((shown.label.replaceAll(",", "").match(/\d+/g) ?? []).map(Number), numbers, name);
  }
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

test("a removed Media path leaves the confirmed root folders", () => {
  assert.deepEqual(foldersWithout({ radarr: { "/data/movies": "films", "/data/docs": "shows" }, sonarr: { "/data/tv": "shows" } }, "shows"), { radarr: { "/data/movies": "films" }, sonarr: {} });
});

test("Next answers a folder with what was typed, else the suggestion, and leaves an empty row waiting", () => {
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

test("a refused answer names the row it was sent for, and any other error names none", () => {
  const sent = [{ source: "radarr" as const, folder: "/a", path: "/x" }, { source: "sonarr" as const, folder: "/b", path: "/x" }];
  assert.deepEqual(answerRefused("folders.1.path: no such folder", sent), { key: unseenKey({ source: "sonarr", folder: "/b" }), why: "no such folder" });
  for (const message of [undefined, "no import waits for a folder", "folders.2.path: no such folder"]) assert.equal(answerRefused(message, sent), undefined);
});

test("an app can be connected once both its fields are filled, and one that failed is left out of the import", () => {
  const both: Arr = { ...arr, found: undefined, given: { radarr: { url: "http://r", api_key: "k" }, sonarr: { url: "http://s", api_key: "k" } } };
  assert.deepEqual([both.given.radarr, { url: "http://s", api_key: "" }, { url: " ", api_key: "k" }].map(isFilled), [true, false, false]);
  const one = { ...both, found: foundWith(undefined, "radarr", source([])) };
  assert.deepEqual(connected(one), ["radarr"]);
  assert.deepEqual(Object.keys(arrInput(onlyOf(one, connected(one)), "any")).filter((key) => key.endsWith("_url")), ["radarr_url"], "the one that failed is left out");
  assert.equal(foundWith(one.found, "radarr", null), undefined, "typed over: nothing is connected");
});

test("Scan starts by itself only what was never scanned", () => {
  const path = (media_path_id: string, of: object) => ({ media_path_id, scanning: false, last_scan: null, refused: null, ...of }) as Parameters<typeof scansToStart>[0][number];
  const scanned = { last_scan: { at: "2026-12-24T10:00:00Z", files: 3 } };
  assert.deepEqual(scansToStart([path("new", {}), path("scanned", scanned), path("running", { scanning: true }), path("refused", { refused: { reason: "no_folder" } })]), ["new"]);
});

test("a card shows what was read before a reload, until its address or key is typed over", () => {
  const read = { radarr: source(["/films"]), sonarr: null };
  const fresh = { found: undefined, edited: undefined };
  assert.equal(shownFound(fresh, read, "radarr"), read.radarr);
  assert.equal(shownFound(fresh, read, "sonarr"), null, "never given");
  assert.equal(shownFound({ ...fresh, edited: { "radarr.url": true } }, read, "radarr"), null);
  const again = source([]);
  assert.equal(shownFound({ found: { radarr: again, sonarr: null }, edited: { "radarr.url": true } }, read, "radarr"), again, "connected again");
});

test("an app connected after a reload leaves what the waiting import read of the other", () => {
  const [films, shows] = [source([folder("/films", 1)]), source([folder("/tv", 1)])];
  const read = { radarr: films, sonarr: null };
  assert.deepEqual(withRead({ radarr: null, sonarr: shows }, read), { radarr: films, sonarr: shows });
  assert.deepEqual(withRead(undefined, read), read);
  assert.equal(withRead(undefined, undefined), undefined);
});

test("an app's address asks for its key and its key for the address, and a kept address is never emptied", () => {
  const rows: [string, { url?: string; api_key?: string; edited?: boolean; kept?: boolean }, { url: boolean; api_key: boolean }, boolean][] = [
    ["nothing typed", {}, { url: false, api_key: false }, false],
    ["the address alone", { url: "http://radarr", edited: true }, { url: false, api_key: true }, true],
    ["the key alone", { api_key: "k", edited: true }, { url: true, api_key: false }, true],
    ["both", { url: "http://radarr", api_key: "k", edited: true }, { url: false, api_key: false }, true],
    ["both emptied again", { edited: true }, { url: false, api_key: false }, false],
    ["kept and not touched", { kept: true }, { url: false, api_key: false }, false],
    ["a kept address emptied", { edited: true, kept: true }, { url: true, api_key: false }, true],
  ];
  for (const [name, { url = "", api_key = "", edited = false, kept = false }, lacks, typed] of rows) {
    const now = { given: { ...NO_ARR.given, radarr: { url, api_key } }, edited: { "radarr.url": edited } };
    assert.deepEqual(connectionLacks(now, "radarr", kept), lacks, name);
    assert.equal(typedOver(now, "radarr", kept), typed, name);
  }
});

test("Connect asks an app with both fields typed, or one kept with its key and not typed over", () => {
  const rows: [string, { url?: string; api_key?: string; edited?: boolean; keySet?: boolean }, boolean][] = [
    ["nothing typed", {}, false],
    ["the address alone", { url: "http://radarr", edited: true }, false],
    ["the key alone", { api_key: "k", edited: true }, false],
    ["both", { url: "http://radarr", api_key: "k", edited: true }, true],
    ["kept and not touched", { keySet: true }, true],
    ["kept, with another address and no key", { url: "http://other", edited: true, keySet: true }, false],
    ["kept, with another address and its key", { url: "http://other", api_key: "k", edited: true, keySet: true }, true],
  ];
  for (const [name, { url = "", api_key = "", edited = false, keySet = false }, asked] of rows) {
    const now = { given: { ...NO_ARR.given, radarr: { url, api_key } }, edited: { "radarr.url": edited } };
    assert.equal(isAsked(now, "radarr", keySet), asked, name);
  }
  assert.equal(isAsked(NO_ARR, "sonarr", false), false, "the other app's fields say nothing of it");
});

test("a folder to confirm is answered by a folder or by leaving its files out", () => {
  const one = { source: "radarr" as const, folder: "/standup", titles: 81, files: 81, suggested: null, typed: null, left_out: false };
  const suggested = { ...one, suggested: { path: "/media/standup", files_found: 81, files_differ: 0, refused: null } };
  const key = unseenKey(one);
  const rows: [string, typeof one | typeof suggested, Parameters<typeof unseenAnswered>[1], boolean][] = [
    ["neither", one, {}, false],
    ["only spaces", one, { [key]: { path: " " } }, false],
    ["a folder", one, { [key]: { path: "/media/standup" } }, true],
    ["left out", one, { [key]: { path: "", out: true } }, true],
    ["left out no more", one, { [key]: { out: false } }, false],
    ["a suggestion", suggested, {}, true],
    ["a suggestion emptied", suggested, { [key]: { path: "" } }, false],
  ];
  for (const [name, row, typed, answered] of rows) assert.equal(unseenAnswered(row, typed), answered, name);
});

test("a refused scan asked again is waited for until it answers anew, also while it only waits in line", () => {
  const refused = (at: string) => ({ at, cause: "missing" as const, reason: "", hint: "" });
  const one = { media_path_id: "standup", scanning: false, last_scan: null };
  const since = "2026-12-24T21:17:00Z";
  assert.equal(scannedSince([{ ...one, refused: refused("2026-12-24T21:16:55Z") }], since), false, "queued");
  assert.equal(scannedSince([{ ...one, scanning: true, refused: null }], since), false, "running");
  assert.equal(scannedSince([{ ...one, refused: refused("2026-12-24T21:17:02Z") }], since), true, "refused again");
  const last_scan = { ...({} as NonNullable<Parameters<typeof scannedSince>[0][number]["last_scan"]>), files: 3 };
  assert.equal(scannedSince([{ ...one, last_scan, refused: null }], since), true, "worked");
  assert.equal(scannedSince([{ ...one, refused: null }], since), false, "its first scan, queued");
});

test("Next asks again for a scan refused and for one whose first call failed, and for no other", () => {
  const last_scan = { ...({} as NonNullable<Parameters<typeof scansToAsk>[0][number]["last_scan"]>), files: 3 };
  const refused = { at: "2026-12-24T21:16:55Z", cause: "missing" as const, reason: "", hint: "" };
  const path = { scanning: false, last_scan: null, refused: null };
  const paths = [
    { ...path, media_path_id: "films", last_scan },
    { ...path, media_path_id: "standup", refused },
    { ...path, media_path_id: "shows" },
    { ...path, media_path_id: "anime", scanning: true },
  ];
  assert.deepEqual(scansToAsk(paths), { refused: ["standup"], first: ["shows"] });
});
