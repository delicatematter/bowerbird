// pnpm test
// #1869: Activity's Event filter takes a whole group; a Config change names its fields; a
// refusal says who refused.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { Activity } = await load<{ Activity: ComponentType }>("pages/Activity.tsx");

const AT = "2026-12-14T10:00:00Z";
const TITLE = { id: "title_lanternharbor0000", ids: {}, kind: "movie", name: "Lantern Harbor", needs_pick: false, never_upgrade: false, year: 2019 };

const refused = (id: string, by: string | null) => ({
  id,
  happened_at: AT,
  name: "release_refused",
  by,
  cause: by ? "canceled" : "stalled",
  job_id: "job_1",
  parts: [],
  reason: by ? "download canceled" : "the download stalled",
  release_id: "release_1",
  release_name: "Lantern.Harbor.2019.1080p",
  title: TITLE,
  want_id: null,
});

const page = (items: unknown[], callers = {}) => ({
  feed_list: { feeds: [] },
  job_list: { items: [], next_offset: null, total: 0 },
  event_list: { callers, items, next_offset: null, oldest_at: AT, total: items.length },
});

/** Mutation: the group's option filters by the group's key, not its names: `names` reads ["wants"]. */
test("choosing a group reads every Event name in it", async () => {
  const shown = await mount(Activity, "/activity", page([]));
  const select = shown.find<HTMLSelectElement>("Event", "select");
  const groups = [...select.querySelectorAll("optgroup")].map((group) => group.label);
  assert.deepEqual(groups, ["Wants", "Downloads", "Library", "Warnings", "Trackers", "Settings"]);
  await shown.choose(select, "wants");
  assert.equal(shown.address(), "/activity?event=wants");
  const read = calls.filter((call) => call.name === "event_list").at(-1);
  assert.deepEqual(
    [...((read?.args.names as string[]) ?? [])].sort(),
    ["want_added", "want_canceled", "want_changed", "want_fulfilled", "want_matched", "want_rescoped"],
  );
});

/** Mutation: `ConfigChanges` leaves `changed` out: the line reads "Ada changed Profile hd". */
test("a Config change names the fields it changed", async () => {
  const applied = {
    id: "e1",
    happened_at: AT,
    name: "config_applied",
    by: "user_ada",
    changes: [
      { kind: "profile", id: "hd", action: "update", item: {}, changed: ["cutoff", "levels"] },
      { kind: "profile", id: "sd", action: "create", item: {}, changed: [] },
    ],
  };
  const shown = await mount(Activity, "/activity", page([applied], { user_ada: { name: "Ada", removed: false } }));
  assert.match(shown.text(), /Ada changed Profile hd: cutoff, levels · added Profile sd/);
});

/** Mutation: `hostsAdded` compares against the new hosts: no line names one. */
test("a save that adds an Adapter's hosts names them", async () => {
  const hosts = (from: string[] | null, to: string[]) => ({ key: "hosts", from, to });
  const applied = (id: string, change: object) => ({ id, happened_at: AT, name: "config_applied", by: "user_ada", changes: [change] });
  const shown = await mount(
    Activity,
    "/activity",
    page(
      [
        applied("e2", {
          kind: "adapter",
          id: "example",
          action: "update",
          item: {},
          changed: ["hosts"],
          values: [hosts(["api.tracker.example"], ["api.tracker.example", "cdn.tracker.example"])],
        }),
        applied("e1", { kind: "adapter", id: "example", action: "create", item: { hosts: ["api.tracker.example"] }, changed: [], values: [] }),
      ],
      { user_ada: { name: "Ada", removed: false } },
    ),
  );
  const lines = shown.findAll((element) => element.tagName === "TR").map((row) => words(row));
  assert.match(lines[0] ?? "", /Ada changed Adapter example: .* · hosts added cdn\.tracker\.example$/);
  assert.match(lines[1] ?? "", /Ada added Adapter example · hosts added api\.tracker\.example$/);
});

