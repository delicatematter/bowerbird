// pnpm check
// Why a value is refused before any save, when a form says so, and which of the server's refusals an edit clears.
import assert from "node:assert/strict";
import { test } from "node:test";
import { fromText } from "../src/draft.ts";
import { mayAnswer, refusalShows, refusalsIn, standing, valueRefusal } from "../src/refusals.ts";
import { levelRefusals, refusedValue, type Draft } from "../src/tuner.ts";
import type { Field, SaveFieldError } from "../src/types.ts";
import { A_NUMBER, REQUIRED } from "../src/words.ts";

const field = (key: string, more: Partial<Field> = {}): Field =>
  ({ key, shape: "text", fields: [], choices: [], item: null, pinned: null, required: false, nullable: false, default: null, expects: `a ${key}`, ...more }) as Field;

test("a value is refused by its shape and its bounds", () => {
  const count = field("at_once", { shape: "integer", minimum: 1, maximum: 9 });
  assert.equal(valueRefusal(count, 9), undefined);
  assert.equal(valueRefusal(count, "x"), "a at_once");
  assert.notEqual(valueRefusal(count, 10), undefined);
  assert.equal(valueRefusal(field("wait", { shape: "span" }), "abc"), A_NUMBER);
  assert.equal(valueRefusal(field("wait", { shape: "span" }), "6h"), undefined);
  const within = field("timeout", { shape: "span", minimum: 10, maximum: 300 });
  const ends = ["9s", "10s", "5m", "301s", "abc"].map((value) => valueRefusal(within, value) === undefined);
  assert.deepEqual(ends, [false, true, true, false, false]);
  assert.equal(new Set(["9s", "301s", "abc"].map((value) => valueRefusal(within, value))).size, 3, "a line for each");
  const perDay = field("most", { shape: "size_per" });
  assert.equal(valueRefusal(perDay, "500GB"), A_NUMBER);
  assert.equal(valueRefusal(perDay, "500GB/d"), undefined);
  const most = field("most", { shape: "size", minimum: 1 });
  assert.equal(valueRefusal(most, "1B"), undefined);
  const refused = ["0MB", "-5MB", "abc"].map((value) => valueRefusal(most, value));
  assert.deepEqual(new Set(refused), new Set([valueRefusal(most, "")]), "one line for each");
  assert.equal(valueRefusal(field("url", { required: true }), ""), REQUIRED);
  assert.equal(valueRefusal(field("url", { nullable: true }), null), undefined);
});

test("a whole number too large for its key, or to hold exactly, is told the largest it takes", () => {
  const points = field("points", { shape: "integer", minimum: 1 });
  const typed = (text: string, one = points) => valueRefusal(one, fromText(one, text));
  const largest = String(Number.MAX_SAFE_INTEGER);
  assert.equal(typed(largest), undefined);
  for (const text of ["9007199254740993", "1".repeat(400)]) assert.ok(typed(text)?.includes(largest), text);
  assert.ok(typed("-9007199254740993", field("points", { shape: "integer" }))?.includes(`-${largest}`));
  assert.ok(typed("5000000000", { ...points, maximum: 2147483647 })?.includes("2147483647"));
  assert.equal(typed("abc"), "a points");
});

test("a refusal inside a list or a map is keyed at its own row", () => {
  const rows = field("search_for", { shape: "list", item: field("", { shape: "group", fields: [field("kind", { required: true }), field("days", { shape: "integer" })] }) });
  assert.deepEqual(refusalsIn(rows, [{ kind: "film", days: 1 }, { days: "x" }]), [
    { field: "search_for.1.kind", message: REQUIRED },
    { field: "search_for.1.days", message: "a days" },
  ]);
  const map = field("waits", { shape: "map", item: field("", { shape: "span" }) });
  assert.deepEqual(refusalsIn(map, { film: "6h", show: "x" }), [{ field: "waits.show", message: A_NUMBER }]);
});

test("a required key left out is refused in a new item only; a pinned one never", () => {
  const url = field("url", { required: true });
  assert.deepEqual(refusalsIn(url, undefined), []);
  assert.deepEqual(refusalsIn(url, undefined, true), [{ field: "url", message: REQUIRED }]);
  assert.deepEqual(refusalsIn({ ...url, pinned: "Set by a flag" }, undefined, true), []);
});

test("a wrong value says why once typing pauses; an empty one waits to be left", () => {
  const now = { left: false, paused: false, tried: false };
  assert.equal(refusalShows(A_NUMBER, now), false);
  assert.equal(refusalShows(A_NUMBER, { ...now, paused: true }), true);
  assert.equal(refusalShows(REQUIRED, { ...now, paused: true }), false);
  assert.equal(refusalShows(REQUIRED, { ...now, left: true }), true);
  assert.equal(refusalShows(REQUIRED, { ...now, tried: true }), true);
  assert.equal(refusalShows(undefined, { left: true, paused: true, tried: true }), false);
});

const draft = {
  engine: { languages: ["original"] },
  scoring: { target: 200 },
  wait: "6h",
  trackers: { one: { film_points: 1, show_points: 2 } },
  profiles: { mine: { levels: [{ resolution: "1080p", min: "1GB/h" }] } },
  default: "mine",
} as unknown as Draft;

test("an edit clears the server's refusal of that value and no other", () => {
  const refusal = (kind: string | null, id: string | null, key: string) => ({ kind, id, field: key, message: "no" }) as SaveFieldError;
  const target = refusal(null, null, "scoring.target");
  const wait = refusal(null, null, "scoring.wait_for_better");
  const points = refusal("tracker", "one", "film_points");
  const all = [target, wait, points];
  assert.deepEqual(standing(all, refusedValue, draft, { ...draft, scoring: { target: 100 } }), [wait, points]);
  assert.deepEqual(standing(all, refusedValue, draft, { ...draft, wait: "7h" }), [target, points]);
  assert.deepEqual(standing(all, refusedValue, draft, { ...draft, trackers: { one: { film_points: 5, show_points: 2 } } }), [target, wait]);
});

test("the address and the certificate's files are judged together: an edit of one lets the others be asked again", () => {
  const files = "server.custom_certificate";
  assert.ok(mayAnswer("server.public_url", `${files}.certificate_path`), "it did not cover the old address");
  assert.ok(mayAnswer(`${files}.certificate_path`, `${files}.key_path`), "the key was not the old certificate's");
  assert.ok(mayAnswer("server.public_url", `${files}.enabled`));
  assert.ok(!mayAnswer("server.log_level", `${files}.key_path`));
  assert.ok(!mayAnswer("server.public_url", "server.log_level"));
});

test("who may sign in is judged together: a domain answers the refusal of the emails", () => {
  assert.ok(mayAnswer("auth.allowed_domains", "auth.allowed_emails"));
  assert.ok(mayAnswer("auth.password.enabled", "auth.pomerium.url"));
  assert.ok(!mayAnswer("server.log_level", "auth.allowed_emails"));
  assert.ok(!mayAnswer("auth.allowed_emails", "server.public_url"));
});

test("a level's size and a profile's tolerance that are no number are refused", () => {
  const profiles = { mine: { tolerance: "abc", levels: [{ resolution: "1080p", max: "abc" }] } } as unknown as Draft["profiles"];
  assert.deepEqual(levelRefusals({ ...draft, profiles }), { "profile/mine/tolerance": A_NUMBER, "profile/mine/levels.0.max": A_NUMBER });
});
