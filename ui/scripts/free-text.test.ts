// No page reads an answer's text, and today's list of breaks (text-breaks.json) only gets shorter: engineering-principles.md, E17.
// TypeScript refuses to read a FreeText; this counts the ways around it. The Rust test of answers.rs keeps the list's names true.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";

type Breaks = { /** Sentences in an answer. */ sentences: string[]; /** Constants sent without their list. */ constants: string[]; /** Each file's reads of a text. */ pages: Record<string, number> };

const LIST = "scripts/text-breaks.json";
const HOME = "src/free-text.ts";
const sources = globSync("src/**/*.{ts,tsx}").sort().map((file) => ({ file, text: readFileSync(file, "utf8") }));
const now = JSON.parse(readFileSync(LIST, "utf8")) as Breaks;

const readsIn = (text: string) => text.match(/\breadToday\(/g)?.length ?? 0;

/** What is left of `text` in a way around FreeText: its name where it is not imported, called in its own place. */
function waysAround(text: string): string[] {
  const calls = text
    .replace(/^(import|export) [^;]*? from "[^"]*";/gm, "")
    .replace(/\breadToday\(/g, "(")
    .replace(/(?<=\s[a-z-]+=\{)(\w+ && )?quoted\(/g, "(")
    .replace(/\bsuper\(quoted\(/g, "(")
    .replace(/\bcodeParts\(text\)\.map\(\(part, index\)/g, "(");
  return [...(calls.match(/\breadToday\b|\b(quoted|codeParts)(?=[(),])|as unknown as (string|FreeText|AnyText)\b/g) ?? []), ...(text.match(/\b(readToday|quoted|codeParts) as \w+/g) ?? [])];
}

const leaf = (name: string) => name.slice(name.lastIndexOf(".") + 1);

/** What `after` lists beyond `before`. A name counts by its field, so a type can be renamed. */
function joined(before: Breaks, after: Breaks): string[] {
  const names = (["sentences", "constants"] as const).flatMap((list) => {
    const left = before[list].map(leaf);
    const unknown = after[list].filter((name) => !before[list].includes(name));
    for (const name of after[list]) if (before[list].includes(name)) left.splice(left.indexOf(leaf(name)), 1);
    return unknown.filter((name) => {
      const at = left.indexOf(leaf(name));
      if (at >= 0) left.splice(at, 1);
      return at < 0;
    });
  });
  const reads = ({ pages }: Breaks) => Object.values(pages).reduce((sum, count) => sum + count, 0);
  return reads(after) > reads(before) ? [...names, `${reads(after) - reads(before)} more readToday`] : names;
}

test("a page reads an answer's text only where the list has it", () => {
  const reads = Object.fromEntries(sources.filter(({ file, text }) => file !== HOME && readsIn(text) > 0).map(({ file, text }) => [file, readsIn(text)]));
  assert.deepEqual(reads, now.pages, `${LIST}, pages: a read that went comes off it, and a new one needs a constant in the answer`);
});

test("nothing goes around FreeText", () => {
  assert.deepEqual(waysAround('import { readToday, quoted } from "./free-text";\nf(readToday(a));\n<p title={quoted(a)} />;\n<p title={a && quoted(a)} />;\nsuper(quoted(a));'), []);
  assert.deepEqual(waysAround("[a].map(readToday)"), ["readToday"]);
  assert.deepEqual(waysAround('quoted(a).includes("x")'), ["quoted"]);
  assert.deepEqual(waysAround("(a as unknown as string).length"), ["as unknown as string"]);
  assert.deepEqual(waysAround('import { readToday as read } from "./free-text";'), ["readToday as read"]);
  assert.deepEqual(sources.filter(({ file }) => file !== HOME).flatMap(({ file, text }) => waysAround(text).map((way) => `${file}: ${way}`)), []);
});

test("the list of breaks only gets shorter", () => {
  const was: Breaks = { sentences: ["A.change", "B.reason"], constants: ["C.kind"], pages: { "a.ts": 2, "b.ts": 1 } };
  assert.deepEqual(joined(was, was), []);
  assert.deepEqual(joined(was, { sentences: ["Renamed.change"], constants: [], pages: { "c.ts": 3 } }), []);
  assert.deepEqual(joined(was, { ...was, sentences: [...was.sentences, "D.change"] }), ["D.change"]);
  assert.deepEqual(joined(was, { ...was, pages: { ...was.pages, "b.ts": 2 } }), ["1 more readToday"]);

  const git = (...args: string[]) => spawnSync("git", args, { encoding: "utf8" });
  const base = git("merge-base", "origin/main", "HEAD");
  // A checkout without main has nothing to hold it against; CI always has it.
  if (base.status !== 0) return assert.ok(!process.env.CI, base.stderr);
  const main = git("show", `${base.stdout.trim()}:ui/${LIST}`);
  if (main.status === 0) assert.deepEqual(joined(JSON.parse(main.stdout) as Breaks, now), [], "a new text in an answer is a constant with its values");
});