/** Mutation: `release_refused` drops its `lead`: neither line names who refused. */
test("a refusal says who refused it", async () => {
  const shown = await mount(
    Activity,
    "/activity",
    page([refused("e2", "user_ada"), refused("e1", null)], { user_ada: { name: "Ada", removed: false } }),
  );
  assert.match(shown.text(), /Ada refused Lantern\.Harbor\.2019\.1080p for Lantern Harbor \(2019\): download canceled/);
  assert.match(shown.text(), /Bowerbird refused Lantern\.Harbor\.2019\.1080p for Lantern Harbor \(2019\): the download stalled/);
});

const want = {
  id: "want_1",
  added_at: AT,
  matched: true,
  progress: {},
  scope: { selection: "all", future: false },
  state: "missing",
  title: TITLE,
};

/** Mutation: `collapse` keeps every `want_matched`: the line reads "Ada matched Lantern Harbor". */
test("the match the Add dialog makes reads as the add, not as a person matching", async () => {
  const shown = await mount(
    Activity,
    "/activity",
    page(
      [
        { id: "e2", happened_at: AT, name: "want_matched", by: "user_ada", want },
        { id: "e1", happened_at: AT, name: "want_added", by: "user_ada", want: { ...want, matched: false } },
      ],
      { user_ada: { name: "Ada", removed: false } },
    ),
  );
  const lines = shown.findAll((element) => element.tagName === "TR").map((row) => words(row));
  assert.equal(lines.length, 1);
  assert.match(lines[0] ?? "", /Ada wanted Lantern Harbor \(2019\)$/);
});

/** Mutation: `collapse` folds any match by the adder while the add is listed: the later match is gone. */
test("a match made later on the Want page keeps its line", async () => {
  const shown = await mount(
    Activity,
    "/activity",
    page(
      [
        { id: "e3", happened_at: AT, name: "want_matched", by: "user_ada", want },
        { id: "e2", happened_at: AT, name: "want_changed", by: "user_ada", change: "profile hd → uhd", want: { ...want, matched: false } },
        { id: "e1", happened_at: AT, name: "want_added", by: "user_ada", want: { ...want, matched: false } },
      ],
      { user_ada: { name: "Ada", removed: false } },
    ),
  );
  const lines = shown.findAll((element) => element.tagName === "TR").map((row) => words(row));
  assert.equal(lines.length, 3);
  assert.match(lines[0] ?? "", /Ada matched Lantern Harbor \(2019\)$/);
});

/** Mutation: `describe` words a match as any change: the opened fold reads "Updated …: matched". */
test("a folded run of matches opens to lines that each read matched", async () => {
  const changed = (id: string, n: number) => ({
    id,
    happened_at: AT,
    name: "title_changed",
    by: null,
    change: "matched",
    title: { ...TITLE, id: `title_${n}`, name: `Harbor ${n}` },
  });
  const shown = await mount(Activity, "/activity", page([changed("e3", 3), changed("e2", 2), changed("e1", 1)]));
  await shown.click(shown.find("Bowerbird matched 3 Titles", "button"));
  const lines = shown.findAll((element) => element.tagName === "TR").map((row) => words(row));
  assert.match(lines.join("\n"), /Bowerbird matched Harbor 3 \(2019\)/);
  assert.doesNotMatch(lines.join("\n"), /Updated/);
});

/** Mutation: `title_changed` drops its `change`: the line reads "Bowerbird updated Lantern Harbor (2019):". */
test("a refresh's line reads the Tags it removed", async () => {
  const refreshed = {
    id: "e1",
    happened_at: AT,
    name: "title_changed",
    by: null,
    change: "untagged netflix, us · new poster",
    title: TITLE,
  };
  const shown = await mount(Activity, "/activity", page([refreshed]));
  assert.match(shown.text(), /Bowerbird updated Lantern Harbor \(2019\): untagged netflix, us · new poster/);
});

