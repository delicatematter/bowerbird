// pnpm test
// #2455: a Wants card's fact lines go through `Joined`, so no line starts with a separator, and
// Last search's mark stays on its word's line (ui.md, "Words on pages" and "An explanation shows
// only from a question mark"). happy-dom draws the page; headless Chrome lays it out with style.css.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();

const title = {
  id: "title_tidewater0000000",
  ids: {},
  kind: "show",
  name: "Tidewater Crossing",
  needs_pick: false,
  never_upgrade: false,
  poster: null,
  profile_id: "uhd",
  removed: false,
  tags: [],
  year: 2001,
  genre: "Drama",
  rating: 6.9,
};
const seen = (season: number, size: number) => ({
  season,
  job_id: `job_tidewater${season}`,
  release_name: `Tidewater.Crossing.S0${season}.1080p.WEB-DL-GRP`,
  quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size, source: "web_dl" },
  ruled_out: "no_level",
  rule: null,
  reason: "",
  lacked: null,
  indexers: ["north", "south"],
  why: "Outside the Profile",
});
const want = {
  added_at: at(-3 * 3600),
  best_seen: [seen(1, 347_000_000), seen(2, 7_100_000_000)],
  choosing: [],
  id: "want_tidewater00000000",
  last_attempt: { at: at(-2 * 3600), outcome: "none_fit" },
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 2, needs_help: 0, parts: 2, processing: 0, unreleased: 0, wants_better: 0 },
  refusals: 2,
  released: "2001-12-01",
  scope: { selection: "all", future: false },
  search_at: at(5 * 3600),
  searched_at: at(-2 * 3600),
  state: "missing",
  title,
  summary: {
    title,
    bytes: 0,
    downloads: [],
    held: false,
    not_found: 0,
    parts_available: 0,
    parts_missing: 2,
    parts_needs_help: 0,
    parts_out: 2,
    parts_out_all: 2,
    parts_processing: 0,
    parts_unreleased: 0,
    resolution: null,
    unchecked: null,
    upgrading: false,
    want_state: "missing",
  },
};
const answers = {
  want_list: { items: [want], total: 1, next_offset: null, by_state: [{ state: "missing", wants: 1 }], open: 1 },
  adapter_list: { adapters: [] },
  tracker_list: { trackers: [{ id: "north", name: "North Shore" }, { id: "south", name: "South Bay" }] },
};

const facts = () => [...document.querySelectorAll<HTMLElement>(".card-facts dd, .card-facts .cell-note")];

// Mutations: `BestSeenWords` back to loose " · " text, or `Joined`'s separator with a plain space:
// a dot follows a breakable space.
test("a Wants card with two Best seen lines joins every fact with Joined's separator", async () => {
  await mount(Wants, "/wants", answers);
  const lines = facts().map((fact) => fact.textContent ?? "");
  assert.equal(lines.filter((line) => line.startsWith("WEB-DL 1080p")).length, 2, lines.join("\n"));
  for (const line of lines) {
    assert.doesNotMatch(line.trim(), /^·|·$/, line);
    assert.doesNotMatch(line, /[^\u00a0]·/, `a dot after a breakable space: ${line}`);
  }
});

/**
 * Each fact's rendered lines, as their characters spaces aside, and whether Last search's mark
 * sits on the line of the word before it.
 */
const LINES = `(() => {
  const lines = [];
  for (const fact of document.querySelectorAll(".card-facts dd, .card-facts .cell-note")) {
    const rows = new Map();
    const walker = document.createTreeWalker(fact, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      for (let i = 0; i < node.length; i++) {
        if (/\\s/.test(node.data[i])) continue;
        const range = document.createRange();
        range.setStart(node, i);
        range.setEnd(node, i + 1);
        const rect = range.getClientRects()[0];
        if (!rect) continue;
        const top = Math.round(rect.top);
        rows.set(top, (rows.get(top) ?? "") + node.data[i]);
      }
    }
    lines.push(...rows.values());
  }
  const mark = document.querySelector(".card-facts button.help-mark");
  const word = mark.previousSibling;
  const range = document.createRange();
  range.setStart(word, word.length - 1);
  range.setEnd(word, word.length);
  const last = range.getClientRects()[0];
  const middle = mark.getBoundingClientRect().top + mark.getBoundingClientRect().height / 2;
  return { lines, held: middle >= last.top && middle <= last.bottom };
})()`;

// Mutation: `AttemptWord` without its nowrap span: at 1440 the mark sits alone under "None fits".
for (const width of [1440, 390]) {
  test(`at ${width} px no card line starts with a separator and Last search's mark stays on its word's line`, { skip: noChrome }, async () => {
    await mount(Wants, "/wants", answers);
    const seen = await measure<{ lines: string[]; held: boolean }>(document.body.innerHTML, width, LINES);
    assert.deepEqual(seen.lines.filter((line) => line.startsWith("·")), [], seen.lines.join("\n"));
    assert.ok(seen.held, "the mark wrapped away from None fits");
  });
}
