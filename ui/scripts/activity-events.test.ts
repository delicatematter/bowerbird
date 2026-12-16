// node --test scripts/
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
