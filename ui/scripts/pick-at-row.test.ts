// pnpm test
// #1885: Pick Release opens at the season or episode that asked for it and comes into view; a row's Take is
// one click, a ruled-out row's says so; a row reads its size per hour, the unit a Profile's Levels use.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");

const TITLE_ID = "title_brackwater0000000";

const part = (season: number, number: number) => ({
  absolute: null,
  choosing: false,
  id: `part_s${season}e${number}`,
  name: `Chapter ${number}`,
  number,
  out: true,
  out_date: "2021-03-02",
  queued: false,
  release_dates: { cinema: null, digital: null, physical: null, air: "2021-03-01" },
  season,
  shadowed: false,
  state: "missing",
  title_id: TITLE_ID,
  running: "1h",
});

const counts = { parts_available: 0, parts_needs_help: 0, parts_processing: 0, parts_unreleased: 0 };
const season = (number: number, length: number) => ({
  ...counts,
  bytes: 0,
  first_out_date: "2021-03-02",
  last_out_date: "2021-03-02",
  parts: Array.from({ length }, (_, at) => part(number, at + 1)),
  parts_missing: length,
  parts_out: length,
  parts_out_all: length,
  parts_total: length,
 
  season: number,
});

const title_get = {
  ...counts,
  bytes: 0,
  downloads: [],
  file_gone: [],
  held: false,
  jobs: [],
  media_files: [],
  not_found: 0,
  parts_missing: 28,
  parts_out: 28,
  parts_out_all: 28,
  resolution: null,
  seasons: [season(1, 8), season(2, 20)],
  title: {
    id: TITLE_ID,
    ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null },
    kind: "show",
    name: "Brackwater",
    needs_pick: false,
    never_upgrade: false,
    profile_id: "hd",
    removed: false,
    tags: [],
    year: 2021,
  },
  unchecked: null,
  upgrades: [],
  upgrading: false,
  want: null,
};

const row = (name: string, more: Record<string, unknown> = {}) => ({
  best: false, held: false, indexer_id: "juniperbay", name, pickable: true, per_hour: null,
  quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, reason: null, seeders: 9, size: null, ...more,
});
const PACK = row("Brackwater.S01.1080p.WEB-DL-Fernbrook", { best: true, size: "24GB", per_hour: "3GB/h" });
const TOO_BIG = row("Brackwater.S01.2160p.REMUX-Kestrel", { ruled_out: "Too big", reason: "meets no level of hd: 33GB/h, max 28GB/h", size: "264GB", per_hour: "33GB/h" });
const OTHER = row("Brackwater.Bay.S01.1080p.WEB-Wrenfield", { ruled_out: "Other title", pickable: false });

const scrolled: Element[] = [];
Element.prototype.scrollIntoView = function (this: Element) {
  scrolled.push(this);
};

async function page(answer: unknown = title_get) {
  scrolled.length = 0;
  return mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, {
    title_get: answer,
    adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
    release_list: { out: true, releases: [PACK, TOO_BIG, OTHER], unsearched: [], terms: [], running_release: null },
    want_search: { jobs: [{ id: "job_1" }], part_ids: [], not_searched: null, widened: [] },
  });
}

type Shown = Awaited<ReturnType<typeof page>>;

const seasonOf = (shown: Shown, name: string) => shown.find(name, "h2").closest("details.season") as HTMLDetailsElement;
const panelOf = (shown: Shown) => {
  const panels = shown.findAll((element) => element.classList.contains("pick-panel"));
  assert.equal(panels.length, 1, "one panel");
  return panels[0];
};

// Mutations: the panel drawn above the seasons; no scroll. happy-dom opens a `details` on any click in its summary, so Chrome proves the opening.
test("Pick Release on a closed season opens inside that season, above its episodes, and comes into view", async () => {
  const shown = await page();
  const one = seasonOf(shown, "Season 1");
  assert.equal(one.open, false, "only the newest season starts open");
  await shown.click(one.querySelector("summary button.season-pick") as HTMLElement);
  const panel = panelOf(shown);
  assert.equal(panel.closest("details.season"), one);
  assert.ok(one.open, "the season opens");
  assert.equal(panel.parentElement, one, "under the season's head, not inside an episode's row");
  const episodes = one.querySelector("table.episodes");
  assert.ok(episodes && panel.compareDocumentPosition(episodes) & Node.DOCUMENT_POSITION_FOLLOWING, "above its episodes");
  assert.ok(scrolled.includes(panel), "brought into view");
});

// Mutation: `picksHere` matching the season alone: the panel opens under S02E01.
test("Pick Release on episode 8 of 20 opens in a row right under that episode", async () => {
  const shown = await page();
  const episode = shown.find("S02E08", "td").parentElement as HTMLTableRowElement;
  const pick = [...episode.querySelectorAll("button")].find((button) => words(button) === "Pick Release");
  assert.ok(pick);
  await shown.click(pick);
  const panel = panelOf(shown);
  const holder = panel.closest("tr");
  assert.ok(holder?.classList.contains("pick-row"));
  assert.equal(holder.previousElementSibling, episode);
  assert.equal((holder.cells[0] as HTMLTableCellElement).colSpan, episode.cells.length, "across every column");
  assert.ok(scrolled.includes(panel));
});

