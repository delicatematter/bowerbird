// pnpm test
// #1931, #2011: at a phone's width the account stays a link in reach, the search placeholder is
// whole, the Library's filters fold so the first card is on the first screen, and joined figures
// in a stacked cell keep single spaces and never start a line with a separator. #2794: the desktop's
// toolbar is one row. happy-dom draws the page; headless Chrome lays it out with style.css.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");

const PHONE = { width: 390, height: 844 };
const AT = "2026-12-14T10:00:00Z";

const card = (id: string, name: string) => ({
  title: { id, kind: "film", name, year: 2019, ids: {}, profile_id: null, locked: false, removed: false, needs_pick: false, tags: [] },
  bytes: 2_000_000_000,
  downloads: [],
  held: true,
  not_found: 0,
  parts_available: 1,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: "1080p",
  unchecked: null,
  upgrading: false,
  want_state: null,
});

const cards = [card("title_a", "Quiet Orchard"), card("title_b", "Copper Harbor"), card("title_c", "Tin Parade"), card("title_d", "Low Tide")];

const library: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: AT },
  onboarding_get: { media_paths: 3, metadata: null, skipped: false, unfinished: false },
  media_path_list: { held: { bytes: 8_000_000_000, files: 4, titles: 4 }, media_paths: [], tags: [] },
  title_list: {
    all: cards.length,
    items: cards,
    media_paths: [
      { media_path_id: "standup", titles: 1 },
      { media_path_id: "series", titles: 1 },
      { media_path_id: "movies", titles: 2 },
    ],
    total: cards.length,
    next_offset: null,
  },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
};

type Header = {
  width: number;
  account: { width: number; right: number; underline: string };
  placeholder: number;
  room: number;
  key: string;
  card: number;
  fields: boolean;
  /** How many lines the toolbar's first row takes. */
  lines: number;
};

// The placeholder is measured in the input's own font: Chrome does not report a placeholder's overflow.
const HEADER = `(() => {
  const account = document.querySelector(".site-header .account a");
  const a = account.getBoundingClientRect();
  const input = document.querySelector(".search input");
  const style = getComputedStyle(input);
  const pen = document.createElement("canvas").getContext("2d");
  pen.font = style.font;
  return {
    width: document.documentElement.scrollWidth,
    account: { width: a.width, right: a.right, underline: getComputedStyle(account).textDecorationLine },
    placeholder: pen.measureText(input.placeholder).width,
    room: input.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
    key: getComputedStyle(document.querySelector(".search-key")).display,
    card: document.querySelector(".grid > li").getBoundingClientRect().top,
    fields: (document.querySelector(".filter-fields input")?.getBoundingClientRect().height ?? 0) > 0,
    lines: new Set([...document.querySelector(".toolbar-row").children].map((child) => Math.round(child.getBoundingClientRect().top))).size,
  };
})()`;

// Mutations: `.account a { display: none }` back at 40rem: width 0. The search back beside Sign out
// (no `order: 2` and `flex: 1 1 100%`): the placeholder has no room. The Filters row open at first:
// the first card is below the first screen.
test("at 390 px the account is a link in reach, the placeholder whole and the first card on the first screen", { skip: noChrome }, async () => {
  const page = await mount(App, "/", library);
  assert.equal(page.find("Wren", "a").getAttribute("href"), "/settings/account");
  const seen = await measure<Header>(document.body.innerHTML, PHONE.width, HEADER, { height: PHONE.height, whole: true });
  assert.ok(seen.width <= PHONE.width, `${seen.width} px wide`);
  assert.ok(seen.account.width > 0 && seen.account.right <= PHONE.width, JSON.stringify(seen.account));
  assert.equal(seen.account.underline, "underline");
  assert.ok(seen.placeholder <= seen.room, `placeholder ${seen.placeholder} px in ${seen.room} px`);
  assert.equal(seen.key, "none", "no key cap on a phone");
  assert.equal(seen.fields, false, "the filters are folded");
  assert.ok(seen.card < PHONE.height, `first card at ${seen.card} px`);
});

/** Each header entry cut by the window or by the nav's own edge, and how far the nav scrolls sideways. */
const NAV = `(() => {
  const nav = document.querySelector(".site-header nav");
  const box = nav.getBoundingClientRect();
  const cut = [...nav.querySelectorAll("a")]
    .filter((a) => {
      const at = a.getBoundingClientRect();
      return at.left < Math.max(0, box.left) - 0.5 || at.right > Math.min(innerWidth, box.right) + 0.5;
    })
    .map((a) => a.textContent);
  return { cut, scrolls: nav.scrollWidth - nav.clientWidth };
})()`;

// #2209. Mutation: the narrow nav back to one row that scrolls (`overflow-x: auto`, no wrap):
// Warnings and Settings are cut.
for (const width of [390, 600, 900, 901, 1024, 1440, 2560]) {
  test(`at ${width} px with Warnings open every header entry is in sight`, { skip: noChrome }, async () => {
    const open = { items: [], total: 12, next_offset: null };
    await mount(App, "/", { ...library, warning_list: open });
    const seen = await measure<{ cut: string[]; scrolls: number }>(document.body.innerHTML, width, NAV, { height: PHONE.height, whole: true });
    assert.deepEqual(seen, { cut: [], scrolls: 0 });
  });
}

