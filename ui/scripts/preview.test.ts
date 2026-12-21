// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { mayStartWork, previewRows } from "../src/preview.ts";

test("only a save that can judge Titles anew, or add a Media path, asks for its plan", () => {
  for (const values of [{ "scoring.hdr": 1 }, { "scoring.films_upgrade_threshold": 1 }, { "engine.languages": [] }]) assert.ok(mayStartWork({ values }), JSON.stringify(values));
  for (const values of [{ "scoring.wait_for_better": "2h" }, { "engine.poll_interval_seconds": 5 }, { "appearance.theme": "classic" }]) assert.ok(!mayStartWork({ values }), JSON.stringify(values));
  assert.ok(mayStartWork({ reset: ["scoring.level"] }));
  for (const kind of ["profile", "tracker", "library"]) assert.ok(mayStartWork({ config: [{ kind, id: "x", item: null }] }), kind);
  assert.ok(!mayStartWork({ config: [{ kind: "jellyfin_sink", id: "x", item: null }] }));
});

test("a plan reads as estimates to two digits, and one that starts nothing has no rows", () => {
  const said = (plan: Parameters<typeof previewRows>[0]) => previewRows(plan).map(({ head, figure }) => `${head} ${figure}`);
  assert.deepEqual(said({ searches: 514, replacements: 38 }), ["Searches about 510", "Replacements about 38"]);
  assert.deepEqual(said({ searches: 1 }), ["Searches about 1", "Replacements about 0"]);
  assert.deepEqual(said({ ruled_out: 2, scans: 1 }), ["Ruled out 2 downloads", "Scans 1 Media path"]);
  assert.deepEqual(said({}), []);
});