const scanned = (id: string, by: string | null) => ({
  id,
  happened_at: AT,
  name: "library_scanned",
  by,
  media_path_id: "films",
  titles: 1,
  adopted: 1,
  known: 0,
  unmatched: 0,
  gone: 0,
  profiled: 0,
});

/** Mutation: `library_scanned` leads with `null`: the person's scan reads "Bowerbird scanned films". */
test("a scan says who started it", async () => {
  const shown = await mount(
    Activity,
    "/activity",
    page([scanned("e2", "user_ada"), scanned("e1", null)], { user_ada: { name: "Ada", removed: false } }),
  );
  assert.match(shown.text(), /Ada scanned films/);
  assert.match(shown.text(), /Bowerbird scanned films/);
});

const change = (id: string) => ({ part_id: id, title_id: TITLE.id, season: 1, number: 1, state: "missing" });
const rescoped = (id: string, title: object, unskipped: number, skipped: number) => ({
  id,
  happened_at: AT,
  name: "want_rescoped",
  by: "user_ada",
  skipped: Array.from({ length: skipped }, (_, at) => change(`part_out${at}`)),
  unskipped: Array.from({ length: unskipped }, (_, at) => change(`part_in${at}`)),
  want: { ...want, title },
});

/** #2028. Mutation: `rescopedWords` ignoring the kind: the film reads "wanted 1 more episode of". */
test("a film wanted again reads so, with no episodes and no counts", async () => {
  const shown = await mount(Activity, "/activity", page([rescoped("e1", TITLE, 1, 0)], { user_ada: { name: "Ada", removed: false } }));
  const line = words(shown.find("Lantern Harbor (2019)", "a").closest("tr") ?? document.body);
  assert.match(line, /Ada wanted Lantern Harbor \(2019\) again$/);
  assert.doesNotMatch(line, /episode|\d+ (in|out|more)/);
});

/** #2028. Mutation: the counts back as "· 3 in · 1 out": neither line reads more or fewer. */
test("a show's re-scope counts the episodes it gained and lost in words", async () => {
  const show = { ...TITLE, id: "title_saltmarsh", kind: "show", name: "Saltmarsh Lane" };
  const shown = await mount(
    Activity,
    "/activity",
    page([rescoped("e2", show, 3, 0), rescoped("e1", show, 1, 2)], { user_ada: { name: "Ada", removed: false } }),
  );
  assert.match(shown.text(), /Ada wanted 3 more episodes of Saltmarsh Lane \(2019\)/);
  assert.match(shown.text(), /Ada wanted 1 more and 2 fewer episodes of Saltmarsh Lane \(2019\)/);
});

const ADA = { user_ada: { name: "Ada", removed: false } };
const library = (id: string, from: boolean, to: boolean) => ({
  id,
  happened_at: AT,
  name: "config_applied",
  by: "user_ada",
  changes: [
    {
      kind: "library",
      id: "library",
      action: "update",
      item: {},
      changed: ["adopted_follow"],
      values: [{ key: "adopted_follow", from, to }],
    },
  ],
});

/** #2196. Mutation: `ChangedValues` leaves the values out: both lines read "changed Library: adopted_follow". */
test("a Library change reads each value before and after", async () => {
  const shown = await mount(Activity, "/activity", page([library("e2", true, false), library("e1", false, true)], ADA));
  const lines = shown.findAll((element) => element.tagName === "TR").map((row) => words(row));
  assert.match(lines[0] ?? "", /Ada changed Library: adopted_follow on → off$/);
  assert.match(lines[1] ?? "", /Ada changed Library: adopted_follow off → on$/);
});

/** #2196. Mutation: `ChangedValues` reads `from`/`to` of a Secret: the line reads "unset → unset". */
test("a saved Secret's key reads with no value", async () => {
  const saved = {
    id: "e1",
    happened_at: AT,
    name: "settings_saved",
    by: "user_ada",
    keys: ["qbittorrent.password", "metadata.films"],
    values: [
      { key: "qbittorrent.password", from: null, to: null, secret: true },
      { key: "metadata.films", from: "tmdb", to: "relay" },
    ],
  };
  const shown = await mount(Activity, "/activity", page([saved], ADA));
  assert.match(shown.text(), /Ada saved qbittorrent\.password, metadata\.films tmdb → relay/);
  assert.doesNotMatch(shown.text(), /unset/);
});

