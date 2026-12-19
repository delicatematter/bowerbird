// pnpm test
// #1825: each Want is a card with its poster, its last and next search, and for a film with
// nothing held the best Release seen; the counts by state filter and the order is asked of the
// server. #1943, #1955: the card is the Library's, with its Downloads' word and progress.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();

const title = {
  id: "title_saltmeridian00000",
  ids: {},
  kind: "film",
  name: "Salt Meridian",
  needs_pick: false,
  locked: false,
  poster: "https://images.example/salt-meridian.jpg",
  profile_id: "uhd",
  removed: false,
  tags: [],
  year: 2021,
  genre: "Drama",
  rating: 6.9,
};

/** A Title as `title_list` and `want_list`'s `summary` count it. */
const summaryOf = (of: typeof title, more: Record<string, unknown> = {}) => ({
  title: of,
  bytes: 0,
  downloads: [],
  held: false,
  not_found: 0,
  parts_available: 0,
  parts_missing: 1,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: null,
  unchecked: null,
  upgrading: false,
  want_state: "missing",
  ...more,
});

const want = {
  added_at: at(-3 * 3600),
  best_seen: [
    {
      season: null,
      job_id: "job_saltmeridian000000",
      release_name: "Salt.Meridian.2021.1080p.WEB-DL-B",
      quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: 7_100_000_000, source: "web_dl" },
      ruled_out: "no_level",
      rule: null,
      reason: "",
      lacked: null,
      indexers: ["north"],
      why: "Outside the Profile",
    },
  ],
  choosing: [],
  id: "want_saltmeridian0000",
  last_attempt: { at: at(-2 * 3600), outcome: "none_fit" },
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, shadowed: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  released: "2021-12-01",
  scope: { selection: "all", future: false },
  search_at: at(5 * 3600 + 60),
  searched_at: at(-2 * 3600),
  state: "missing",
  title,
  summary: summaryOf(title),
};

const unmatched = {
  ...want,
  best_seen: [],
  id: "want_quietmeadow00000",
  last_attempt: { at: at(-600), outcome: "not_found" },
  match_at: at(1830),
  matched: false,
  released: null,
  search_at: null,
  searched_at: null,
  state: "not_matched",
  title: { ...title, id: "title_quietmeadow000000", name: "Quiet Meadow", poster: null },
};
unmatched.summary = summaryOf(unmatched.title, { parts_out: 0, parts_out_all: 0, parts_missing: 0, want_state: "not_matched" });

const answers = {
  want_list: { items: [unmatched, want], total: 2, next_offset: null, by_state: [
    { state: "not_matched", wants: 1 },
    { state: "missing", wants: 1 },
    { state: "available", wants: 4 },
  ], open: 2 },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [{ id: "north", name: "North Shore" }] },
};

test("a Want's card shows its poster, labeled searches and the best Release seen", async () => {
  const page = await mount(Wants, "/wants", answers);
  const posters = page.findAll((element) => element.classList.contains("poster"));
  assert.equal(posters.length, 2, "one each, drawn when there is no picture");
  assert.equal(posters[1].getAttribute("src"), title.poster);
  assert.ok(posters[0].classList.contains("drawn"));
  const text = page.text();
  assert.match(text, /Last search2 h ago · None fits/);
  assert.match(text, /Next search(today |\d{1,2} [A-Z][a-z]{2}( \d{4},)? )\d\d:\d\d/, "five hours on reads its day and clock");
  assert.match(text, /Best seenWEB-DL 1080p · 7\.1GB · North Shore · Outside the Profile/);
  assert.match(text, /Last match10 min ago · No match/);
  assert.match(text, /Next matchin 30 min/);
  assert.match(text, /Out1 Dec 2021/);
});

test("the counts by state filter the list; Open sums the open ones", async () => {
  const page = await mount(Wants, "/wants", answers);
  const counts = page.find("State");
  assert.match(counts.textContent ?? "", /^Open2Not matched1Missing1In Library4All6$/);
  await page.click(page.find(/^Missing1$/, "button"));
  assert.equal(page.address(), "/wants?state=missing");
  const asked = calls.filter((call) => call.name === "want_list").at(-1);
  assert.deepEqual(asked?.args.states, ["missing"]);
});

