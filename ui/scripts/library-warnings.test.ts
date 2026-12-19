// pnpm test
// #1830, BEHAVIORS.md 7.6 and 7.9: the navigation's Warnings entry shows only while a Warning is
// open and not dismissed, with their count; the top of every page shows Hard errors, never Warnings.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, type ComponentType } from "react";
import { done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");
const { Downloads } = await load<{ Downloads: ComponentType }>("pages/Downloads.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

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

/** `warning_list` as the server answers it: `dismissed: false` leaves the set-aside ones out. */
function answers(open: string[], hardErrors: object[] = []) {
  const aside = new Set<string>();
  const all = open.map((id) => warning(id, `Title ${id}`));
  const given: Answers = {
    "/auth/session": {
      oidc: null,
      setup: false,
      user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
    },
    system_info: { hard_errors: hardErrors, mode: "live", started_at: "2026-01-01T00:00:00Z" },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    title_list: { all: 0, items: [], media_paths: [], total: 0, next_offset: null },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
    wants_list: { items: [], total: 0, next_offset: null },
    warning_list: (args: Record<string, unknown>) => {
      const items = all
        .map((w) => ({ ...w, dismissed: aside.has(w.id) ? { at: "2026-01-02T00:00:00Z", by: "Wren" } : null }))
        .filter((w) => args.dismissed !== false || !aside.has(w.id));
      return { items, total: items.length, next_offset: null };
    },
  };
  const dismiss = async (id: string) => {
    aside.add(id);
    await act(async () => emit({ kind: "event", event: { name: "warning_dismissed", warning_id: id } }));
    // Re-reads come at most once a second (`rereader`).
    await act(async () => new Promise((settled) => setTimeout(settled, 1100)));
  };
  return { given, dismiss };
}

const entry = (page: Page) => page.findAll((element) => element.tagName === "A" && /^Warnings/.test(words(element)));

test("with Warnings open, the navigation has a Warnings entry with their count in red", async () => {
  const { given } = answers(["warning_a", "warning_b", "warning_c"]);
  const page = await mount(App, "/wants", given);
  const [link] = entry(page);
  assert.equal(link?.getAttribute("href"), "/settings/warnings");
  const count = link?.querySelector(".nav-count.alert");
  assert.equal(count?.textContent, "3");
  assert.equal(count?.getAttribute("aria-label"), "3 open Warnings");
  assert.equal(words(page.find(/^Library/, "A")), "Library");
  assert.equal(words(page.find(/^Settings/, "A")), "Settings");
});

test("with no Warning open, there is no Warnings entry", async () => {
  const { given } = answers([]);
  const page = await mount(App, "/wants", given);
  assert.deepEqual(entry(page), []);
});

/** The header entries marked current. */
const current = (page: Page) => page.findAll((element) => element.tagName === "A" && element.closest("header nav") !== null && element.getAttribute("aria-current") === "page").map(words);

// #2209. Mutation: `onWarnings` without `warnings > 0`: with none open, no entry is current.
test("on the Warnings page, Settings is current with none open, and Warnings with some", async () => {
  assert.deepEqual(current(await mount(App, "/settings/warnings", answers([]).given)), ["Settings"]);
  assert.deepEqual(current(await mount(App, "/settings/warnings", answers(["warning_a"]).given)), ["Warnings1"]);
});

test("a dismiss lowers the count, and the entry goes with the last one", async () => {
  const { given, dismiss } = answers(["warning_a", "warning_b"]);
  const page = await mount(App, "/wants", given);
  assert.equal(entry(page)[0]?.querySelector(".nav-count")?.textContent, "2");
  await dismiss("warning_a");
  assert.equal(entry(page)[0]?.querySelector(".nav-count")?.textContent, "1");
  await dismiss("warning_b");
  assert.deepEqual(entry(page), []);
});

/** Each line's words and its link. */
const strip = (page: Page) =>
  page.findAll((element) => element.className === "hard-error").map((line) => [...line.children].map(words));

test("the Library shows no Warning at its top", async () => {
  const { given } = answers(["warning_a"]);
  const page = await mount(Library, "/", given);
  assert.deepEqual(strip(page), []);
  assert.ok(!page.text().includes("Title warning_a"));
});

test("the top of the page names each Hard error and links to where it is fixed", async () => {
  const { given } = answers(
    ["warning_a"],
    [
      { kind: "download_client", warning_ids: ["warning_a"], missing: [] },
      { kind: "media_paths", warning_ids: ["warning_b"], missing: [] },
      { kind: "trackers", warning_ids: [], missing: [] },
    ],
  );
  const page = await mount(App, "/", given);
  assert.deepEqual(strip(page), [
    ["Download client unavailable", "Downloads"],
    ["No Media path usable", "Media paths"],
    ["No Tracker on", "Trackers"],
  ]);
  assert.equal(page.find("Downloads", "A").getAttribute("href"), "/settings/downloads");
  assert.equal(page.find("Media paths", "A").getAttribute("href"), "/settings/storage");
  assert.equal(page.find("Trackers", "A").getAttribute("href"), "/settings/trackers");
});

// #2208, mutation: `hardErrorWords` ignoring `client`: the banner reads "Download client unavailable".
test("the download client's Hard error reads the state word Downloads reads", async () => {
  for (const client of ["off", "down", "refused"]) {
    const { given } = answers(["warning_a"], [{ kind: "download_client", warning_ids: ["warning_a"], missing: [], client }]);
    const banner = strip(await mount(App, "/", given));
    const downloads = await mount(Downloads, "/downloads", { ...given, download_list: { client, error: null, items: [], total: 0, next_offset: null } });
    const pill = words(downloads.findAll((element) => element.matches(".client-state .pill"))[0] as HTMLElement);
    assert.deepEqual(banner, [[`Download client ${pill.toLowerCase()}`, "Downloads"]]);
  }
});

// #2794. Mutation: `HardErrors` taken out of the page frame: neither page has the banner.
test("the Hard errors sit in the page frame under the top menu, above the page, on the Library and on Wants", async () => {
  const { given } = answers([], [{ kind: "download_client", warning_ids: [], missing: [], client: "off" }]);
  for (const address of ["/", "/wants"]) {
    const page = await mount(App, address, given);
    const banner = page.findAll((element) => element.className === "hard-errors")[0];
    assert.ok(banner, address);
    const main = banner.parentElement as HTMLElement;
    assert.equal(main.tagName, "MAIN", address);
    assert.equal(main.firstElementChild, banner, `${address}: first in the page frame`);
    assert.equal(main.querySelector(".page-head")?.compareDocumentPosition(banner), Node.DOCUMENT_POSITION_PRECEDING, address);
  }
});

// #2127
test("a missing default Media path is a Hard error naming its Kind", async () => {
  const { given } = answers([], [{ kind: "media_path_defaults", warning_ids: [], missing: ["film", "show"] }]);
  const page = await mount(App, "/", given);
  assert.deepEqual(strip(page), [["No default for films or shows", "Media paths"]]);
  assert.equal(page.find("Media paths", "A").getAttribute("href"), "/settings/storage");
});
