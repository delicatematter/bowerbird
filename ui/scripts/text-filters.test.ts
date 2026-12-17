// pnpm test
// #2013, BEHAVIORS.md 1.26: every typed filter keeps its text, applies once the text reads
// as a value, and comes off when its box is emptied; Wants counts as the Library does.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, words, type Page } from "./page.ts";

after(done);

const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const library = {
  // 17 Titles, none of which a filter matches. An empty Library shows no filters (#2204).
  title_list: (args: Record<string, unknown>) => {
    const filtered = args.limit !== 1 && (args.name || (args.tags as string[]).length > 0 || args.min_year);
    const total = filtered ? 0 : 17;
    return { items: [], total, next_offset: null, media_paths: [], all: total };
  },
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: ["horror", "standup"] },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
};

const count = (page: Page) => page.findAll((element) => element.classList.contains("head-summary"))[0]?.textContent;

const box = (page: Page, label: string) => page.find<HTMLInputElement>(label, "INPUT");

/** Types `text` into the box and presses Enter. */
async function enter(page: Page, label: string, text: string) {
  await page.type(box(page, label), text);
  await page.press(box(page, label), "Enter");
}

test("a Tag no Title shows becomes no filter, and the box says so", async () => {
  const page = await mount(Library, "/", library);
  await enter(page, "Tag", "hor");
  assert.equal(page.address(), "/");
  assert.equal(box(page, "Tag").value, "hor", "the text stays");
  assert.equal(box(page, "Tag").getAttribute("aria-invalid"), "true");
  assert.ok(!calls.some((call) => call.name === "title_list" && (call.args.tags as string[]).length > 0));
});

test("a known Tag is offered as it is typed and applies on Enter", async () => {
  const page = await mount(Library, "/", library);
  await page.type(box(page, "Tag"), "st");
  const list = document.getElementById(box(page, "Tag").getAttribute("list") ?? "");
  const offered = [...(list?.children ?? [])].map((option) => option.getAttribute("value"));
  assert.deepEqual(offered, ["standup"]);
  await enter(page, "Tag", "standup");
  assert.equal(page.address(), "/?tag=standup");
  assert.equal(box(page, "Tag").value, "standup");
  assert.equal(box(page, "Tag").getAttribute("aria-invalid"), null);
});

test("Name and Tag both come off when their box is emptied", async () => {
  const page = await mount(Library, "/", library);
  await enter(page, "Filter by name", "alpha");
  await enter(page, "Tag", "horror");
  assert.equal(page.address(), "/?name=alpha&tag=horror");
  assert.equal(box(page, "Filter by name").value, "alpha", "both keep their text");
  assert.equal(box(page, "Tag").value, "horror");
  await page.type(box(page, "Tag"), "");
  assert.equal(page.address(), "/?name=alpha");
  await page.type(box(page, "Filter by name"), "");
  assert.equal(page.address(), "/");
});

test("a chip taken off empties its box", async () => {
  const page = await mount(Library, "/?name=alpha&tag=horror", library);
  assert.equal(box(page, "Tag").value, "horror");
  await page.click(page.find("Remove horror", "BUTTON"));
  assert.equal(box(page, "Tag").value, "");
  await page.click(page.find("Remove “alpha”", "BUTTON"));
  assert.equal(box(page, "Filter by name").value, "");
});

const chips = (page: Page) =>
  page.findAll((element) => element.getAttribute("role") === "group" && element.getAttribute("aria-label") === "Filters").map(words);
const refusals = (page: Page) => page.findAll((element) => element.classList.contains("field-error")).map(words);

// #2451: the box dropped each key it did not take, so `1990-2010` read `1990` with no mark. Mutation: the
// keystroke filter back on the box: the text reads `1990` and nothing is marked.
test("a Year range stays in the box, marked, with what the box takes under it", async () => {
  const page = await mount(Library, "/", library);
  await enter(page, "Year", "1990-2010");
  assert.equal(box(page, "Year").value, "1990-2010");
  assert.equal(box(page, "Year").getAttribute("aria-invalid"), "true");
  assert.deepEqual(refusals(page), ["A year or a decade"]);
  assert.equal(page.address(), "/");
  await enter(page, "Year", "1990s");
  assert.equal(page.address(), "/?year=1990s");
});

// #2320: "20" left the "2004" chip filtering beside a box marked with no message. Mutations: text
// read as none leaving the filter as it was: both fail on the address; no `FieldError`: both fail on it.
test("a Year that reads as none takes the Year filter off and says what the box takes", async () => {
  const page = await mount(Library, "/?year=2004", library);
  assert.deepEqual(chips(page), ["2004×"]);
  await enter(page, "Year", "20");
  assert.equal(page.address(), "/");
  assert.deepEqual(chips(page), [], "no chip beside a box that applies nothing");
  assert.equal(box(page, "Year").value, "20", "the text stays");
  assert.equal(box(page, "Year").getAttribute("aria-invalid"), "true");
  assert.deepEqual(refusals(page), ["A year or a decade"]);
  await enter(page, "Year", "2010");
  assert.equal(page.address(), "/?year=2010");
  assert.deepEqual(refusals(page), []);
});

test("a Tag no Title shows takes the Tag filter off and says what the box takes", async () => {
  const page = await mount(Library, "/?tag=horror", library);
  await enter(page, "Tag", "horror bogus");
  assert.equal(page.address(), "/");
  assert.deepEqual(chips(page), []);
  assert.deepEqual(refusals(page), ["A Tag some Title has"]);
});

test("the Library filtered to nothing reads the count of the whole", async () => {
  const page = await mount(Library, "/?name=zzz", library);
  assert.equal(count(page), "0 of 17 Titles");
});

test("Wants filtered to nothing reads 0 of the Wants the tab shows, and the tabs count them all", async () => {
  const page = await mount(Wants, "/wants?name=zzz", {
    want_list: (args: Record<string, unknown>) =>
      args.name
        ? { items: [], total: 0, next_offset: null, by_state: [], open: 0 }
        : { items: [], total: 1, next_offset: null, by_state: [{ state: "missing", wants: 1 }], open: 1 },
  });
  assert.equal(count(page), "0 of 1 Want · Open");
  const tabs = page.findAll((element) => element.className === "figure tab-count").map((tab) => tab.textContent);
  assert.deepEqual(tabs, ["1", "1", "1"]);
});

test("a Tag in the address is not marked when the known Tags fail to load", async () => {
  const { media_path_list: _, ...without } = library;
  const page = await mount(Library, "/?tag=horror", without);
  assert.equal(box(page, "Tag").value, "horror");
  assert.equal(box(page, "Tag").getAttribute("aria-invalid"), null);
});
