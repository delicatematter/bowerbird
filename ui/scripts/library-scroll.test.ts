// node --test scripts/
// #1827, BEHAVIORS.md 1.11 and 1.15: the Library loads its next page near its end, with no
// button, and its filters combine and live in the address.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { act } from "react";
import { calls, done, load, mount, settle, type Page } from "./page.ts";

after(done);

/** Stands in for the browser's: the end of the list is in view when `inView` says so. */
const observers = new Set<FakeObserver>();
let inView = false;
class FakeObserver {
  readonly callback: (entries: { isIntersecting: boolean }[]) => void;
  constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
    this.callback = callback;
  }
  observe() {
    observers.add(this);
    // As the browser does: a new observer reports at once.
    if (inView) queueMicrotask(() => observers.has(this) && this.callback([{ isIntersecting: true }]));
  }
  disconnect() {
    observers.delete(this);
  }
  report() {
    this.callback([{ isIntersecting: inView }]);
  }
}
Object.assign(globalThis, { IntersectionObserver: FakeObserver });

/** Scrolls the end of the list into view, and lets every page it asks for arrive. */
async function scrollToEnd() {
  inView = true;
  await act(async () => [...observers].forEach((observer) => observer.report()));
  for (let round = 0; round < 10; round++) await settle();
}

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const summary = (n: number) => ({
  title: { id: `title_${n}`, kind: "film", name: `Film ${String(n).padStart(3, "0")}`, year: 2000, tags: [] },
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
    library_scan: { media_paths: {} },
    warning_list: { items: [], total: 0, next_offset: null },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }, { id: "4k" }], titles: {} },
  };
}

const cards = (page: Page) => page.findAll((element) => element.className === "card-name").length;
const pagesRead = () => calls.filter((call) => call.name === "title_list" && call.args.limit !== 1).map((call) => call.args.offset);

test("the Library loads its next pages as its end nears, with no button", async () => {
  inView = false;
  const page = await mount(Library, "/", answers(130));
  assert.equal(cards(page), 60, "one page at first");
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && /Next|Show more/.test(element.textContent ?? "")).length, 0);
  await scrollToEnd();
  assert.equal(cards(page), 130);
  assert.deepEqual(pagesRead(), [0, 60, 120]);
});

test("at the end of the list nothing more is asked for and no sign shows", async () => {
  inView = false;
  const page = await mount(Library, "/", answers(130));
  await scrollToEnd();
  const read = pagesRead().length;
  await scrollToEnd();
  assert.equal(pagesRead().length, read, "no read past the end");
  assert.equal(page.findAll((element) => element.className === "more-on-scroll").length, 0);
  assert.doesNotMatch(page.text(), /Loading/);
  assert.match(page.text(), /130 titles/);
});

test("filters from the address combine in one ask, show as chips, and each comes off alone", async () => {
  inView = false;
  const page = await mount(Library, "/?kind=show&state=incomplete&profile=hd&year=1990s&warned", answers(3));
  const asked = calls.find((call) => call.name === "title_list" && call.args.limit !== 1)?.args;
  assert.deepEqual(
    [asked?.kinds, asked?.complete, asked?.profile_id, asked?.min_year, asked?.max_year, asked?.warned, asked?.held],
    [["show"], false, "hd", 1990, 1999, true, true],
  );
  const chips = page.find("Filters", "DIV");
  assert.match(chips.textContent ?? "", /Shows.*Incomplete.*hd.*1990s.*Warning/);
  await page.click(page.find("Remove Shows", "BUTTON"));
  assert.equal(page.address(), "/?state=incomplete&profile=hd&year=1990s&warned");
  await page.click(page.find("Clear", "BUTTON"));
  assert.equal(page.address(), "/");
});

test("a filter chosen on the page is written to the address", async () => {
  inView = false;
  const page = await mount(Library, "/?sort=year", answers(3));
  await page.choose(page.find<HTMLSelectElement>("Kind", "SELECT"), "film");
  await page.choose(page.find<HTMLSelectElement>("State", "SELECT"), "wants-better");
  await page.click(page.find("Never upgrade", "BUTTON"));
  await page.type(page.find<HTMLInputElement>("Year", "INPUT"), "1994");
  assert.equal(page.address(), "/?kind=film&state=wants-better&year=1994&never_upgrade&sort=year");
  const last = calls.filter((call) => call.name === "title_list" && call.args.limit !== 1).at(-1)?.args;
  assert.deepEqual(
    [last?.kinds, last?.wants_better, last?.min_year, last?.max_year, last?.never_upgrade, last?.sort],
    [["film"], true, 1994, 1994, true, "year"],
  );
});