test("an order is asked of the server and kept in the address", async () => {
  const page = await mount(Wants, "/wants?state=missing", answers);
  await page.choose(page.find<HTMLSelectElement>("Sort"), "attempted");
  assert.equal(page.address(), "/wants?state=missing&sort=attempted");
  const asked = calls.filter((call) => call.name === "want_list").at(-1);
  assert.equal(asked?.args.sort, "attempted");
  assert.equal(asked?.args.offset, 0);
});

const library = {
  title_list: { all: 1, items: [want.summary], media_paths: [], total: 1, next_offset: null },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
};

const cards = (page: Page) => page.findAll((element) => element.classList.contains("card"));

// Mutation: Wants drawing its own card again (Poster and KindTag in Wants.tsx, as before #1943): the markup differs.
test("a Want's card is the Library's card for its Title, opening the Want", async () => {
  const shelf = cards(await mount(Library, "/", library));
  const wanted = cards(await mount(Wants, "/wants", { ...answers, want_list: { ...answers.want_list, items: [want] } }));
  assert.equal(shelf.length, 1);
  assert.equal(wanted.length, 1);
  assert.equal(shelf[0].getAttribute("href"), `/titles/${title.id}`);
  assert.equal(wanted[0].getAttribute("href"), `/wants/${want.id}`);
  const markup = (card: HTMLElement) => card.outerHTML.replace(/ href="[^"]*"/, "");
  assert.equal(markup(wanted[0]), markup(shelf[0]));
  assert.equal(words(wanted[0]), "Salt MeridianDrama★ 6.92021Missing");
});

const download = (id: string, state: "downloading" | "queued", progress: number) => ({
  bytes: 8_000_000_000,
  bytes_done: 8_000_000_000 * progress,
  bytes_downloaded: null,
  bytes_per_second: null,
  bytes_uploaded: null,
  client_download_id: id,
  leechers: null,
  message: null,
  part_ids: [`part_${id}`],
  progress,
  ratio: null,
  reported_at: at(-20),
  reported_state: state === "queued" ? "queuedDL" : "downloading",
  seconds_left: null,
  seeders: null,
  state,
  stopping: false,
  stuck: null,
  upload_bytes_per_second: null,
});

const fetching = (state: "downloading" | "queued", name: string, progress: number) => {
  const of = { ...title, id: `title_${name}`, name };
  return {
    ...want,
    best_seen: [],
    id: `want_${name}`,
    state,
    title: of,
    summary: summaryOf(of, { downloads: [download(name, state, progress)], parts_missing: 0, want_state: state }),
  };
};

const filled = (card: HTMLElement) => card.querySelector<HTMLElement>(".frame-fetching")?.style.getPropertyValue("--done");

// Mutations: `TitleCard` dropping every queued Download, as before: the rechecking card has no fill. Wants
// reading `job_list` for progress again: the calls differ.
test("a Want's Download reads its word on the card with its fill, queued ones too", async () => {
  calls.length = 0;
  const items = [fetching("downloading", "lantern", 0.42), fetching("queued", "rechecking", 0.3), fetching("queued", "orchard", 0)];
  const page = await mount(Wants, "/wants", { ...answers, want_list: { items, total: 3, next_offset: null, by_state: [], open: 3 } });
  const [running, rechecking, waiting] = cards(page);
  assert.deepEqual([running, rechecking, waiting].map((card) => words(card.querySelector(".card-state")!)), [
    "Downloading",
    "Queued",
    "Queued",
  ]);
  assert.match(words(running.parentElement!), /Downloading.*42%/, "the percent is said once, on the Download's line");
  assert.equal(words(running.parentElement!).match(/42%/g)?.length, 1);
  assert.deepEqual([running, rechecking, waiting].map(filled), ["42%", "30%", undefined]);
  assert.ok(!calls.some((call) => call.name === "job_list"), "progress comes with the list, as the Library's does");
});

