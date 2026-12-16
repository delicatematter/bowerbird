// node --test scripts/
// #1808, BEHAVIORS.md 7.8: the Warnings page dismisses a row with its ×, all it shows at once, and restores one.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, type Page } from "./page.ts";

after(done);

const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");

const warning = (id: string, name: string, kind: string, answers: string[]) => ({
  answers,
  id,
  kind,
  message: "",
  parts: [],
  paths: [],
  raised_at: "2026-01-01T00:00:00Z",
  reason: null,
  title: { id: `title_${id}`, ids: { imdb_id: null, tmdb_id: null, tvdb_id: null }, name, year: 2019 },
  titles: [],
  want_id: null,
});

/** `warning_list` and `warning_dismiss` answer as the server does. */
function answers() {
  const aside = new Set(["warning_aside"]);
  const all = [
    warning("warning_gone", "The Paper Lantern", "file_gone", ["want", "remove"]),
    warning("warning_short", "Copper Fields", "file_incomplete", []),
    warning("warning_aside", "Quiet Harbor", "videos_beside", ["keep"]),
  ];
  return {
    warning_list: (args: Record<string, unknown>) => {
      const items = all
        .map((w) => ({ ...w, dismissed: aside.has(w.id) ? { by: "someone", at: "2026-01-02T00:00:00Z" } : null }))
        .filter((w) => args.dismissed === undefined || args.dismissed === aside.has(w.id));
      return { items: items.slice(0, Number(args.limit ?? 50)), total: items.length, next_offset: null };
    },
    warning_dismiss: (args: Record<string, unknown>) => {
      const ids = args.warning_id === undefined ? all.map((w) => w.id) : [String(args.warning_id)];
      for (const id of ids) {
        if (args.undo) aside.delete(id);
        else aside.add(id);
      }
      return { warnings: [], change: null };
    },
  };
}

const rows = (page: Page) =>
  page.findAll((element) => element.tagName === "H2").map((h2) => h2.textContent?.replace(/\s+/g, " ").trim());
const dismissCalls = () => calls.filter((call) => call.name === "warning_dismiss").map((call) => call.args);
const count = (page: Page, filter: string) => page.find(new RegExp(`^${filter}\\d+$`), "BUTTON").textContent;

test("the list shows what the count counts: Warnings not dismissed", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers());
  assert.deepEqual(rows(page), ["The Paper Lantern (2019) File gone", "Copper Fields (2019) Incomplete"]);
  assert.equal(count(page, "Shown"), "Shown2");
  assert.equal(count(page, "Dismissed"), "Dismissed1");
  assert.ok(page.find("Want it again", "BUTTON"), "a row's answers stay beside its ×");
});

test("a row's × dismisses it at once", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers());
  await page.click(page.find("Dismiss The Paper Lantern (2019) File gone", "BUTTON"));
  assert.deepEqual(dismissCalls(), [{ warning_id: "warning_gone" }]);
  assert.deepEqual(rows(page), ["Copper Fields (2019) Incomplete"]);
});

test("Dismiss all under the Shown filter is one call and empties the list", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers());
  await page.click(page.find("Dismiss all", "BUTTON"));
  assert.deepEqual(dismissCalls(), [{}]);
  assert.deepEqual(rows(page), []);
  assert.ok(page.find("Nothing to answer"));
});

test("the Dismissed filter lists dismissed ones, offers no Dismiss all, and restores one", async () => {
  const page = await mount(Warnings, "/settings/warnings?show=dismissed", answers());
  assert.deepEqual(rows(page), ["Quiet Harbor (2019) Videos beside"]);
  assert.equal(
    page.findAll((element) => element.textContent === "Dismiss all").length,
    0,
  );
  await page.click(page.find("Restore Quiet Harbor (2019) Videos beside", "BUTTON"));
  assert.deepEqual(dismissCalls(), [{ warning_id: "warning_aside", undo: true }]);
  assert.deepEqual(rows(page), []);
});

test("the filter is in the address", async () => {
  const page = await mount(Warnings, "/settings/warnings", answers());
  await page.click(page.find(/^Dismissed\d+$/, "BUTTON"));
  assert.equal(page.address(), "/settings/warnings?show=dismissed");
  assert.deepEqual(rows(page), ["Quiet Harbor (2019) Videos beside"]);
});
