// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { countRows, hasKey, keyGiven, listNotes, listsInput, listsShown, listTicked, readsAnew, takesMore, withKind } from "../src/lists.ts";
import { foundWith } from "../src/setup-arr.ts";
import type { List, SourceFound, SourceList } from "../src/types.ts";

const trakt: Partial<List> = { kind: "trakt", client_id: "list.a.client_id", user: "harbor", list: "sunday", profile: "any", tags: ["kids"] };

test("a List has the keys its kind takes, and another kind drops the rest", () => {
  assert.deepEqual(["user", "list", "url", "token", "profile"].map((key) => hasKey(trakt, key)), [true, true, false, false, true]);
  assert.deepEqual(withKind(trakt, "address"), { kind: "address", profile: "any", tags: ["kids"] });
});

test("a key its kind needs is asked for, but no Secret of a List that is off", () => {
  const bare: Partial<List> = { kind: "trakt" };
  assert.deepEqual(["client_id", "user", "list", "url"].map((key) => keyGiven(bare, key)), [false, false, undefined, undefined]);
  assert.deepEqual(["client_id", "user"].map((key) => keyGiven({ ...bare, enabled: false }, key)), ["can wait", false]);
  assert.equal(keyGiven(trakt, "client_id"), true);
});

test("only a save that reads a list anew has a Preview", () => {
  const rows: [string, Partial<List>, Partial<List> | undefined, boolean, boolean][] = [
    ["new", trakt, undefined, false, true],
    ["new and off", { ...trakt, enabled: false }, undefined, true, false],
    ["turned on", trakt, { ...trakt, enabled: false }, false, true],
    ["another list", { ...trakt, list: null }, trakt, false, true],
    ["another key", trakt, trakt, true, true],
    ["another Profile and Tags", { ...trakt, profile: "hd", tags: [] }, trakt, false, false],
  ];
  for (const [name, item, was, typed, anew] of rows) assert.equal(readsAnew(item, was, typed), anew, name);
});

test("the Preview leaves out what counts none, but for what will be wanted", () => {
  const counts = { total: 3, known: 3, away: 0, barred: 0, unidentified: 0, wanted: 0 };
  assert.deepEqual(countRows(counts).map(({ key, titles }) => [key, titles]), [["known", 3], ["wanted", 0]]);
});

const one = (name: string, more: Partial<SourceList> = {}): SourceList => ({ name, kind: "address", their_kind: "Custom", left_out: null, reads: `address ${name}`, needs_key: false, off: false, here: false, ...more });
const found = (lists: SourceList[]) => ({ lists }) as unknown as SourceFound;
const both = foundWith(foundWith(undefined, "radarr", found([one("shared"), one("mine"), one("no"), one("held", { here: true }), one("imdb", { left_out: "kind", reads: null })])), "sonarr", found([one("theirs", { reads: "address shared" })]));

test("an import names the lists ticked, and none left out or here already", () => {
  assert.deepEqual(listsInput({ found: both, lists: { radarr: { no: false } } }), { radarr_lists: ["shared", "mine"], sonarr_lists: ["theirs"] });
});

test("a list takes a kind its app did not, unless the other app's same list comes too", () => {
  const more = (ticks: object) => ["shared", "mine", "imdb"].map((name) => takesMore({ lists: ticks, found: both }, "radarr", both?.radarr?.lists.find((list) => list.name === name) as SourceList));
  assert.deepEqual(more({}), [false, true, false]);
  assert.deepEqual(more({ sonarr: { theirs: false } }), [true, true, false]);
});

test("a list left out at Next stays without a tick, and comes in once ticked, over a reload and after Connect", () => {
  const read = found([one("mine", { here: true }), one("no")]);
  const imported = { radarr: read, sonarr: null };
  // Connect read it before the import brought "mine" in.
  const before = { radarr: found([one("mine"), one("no")]), sonarr: null };
  for (const arr of [{}, { found: before }]) {
    const ticks = (lists?: object) => listsShown(arr, imported, "radarr").map((list) => listTicked({ lists }, "radarr", list, imported));
    assert.deepEqual(ticks(), [true, false]);
    assert.deepEqual(listsInput(arr, imported), { radarr_lists: [], sonarr_lists: [] });
    const ticked = { radarr: { no: true } };
    assert.deepEqual(ticks(ticked), [true, true]);
    assert.deepEqual(listsInput({ ...arr, lists: ticked }, imported), { radarr_lists: ["no"], sonarr_lists: [] });
  }
});

test("a list's line says it comes in off and that its folder stays behind, and one left out or here says neither", () => {
  const notes = (more: Partial<SourceList>) => listNotes(one("a", { off: true, root_folder: "/data/kids", ...more }), "radarr", true).length;
  assert.deepEqual([notes({}), notes({ off: false }), notes({ off: false, root_folder: null }), notes({ left_out: "kind" }), notes({ here: true })], [4, 3, 1, 0, 1]);
});