// #2635. Mutations: the card offering Search now in every state (the Missing card has one too); the button not drawn.
test("a Stopped Want's card offers Search now, as its page does, and another state's card does not", async () => {
  const stopped = { ...want, best_seen: [], id: "want_stopped000000", state: "stopped", title: { ...title, id: "title_stopped0000000", name: "Stopped Film" }, summary: summaryOf({ ...title, id: "title_stopped0000000", name: "Stopped Film" }, { want_state: "stopped" }) };
  const page = await mount(Wants, "/wants", { ...answers, want_list: { items: [stopped, want], total: 2, next_offset: null, by_state: [], open: 2 }, want_search: { jobs: [], not_searched: null, part_ids: [] } });
  const [first, second] = cards(page);
  const searches = (card: HTMLElement) => [...card.parentElement!.querySelectorAll("button")].filter((button) => words(button) === "Search now");
  assert.equal(searches(first).length, 1);
  assert.equal(searches(second).length, 0);
  await page.click(searches(first)[0]);
  assert.deepEqual(calls.filter((call) => call.name === "want_search").map((call) => call.args.title_id), ["title_stopped0000000"]);
});

// #2212: a Wants card counts its Want's Scope, as the Want page does; the Library's counts the show.
const show = { ...title, id: "title_tidewater0000000", kind: "show", name: "Tidewater", year: 2001 };
const oneEpisode = {
  ...want,
  best_seen: [],
  id: "want_tidewater00000000",
  scope: { selection: { episodes: ["part_s02e09"] }, future: false },
  title: show,
  summary: summaryOf(show, { held: true, parts_available: 3, parts_out: 4, parts_out_all: 10 }),
};
const heldOf = (card: HTMLElement) => words(card.querySelector(".held-of")!);
const frameCount = (card: HTMLElement) => card.querySelectorAll(".frames i").length;

// Mutations: `WantCard` passing no `counted`: the Wants card reads "3 of 10" with ten frames. `Card`
// ignoring `counted`: the same.
test("a Want for one episode of a long show counts its Scope on Wants, the show on the Library", async () => {
  const wanted = cards(await mount(Wants, "/wants", { ...answers, want_list: { ...answers.want_list, items: [oneEpisode] } }));
  const shelf = cards(await mount(Library, "/", { ...library, title_list: { ...library.title_list, items: [oneEpisode.summary] } }));
  assert.equal(heldOf(wanted[0]), "0 of 1");
  assert.equal(frameCount(wanted[0]), 1);
  assert.equal(heldOf(shelf[0]), "3 of 10");
  assert.equal(frameCount(shelf[0]), 10);
});

// #2440: the head counts the shown tab from the same `by_state` the tabs read, and says which tab.
const only = (found: HTMLElement[]) => {
  assert.equal(found.length, 1);
  return words(found[0]);
};
const head = (page: Page) => only(page.findAll((element) => element.matches(".page-head > .head-summary")));
const pressed = (page: Page) => only(page.findAll((element) => element.getAttribute("aria-pressed") === "true"));
const listedBy = (by_state: { state: string; wants: number }[]) => ({
  ...answers,
  want_list: (args: Record<string, unknown>) => {
    const states = args.states as string[] | undefined;
    // Stands in for the server's `open`: the page itself no longer names closed states.
    const open = by_state.filter((row) => !["available", "off_target", "canceled"].includes(row.state));
    const kept = states ? by_state.filter((row) => states.includes(row.state)) : open;
    const sum = (rows: typeof by_state) => rows.reduce((total, row) => total + row.wants, 0);
    return { items: [], total: sum(kept), next_offset: null, by_state, open: sum(open) };
  },
});

// Mutations: `headCount` leaving out the tab's word: "0 Wants" on Open, as in the issue. `tabOf`
// always answering Open: "0 Wants · Open" on Canceled.
test("with only a canceled Want, the head counts the shown tab and names it", async () => {
  const canceledOnly = listedBy([{ state: "canceled", wants: 1 }]);
  const open = await mount(Wants, "/wants", canceledOnly);
  assert.equal(head(open), "0 Wants · Open");
  assert.equal(pressed(open), "Open0");
  const canceled = await mount(Wants, "/wants?state=canceled", canceledOnly);
  assert.equal(head(canceled), "1 Want · Canceled");
  assert.equal(pressed(canceled), "Canceled1");
  const all = await mount(Wants, "/wants?state=all", canceledOnly);
  assert.equal(head(all), "1 Want");
  assert.equal(pressed(all), "All1");
});

