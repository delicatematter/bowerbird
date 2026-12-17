// pnpm test
// #1833, BEHAVIORS.md 1.15: Wants, Warnings and Compare load their next page near their end,
// with no button, and ask nothing past it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import type { CompareListOutput, CompareRow, ListedWant, Title, WarningDetail } from "../src/types.ts";
import { type Answers, calls, done, load, mount, type Page } from "./page.ts";
import { scrollToEnd, scrollToTop } from "./scroll.ts";

after(done);

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { Warnings } = await load<{ Warnings: ComponentType }>("pages/Warnings.tsx");
const { Compare } = await load<{ Compare: ComponentType }>("pages/Compare.tsx");

/** `count` made-up items served a page at a time, as a list operation serves them. */
function paged<T>(count: number, item: (n: number) => T, extra: Record<string, unknown> = {}) {
  const every = Array.from({ length: count }, (_, n) => item(n + 1));
  return (args: Record<string, unknown>) => {
    const offset = Number(args.offset ?? 0);
    const items = every.slice(offset, offset + Number(args.limit ?? 50));
    const next = offset + items.length;
    return { ...extra, items, total: count, next_offset: next < count ? next : null };
  };
}

const name = (n: number) => `Film ${String(n).padStart(3, "0")}`;

const title = (n: number): Title => ({
  id: `title_${n}`,
  ids: { imdb_id: null, tmdb_id: null, tvdb_id: null },
  kind: "film",
  name: name(n),
  needs_pick: false,
  never_upgrade: false,
  poster: null,
  profile_id: "hd",
  removed: false,
  tags: [],
  year: 2001,
});

const want = (n: number): ListedWant => ({
  added_at: "2026-01-01T00:00:00Z",
  best_seen: [],
  choosing: [],
  id: `want_${n}`,
  last_attempt: null,
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, shadowed: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  released: null,
  scope: { selection: "all", future: false },
  search_at: null,
  searched_at: null,
  state: "missing",
  title: title(n),
  summary: {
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
    title: title(n),
    unchecked: null,
    upgrading: false,
    want_state: "missing",
  },
});

const warning = (n: number): WarningDetail => ({
  answers: [],
  dismissed: null,
  id: `warning_${n}`,
  kind: "file_incomplete",
  message: "",
  parts: [],
  paths: [],
  raised_at: "2026-01-01T00:00:00Z",
  reason: null,
  title: title(n),
  title_want: null,
  titles: [],
  want_id: null,
});

const row = (n: number): CompareRow => ({
  first: null,
  ids: { kind: "film", tmdb_id: 900000 + n },
  name: name(n),
  outcome: "matched",
  differs: [],
  parts: null,
  title_id: `title_${n}`,
  year: 2001,
  bowerbird: { lines: [], nothing: { cause: "not_wanted" } },
  theirs: { lines: [], nothing: "no_file" },
});

const counts: CompareListOutput["counts"] = {
  matched: 0,
  differed: 0,
  differed_by: { release: 0, quality: 0, hdr: 0, tracker: 0, size: 0, bowerbird_nothing: 0, their_nothing: 0 },
  bowerbird_nothing_by: {
    not_wanted: 0,
    not_matched: 0,
    not_listed: 0,
    refused: 0,
    ruled_out: 0,
    choosing: 0,
    not_seen: 0,
    not_seen_by: { takes: 0, turned_down: 0, other_title: 0, other_part: 0, size_unknown: 0, turned_down_by: [] },
  },
  their_nothing_by: { met: 0, not_met: 0, no_file: 0, not_read: 0, not_connected: 0 },
  choice_by: { missing: 0, higher_level: 0, same_level: 0, bytes: 0 },
};

/** Each list: its page, its operation, how many it reads at a time, and how a shown item is told. */
const lists: { list: string; page: ComponentType; address: string; operation: string; size: number; shown: (page: Page) => number; answers: (count: number) => Answers }[] = [
  {
    list: "Wants",
    page: Wants,
    address: "/wants",
    operation: "want_list",
    size: 50,
    shown: (page) => page.findAll((element) => element.matches(".grid > li")).length,
    answers: (count) => ({
      want_list: paged(count, want, { by_state: [{ state: "missing", wants: count }], open: count }),
      adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    }),
  },
  {
    list: "Warnings",
    page: Warnings,
    address: "/settings/warnings",
    operation: "warning_list",
    size: 50,
    shown: (page) => page.findAll((element) => element.tagName === "H2").length,
    answers: (count) => ({ warning_list: paged(count, warning) }),
  },
  {
    list: "Compare",
    page: Compare,
    address: "/compare",
    operation: "compare_list",
    size: 100,
    shown: (page) => page.findAll((element) => element.classList.contains("compare-name")).length,
    answers: (count) => ({
      compare_list: paged(count, row, {
        connected: { radarr: true, sonarr: false },
        counts: { ...counts, matched: count },
        reads: { radarr: null, sonarr: null },
        warnings: 0,
      }),
    }),
  },
];

/** The offsets of the list's own reads; the header's counts read one at a time. */
const read = (operation: string) =>
  calls.filter((call) => call.name === operation && call.args.limit !== 1).map((call) => call.args.offset);

for (const { list, page: component, address, operation, size, shown, answers } of lists) {
  test(`${list} loads its next pages as its end nears, with no button`, async () => {
    scrollToTop();
    const count = size * 2 + 7;
    const page = await mount(component, address, answers(count));
    assert.equal(shown(page), size, "one page at first");
    assert.doesNotMatch(page.text(), /Previous|Page \d+ of/);
    await scrollToEnd();
    assert.equal(shown(page), count);
    assert.deepEqual(read(operation), [0, size, size * 2]);
  });

  test(`${list} asks nothing past its end and shows no sign there`, async () => {
    scrollToTop();
    const page = await mount(component, address, answers(size + 1));
    await scrollToEnd();
    const asked = read(operation).length;
    await scrollToEnd();
    assert.equal(read(operation).length, asked, "no read past the end");
    assert.equal(page.findAll((element) => element.className === "more-on-scroll").length, 0);
    assert.doesNotMatch(page.text(), /Loading/);
  });
}
