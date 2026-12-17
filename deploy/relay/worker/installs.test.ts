import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { forwarded, INSTALL_HEADER, prepare, record, stats, VERSION_HEADER, type Sql } from "./installs.ts";

/** SQLite in memory, run as a Durable Object's `exec` runs: at once. */
function memory(): { sql: Sql; db: DatabaseSync } {
  const db = new DatabaseSync(":memory:");
  const sql: Sql = {
    exec(query, ...bindings) {
      const rows = db.prepare(query).all(...bindings) as Record<string, unknown>[];
      return { toArray: () => rows };
    },
  };
  prepare(sql);
  return { sql, db };
}

const DAY_ONE = Date.parse("2026-12-17T10:00:00Z");
const DAY_TWO = Date.parse("2026-12-18T09:00:00Z");
const ONE = "made-up-install-one";
const TWO = "made-up-install-two";

const from = (id: string | null, version: string | null) => {
  const headers = new Headers();
  if (id !== null) headers.set(INSTALL_HEADER, id);
  if (version !== null) headers.set(VERSION_HEADER, version);
  return headers;
};

test("two installs on two versions over two days read back as their counts, and no answer holds an id", async () => {
  const { sql, db } = memory();
  record(sql, from(ONE, "1.0.0"), DAY_ONE);
  record(sql, from(ONE, "1.0.0"), DAY_ONE + 60_000);
  record(sql, from(TWO, "1.1.0"), DAY_ONE);
  // Updated that day: one install under two versions.
  record(sql, from(ONE, "1.0.0"), DAY_TWO);
  record(sql, from(ONE, "1.1.0"), DAY_TWO);
  record(sql, from(TWO, "1.1.0"), DAY_TWO);
  // Not counted: a header missing or out of shape.
  record(sql, from(null, "1.1.0"), DAY_TWO);
  record(sql, from("made up", "1.1.0"), DAY_TWO);
  record(sql, from("made-up-install-three", "latest"), DAY_TWO);

  const answer = stats(sql, DAY_TWO);
  const body = await answer.text();

  assert.deepEqual(JSON.parse(body), {
    days: [
      { day: "2026-12-18", installs: 2, versions: { "1.0.0": 1, "1.1.0": 2 } },
      { day: "2026-12-17", installs: 2, versions: { "1.0.0": 1, "1.1.0": 1 } },
    ],
  });
  assert.ok(!body.includes(ONE) && !body.includes(TWO), body);
  assert.equal(answer.headers.get("cache-control"), "no-store");
  const kept = db.prepare("SELECT DISTINCT day FROM seen").all().map((row) => ({ ...row }));
  assert.deepEqual(kept, [{ day: "2026-12-18" }], "a past day keeps its counts alone");
});

test("the container gets the version and never the install's id", () => {
  const request = new Request("https://relay.example/film/tmdb/1", { headers: from(ONE, "1.0.0") });

  const sent = forwarded(request, "http://relay/film/tmdb/1");

  assert.equal(sent.url, "http://relay/film/tmdb/1");
  assert.equal(sent.headers.get(INSTALL_HEADER), null);
  assert.equal(sent.headers.get(VERSION_HEADER), "1.0.0");
});