// Mutations: Row reading "Take" on a ruled-out row; the per-hour span dropped.
test("each row takes in one click, a ruled-out one says anyway, and its size reads per hour too", async () => {
  const shown = await page();
  await shown.click(seasonOf(shown, "Season 1").querySelector("summary button.season-pick") as HTMLElement);
  const panel = panelOf(shown);
  const rowOf = (name: string) =>
    [...panel.querySelectorAll("tbody tr")].find((tr) => words(tr.querySelector("code.release") ?? tr) === name) as HTMLTableRowElement;
  const button = (name: string) => rowOf(name).querySelector("button") as HTMLButtonElement;
  assert.equal(words(button(PACK.name)), "Take");
  assert.equal(words(button(TOO_BIG.name)), "Take anyway");
  assert.ok(button(OTHER.name).disabled, "what a pick may not overrule is not taken");
  assert.equal(words(rowOf(PACK.name).querySelector("td[data-label=Size]") ?? panel), "24GB · 3GB/h");
  assert.equal(words(rowOf(TOO_BIG.name).querySelector(".per-hour") ?? panel), "· 33GB/h");
  await shown.click(button(TOO_BIG.name));
  assert.deepEqual(
    calls.filter((call) => call.name === "want_search" && call.args.release_name).map((call) => call.args),
    [{ title_id: TITLE_ID, release_name: TOO_BIG.name }],
  );
});

// #2191. Mutation: `openingSeason` answering the first season: the panel opens on Season 1.
test("Pick Release from the head opens on the first season with an episode out and not held, past a complete one", async () => {
  const held = (group: ReturnType<typeof season>) => ({ ...group, parts: group.parts.map((one) => ({ ...one, state: "available" })), parts_available: group.parts.length, parts_missing: 0 });
  const newest = season(3, 4);
  newest.parts[3] = { ...newest.parts[3], out: false, state: "unreleased" };
  const shown = await page({ ...title_get, seasons: [held(season(1, 8)), held(season(2, 2)), newest] });
  const head = shown.findAll((element) => element.classList.contains("head-actions"))[0];
  await shown.click([...head.querySelectorAll("button")].find((button) => words(button) === "Pick Release") as HTMLElement);
  assert.equal((shown.findAll((element) => element.id === "pick-season")[0] as HTMLSelectElement).value, "3");
  assert.deepEqual(calls.filter((call) => call.name === "release_list").map((call) => [call.args.season, call.args.episode]), [[3, undefined]]);
});

// #2446. Mutation: PickPanel's focus effect dropped: focus stays on the opener.
test("Pick Release takes focus into its panel, from an episode's row and from the head", async () => {
  const openers = [
    (shown: Shown) => shown.find("Pick Release S02E08", "button"),
    (shown: Shown) => shown.findAll((element) => element.classList.contains("head-actions"))[0].querySelector("button[aria-pressed]") as HTMLElement,
  ];
  for (const openerOf of openers) {
    const shown = await page();
    const opener = openerOf(shown);
    opener.focus();
    await shown.click(opener);
    assert.ok(panelOf(shown).contains(document.activeElement), `focus inside the panel, not on ${words(document.activeElement ?? document.body)}`);
  }
});

// #2449. Mutation: the Episode select's numbers read from the wanted Parts: S01E03 and S01E05 are left out.
test("Pick Release on a Not wanted episode lists every episode of its season, wanted or not", async () => {
  const mixed = season(1, 6);
  mixed.parts = mixed.parts.map((one) => ([2, 3, 5].includes(one.number) ? { ...one, state: "skipped" } : one));
  const shown = await page({ ...title_get, seasons: [mixed] });
  await shown.click(shown.find("Pick Release S01E02", "button"));
  const episode = shown.findAll((element) => element.id === "pick-episode")[0] as HTMLSelectElement;
  assert.deepEqual([...episode.options].map((option) => words(option)), ["Whole season", "S01E01", "S01E02", "S01E03", "S01E04", "S01E05", "S01E06"]);
  assert.equal(episode.value, "2");
});

// #2522. Mutation: the Episode select reads only the Parts it is given: S01E02 alone.
test("Pick Release on a season served without its Parts lists every episode of that season", async () => {
  const notWanted = season(1, 6);
  notWanted.parts = notWanted.parts.map((one) => ({ ...one, state: "skipped" }));
  const { parts: _, ...quiet } = notWanted;
  const shown = await page((input: { seasons?: number[] }) =>
    input.seasons ? { ...title_get, seasons: [notWanted] } : { ...title_get, seasons: [quiet, season(2, 6)] },
  );
  await shown.click(seasonOf(shown, "Season 1").querySelector("summary") as HTMLElement);
  await shown.click(shown.find("Pick Release S01E02", "button"));
  const episode = shown.findAll((element) => element.id === "pick-episode")[0] as HTMLSelectElement;
  assert.deepEqual([...episode.options].map((option) => words(option)), ["Whole season", "S01E01", "S01E02", "S01E03", "S01E04", "S01E05", "S01E06"]);
  assert.equal(episode.value, "2");
});