// #2794. Mutation: the name box at `flex: 1 1 100%`: the sort wraps to a second line.
test("at 1440 px the toolbar is one row with the filters shut, and the shortcut is a key cap", { skip: noChrome }, async () => {
  await mount(App, "/", library);
  const seen = await measure<Header>(document.body.innerHTML, 1440, HEADER, { whole: true });
  assert.equal(seen.fields, false);
  assert.equal(seen.lines, 1);
  assert.equal(seen.key, "grid");
  assert.ok(seen.placeholder <= seen.room, `placeholder ${seen.placeholder} px in ${seen.room} px`);
});

// Mutation: `FilterBar`'s button not toggling `open`: the filters stay folded.
test("Filters opens the folded filters", { skip: noChrome }, async () => {
  const page = await mount(App, "/", library);
  const button = page.find("Filters", "button");
  assert.equal(button.getAttribute("aria-expanded"), "false");
  await page.click(button);
  assert.equal(button.getAttribute("aria-expanded"), "true");
  const seen = await measure<Header>(document.body.innerHTML, PHONE.width, HEADER, { height: PHONE.height, whole: true });
  assert.equal(seen.fields, true);
});

/**
 * In each stacked cell: loose text beside an element, which as a flex item gets the cell's gap on
 * both sides; and each separator that starts a line.
 */
const JOINS = `(() => {
  const loose = [...document.querySelectorAll(".stack td")]
    .filter((cell) => getComputedStyle(cell).display === "flex")
    .filter((cell) => cell.children.length > 0 && [...cell.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim() !== ""))
    .map((cell) => cell.textContent.trim());
  const leading = [];
  for (const joined of document.querySelectorAll(".stack .joined")) {
    const walker = document.createTreeWalker(joined, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const at = node.textContent.indexOf("·");
      const word = node.previousSibling;
      if (at < 0 || !word) continue;
      // Squeezed so the dot cannot fit after the word: the line must break at the dot or before the word.
      const end = [...word.getClientRects()].at(-1).right;
      joined.style.flex = "0 0 " + (end - joined.getBoundingClientRect().left + 2) + "px";
      const range = document.createRange();
      range.setStart(node, at);
      range.setEnd(node, at + 1);
      if (range.getBoundingClientRect().top > [...word.getClientRects()].at(-1).top + 1) leading.push(joined.textContent);
      joined.style.flex = "";
    }
  }
  return { loose, leading };
})()`;

const SchedulesPage = () => createElement(DraftProvider, null, createElement(Schedules));

const schedule = (name: string, outcome: string, failed: boolean) => ({
  id: `schedule_${name}`,
  name,
  description: `What ${name} does.`,
  on: true,
  when: "6h",
  next_run_at: AT,
  running_since: null,
  runs: [{ by: null, failed, finished_at: AT, id: `schedule_run_${name}`, outcome, schedule_id: `schedule_${name}`, started_at: AT }],
});

// Mutations: Schedules' Last run back to loose `<At> · outcome`: `loose` names the cell. `SEPARATOR`
// a plain space: the long outcome's separator starts the second line.
test("a stacked Schedule's last run keeps one space around each separator and never starts a line with one", { skip: noChrome }, async () => {
  const page = await mount(SchedulesPage, "/settings/schedules", {
    schedule_list: {
      schedules: [
        schedule("feed_poll", "1 Feed read", false),
        schedule("library_scan", "media path standup: /library/standup does not exist", true),
        schedule("retention", "0 Events and 0 Jobs pruned", false),
      ],
    },
  });
  assert.match(page.text(), /· failed: media path standup/);
  const seen = await measure<{ loose: string[]; leading: string[] }>(page.findAll((element) => element.tagName === "SECTION")[0]!.outerHTML, PHONE.width, JOINS);
  assert.deepEqual(seen, { loose: [], leading: [] });
});

// Mutation: Activity's Feed line back to loose `Read <Ago> · …`: `loose` names the cell.
test("Activity's stacked Feed line keeps one space around each separator and never starts a line with one", { skip: noChrome }, async () => {
  const feed = { worked_at: AT, dropped: {}, error: null, failing: null, gap_open: false, gap_opened_at: null, has_feed: true, indexer_id: "harbor", matched: 0, polled_at: AT, seen: 151, unanswered_since: null };
  const page = await mount(Activity, "/activity", {
    feed_list: { feeds: [feed] },
    job_list: { items: [], next_offset: null, total: 0 },
    event_list: { callers: {}, items: [], next_offset: null, oldest_at: AT, total: 0 },
  });
  assert.match(page.text(), /Read .* · 151 new Releases · 0 wanted/);
  const seen = await measure<{ loose: string[]; leading: string[] }>(page.findAll((element) => element.tagName === "SECTION")[0]!.outerHTML, PHONE.width, JOINS);
  assert.deepEqual(seen, { loose: [], leading: [] });
});
