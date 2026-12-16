// node --test scripts/
// #1825: each Want is a card with its poster, its last and next search, and for a film with
// nothing held the best Release seen; the counts by state filter and the order is asked of the
// server.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const at = (seconds: number) => new Date(Date.now() + seconds * 1000).toISOString();

const title = {
  id: "title_saltmeridian00000",
  ids: {},
  kind: "film",
  name: "Salt Meridian",
  needs_pick: false,
  never_upgrade: false,
  poster: "https://images.example/salt-meridian.jpg",
  profile_id: "uhd",
  removed: false,
  tags: [],
  year: 2021,
};

const want = {
  added_at: at(-3 * 3600),
  best_seen: [
    {
      season: null,
      job_id: "job_saltmeridian000000",
      release_name: "Salt.Meridian.2021.1080p.WEB-DL-B",
      quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: 7_100_000_000, source: "web_dl" },
      ruled_out: "no_level",
      rule: null,
      reason: "",
      lacked: null,
      indexers: ["north"],
      why: "No level",
    },
  ],
  choosing: [],
  id: "want_saltmeridian0000",
  last_attempt: { at: at(-2 * 3600), outcome: "none_fit" },
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, shadowed: 0, unreleased: 0, wants_better: 0 },
  refusals: 0,
  released: "2021-12-01",
  scope: { selection: "all", future: false },
  search_at: at(5 * 3600 + 60),
  searched_at: at(-2 * 3600),
  state: "missing",
  title,
};

const unmatched = {
  ...want,
  best_seen: [],
  id: "want_quietmeadow00000",
  last_attempt: { at: at(-600), outcome: "not_found" },
  match_at: at(1830),
  matched: false,
  released: null,
  search_at: null,
  searched_at: null,
  state: "not_matched",
  title: { ...title, id: "title_quietmeadow000000", name: "Quiet Meadow", poster: null },
};

const answers = {
  want_list: { items: [unmatched, want], total: 2, next_offset: null, by_state: [
    { state: "not_matched", wants: 1 },
    { state: "missing", wants: 1 },
    { state: "available", wants: 4 },
  ] },
  job_list: { items: [], total: 0, next_offset: null },
  tracker_list: { trackers: [{ id: "north", name: "North Shore" }], scripts: [] },
};

test("a Want's card shows its poster, labeled searches and the best Release seen", async () => {
  const page = await mount(Wants, "/wants", answers);
  const posters = page.findAll((element) => element.classList.contains("poster"));
  assert.equal(posters.length, 2, "one each, drawn when there is no picture");
  assert.equal(posters[1].getAttribute("src"), title.poster);
  assert.ok(posters[0].classList.contains("drawn"));
  const text = page.text();
  assert.match(text, /Last search2 h ago · None fit/);
  assert.match(text, /Next searchin 5 h/);
  assert.match(text, /Best seenWEB-DL 1080p · 7\.1GB · North Shore · No level/);
  assert.match(text, /Last match10 min ago · Not found/);
  assert.match(text, /Next matchin 30 min/);
  assert.match(text, /Release date1 Dec 2021/);
});

test("the counts by state filter the list; Open sums the open ones", async () => {
  const page = await mount(Wants, "/wants", answers);
  const counts = page.find("State");
  assert.match(counts.textContent ?? "", /^Open2Not matched1Missing1Done4All6$/);
  await page.click(page.find(/^Missing1$/, "button"));
  assert.equal(page.address(), "/wants?state=missing");
  const asked = calls.filter((call) => call.name === "want_list").at(-1);
  assert.deepEqual(asked?.args.states, ["missing"]);
});

test("an order is asked of the server and kept in the address", async () => {
  const page = await mount(Wants, "/wants?state=missing", answers);
  await page.choose(page.find<HTMLSelectElement>("Sort"), "attempted");
  assert.equal(page.address(), "/wants?state=missing&sort=attempted");
  const asked = calls.filter((call) => call.name === "want_list").at(-1);
  assert.equal(asked?.args.sort, "attempted");
  assert.equal(asked?.args.offset, 0);
});
