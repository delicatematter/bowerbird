// pnpm test
// #2019, statement 1.13: Pick Release marks what Best Release would take, groups what fits apart
// from what is ruled out, and a Release name wraps only between its pieces.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, type ComponentType } from "react";
import { parseSync } from "vite";
import { done, load, mount, words } from "./page.ts";

after(done);

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_quillmere00000000";
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2019-01-01",
  queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null }, season: null,
  shadowed: false, state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const title_get = {
  ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
  seasons: [{ ...counts, bytes: 0, first_out_date: "2019-01-01", last_out_date: "2019-01-01", parts: [part], parts_total: 1, season: null }],
  title: { id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Quillmere", needs_pick: false, never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2019 },
  unchecked: null, upgrades: [], upgrading: false, want: null,
};

const row = (name: string, more: Record<string, unknown> = {}) => ({
  best: false, held: false, indexer_id: "juniperbay", name, pickable: true,
  quality: { resolution: "1080p", source: "bluray", modifier: null }, ruled_out: null, reason: null, seeders: 9, size: "9GB", ...more,
});
const BEST = row("Quillmere.2019.1080p.BluRay.x264-DETAiLS", { best: true });
const FITS = row("Quillmere.2019.1080p.WEB-DL.H.264-Fernbrook");
const HUNGARIAN = row("Quillmere.2019.HUN.1080p.BluRay.x264-Kestrel", { ruled_out: "Hungarian audio", reason: "Hungarian audio, not in languages" });
const TOO_BIG = row("Quillmere.2019.2160p.REMUX-Kestrel", { ruled_out: "Too big for its Level", reason: "meets no Level of hd: 33GB/h, max 28GB/h" });
const OTHER_TITLE = row("Quillmere.Returns.2021.1080p.WEB-Wrenfield", { ruled_out: "Other title", pickable: false });

async function picker(releases: unknown[], running_release: string | null = null) {
  const page = await mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get,
    release_list: { out: true, releases, unsearched: [], terms: [], running_release },
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  });
  await page.click(page.find("Pick Release", "button"));
  const table = page.findAll((element) => element.classList.contains("pick-list"))[0];
  assert.ok(table, "the list is drawn");
  const bodies = [...table.querySelectorAll("tbody")].map((body) => ({
    group: body.className,
    names: [...body.querySelectorAll("code.release")].map(words),
  }));
  const rowOf = (name: string) => [...table.querySelectorAll("tbody tr")].find((tr) => words(tr.querySelector("code.release") ?? tr) === name);
  return { page, table, bodies, rowOf };
}

// Mutation: `headWords` returning null whenever releases are listed: "None fits" is missing.
// Mutation: `groupsOf` putting every row in one body: the groups differ.
test("a list where nothing fits says None fits and marks every row ruled out", async () => {
  const { page, table, bodies } = await picker([HUNGARIAN, TOO_BIG, OTHER_TITLE]);
  assert.match(page.text(), /None fits/);
  assert.deepEqual(bodies.map(({ group }) => group), ["ruled-out"]);
  assert.equal(words(table.querySelector("tbody.ruled-out th[scope=rowgroup]") ?? table), "Ruled out");
  const rows = [...table.querySelectorAll("tbody tr:not(.pick-group)")];
  assert.equal(rows.length, 3);
  for (const tr of rows) assert.ok(tr.classList.contains("off"), `${words(tr)} reads ruled out`);
});

// Mutation: Row drawing the reason without `ruled-out` or the row without `off`: the language
// row reads like the fitting one.
test("a language refusal and a fitting row differ in markup, and the refusal names the language as audio", async () => {
  const { rowOf } = await picker([BEST, FITS, HUNGARIAN]);
  const refused = rowOf(HUNGARIAN.name);
  const fitting = rowOf(FITS.name);
  assert.ok(refused && fitting);
  assert.ok(refused.classList.contains("off") && refused.closest("tbody.ruled-out"), "the refusal is in the ruled-out group");
  assert.ok(!fitting.classList.contains("off") && fitting.closest("tbody.fits"), "the fitting row is not");
  assert.equal(words(refused.querySelector(".ruled-out") ?? refused), "Hungarian audio?");
  assert.equal(fitting.querySelector(".ruled-out"), null);
  const mark = refused.querySelector("button[aria-label='About Hungarian audio']");
  assert.ok(mark, "the reason has its question mark");
});

