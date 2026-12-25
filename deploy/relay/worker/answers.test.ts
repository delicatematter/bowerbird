import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { Answers, CALLS_A_ROUND, TAGS_A_CALL, type Purge, type Sql } from "./answers.ts";
import calls from "./store-calls.json" with { type: "json" };

const bytes = (text: string) => new TextEncoder().encode(text).slice().buffer;

/** Answers over SQLite in memory, called as the container calls them. */
function memory() {
  const db = new DatabaseSync(":memory:");
  const sql: Sql = {
    exec(query, ...bindings) {
      const bound = bindings.map((value) => (value instanceof ArrayBuffer ? new Uint8Array(value) : value));
      const rows = db.prepare(query).all(...bound) as Record<string, never>[];
      return { toArray: () => rows };
    },
  };
  const answers = new Answers(sql);
  const call = async (path: string, sent: unknown) => {
    const answer = answers.answer(path, bytes(typeof sent === "string" ? sent : JSON.stringify(sent)));
    assert.ok(answer.status === 200 || answer.status === 204, `${path} answered ${answer.status}`);
    return answer.status === 204 ? null : await answer.text();
  };
  const row = (key: string, more = {}) => call("/write", `${JSON.stringify({ key, tags: [key], asked_at: 1000, expires_at: 5000, size: 0, ...more })}\n`);
  const holds = async (key: string) => (await call("/read", { key, now: 1000 })) !== null;
  const drop = (changes = {}) => call("/drop", { titles: {}, seasons: {}, episodes: {}, ...changes });
  const positions = async () => JSON.parse((await call("/positions", "")) ?? "");
  const written = () => Number(db.prepare("SELECT total_changes() AS n").get()?.n);
  return { answers, call, row, holds, drop, positions, written };
}

/** The edge: what it was asked to purge, and whether it does. */
function edge() {
  const asked: Parameters<Purge>[0][] = [];
  const state = { works: true };
  const purge: Purge = async (options) => {
    asked.push(options);
    return { success: state.works };
  };
  return { asked, state, purge };
}

test("each call the container makes is answered as the container reads it", async () => {
  const { call } = memory();
  for (const { path, sent, answer } of calls) assert.equal(await call(path, sent), answer, `${path} ${sent}`);
});

test("a stored title a feed names goes with its edge copies, and one not stored costs nothing", async () => {
  const { answers, row, holds, drop, written } = memory();
  const { asked, purge } = edge();
  await row("/film/tmdb/1");
  await row("/film/tmdb/2");
  await row("/show/tvdb/3", { seasons: [31], episodes: [32] });
  await row("/show/tvdb/4", { seasons: [41], episodes: [42] });
  const before = written();

  await drop({ titles: { "/film/tmdb/9": 2000 }, seasons: { 3: 2000 }, episodes: { 4: 2000 } });
  await drop({ titles: { "/film/tmdb/1": 1000 } });
  assert.equal(written(), before, "not stored, or asked for since");
  await drop({ titles: { "/film/tmdb/1": 1001 }, episodes: { 32: 1001 } });
  await drop({ seasons: { 41: 1001 } });
  await answers.purge(purge);

  assert.deepEqual(asked, [{ tags: ["/film/tmdb/1", "/show/tvdb/3", "/show/tvdb/4"] }]);
  assert.deepEqual(await Promise.all(["/film/tmdb/1", "/film/tmdb/2", "/show/tvdb/3", "/show/tvdb/4"].map(holds)), [false, true, false, false]);
});

test("a title a feed names ends the searches that list it, stored itself or not", async () => {
  const { answers, row, holds, drop, written } = memory();
  const { asked, purge } = edge();
  const [one, two, other] = ["/film/tmdb/1", "/film/tmdb/2", "/film/tmdb/3"];
  await row("/search/film?q=both", { tags: [one, two] });
  await row("/search/film?q=two", { tags: [two] });
  await row("/search/film?q=later", { tags: [two], asked_at: 2000 });
  await row("/search/film?q=other", { tags: [other] });
  await row(one);

  await drop({ titles: { [one]: 2000 } });
  assert.equal(await holds("/search/film?q=two"), true, "it does not list the title");
  await drop({ titles: { [two]: 2000 } });
  const left = ["both", "two", "later", "other"].map((q) => holds(`/search/film?q=${q}`));
  assert.deepEqual(await Promise.all(left), [false, false, true, true]);

  await answers.purge(purge);
  assert.deepEqual(asked, [{ tags: [one, two] }]);
  const before = written();
  await drop({ titles: { [two]: 2000 } });
  assert.equal(written(), before, "nothing left that is older");
});

