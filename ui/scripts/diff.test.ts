// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { diffLines, fieldDiff, valueLines, valuesDiff } from "../src/diff.ts";

const level = (resolution: string, max: string) => ({ resolution, min: "3GB/h", max });
const read = (blocks: ReturnType<typeof fieldDiff>) => blocks.map(({ of, lines }) => [of, ...lines.map(({ sign, text }) => `${sign} ${text}`)]);

test("a field's diff names what changed and shows only those lines", () => {
  const cases: [string, [string, unknown, unknown], string[][]][] = [
    ["a value", ["tolerance", "20%", "25%"], [["tolerance", "− 20%", "+ 25%"]]],
    ["a value set for the first time", ["tolerance", null, "25%"], [["tolerance", "+ 25%"]]],
    ["a value no longer set", ["enabled", false, null], [["enabled", "− false"]]],
    ["one key of a level", ["levels", [level("2160p", "23GB/h"), level("1080p", "9GB/h")], [level("2160p", "25GB/h"), level("1080p", "9GB/h")]], [["levels 2160p", "− max: 23GB/h", "+ max: 25GB/h"]]],
    ["the second of two levels of one name", ["levels", [level("sd", "1GB/h"), level("sd", "2GB/h")], [level("sd", "1GB/h"), level("sd", "3GB/h")]], [["levels sd", "− max: 2GB/h", "+ max: 3GB/h"]]],
    ["a level more", ["levels", [], [level("sd", "1GB/h")]], [["levels sd", "+ resolution: sd", "+ min: 3GB/h", "+ max: 1GB/h"]]],
    ["two places in a script", ["source", "a\nb\nc\nd\n", "A\nb\nc\nD\n"], [["source", "− a", "+ A", "… ", "− d", "+ D"]]],
    ["a condition, which has no name", ["conditions", [], [{ fact: "year", test: "to", values: ["1960"] }]], [["conditions", "+ fact: year", "+ test: to", "+ values:", "+   - 1960"]]],
    ["a list of words", ["engine.languages", ["english"], ["english", "german"]], [["engine.languages", "+ - german"]]],
  ];
  for (const [name, given, wanted] of cases) assert.deepEqual(read(fieldDiff(...given)), wanted, name);
  const [moved] = fieldDiff("levels", [level("sd", "1GB/h"), level("any", "1GB/h")], [level("any", "1GB/h"), level("sd", "1GB/h")]);
  assert.equal(moved?.of, "levels", "only the order changed");
  assert.notEqual(moved?.lines.length, 0, "only the order changed");
});

test("a secret and a field with no stored value say only that they changed", () => {
  assert.deepEqual(valuesDiff(["qbittorrent.password"], [{ key: "qbittorrent.password", secret: true, from: null, to: null }]), [{ of: "qbittorrent.password", lines: [] }]);
  assert.deepEqual(valuesDiff(["levels"], undefined), [{ of: "levels", lines: [] }]);
});

test("a URL's password is in no line", () => {
  assert.deepEqual(valueLines({ url: "http://user:pw@host:8080/x", hosts: ["see a@example.org"] }), ["url: http://host:8080/x", "hosts:", "  - see a@example.org"]);
});

test("a text too long to compare line by line goes whole", () => {
  const lines = (word: string) => Array.from({ length: 2_500 }, (_, index) => `${word} ${index}`);
  assert.equal(diffLines(lines("a"), lines("b")).length, 5_000);
});