// Mutation: `groupsOf` dropping the best group, or `headWords` ignoring `best`: Best is not first,
// or "None fits" shows.
test("a list with a Best row puts it first and marked, and says nothing in its head", async () => {
  const { page, bodies, rowOf } = await picker([BEST, FITS, HUNGARIAN]);
  assert.deepEqual(bodies, [
    { group: "best", names: [BEST.name] },
    { group: "fits", names: [FITS.name] },
    { group: "ruled-out", names: [HUNGARIAN.name] },
  ]);
  assert.ok(rowOf(BEST.name)?.querySelector(".pill.best"), "Best is marked");
  assert.doesNotMatch(page.text(), /None fits/);
});

// #2441: the engine serves the running Release unpickable and ruled out as Running, Best or not.
const running = (release: typeof BEST) => ({ ...release, pickable: false, ruled_out: "Running" });

// Mutation: `headWords` back to counting only pickable rows: "None fits" shows over the Best.
test("a list whose Best is held back as Running says nothing in its head", async () => {
  const { page, bodies } = await picker([running(BEST), HUNGARIAN], BEST.name);
  assert.deepEqual(bodies.map(({ group }) => group), ["best", "ruled-out"]);
  assert.doesNotMatch(page.text(), /None fits/);
});

// Mutation: `headWords` ignoring `running_release`: "None fits" shows over the running Download.
test("a list whose running Release is not Best says nothing in its head", async () => {
  const { page } = await picker([running(FITS), HUNGARIAN], FITS.name.toLowerCase());
  assert.doesNotMatch(page.text(), /None fits/);
});

// Mutation: `headWords` reading `running_release` alone, listed or not: "None fits" is missing.
test("a list of only ruled-out rows says None fits while a Download it does not list runs", async () => {
  const { page } = await picker([HUNGARIAN, TOO_BIG], BEST.name);
  assert.match(page.text(), /None fits/);
});

// Mutation: ReleaseName splitting on any letter, or not at all: the breaks differ.
test("a Release name may wrap only after a dot, a dash or an underscore", async () => {
  const { rowOf } = await picker([BEST]);
  const code = rowOf(BEST.name)?.querySelector("code.release");
  assert.ok(code);
  const pieces = code.innerHTML.split("<wbr>");
  assert.deepEqual(pieces, ["Quillmere.", "2019.", "1080p.", "BluRay.", "x264-", "DETAiLS"]);
});

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

// Mutation: a page drawing `<code className="release">` itself: this lists it.
test("no file but common.tsx draws a Release name's code", () => {
  const faults: string[] = [];
  for (const file of readdirSync(src, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".tsx"))) {
    if (file === "common.tsx") continue;
    walk(parseSync(file, readFileSync(join(src, file), "utf8")).program, (node) => {
      if (node.type !== "JSXOpeningElement" || (node.name as Node).name !== "code") return;
      for (const attribute of node.attributes as Node[]) {
        const value = (attribute.value as Node | undefined)?.value;
        if ((attribute.name as Node | undefined)?.name === "className" && typeof value === "string" && value.split(" ").includes("release")) faults.push(file);
      }
    });
  }
  assert.deepEqual(faults, []);
});

// Mutation: `word-break: break-all` back on `.releases code.release`: this finds it.
test("no style breaks a Release name inside a piece", () => {
  const css = readFileSync(join(src, "style.css"), "utf8");
  const faults = [...css.matchAll(/([^{}]*\.release\b[^{}]*)\{([^}]*)\}/g)]
    .filter(([, , body]) => /word-break:\s*break-all|overflow-wrap:\s*anywhere/.test(body))
    .map(([, selector]) => selector.trim());
  assert.deepEqual(faults, []);
});
