// pnpm check
// #2100: a length of time and a size read one way on every page (ui.md, "A size and a duration read one way").
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { durationLabel, spanLabel, whenLabel } from "../src/words.ts";
import { firstWords } from "../src/compare.ts";

test("a duration reads its largest unit and the next, as the server's running time does", () => {
  const cases: [number, string][] = [
    [0, "0 secs"],
    [44.6, "45 secs"],
    [59.4, "59 secs"],
    [60, "1 min"],
    [3_569, "59 mins"],
    [3_570, "1 hr"],
    [7_860, "2 hrs 11 mins"],
    [7_200, "2 hrs"],
    [86_369, "23 hrs 59 mins"],
    [86_370, "1 day"],
    [3 * 86_400 + 3_600, "3 days 1 hr"],
    [9 * 86_400, "9 days"],
  ];
  assert.deepEqual(
    cases.map(([seconds]) => durationLabel(seconds)),
    cases.map(([, words]) => words),
  );
});

// Mutation: `firstWords` back on the raw Span: "Bowerbird 38m".
test("a served Span reads as a duration wherever a page states it", () => {
  assert.equal(spanLabel("2h10m"), "2 hrs 10 mins");
  assert.equal(spanLabel("1w2d"), "9 days");
  assert.equal(spanLabel("not a span"), "not a span");
  assert.equal(whenLabel("15m"), "every 15 mins");
  assert.equal(firstWords({ side: "bowerbird", by: "38m" }), "Bowerbird 38 mins");
});

function sources(folder: string): string[] {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) return sources(path);
    return /\.tsx?$/.test(entry.name) && entry.name !== "types.ts" ? [path] : [];
  });
}

const src = join(import.meta.dirname, "..", "src");

/** Every field `types.ts` serves as a Span or Size, less two names mostly a count's: `length` (but `running.length`) and `total`. */
const SERVED = new Set(
  [...readFileSync(join(src, "types.ts"), "utf8").matchAll(/^\s+(\w+)\??: (?:Span|Size)(?: \| null)?;$/gm)]
    .map((match) => match[1])
    .filter((name) => name !== "length" && name !== "total"),
);

// Mutations: a size written by hand (`${bytes / 1e9}GB`); `{release.size ?? ""}` back in release-picker.tsx;
// `sizeLabel(download.bytes / 1048576 * 1e6)` in Downloads.tsx.
test("no page writes a size or a duration itself: words.ts's helpers, never a unit after a number or a served value as is", () => {
  assert.ok(SERVED.has("seed_time") && SERVED.has("size"), "types.ts still names its Spans and Sizes");
  const wrong: string[] = [];
  for (const path of sources(src)) {
    if (path.endsWith("words.ts")) continue;
    const code = readFileSync(path, "utf8");
    const name = path.slice(src.length + 1);
    // A number interpolated, then a unit: `${n} min`, `{n}GB`, `${n} Mb/s`. A glued `s` is a plural.
    for (const match of code.matchAll(/\}(?:(?: |\\u00a0)s|(?: |\\u00a0)?(?:min|h|d|B|KB|MB|GB|TB|Mb)(?:\/[hs])?)(?![\w-])/g)) {
      const line = code.slice(code.lastIndexOf("\n", match.index) + 1, code.indexOf("\n", match.index));
      wrong.push(`${name}: ${line.trim()}`);
    }
    // Bytes divided by hand, or a binary unit (#2207): `/ 1_000_000`, `/ 1048576`, `/ 2 ** 20`, `>> 20`, `MiB`.
    const divided = /\/ ?(?:1e[369]|1024|1_?048_?576|1_?000_?000(?:_?000)*|2 ?\*\* ?\d+)\b|>> ?[123]0\b|\b[KMGT]iB\b/g;
    for (const match of code.matchAll(divided)) wrong.push(`${name}: ${match[0]}`);
    // A served Span or Size put on the page as is: `{first.by}`, `${rule.seed_time}`, `{size ?? ""}`.
    for (const match of code.matchAll(/(?<![=\w])\$?\{\s*[\w?.]*\.(\w+)\s*(?:\?\?\s*"")?\s*\}/g)) {
      if (SERVED.has(match[1]) || /\brunning\??\.length\b/.test(match[0])) wrong.push(`${name}: ${match[0]}`);
    }
  }
  assert.deepEqual(wrong, []);
});