// Mutations: the same two; under the second, the Missing head reads 3 beside a tab of 2.
test("with Wants in several states, the head reads the number of the tab it shows", async () => {
  const mixed = listedBy([
    { state: "missing", wants: 2 },
    { state: "downloading", wants: 1 },
    { state: "available", wants: 3 },
    { state: "canceled", wants: 1 },
  ]);
  const shown = ["", "?state=missing", "?state=downloading", "?state=available", "?state=canceled", "?state=all"];
  const heads = [];
  for (const query of shown) {
    const page = await mount(Wants, `/wants${query}`, mixed);
    assert.equal(head(page).split(" ")[0], pressed(page).match(/\d+$/)?.[0], query);
    heads.push(head(page));
  }
  assert.deepEqual(heads, ["3 Wants · Open", "2 Wants · Missing", "1 Want · Downloading", "3 Wants · In Library", "1 Want · Canceled", "7 Wants"]);
  assert.equal(head(await mount(Wants, "/wants?state=stalled", mixed)), "0 Wants · Stalled", "a state no Want is in counts 0");
});

// #2469: Open is vocabulary's: an Off target Want is fulfilled, so it counts under In Library, not Open.
// #2791: it reads In Library, so it shares that tab. Mutations: `tabsOf` summing every state but
// Done and Canceled, as before: Open reads 2. `TAB_OF` empty: two In Library tabs.
test("an Off target Want counts under the In Library tab, not Open", async () => {
  const page = await mount(Wants, "/wants", listedBy([
    { state: "missing", wants: 1 },
    { state: "off_target", wants: 1 },
    { state: "available", wants: 1 },
  ]));
  assert.equal(head(page), "1 Want · Open");
  assert.match(page.find("State").textContent ?? "", /^Open1Missing1In Library2All3$/);
});

const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");

// #2620. Mutation: `pill` hiding the held words on a Want's card: the In Library card has no state.
test("every Want's card says its state, In Library too", async () => {
  const of = { ...title, id: "title_finished000000", name: "Finished" };
  const finished = {
    ...want,
    best_seen: [],
    id: "want_finished0000",
    state: "available",
    title: of,
    progress: { ...want.progress, available: 1, missing: 0 },
    summary: summaryOf(of, { parts_available: 1, parts_missing: 0, held: true, bytes: 2_000_000_000, want_state: "available" }),
  };
  const page = await mount(Wants, "/wants?state=available", { ...answers, want_list: { ...answers.want_list, items: [finished] } });
  assert.match(words(cards(page)[0].querySelector(".card-state")!), /^In Library/);
});

// #2791. Mutation: `WantFacts` dropping the reason: no Wants better fact.
test("a Want with a reason shows it beside its Profile", async () => {
  const of = { ...title, id: "title_offtarget00000", name: "Offtarget" };
  const held = (state: string, reason?: string) => ({
    ...want,
    best_seen: [],
    id: `want_${state}0000`,
    state,
    title: of,
    progress: { ...want.progress, available: 1, missing: 0, wants_better: reason ? 1 : 0, wants_better_reason: reason },
    summary: summaryOf(of, { parts_available: 1, parts_missing: 0, held: true, want_state: state }),
  });
  const listed = (item: object) => ({ ...answers, want_list: { ...answers.want_list, items: [item] } });
  const off = await mount(Wants, "/wants?state=available", listed(held("off_target", "off_target")));
  assert.match(words(cards(off)[0].querySelector(".card-state")!), /^In Library/);
  assert.match(off.text(), /Wants better\s*off_target/);
  const kept = await mount(Wants, "/wants?state=available", listed(held("available")));
  assert.doesNotMatch(kept.text(), /Wants better/);
});

