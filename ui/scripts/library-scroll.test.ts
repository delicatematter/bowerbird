// pnpm test
// #1827, BEHAVIORS.md 1.11 and 1.15: the Library draws its next cards near its end, with no
// button, and its filters combine and live in the address. #2794: it reads its Titles once, and
// filters, sorts and searches them in the page.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, type Page } from "./page.ts";
import { scrollToEnd, scrollToTop } from "./scroll.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

/** Film 001 came last, so Recently added lists them by number. */
const summary = (n: number) => ({
  title: { id: `title_${n}`, kind: "film", name: `Film ${String(n).padStart(3, "0")}`, year: 2000, tags: [], locked: n === 2, profile_id: "hd" },
  added_at: new Date(Date.UTC(2026, 0, 1) - n * 60_000).toISOString(),
  media_path_id: "films",
  warned: false,
  wants_better: false,
  watched: null,
  parts_out: 1,
  parts_available: 1,
  parts_out_all: 1,
  parts_unreleased: 0,
  parts_needs_help: 0,
  parts_processing: 0,
  parts_missing: 0,
  want_state: null,
  held: true,
  downloads: [],
  upgrading: false,
  bytes: 0,
  resolution: null,
  unchecked: null,
  not_found: 0,
});

/** A Library of `count` films, paged as `title_list` pages. */
function answers(count: number) {
  const every = Array.from({ length: count }, (_, n) => summary(n + 1));
  return {
    title_list: (args: Record<string, unknown>) => {
      const offset = Number(args.offset ?? 0);
      const limit = Number(args.limit ?? 50);
      const items = every.slice(offset, offset + limit);
      const next = offset + items.length;
      return { items, total: count, next_offset: next < count ? next : null, media_paths: [], all: count };
    },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
    warning_list: { items: [], total: 0, next_offset: null },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }, { id: "4k" }], titles: {} },
  };
}

const cards = (page: Page) => page.findAll((element) => element.className === "card-name").length;
const pagesRead = () => calls.filter((call) => call.name === "title_list").map((call) => call.args.offset);
const names = (page: Page) => page.findAll((element) => element.className === "card-name").map((element) => element.textContent);

// Mutation: `count` kept at PAGE: the end never draws.
test("the Library reads every Title once and draws its next cards as its end nears, with no button", async () => {
  scrollToTop();
  const page = await mount(Library, "/", answers(630));
  assert.equal(cards(page), 60, "one page at first");
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && /Next|Show more/.test(element.textContent ?? "")).length, 0);
  await scrollToEnd();
  assert.equal(cards(page), 630);
  assert.deepEqual(pagesRead(), [0, 60, 345], "a first screen, then the rest in even pages at once (#2836)");
});

// Mutation: the sort's default left at "name": the select reads By name.
test("the sort starts at Recently added, and the Filters row is shut until its button opens it", async () => {
  scrollToTop();
  const page = await mount(Library, "/", answers(3));
  assert.equal(page.find<HTMLSelectElement>("Sort", "SELECT").value, "added");
  const filters = page.find<HTMLButtonElement>("Filters", "BUTTON");
  assert.equal(filters.getAttribute("aria-expanded"), "false");
  assert.equal(page.findAll((element) => element.tagName === "SELECT" && element.getAttribute("aria-label") === "Kind").length, 0);
  await page.click(filters);
  assert.equal(filters.getAttribute("aria-expanded"), "true");
  page.find("Kind", "SELECT");
  assert.equal(page.find<HTMLInputElement>("Locked", "LABEL").querySelector("input")?.type, "checkbox");
  assert.equal(page.find<HTMLInputElement>("Warning", "LABEL").querySelector("input")?.type, "checkbox");
});

// Mutation: the filters sent to `title_list` again (the view keyed into its load): a read follows each change.
test("a search, a filter and a sort change the cards with no request", async () => {
  scrollToTop();
  const page = await mount(Library, "/", answers(12));
  const read = calls.length;
  const name = page.find<HTMLInputElement>("Filter by name", "INPUT");
  await page.type(name, "film 01");
  await page.press(name, "Enter");
  assert.deepEqual(names(page), ["Film 010", "Film 011", "Film 012"]);
  await page.choose(page.find<HTMLSelectElement>("Sort", "SELECT"), "name");
  assert.deepEqual(names(page), ["Film 010", "Film 011", "Film 012"]);
  await page.choose(page.find<HTMLSelectElement>("Sort", "SELECT"), "added");
  await page.type(name, "");
  await page.press(name, "Enter");
  await page.click(page.find("Filters", "BUTTON"));
  await page.click(page.find<HTMLElement>("Locked", "LABEL").querySelector("input") as HTMLInputElement);
  assert.deepEqual(names(page), ["Film 002"]);
  assert.equal(page.address(), "/?locked");
  assert.deepEqual(calls.slice(read).filter((call) => call.name === "title_list"), []);
});

test("at the end of the list nothing more is asked for and no sign shows", async () => {
  scrollToTop();
  const page = await mount(Library, "/", answers(130));
  await scrollToEnd();
  const read = pagesRead().length;
  await scrollToEnd();
  assert.equal(pagesRead().length, read, "no read past the end");
  assert.equal(page.findAll((element) => element.className === "more-on-scroll").length, 0);
  assert.doesNotMatch(page.text(), /Loading/);
  assert.match(page.text(), /130 Titles/);
});

test("filters from the address combine, show as chips, and each comes off alone", async () => {
  scrollToTop();
  const page = await mount(Library, "/?kind=show&state=incomplete&profile=hd&year=1990s&warned", answers(3));
  const asked = calls.find((call) => call.name === "title_list")?.args;
  assert.deepEqual(asked, { held: true, sort: "added", limit: 60, offset: 0, counts: false }, "every held Title, unfiltered");
  const chips = page.find("Filters", "DIV");
  assert.match(chips.textContent ?? "", /Shows.*Incomplete.*hd.*1990s.*Warning/);
  await page.click(page.find("Remove Shows", "BUTTON"));
  assert.equal(page.address(), "/?state=incomplete&profile=hd&year=1990s&warned");
  await page.click(page.find("Clear filters", "BUTTON"));
  assert.equal(page.address(), "/");
});

test("one chip comes off by its own button, with no Clear filters", async () => {
  scrollToTop();
  const page = await mount(Library, "/?kind=film", answers(1));
  page.find("Remove Films", "BUTTON");
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Clear filters").length, 0);
});

test("a filter chosen on the page is written to the address", async () => {
  scrollToTop();
  const page = await mount(Library, "/?sort=year", answers(3));
  await page.click(page.find("Filters", "BUTTON"));
  await page.choose(page.find<HTMLSelectElement>("Kind", "SELECT"), "film");
  await page.choose(page.find<HTMLSelectElement>("State", "SELECT"), "wants-better");
  await page.click(page.find<HTMLElement>("Locked", "LABEL").querySelector("input") as HTMLInputElement);
  const year = page.find<HTMLInputElement>("Year", "INPUT");
  await page.type(year, "1994");
  await page.press(year, "Enter");
  assert.equal(page.address(), "/?kind=film&state=wants-better&year=1994&locked&sort=year");
});
