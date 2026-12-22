// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { mayStartWork, previewRows, startsWork } from "../src/preview.ts";

test("only a save that can judge Titles anew, or add a Media path, asks for its plan", () => {
  for (const values of [{ "scoring.hdr": 1 }, { "scoring.films_upgrade_threshold": 1 }, { "engine.languages": [] }]) assert.ok(mayStartWork({ values }), JSON.stringify(values));
  for (const values of [{ "scoring.wait_for_better": "2h" }, { "engine.poll_interval_seconds": 5 }, { "appearance.theme": "classic" }]) assert.ok(!mayStartWork({ values }), JSON.stringify(values));
  assert.ok(mayStartWork({ reset: ["scoring.level"] }));
  for (const kind of ["profile", "tracker", "library"]) assert.ok(mayStartWork({ config: [{ kind, id: "x", item: null }] }), kind);
  assert.ok(!mayStartWork({ config: [{ kind: "jellyfin_sink", id: "x", item: null }] }));
});

test("only a rule-out or a scan is started by the save itself", () => {
  assert.ok(!startsWork({ searches: 40 }));
  assert.ok(startsWork({ ruled_out: 1 }));
  assert.ok(startsWork({ scans: 1 }));
});

const file = { name: "A", bytes: 1, score: 1 };
const replacement = { title_id: "t", title: "A", parts: null, held: file, release: file, searched_at: "2026-12-01T00:00:00Z" };

test("a plan reads as estimates, the Titles never searched apart, and an empty one has no rows", () => {
  const said = (plan: Parameters<typeof previewRows>[0]) => previewRows(plan).map(({ head, figure }) => `${head} ${figure}`);
  assert.deepEqual(said({ searches: 263, replacements: [replacement], unknown: 12 }), ["Searches about 263", "Replacements about 1", "Never searched, not in this estimate 12 Titles"]);
  assert.deepEqual(said({ searches: 1 }), ["Searches about 1", "Replacements about 0"]);
  assert.deepEqual(said({ ruled_out: 2, scans: 1 }), ["Ruled out 2 downloads", "Scans 1 Media path"]);
  assert.deepEqual(said({}), []);
});
