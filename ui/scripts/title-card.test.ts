// pnpm test
// #1831, BEHAVIORS.md 1.16: a Library card tells a film from a show by its mark, shows the genre and
// the source's rating, and says a state only when there is something to know.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";
import { titleList } from "./listed.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const summary = (id: string, kind: "film" | "show", name: string, more: Record<string, unknown>) => ({
  title: {
    id,
    kind,
    name,
    year: 2019,
    ids: { tmdb_id: null, imdb_id: null, tvdb_id: null },
    profile_id: null,
    locked: false,
    removed: false,
    needs_pick: false,
    tags: [],
    ...more,
  },
  bytes: 2_000_000_000,
  downloads: [],
  held: true,
  not_found: 0,
  parts_available: kind === "film" ? 1 : 10,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: kind === "film" ? 1 : 10,
  parts_out_all: kind === "film" ? 1 : 12,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: "1080p",
  unchecked: null,
  upgrading: false,
  want_state: null,
});

const facts = (card: HTMLElement) =>
  [...card.querySelector(".card-meta")!.children].filter((fact) => !fact.classList.contains("kind-mark")).map(words);

/** The Library over `items`, the first added last, so Recently added keeps their order. */
const answers = (items: object[]) => ({
  title_list: titleList(items.map((item, n) => ({ ...item, added_at: new Date(Date.UTC(2026, 0, 1) - n * 60_000).toISOString() }))),
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
});

test("a card shows the genre and rating, tells the kind by its mark, and says no Film, Show or In Library", async () => {
  const film = summary("title_film", "film", "Quiet Orchard", { genre: "Science Fiction", rating: 7.8 });
  const show = summary("title_show", "show", "Copper Harbor", { genre: "Drama" });
  const page = await mount(Library, "/", answers([film, show]));
  const cards = page.findAll((element) => element.classList.contains("card"));
  assert.equal(cards.length, 2);
  const [filmCard, showCard] = cards;
  assert.deepEqual(facts(filmCard), ["Science Fiction", "★ 7.8", "2019"]);
  assert.deepEqual(facts(showCard), ["Drama", "2019"], "a source with no rating shows none");
  for (const card of cards) assert.doesNotMatch(words(card), /Film|Show|In Library/i);
  const mark = (card: HTMLElement) => card.querySelector(".kind-mark")?.getAttribute("aria-label");
  assert.deepEqual([mark(filmCard), mark(showCard)], ["Film", "Show"]);
  assert.ok(filmCard.classList.contains("card-film") && showCard.classList.contains("card-show"));
});

test("a card says a state only when there is something to know", async () => {
  const held = summary("title_held", "show", "Paper Lantern", {});
  const missing = { ...summary("title_missing", "show", "Salt Meadow", {}), parts_available: 4, parts_missing: 6 };
  const finished = { ...summary("title_done", "film", "Iron Shore", {}), want_state: "available" };
  const page = await mount(Library, "/", answers([held, missing, finished]));
  const pills = page.findAll((element) => element.classList.contains("pill")).map(words);
  assert.deepEqual(pills, ["Missing"]);
});

test("a matched show listing no episode reads Not out yet, an unmatched one Not matched", async () => {
  const none = { parts_available: 0, parts_out: 0, parts_out_all: 0, bytes: 0, held: false };
  const listed = { ...summary("title_listed", "show", "Glass Meridian", {}), ...none, want_state: "unreleased" };
  const unmatched = { ...summary("title_unmatched", "show", "Hollow Pines", {}), ...none, want_state: "not_matched" };
  const page = await mount(Library, "/", answers([listed, unmatched]));
  const pills = page.findAll((element) => element.classList.contains("pill")).map(words);
  assert.deepEqual(pills, ["Not out yet", "Not matched"]);
});

test("#2023: a card with no poster draws an empty one, not its name", async () => {
  const unmatched = summary("title_unmatched", "show", "Night Kitchen with Ada Vale", { poster: null, year: null });
  const page = await mount(Library, "/", answers([unmatched]));
  const [card] = page.findAll((element) => element.classList.contains("card"));
  assert.equal(card.querySelector(".poster")!.textContent, "");
  assert.equal(words(card.querySelector(".card-name")!), "Night Kitchen with Ada Vale");
});

test("#2022: a card under Incomplete reads short of every episode out, one under Complete draws no bar", async () => {
  // Nobody wants the rest: its unheld episodes are skipped, so `parts_out` is only 7.
  const short = { ...summary("title_short", "show", "Kestrel Bay", {}), parts_available: 7, parts_out: 7, parts_out_all: 20 };
  const whole = { ...summary("title_whole", "show", "Marrow Lane", {}), parts_available: 12, parts_out_all: 12 };
  const film = summary("title_film", "film", "Quiet Orchard", {});
  // Not wanted, not held: `parts_out` leaves it out, `parts_out_all` counts it.
  const filmShort = { ...summary("title_film_short", "film", "Ember Field", {}), parts_available: 0, parts_out: 0, held: false };
  const served = answers([short, filmShort, whole, film]);
  const drawn = (card: HTMLElement) => {
    const count = card.querySelector(".held-of");
    return { count: count && words(count).replace(/ · .*/, ""), bar: card.querySelector(".bar, .frames") != null };
  };
  const cards = async (state: string) => {
    const page = await mount(Library, `/?state=${state}`, served);
    return page.findAll((element) => element.classList.contains("card")).map(drawn);
  };
  assert.deepEqual(await cards("incomplete"), [
    { count: "7 of 20", bar: true },
    { count: "1080p", bar: true },
  ]);
  assert.deepEqual(await cards("complete"), [
    { count: "12 of 12", bar: false },
    { count: "1080p", bar: false },
  ]);
});

/** Each line drawing a full-size `Poster`; `small` is a search row's or a pick's thumbnail. */
function posters(path: string, source: string): string[] {
  return source.split("\n").flatMap((line, i) => (/<Poster\b(?![^>]*\bsmall\b)/.test(line) ? [`${path}:${i + 1}`] : []));
}

const sources = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? sources(join(dir, entry.name)) : entry.name.endsWith(".tsx") ? [join(dir, entry.name)] : [],
  );

// #1943: one Title, one card. A list of Titles draws `TitleCard`; only a Title's or a Want's own page draws its
// poster, as its head. Mutation: a probe line drawing `<Poster url={title.poster} />` is named.
test("a full-size poster is drawn by TitleCard alone, and as a Title's or Want's own page head", () => {
  assert.deepEqual(posters("probe.tsx", "<li><Poster url={title.poster} /></li>"), ["probe.tsx:1"]);
  assert.deepEqual(posters("probe.tsx", "<Poster url={title.poster} small />"), []);
  const src = new URL("../src", import.meta.url).pathname;
  const found = sources(src).flatMap((path) => posters(relative(src, path), readFileSync(path, "utf8")));
  assert.deepEqual(found.map((at) => at.replace(/:\d+$/, "")).sort(), ["title-card.tsx", "title-head.tsx", "title-head.tsx"]);
});
