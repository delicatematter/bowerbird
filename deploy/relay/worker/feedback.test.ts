import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { ALL_A_DAY, type Db, feedback, forget, INSTALL_A_DAY, KEPT_DAYS, MAX_BYTES, MAX_CHARS } from "./feedback.ts";
import { INSTALL_HEADER, VERSION_HEADER } from "./installs.ts";

const NOW = Date.parse("2027-01-15T18:00:00Z");
const DAY = 24 * 60 * 60_000;
const ONE = "made-up-install-one";

/** SQLite in memory with the migration, answering as D1 does. */
function memory() {
  const sqlite = new DatabaseSync(":memory:");
  sqlite.exec(readFileSync(new URL("../migrations/0001_feedback.sql", import.meta.url), "utf8"));
  const db: Db = {
    prepare(query) {
      let values: (string | number | null)[] = [];
      const statement = {
        bind(...given: (string | number | null)[]) {
          values = given;
          return statement;
        },
        async run() {
          return { meta: { changes: Number(sqlite.prepare(query).run(...values).changes) } };
        },
        async first<T>(column: string) {
          return (sqlite.prepare(query).get(...values)?.[column] ?? null) as T | null;
        },
      };
      return statement;
    },
  };
  const rows = () => sqlite.prepare("SELECT * FROM feedback ORDER BY id").all().map((row) => ({ ...row }));
  return { db, sqlite, rows };
}

let made = 0;
const newId = () => `feedback_${String(++made).padStart(17, "0")}`;

/** `body` under an id of its own, unless it brings one or is no report. */
function report(body: unknown, headers: Record<string, string> = {}): Request {
  return new Request("https://relay.example.org/feedback", {
    method: "POST",
    headers: { [INSTALL_HEADER]: ONE, [VERSION_HEADER]: "1.2.3", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(Array.isArray(body) ? body : { id: newId(), ...(body as object) }),
  });
}

const reason = async (answer: Response) => `${answer.status} ${((await answer.json()) as { error: string }).error}`;

test("a report is stored as sent, under its install, version and day", async () => {
  const { db, rows } = memory();
  const text = "'); DROP TABLE feedback; --\u0000 <b>é</b>";
  const answer = await feedback(report({ id: "feedback_00000000000000abc", about: "title_search", kind: "show", happened: text, expected: " " }), db, NOW);
  assert.equal(answer.status, 204);
  assert.deepEqual(rows(), [
    { id: 1, day: "2027-01-15", install: ONE, version: "1.2.3", report: "feedback_00000000000000abc", about: "title_search", kind: "show", doing: null, happened: text, expected: null, feedback: null },
  ]);
});

test("what is not a report is refused and never stored", async () => {
  const { db, rows } = memory();
  const long = "é".repeat(MAX_CHARS);
  const cases: [string, Request, string][] = [
    ["no field", report({}), "400 empty"],
    ["blank fields", report({ about: "  ", feedback: "" }), "400 empty"],
    ["not JSON", report("about=x"), "400 json"],
    ["a list", report([]), "400 json"],
    ["an unknown field", report({ feedback: "x", email: "x" }), "400 field"],
    ["a field that is no text", report({ feedback: { nested: true } }), "400 field"],
    ["another kind", report({ kind: "album" }), "400 kind"],
    ["one character too many", report({ doing: `${long}x` }), "400 too_long"],
    ["one too many over two fields", report({ about: "x", feedback: long }), "400 too_long"],
    ["no id", report({ id: undefined, feedback: "x" }), "400 id"],
    ["an id out of shape", report({ id: "feedback_x", feedback: "x" }), "400 id"],
    ["a body past the limit", report({ feedback: "x".repeat(MAX_BYTES) }), "413 too_large"],
    ["an install id out of shape", report({ feedback: "x" }, { [INSTALL_HEADER]: "a b" }), "400 install"],
    ["a version out of shape", report({ feedback: "x" }, { [VERSION_HEADER]: "latest" }), "400 version"],
    ["a read", new Request("https://relay.example.org/feedback"), "405 method"],
  ];
  for (const [name, request, expected] of cases) assert.equal(await reason(await feedback(request, db, NOW)), expected, name);
  assert.deepEqual(rows(), []);

  // The longest report there is, in the most bytes: a control character is 6 in JSON.
  const part = "\u0001".repeat(MAX_CHARS / 5);
  const whole = await feedback(report({ about: part, doing: part, happened: part, expected: part, feedback: part }), db, NOW);
  assert.equal(whole.status, 204);
});

test("a report sent again is stored once, also past the day's limit", async () => {
  const { db, rows } = memory();
  const again = () => feedback(report({ id: "feedback_00000000000000abc", feedback: "x" }), db, NOW);
  assert.equal((await again()).status, 204);
  assert.equal((await again()).status, 204);
  assert.equal(rows().length, 1);
  for (let sent = 1; sent < INSTALL_A_DAY; sent++) await feedback(report({ feedback: "x" }), db, NOW);
  assert.equal((await again()).status, 204);
  assert.equal(rows().length, INSTALL_A_DAY);
});

test("an install's day and everyone's day each end at their limit, and the next day starts again", async () => {
  const { db, sqlite, rows } = memory();
  const send = (install: string, now = NOW) => feedback(report({ feedback: "x" }, { [INSTALL_HEADER]: install }), db, now);
  for (let sent = 0; sent < INSTALL_A_DAY; sent++) assert.equal((await send(ONE)).status, 204);
  const over = await send(ONE);
  assert.equal(over.headers.get("retry-after"), String(6 * 60 * 60), "until 00:00 UTC");
  assert.equal(await reason(over), "429 install_limit");
  assert.equal((await send("another")).status, 204, "another install still sends");

  const fill = sqlite.prepare("INSERT INTO feedback (day, install, version, report, feedback) VALUES ('2027-01-15', ?1, '1.2.3', ?1, 'x')");
  for (let row = rows().length; row < ALL_A_DAY; row++) fill.run(`install-${row}`);
  assert.equal(await reason(await send("a-new-one")), "429 daily_limit");
  assert.equal(rows().length, ALL_A_DAY);
  assert.equal((await send(ONE, NOW + DAY)).status, 204);
});

test("a report goes once it is as old as the relay keeps one", async () => {
  const { db, rows } = memory();
  await feedback(report({ feedback: "old" }), db, NOW);
  await feedback(report({ feedback: "new" }), db, NOW + DAY);
  await forget(db, NOW + (KEPT_DAYS - 1) * DAY);
  assert.equal(rows().length, 2);
  await forget(db, NOW + KEPT_DAYS * DAY);
  assert.deepEqual(rows().map((row) => row.feedback), ["new"]);
});

test("a database that fails is a 503, and the log holds none of the report", async (t) => {
  const logged: unknown[][] = [];
  t.mock.method(console, "error", (...args: unknown[]) => logged.push(args));
  const { db, sqlite } = memory();
  sqlite.exec("DROP TABLE feedback");
  assert.equal(await reason(await feedback(report({ feedback: "a made-up secret" }), db, NOW)), "503 feedback_unavailable");
  assert.equal(logged.length, 1);
  assert.ok(!logged.map(String).join().includes("made-up secret"));
});