// #2620. Mutation: `wantLine` saying "all 1 here" again.
test("a Want's facts do not repeat the card's count", async () => {
  const show = { ...title, id: "title_showdone0000000", name: "Showdone", kind: "show" };
  const finished = {
    ...want,
    best_seen: [],
    id: "want_showdone0000",
    state: "available",
    title: show,
    progress: { ...want.progress, available: 1, missing: 0, parts: 1 },
    summary: summaryOf(show, { parts_available: 1, parts_missing: 0, held: true, want_state: "available" }),
  };
  const page = await mount(Wants, "/wants?state=available", { ...answers, want_list: { ...answers.want_list, items: [finished] } });
  assert.doesNotMatch(page.text(), /all 1 here/);
  assert.match(words(cards(page)[0].querySelector(".card-state")!), /1 of 1/);
});

// #2620. Mutation: the card's facts drawn by a copy of `DownloadBar` without the seeders: the texts differ.
test("a Download reads the same facts in the same order on Downloads and the Want's card", async () => {
  const moving = { ...download("larkspur", "downloading", 0.42), reported_at: at(0), bytes_per_second: 12_500_000, seeders: 148, leechers: 9, seconds_left: 840 };
  const of = { ...title, id: "title_larkspur0000000", name: "Larkspur" };
  const item = { ...want, best_seen: [], id: "want_larkspur00000", state: "downloading", title: of, summary: summaryOf(of, { downloads: [moving], want_state: "downloading" }) };
  const wants = await mount(Wants, "/wants", { ...answers, want_list: { items: [item], total: 1, next_offset: null, by_state: [], open: 1 } });
  const onCard = words(wants.findAll((element) => element.classList.contains("download"))[0]);
  const { part_ids: _parts, reported_at: _at, ...listed } = moving;
  const row = { ...listed, indexer_id: null, job_id: null, name: "Larkspur.2020.WEB-DL", release_name: null, needs_help: false, seeding: null, seeding_since: null, title: of };
  const downloads = await mount(Downloads, "/downloads", {
    ...answers,
    download_list: { client: "ready", error: null, items: [row], total: 1, next_offset: null },
  });
  const inRow = words(downloads.findAll((element) => element.classList.contains("download"))[0]);
  assert.match(onCard, /42%.*12\.5MB\/s.*14 min left.*148 seeders.*9 leechers/);
  assert.equal(inRow, onCard);
});

// #2620. Mutation: the Library card ignoring `noMatch`: Broken reads no state.
test("a Library card for a Title the metadata source found nothing for says No match", async () => {
  const lost = { ...title, id: "title_broken0000000", name: "Broken", ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, poster: null };
  const summary = summaryOf(lost, { held: true, bytes: 300_000_000, want_state: null, parts_available: 1, parts_missing: 0, resolution: "1080p" });
  const notFound = { title_id: lost.id, kind: "film", name: "Broken", year: 2001, file: null, candidates: [], not_found: true, attempts: 1, reason: "", attempted_at: at(-60), want_id: null };
  const page = await mount(Library, "/", {
    ...library,
    title_list: { all: 1, items: [summary], media_paths: [], total: 1, next_offset: null },
    match_attempt_list: (args: Record<string, unknown>) => ({ ...library.match_attempt_list, items: args.not_found ? [notFound] : [], total: args.not_found ? 1 : 0 }),
  });
  assert.match(words(cards(page)[0].querySelector(".card-state")!), /^No match/);
  const other = await mount(Library, "/", { ...library, title_list: { all: 1, items: [summary], media_paths: [], total: 1, next_offset: null } });
  assert.doesNotMatch(words(cards(other)[0]), /No match/);
});

// #2620. Mutation: `Toggle` without aria-pressed; `FilterBar`'s button without aria-expanded.
test("the Library's toggles and its Filters button show which is on", async () => {
  const page = await mount(Library, "/", library);
  const never = page.find("Locked", "button");
  assert.equal(never.getAttribute("aria-pressed"), "false");
  await page.click(never);
  assert.equal(page.address(), "/?locked");
  assert.equal(page.find("Locked", "button").getAttribute("aria-pressed"), "true");
  assert.equal(page.find("Warning", "button").getAttribute("aria-pressed"), "false");
  const fold = page.find("Filters", "button");
  assert.equal(fold.getAttribute("aria-expanded"), "false");
  await page.click(fold);
  assert.equal(page.find("Filters", "button").getAttribute("aria-expanded"), "true");
});
