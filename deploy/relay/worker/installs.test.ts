import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mock, test } from "node:test";
import { forwarded, INSTALL_HEADER, Installs, MAX_VERSIONS, QUIET_MS, VERSION_HEADER, type Sql } from "./installs.ts";

const DAY_ONE = Date.parse("2026-12-17T10:00:00Z");
const DAY_TWO = Date.parse("2026-12-18T09:00:00Z");
const HOUR = 60 * 60_000;
const ONE = "made-up-install-one";
const TWO = "made-up-install-two";

mock.timers.enable({ apis: ["setTimeout", "Date"], now: DAY_ONE });

/** SQLite in memory, run as a Durable Object's `exec` runs: at once. */
function memory() {
  const db = new DatabaseSync(":memory:");
  let writes = 0;
  const sql: Sql = {
    exec(query, ...bindings) {
      if (query.startsWith("INSERT")) writes++;
      const rows = db.prepare(query).all(...bindings) as Record<string, unknown>[];
      return { toArray: () => rows };
    },
  };
  const rows = () =>
    db.prepare("SELECT day, total, versions, sketches IS NOT NULL AS counting FROM installs ORDER BY day").all()
      .map((row) => ({ day: row.day, total: row.total, versions: JSON.parse(String(row.versions)), counting: row.counting === 1 }));
  /** Everything stored, as text. */
  const stored = () =>
    db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all()
      .map(({ name }) => JSON.stringify(db.prepare(`SELECT * FROM ${name}`).all())).join();
  return { db, sql, rows, stored, writes: () => writes };
}

const from = (id: string | null, version: string | null) => {
  const headers = new Headers();
  if (id !== null) headers.set(INSTALL_HEADER, id);
  if (version !== null) headers.set(VERSION_HEADER, version);
  return headers;
};
const quiet = () => mock.timers.tick(QUIET_MS);

test("a day is one row of counts, an install updated that day counts once in its total, and no id is stored", () => {
  const { sql, rows, stored } = memory();
  const installs = new Installs(sql, DAY_ONE);
  installs.count(from(ONE, "1.0.0"), DAY_ONE);
  installs.count(from(ONE, "1.0.0"), DAY_ONE);
  installs.count(from(ONE, "1.1.0"), DAY_ONE);
  installs.count(from(TWO, "1.1.0"), DAY_ONE);
  quiet();
  assert.deepEqual(rows(), [{ day: "2026-12-17", total: 2, versions: { "1.0.0": 1, "1.1.0": 2 }, counting: true }]);
  assert.ok(!stored().includes(ONE) && !stored().includes(TWO));
});

test("the next day has its own row, and the past one keeps its counts alone", () => {
  const { sql, rows } = memory();
  const installs = new Installs(sql, DAY_ONE);
  installs.count(from(ONE, "1.0.0"), DAY_ONE);
  // No quiet moment before midnight: the first request after it writes the past day.
  installs.count(from(TWO, "1.1.0"), DAY_TWO);
  assert.deepEqual(rows(), [{ day: "2026-12-17", total: 1, versions: { "1.0.0": 1 }, counting: false }]);
  quiet();
  assert.deepEqual(rows()[1], { day: "2026-12-18", total: 1, versions: { "1.1.0": 1 }, counting: true });
});

test("a busy relay writes hourly, a quiet one once, and nothing new writes nothing", () => {
  const { sql, writes } = memory();
  const installs = new Installs(sql, DAY_ONE);
  for (let n = 0; n < 10; n++) installs.count(from(`made-up-${n}`, "1.0.0"), DAY_ONE + n);
  assert.equal(writes(), 0);
  installs.count(from("made-up-later", "1.0.0"), DAY_ONE + HOUR);
  assert.equal(writes(), 1);
  installs.count(from("made-up-last", "1.0.0"), DAY_ONE + HOUR + 1);
  quiet();
  assert.equal(writes(), 2);
  installs.count(from("made-up-last", "1.0.0"), DAY_ONE + 3 * HOUR);
  quiet();
  assert.equal(writes(), 2);
});

test("a restart goes on counting the day, and one on a later day drops the sketches", () => {
  const { sql, rows } = memory();
  new Installs(sql, DAY_ONE).count(from(ONE, "1.0.0"), DAY_ONE);
  quiet();
  const restarted = new Installs(sql, DAY_ONE + HOUR);
  restarted.count(from(ONE, "1.0.0"), DAY_ONE + HOUR);
  restarted.count(from(TWO, "1.0.0"), DAY_ONE + HOUR);
  quiet();
  assert.deepEqual(rows(), [{ day: "2026-12-17", total: 2, versions: { "1.0.0": 2 }, counting: true }]);
  new Installs(sql, DAY_TWO);
  assert.equal(rows()[0].counting, false);
});

test("only versions in shape count, and past the cap the rest are other", () => {
  const { sql, rows } = memory();
  const installs = new Installs(sql, DAY_ONE);
  for (const [id, version] of [[null, "1.0.0"], [ONE, null], ["made up", "1.0.0"], [ONE, "latest"], [ONE, "0.4.0+branch"], [ONE, "1.0.0-x"]] as const) {
    installs.count(from(id, version), DAY_ONE);
  }
  quiet();
  assert.deepEqual(rows(), []);
  for (let n = 0; n < MAX_VERSIONS + 5; n++) installs.count(from(`made-up-${n}`, `1.0.${n}`), DAY_ONE);
  installs.count(from("made-up-again", "1.0.0"), DAY_ONE);
  quiet();
  const [{ versions }] = rows();
  assert.equal(Object.keys(versions).length, MAX_VERSIONS + 1);
  assert.equal(versions.other, 5);
  assert.equal(versions["1.0.0"], 2, "a version already counted goes on");
});

test("an older Worker's days keep their counts, today goes on, and its ids are gone", () => {
  const { db, sql, rows, stored } = memory();
  db.exec(`CREATE TABLE seen (day TEXT, id TEXT, version TEXT);
    CREATE TABLE days (day TEXT PRIMARY KEY, installs INTEGER);
    CREATE TABLE versions (day TEXT, version TEXT, installs INTEGER);
    INSERT INTO days VALUES ('2026-12-16', 7);
    INSERT INTO versions VALUES ('2026-12-16', '1.0.0', 7);
    INSERT INTO seen VALUES ('2026-12-17', '${ONE}', '1.0.0'), ('2026-12-17', '${ONE}', '1.1.0'), ('2026-12-18', '${ONE}', '1.1.0')`);
  const installs = new Installs(sql, DAY_TWO);
  installs.count(from(ONE, "1.1.0"), DAY_TWO);
  installs.count(from(TWO, "1.1.0"), DAY_TWO);
  quiet();
  assert.deepEqual(rows(), [
    { day: "2026-12-16", total: 7, versions: { "1.0.0": 7 }, counting: false },
    { day: "2026-12-17", total: 1, versions: { "1.0.0": 1, "1.1.0": 1 }, counting: false },
    { day: "2026-12-18", total: 2, versions: { "1.1.0": 2 }, counting: true },
  ]);
  assert.deepEqual(db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all().map((row) => row.name), ["installs"]);
  assert.ok(!stored().includes(ONE));
});

test("the container gets the version and never the install's id", () => {
  const request = new Request("https://relay.example/film/tmdb/1", { headers: from(ONE, "1.0.0") });

  const sent = forwarded(request, "http://relay/film/tmdb/1");

  assert.equal(sent.url, "http://relay/film/tmdb/1");
  assert.equal(sent.headers.get(INSTALL_HEADER), null);
  assert.equal(sent.headers.get(VERSION_HEADER), "1.0.0");
});
