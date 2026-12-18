// pnpm test
// #1807: each Schedule edits in place; the page's Save, or Enter, sends what changed.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType, type ReactNode } from "react";
import { calls, done, load, mount, settle, words, type Page } from "./page.ts";

after(done);

const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");
const Page = () => createElement(DraftProvider, null, createElement(Schedules));

const schedule = (name: string, id: string, when: string) => ({
  id,
  name,
  description: `What ${name} does.`,
  on: true,
  when,
  next_run_at: "2026-12-16T10:00:00Z",
  running_since: null,
  runs: [],
});

const answers = {
  schedule_list: { schedules: [schedule("feed_poll", "schedule_feed", "15m"), schedule("library_scan", "schedule_scan", "6h")] },
  schedule_set: (args: Record<string, unknown>) => ({ ...schedule("feed_poll", String(args.schedule_id), String(args.when)), on: args.on }),
};

const sets = () => calls.filter((call) => call.name === "schedule_set").map((call) => call.args);
const saveButtons = (page: Page) => page.findAll((element) => element.tagName === "BUTTON" && element.textContent === "Save");

async function key(element: HTMLElement, name: string) {
  await act(async () => element.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
}

test("each Schedule shows its raw name, a Switch and its cadence; no Save before a change", async () => {
  const page = await mount(Page, "/settings/schedules", answers);
  assert.equal(page.find("feed_poll", "code").tagName, "CODE");
  assert.equal(page.find("feed_poll on", "button").getAttribute("aria-checked"), "true");
  const every = page.find<HTMLInputElement>("feed_poll every", "input");
  assert.equal(every.value, "15m");
  assert.equal(every.placeholder, "15m");
  assert.equal(saveButtons(page).length, 0);
});

test("switching a Schedule off shows Save, which sends it off", async () => {
  const page = await mount(Page, "/settings/schedules", answers);
  await page.click(page.find("feed_poll on", "button"));
  assert.ok(saveButtons(page).length > 0);
  assert.deepEqual(sets(), []);
  await page.click(saveButtons(page)[0]!);
  assert.deepEqual(sets(), [{ schedule_id: "schedule_feed", on: false, when: "15m" }]);
});

test("a new cadence is saved by Enter; typed back to the old one, Save goes", async () => {
  const page = await mount(Page, "/settings/schedules", answers);
  const every = page.find<HTMLInputElement>("library_scan every", "input");
  await page.type(every, "6h");
  assert.equal(saveButtons(page).length, 0, "the same value is no change");
  await page.type(every, "12h");
  assert.ok(saveButtons(page).length > 0);
  await key(every, "Enter");
  await settle();
  assert.deepEqual(sets(), [{ schedule_id: "schedule_scan", on: true, when: "12h" }]);
});

test("Escape puts the row back", async () => {
  const page = await mount(Page, "/settings/schedules", answers);
  const every = page.find<HTMLInputElement>("feed_poll every", "input");
  await page.type(every, "30m");
  await page.click(page.find("feed_poll on", "button"));
  await key(every, "Escape");
  assert.equal(page.find<HTMLInputElement>("feed_poll every", "input").value, "15m");
  assert.equal(page.find("feed_poll on", "button").getAttribute("aria-checked"), "true");
  assert.equal(saveButtons(page).length, 0);
});

test("a wrong cadence is refused where it is typed and never sent", async () => {
  const page = await mount(Page, "/settings/schedules", answers);
  const every = page.find<HTMLInputElement>("feed_poll every", "input");
  await page.type(every, "15 minutes");
  await page.leave(every);
  assert.ok(page.find("A length of time, like 1w2d, 6h or 90s"));
  assert.equal(every.getAttribute("aria-invalid"), "true");
  await page.type(every, "30s");
  assert.ok(page.find("At least 1m"));
  await key(every, "Enter");
  await page.click(saveButtons(page)[0]!);
  assert.deepEqual(sets(), []);
});

// #2450: the Draft's one guard holds a Schedule's edit.
const { Link, redirect } = await load<{ Link: ComponentType<{ to: string; children: ReactNode }>; redirect: (to: string) => void }>("router.tsx");
const WithHeader = () => createElement("div", null, createElement("header", null, createElement(Link, { to: "/wants" }, "Wants")), createElement(Page));
const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");

async function keep() {
  const box = dialog();
  assert.ok(box, "the leave question");
  assert.match(words(box), /Leave without saving\?/);
  await key(box, "Escape");
  await settle();
  assert.equal(dialog(), null);
}

// Mutation: the Draft's guard counting settings edits only (`changes` without the Schedules): both fail.
test("with a Schedule switched and unsaved, a header link and Back ask before leaving", async () => {
  const page = await mount(WithHeader, "/settings/schedules", answers);
  redirect("/settings/schedules"); // The router learns the shown address as the app moves; a mount sets it directly.
  await page.click(page.find("feed_poll on", "button"));
  assert.ok(saveButtons(page).length > 0);
  await page.click(page.find("Wants", "a"));
  assert.equal(page.address(), "/settings/schedules");
  await keep();
  // What Back does: the browser has moved, then says so.
  history.replaceState(null, "", "/wants");
  await act(async () => window.dispatchEvent(new PopStateEvent("popstate")));
  await settle();
  assert.equal(page.address(), "/settings/schedules");
  await keep();
  assert.equal(page.find("feed_poll on", "button").getAttribute("aria-checked"), "false", "the edit stays");
});

// #1910: a Last run cell, read as a person reads it.
const { momentLabel, NO_FEED_OUTCOME, NO_TRACKER_OUTCOME } = await load<{
  momentLabel: (at: string, now: number) => string;
  NO_FEED_OUTCOME: string;
  NO_TRACKER_OUTCOME: string;
}>("words.ts");
const lastRun = (page: Page, name: string) => {
  const [cell] = page.findAll((element) => element.dataset.label === "Last run" && element.closest("tr")?.dataset.schedule === name);
  assert.ok(cell, name);
  return words(cell);
};
const RAN = "2026-12-10T05:43:00Z";
const ran = (name: string, id: string, outcome: string) => ({
  ...schedule(name, id, "6h"),
  runs: [{ id: "schedule_run_1", schedule_id: id, started_at: RAN, finished_at: RAN, failed: false, outcome, by: null, cause: null }],
});
const HELD = { titles: 0, files: 0, bytes: 0 };
const mediaPath = (id: string, at: string) => ({
  media_path_id: id,
  path: `/library/${id}`,
  effective_methods: [],
  held: HELD,
  placement: [],
  last_scan: { adopted: 0, at, gone: 0, known: 1, seconds: 1, unmatched: 0 },
});

// Mutation: `LastScan` keeps the Schedule's run whatever scanned since: the row reads "no change".
test("a scan from the Library shows on library_scan's row as its last run", async () => {
  const scanned = new Date().toISOString();
  const page = await mount(Page, "/settings/schedules", {
    schedule_list: { schedules: [ran("library_scan", "schedule_scan", "no change")] },
    media_path_list: { media_paths: [mediaPath("movies", scanned), mediaPath("series", RAN)], held: HELD },
  });
  assert.equal(lastRun(page, "library_scan"), `${momentLabel(scanned, Date.now())} · scanned movies`);
});

// Mutation: `LastScan`'s newer test made `>=`: the scan the Schedule's run made replaces its outcome.
test("the Schedule's own scan keeps its outcome", async () => {
  const page = await mount(Page, "/settings/schedules", {
    schedule_list: { schedules: [ran("library_scan", "schedule_scan", "1 new")] },
    media_path_list: { media_paths: [mediaPath("movies", RAN)], held: HELD },
  });
  assert.match(lastRun(page, "library_scan"), / · 1 new$/);
});

// Mutation: `LastRun` without the cause: the first Tracker's run reads as an on-time one.
test("the first Tracker's run says its cause in one word", async () => {
  const run = ran("missing_search", "schedule_missing", "3 missing Parts");
  const caused = { ...run, runs: [{ ...run.runs[0], cause: "first_tracker" }] };
  const page = await mount(Page, "/settings/schedules", {
    schedule_list: { schedules: [caused] },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [{ id: "lantern", name: "Lantern" }] },
  });
  assert.match(lastRun(page, "missing_search"), / · Tracker · 3 missing Parts$/);
});