/** #2196. Mutation: the Gap word without `Help`: no "About Gap: catching up" mark. */
test("a Feed's Gap word has a help mark", async () => {
  const feed = {
    indexer_id: "harbor",
    has_feed: true,
    polled_at: AT,
    worked_at: AT,
    error: null,
    failing: null,
    unanswered_since: null,
    seen: 3,
    matched: 0,
    dropped: {},
    gap_open: true,
    gap_opened_at: AT,
  };
  const shown = await mount(Activity, "/activity", { ...page([]), feed_list: { feeds: [feed] } });
  const mark = shown.find("About Gap: catching up", "button");
  const tip = document.getElementById(mark.getAttribute("aria-describedby") ?? "");
  assert.equal(tip?.textContent, "A poll missed some Releases, so the backlog search hurries");
});

const cleared = (id: string, count: number) => ({
  id,
  happened_at: AT,
  name: "refusal_cleared",
  by: "user_ada",
  title: TITLE,
  part: { absolute: null, id: "part_1", name: null, number: null, release_dates: {}, season: null, state: "missing", title_id: TITLE.id },
  cleared: count,
});

/** #2223. Mutation: the line ignores `cleared`: the kept one reads "cleared refused Releases". */
test("a refusal_cleared line says how many it cleared, and none reads as a search", async () => {
  const shown = await mount(Activity, "/activity", page([cleared("e2", 2), cleared("e1", 0)], ADA));
  assert.match(shown.text(), /Ada cleared 2 refused Releases of Lantern Harbor \(2019\)/);
  assert.match(shown.text(), /Ada asked to search Lantern Harbor \(2019\) again/);
  assert.doesNotMatch(shown.text(), /cleared 0|cleared refused/);
});

/**
 * #2223. Mutation: `user_changed` leads with `who(event.by)`: the rename reads "Guest removed
 * changed their name to Guest".
 */
test("a removed User's add, rename and removal name them as they were", async () => {
  const guest = "user_guest";
  const events = [
    { id: "e3", happened_at: AT, name: "user_removed", by: "user_ada", user_id: guest, user_name: "Guest" },
    {
      id: "e2",
      happened_at: AT,
      name: "user_changed",
      by: guest,
      user_id: guest,
      user: "guest@example.com",
      user_name: "guest@example.com",
      display_name: "Guest",
      password: false,
    },
    { id: "e1", happened_at: AT, name: "user_added", by: "user_ada", user_id: guest, user: "guest@example.com", user_name: "guest@example.com" },
  ];
  const callers = { ...ADA, [guest]: { name: "Guest", removed: true } };
  const text = (await mount(Activity, "/activity", page(events, callers))).text();
  assert.match(text, /Ada removed User Guest/);
  assert.match(text, /guest@example\.com changed their name to Guest/);
  assert.match(text, /Ada added User guest@example\.com/);
  assert.doesNotMatch(text, /removed changed/);
});

/** #2223. Mutation: the line reads `user`, not `user_name`: it names Bob by his email. */
test("a User another changed is named as they were, by email in an Event without a name", async () => {
  const changed = (id: string, user_name?: string) => ({
    id,
    happened_at: AT,
    name: "user_changed",
    by: "user_ada",
    user_id: "user_bob",
    user: "bob@example.com",
    ...(user_name ? { user_name } : {}),
    display_name: null,
    password: true,
  });
  const shown = await mount(Activity, "/activity", page([changed("e2", "Bob"), changed("e1")], ADA));
  assert.match(shown.text(), /Ada changed User Bob's password/);
  assert.match(shown.text(), /Ada changed User bob@example\.com's password/);
});
