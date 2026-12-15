// node --test scripts/
// #1445, BEHAVIORS.md 7.6: open Warnings show at the top of the Library; a set-aside one does not.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

const warning = (id: string, name: string) => ({
  answers: [],
  id,
  kind: "file_gone",
  message: "",
  parts: [],
  paths: [`${name}/${name}.mkv`],
  raised_at: "2026-01-01T00:00:00Z",
  reason: null,
  title: { name, year: 2019 },
  want_id: null,
});

/** `warning_list` and `warning_dismiss` answer as the server does: `dismissed: false` leaves set-aside ones out. */
function answers() {
  const aside = new Set(["warning_aside"]);
  const all = [warning("warning_open", "The Paper Lantern"), warning("warning_aside", "Quiet Harbor")];
  return {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    title_list: { all: 0, items: [], media_paths: [], total: 0, next_offset: null },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    library_scan: { media_paths: {} },
    warning_list: (args: Record<string, unknown>) => {
      const items = all
        .map((w) => ({ ...w, dismissed: aside.has(w.id) ? { at: "2026-01-02T00:00:00Z" } : null }))
        .filter((w) => args.dismissed !== false || !aside.has(w.id));
      return { items, total: items.length, next_offset: null };
    },
    warning_dismiss: (args: Record<string, unknown>) => {
      aside.add(String(args.warning_id));
      return {};
    },
  };
}

const lines = (page: Page) =>
  page.findAll((element) => element.className === "warning-line").map((line) => words(line.querySelector("a")!));

test("the Library shows its open Warnings at its top, not a set-aside one", async () => {
  const page = await mount(Library, "/", answers());
  assert.deepEqual(lines(page), ["The Paper Lantern (2019)"]);
  const list = page.find("Warnings", "UL");
  const filter = page.find("Filter by name", "INPUT");
  assert.ok(list.compareDocumentPosition(filter) & Node.DOCUMENT_POSITION_FOLLOWING, "the Warnings come before the titles");
  assert.ok(page.find("Dismiss The Paper Lantern (2019) File gone", "BUTTON"));
});

test("Dismiss sets the Warning aside and it leaves the top", async () => {
  const page = await mount(Library, "/", answers());
  await page.click(page.find("Dismiss The Paper Lantern (2019) File gone", "BUTTON"));
  assert.deepEqual(
    calls.filter((call) => call.name === "warning_dismiss").map((call) => call.args),
    [{ warning_id: "warning_open" }],
  );
  assert.deepEqual(lines(page), []);
});