// #2618, mutation: `LastPoll` dropped: the row says "no Feed", which the Trackers and Activity pages never do.
test("feed_poll with no Feed reads Not read yet, the word Trackers and Activity use", async () => {
  const page = await mount(Page, "/settings/schedules", {
    schedule_list: { schedules: [ran("feed_poll", "schedule_feed", NO_FEED_OUTCOME)] },
  });
  assert.equal(lastRun(page, "feed_poll"), `${momentLabel(RAN, Date.now())} · Not read yet`);
});

// #2618, mutation: `LastSearch` keeping the outcome: "no Tracker" reads as current beside a listed Tracker. Nothing is struck through.
test("a no Tracker from before the first Tracker says nothing once one is listed, and nothing is struck through", async () => {
  const schedules = { schedules: [ran("missing_search", "schedule_missing", NO_TRACKER_OUTCOME)] };
  const none = await mount(Page, "/settings/schedules", { schedule_list: schedules, adapter_list: { adapters: [] }, tracker_list: { trackers: [] } });
  assert.equal(lastRun(none, "missing_search"), `${momentLabel(RAN, Date.now())} · ${NO_TRACKER_OUTCOME}`, "true while there is none");
  const page = await mount(Page, "/settings/schedules", {
    schedule_list: schedules,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [{ id: "lantern", name: "Lantern" }] },
  });
  assert.equal(lastRun(page, "missing_search"), momentLabel(RAN, Date.now()));
  assert.equal(page.findAll((element) => element.tagName === "S").length, 0);
});
