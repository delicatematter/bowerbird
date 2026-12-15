// node --test scripts/
// The writing guide's check fails on what it is for (docs/conventions/writing.md), run on a copy of this checkout.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const COPIED = [
  "ui/src",
  "ui/scripts/copy-allow.json",
  "ui/scripts/tooltips.json",
  "docs/conventions/writing.md",
];

/** Runs the check on a copy of the checkout after `plant` changes it. */
function check(plant: (copy: string) => void = () => {}) {
  const copy = mkdtempSync(join(tmpdir(), "copy-check-"));
  try {
    for (const path of COPIED) cpSync(join(root, path), join(copy, path), { recursive: true });
    plant(copy);
    const run = spawnSync(process.execPath, [join(root, "ui/scripts/copy-check.mjs"), "--root", copy], {
      encoding: "utf8",
    });
    return { status: run.status, errors: run.stderr };
  } finally {
    rmSync(copy, { recursive: true, force: true });
  }
}

const page = (copy: string, jsx: string) =>
  writeFileSync(join(copy, "ui/src/planted.tsx"), `export const Planted = () => (\n  ${jsx}\n);\n`);

test("the checkout as it is passes", () => {
  const { status, errors } = check();
  assert.equal(status, 0, errors);
});

test("a word from the swap table in page text fails, with its file and line", () => {
  const { status, errors } = check((copy) => page(copy, "<p>Saved, therefore done</p>"));
  assert.equal(status, 1);
  assert.match(errors, /^src\/planted\.tsx:2: "therefore", say "so": Saved, therefore done$/m);
});

test("a plural and a phrase from the swap table fail", () => {
  const { status, errors } = check((copy) => page(copy, "<p>Requests in order to receive</p>"));
  assert.equal(status, 1);
  assert.match(errors, /: "request", say "ask"; "in order to", say "to"; "receive", say "get": Requests/);
});

test("a word in a code span or inside a longer word does not count", () => {
  const { status, errors } = check((copy) => page(copy, "<p>Selected `request` attempts</p>"));
  assert.equal(status, 1);
  assert.match(errors, /^src\/planted\.tsx:2: "attempt", say "try": Selected `request` attempts$/m);
});

test("a 200-character tooltip fails, on a page or from Rust", () => {
  const long = `Wait ${"a".repeat(195)}`;
  const { status, errors } = check((copy) => {
    page(copy, `<Help text="${long}" about="x" />`);
    const path = join(copy, "ui/scripts/tooltips.json");
    const tooltips = JSON.parse(readFileSync(path, "utf8"));
    writeFileSync(path, JSON.stringify({ ...tooltips, "settings: planted": long }, null, 2));
  });
  assert.equal(status, 1);
  assert.match(errors, /^src\/planted\.tsx:2: a tooltip of 200 characters, over 60: Wait a+$/m);
  assert.match(errors, /^scripts\/tooltips\.json:\d+ \(settings: planted\): a tooltip of 200 characters/m);
});

test("the same text outside a tooltip is no tooltip", () => {
  const { status, errors } = check((copy) => page(copy, `<p>Wait ${"a".repeat(195)}</p>`));
  assert.equal(status, 0, errors);
});

test("the word Indexer fails in page text and in a tooltip, on a page or from Rust, but not in a code span", () => {
  const { status, errors } = check((copy) => {
    page(copy, "<><p>Two INDEXERS</p><Help text=\"Its indexer\" about=\"x\" /><p>Set `indexer_id`</p></>");
    const path = join(copy, "ui/scripts/tooltips.json");
    const tooltips = JSON.parse(readFileSync(path, "utf8"));
    writeFileSync(path, JSON.stringify({ ...tooltips, "settings: planted": "Each Indexer" }, null, 2));
  });
  assert.equal(status, 1);
  assert.match(errors, /^src\/planted\.tsx:2: "indexer", say "Tracker": Two INDEXERS$/m);
  assert.match(errors, /^src\/planted\.tsx:2: "indexer", say "Tracker": Its indexer$/m);
  assert.match(errors, /^scripts\/tooltips\.json:\d+ \(settings: planted\): "indexer", say "Tracker": Each Indexer$/m);
  assert.doesNotMatch(errors, /say "Tracker": Set `indexer_id`/);
});

test("a key in page text fails, alone or in a phrase (#1655)", () => {
  const { status, errors } = check((copy) => page(copy, "<><p>No writable media_path</p><span>display_name</span><b>Set `tmdb_id`</b></>"));
  assert.equal(status, 1);
  assert.match(errors, /^src\/planted\.tsx:2: the key media_path, say it in words: No writable media_path$/m);
  assert.match(errors, /^src\/planted\.tsx:2: the key display_name, say it in words: display_name$/m);
  assert.match(errors, /^src\/planted\.tsx:2: the key tmdb_id, say it in words: Set `tmdb_id`$/m);
});

test("a key in a code element or a link passes", () => {
  const { status, errors } = check((copy) =>
    page(copy, "<><label><code>media_path</code></label><a href={`/?media_path=${1}`}>Films</a></>"),
  );
  assert.equal(status, 0, errors);
});