test("an episode that moved to another show ends the show it left, and later the new one", async () => {
  const { row, holds, drop } = memory();
  await row("/show/tvdb/1", { episodes: [9] });
  await row("/show/tvdb/2", { episodes: [9], asked_at: 3000 });

  await drop({ episodes: { 9: 3000 } });
  assert.equal(await holds("/show/tvdb/1"), false);
  assert.equal(await holds("/show/tvdb/2"), true, "asked for since");

  await drop({ episodes: { 9: 3001 } });
  assert.equal(await holds("/show/tvdb/2"), false);
});

test("a feed's position moves on only once every purge before it succeeded", async () => {
  const { answers, call, row, drop, positions } = memory();
  const { asked, state, purge } = edge();
  await call("/reached", { upstream: "tmdb", through: 100, ran_at: 200 });
  await row("/film/tmdb/1");
  await drop({ titles: { "/film/tmdb/1": 2000 } });
  await call("/reached", { upstream: "tmdb", through: 300, ran_at: 400 });

  state.works = false;
  await answers.purge(purge);
  assert.deepEqual(await positions(), { tmdb: { through: 100, ran_at: 200 } });
  state.works = true;
  await answers.purge(purge);

  assert.deepEqual(await positions(), { tmdb: { through: 300, ran_at: 400 } });
  assert.equal(asked.length, 2, "asked again");
});

test("a round purges no more than Cloudflare allows in a minute, and the next goes on", async () => {
  const { answers, row, drop } = memory();
  const { asked, purge } = edge();
  const most = TAGS_A_CALL * CALLS_A_ROUND;
  const keys = Array.from({ length: most + 1 }, (_, i) => `/film/tmdb/${i}`);
  for (const key of keys) await row(key);
  await drop({ titles: Object.fromEntries(keys.map((key) => [key, 2000])) });

  await answers.purge(purge);
  assert.deepEqual(asked.map((options) => "tags" in options && options.tags.length), Array(CALLS_A_ROUND).fill(TAGS_A_CALL));
  assert.equal(answers.pending(), true);
  await answers.purge(purge);
  assert.equal(answers.pending(), false);
});

test("the daily pass deletes what ended and purges its titles", async () => {
  const { answers, call, row } = memory();
  const { asked, purge } = edge();
  await row("/film/tmdb/1", { expires_at: 2000 });
  await row("/search/film?q=a", { expires_at: 2000, tags: ["/film/tmdb/2"] });
  await row("/film/tmdb/2", { expires_at: 2001 });
  const kept = (now: number) => call("/read", { key: "/film/tmdb/2", now });

  await call("/sweep", { now: 2000 });
  await answers.purge(purge);
  assert.deepEqual(asked, [{ tags: ["/film/tmdb/1"] }]);
  assert.notEqual(await kept(2000), null);
});

test("a gap ends every row and copy", async () => {
  const { answers, call, row } = memory();
  const { asked, purge } = edge();
  await row("/film/tmdb/2", { expires_at: 2001 });

  await call("/shorten", { until: 1500 });
  await answers.purge(purge);

  assert.deepEqual(asked, [{ purgeEverything: true }]);
  assert.equal(answers.pending(), false);
  assert.equal(await call("/read", { key: "/film/tmdb/2", now: 1500 }), null);
});

// Cloudflare bills each row written: 50 million a month are included.
test("a read writes nothing, an answer one row, and a show built again no id twice", async () => {
  const { call, row, drop, positions, written } = memory();
  const show = { seasons: [1, 2], episodes: [11, 12, 13] };
  const cost = async (work: () => Promise<unknown>) => {
    const before = written();
    await work();
    return written() - before;
  };

  assert.equal(await cost(() => row("/film/tmdb/1")), 1);
  assert.equal(await cost(() => row("/show/tvdb/1", show)), 1 + 5);
  assert.equal(await cost(() => call("/read", { key: "/film/tmdb/1", now: 1000 })), 0);
  assert.equal(await cost(() => call("/read", { key: "/film/tmdb/9", now: 1000 })), 0);
  assert.equal(await cost(positions), 0);
  assert.equal(await cost(() => drop({ titles: { "/show/tvdb/1": 2000 } })), 2, "the row, its tag");
  assert.equal(await cost(() => row("/show/tvdb/1", { ...show, episodes: [11, 12, 13, 14] })), 1 + 1);
});
