// pnpm test
// #2658, #2932: Settings > Tuner: Scoring, Tracker Priority and Profiles on top; Fitting offers the 10 Titles whose
// files arrived last, each ranked by `release_rank` from its stored search, searching only once clicked (#2839). Every
// edit ranks again and writes nothing; Apply writes through `settings_save` and `new_want_profile_set`, a refusal at its
// field; Reset goes back to what is saved.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, Fragment, type ComponentType, type ReactNode } from "react";
import type { Field } from "../src/types.ts";
import { measure, noChrome } from "./chrome-frame.ts";
import { calls, done, load, mount, settle, words, type Answers, type Page } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

const { Tuner } = await load<{ Tuner: ComponentType }>("pages/Tuner.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const POINTS = { full_season: 1000, upscaled: -1000, multilanguage: -500, recorded_from_tv: -300, hdr: 200, dolby_vision: 50, hdr10_plus: 10, dolby_vision_alone: -100, on_target: 1000 };
const MIN_INCREASE = { film: 100, show: 100 };
const ENGINE = field("engine", "group", {
  fields: [
    field("engine.points", "group", { fields: Object.keys(POINTS).map((key) => field(`engine.points.${key}`, "number", { description: key === "dolby_vision" ? "A Dolby Vision layer, added to `hdr`." : `About ${key}` })) }),
    field("engine.min_increase", "group", { description: "About the minimum increase", fields: ["film", "show"].map((kind) => field(`engine.min_increase.${kind}`, "integer")) }),
    field("engine.languages", "list", { item: field("", "choice", { choices: ["original", "english"] }) }),
    field("engine.upgrade_language_when_done", "switch", { default: true }),
  ],
});

const title = (n: number, kind: string) => ({ id: `title_${kind}${n}`, ids: {}, kind, name: `${kind === "show" ? "Show" : "Film"} ${n}`, year: 2020 + n, profile_id: "hd", tags: [] });
const SHOWS = [1, 2, 3, 4, 5].map((n) => title(n, "show"));
const FILMS = [1, 2, 3, 4, 5].map((n) => title(n, "film"));
const LANTERN = { ...title(9, "film"), id: "title_lantern", name: "Paper Lanterns" };
/** Only wanted, with no file: its Want is the newest, so `added` without `held` lists it first. */
const WANTED = { ...title(8, "film"), id: "title_wanted", name: "Only Wanted" };

const quality = { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: 5e9, source: "web_dl" };
const release = (name: string, total: number, best: boolean) => ({
  name, indexer_id: "made-up-tracker", level: 1, bytes: 8e9, per_hour: 4e9, quality, ruled_out: null, cause: null, held: false, best, score: { total, parts: [{ point: "on_target", points: total }] },
});
/** The engine stand-in: Recorded from TV at -800 or below moves the pick from the capture to the WEB-DL; a show's
 * minimum increase over 100 keeps its held file, so no row replaces it. */
function ranked(args: Record<string, unknown>) {
  // A card's search sends no `engine`: the saved numbers rank it.
  const { points, min_increase } = (args.engine ?? { points: POINTS, min_increase: MIN_INCREASE }) as { points: typeof POINTS; min_increase: Record<string, number> };
  if (String(args.title_id).startsWith("title_show") && min_increase.show > 100) {
    const kept = (name: string, total: number) => ({ ...release(name, total, false), ruled_out: "Not better", cause: "not_upgrade" });
    return { profile_id: "hd", searched_at: "2026-12-01T00:00:00Z", searching: false, saved_best: "Made.Up.HDTV", differs: true, releases: [kept("Made.Up.HDTV", 700), kept("Made.Up.WEB-DL", 400)] };
  }
  const web = points.recorded_from_tv <= -800;
  return savedAs(
    { profile_id: "hd", searched_at: "2026-12-01T00:00:00Z", searching: false, releases: web ? [release("Made.Up.WEB-DL", 400, true), release("Made.Up.HDTV", 200, false)] : [release("Made.Up.HDTV", 700, true), release("Made.Up.WEB-DL", 400, false)] },
    "Made.Up.HDTV",
  );
}

/** An answer whose saved settings pick `saved_best`; it differs when the tried pick is another name, as the engine says. */
function savedAs<T extends { releases: { name: string; best: boolean }[] }>(answer: T, saved_best: string | null) {
  return { ...answer, saved_best, differs: (answer.releases.find((one) => one.best)?.name ?? null) !== saved_best };
}

/** Served default 25%, unlike the rows' 10%, so a page drawing either hard-coded or a row's value fails. */
const BAND = field("tolerance", "text", { default: "25%", description: "How far off target a file may be." });
const HD = { levels: [{ resolution: "1080p", min: "1GB/h", target: "3GB/h", max: "10GB/h" }] };
const SAVED = { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] };

function answers(more: Answers = {}): Answers {
  return {
    settings_get: { fields: [ENGINE], values: { engine: { points: POINTS, min_increase: MIN_INCREASE, languages: ["original"], upgrade_language_when_done: true } }, origins: {} },
    config_schema: { fields: { profile: [BAND] }, kinds: {} },
    config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "made-up-tracker", errors: [], item: { adapter: "made-up", searching: { film_points: 0 } } }] }] },
    profile_list: {
      new_want_profile_id: "hd", remove_refused: { uhd: ["2 Titles use it"] }, titles: {},
      profiles: [
        { id: "hd", origin: "builtin", item: HD, levels: [], choose_after: "1h", tolerance: "10%", description: null },
        { id: "uhd", origin: "added", item: { levels: [{ resolution: "2160p" }] }, levels: [], choose_after: "1h", tolerance: "10%", description: null },
      ],
    },
    tracker_list: { trackers: [{ id: "made-up-tracker", name: "Made Up" }] },
    adapter_list: { adapters: [] },
    title_list: (args) => {
      const items = args.name ? [LANTERN].filter((t) => t.name.includes(String(args.name))) : [...(args.held ? [] : [WANTED]), ...SHOWS, ...FILMS];
      return { all: items.length, items: items.map((t) => ({ title: t })), media_paths: [], next_offset: null, total: items.length };
    },
    release_rank: ranked,
    settings_save: SAVED,
    new_want_profile_set: { profile_id: "uhd" },
    ...more,
  };
}

const open = (more?: Answers) => mount(Tuner, "/settings/tuner", answers(more));
const cards = (page: Page) => page.findAll((element) => element.matches("article.tuner-title")).map((card) => card.getAttribute("aria-label"));
const card = (page: Page, name: string) => page.findAll((element) => element.matches("article.tuner-title") && element.getAttribute("aria-label") === name)[0];
/** Opens a Title's list in Fitting, or closes it. */
const toggle = (page: Page, name: string) => page.click(card(page, name).querySelector("button.tuner-title-name") as HTMLElement);
const pick = (page: Page, name: string) => card(page, name)?.querySelector(".tuner-pick")?.getAttribute("data-release");
const differing = (page: Page) => words(page.findAll((element) => element.matches(".page-head .head-summary"))[0]);
/** What `name` was sent, a `settings_save` plan left out: a plan writes nothing. */
const sent = (name: string) => calls.filter((call) => call.name === name && !(call.args as { plan?: boolean }).plan).map((call) => call.args);
/** Each card's search ask (#2839), and the rankings apart from them. */
const searchAsks = () => sent("release_rank").filter((args) => (args as { search?: boolean }).search);
const ranks = () => sent("release_rank").filter((args) => !(args as { search?: boolean }).search);
const plans = () => calls.filter((call) => call.name === "settings_save" && (call.args as { plan?: boolean }).plan).map((call) => call.args);
const apply = (page: Page) => page.findAll((element) => element.matches("button.primary"))[0] as HTMLButtonElement;
const dialog = () => document.querySelector<HTMLElement>("[role=dialog]") as HTMLElement;
const inDialog = (name: string) =>
  [...dialog().querySelectorAll<HTMLElement>("button, input, select, label")].find((element) => words(element) === name || element.getAttribute("aria-label") === name) as HTMLElement;

// Mutation: the Help dropped from the Tracker Priority heading, or its text changed.
test("a help mark by Tracker Priority says what the numbers are", async () => {
  const page = await open();
  const heading = page.findAll((element) => element.matches("h2") && words(element).startsWith("Tracker Priority"))[0];
  const mark = heading.querySelector("button.help-mark") as HTMLElement;
  assert.equal(mark.getAttribute("aria-label"), "About Tracker Priority");
  const tip = document.getElementById(mark.getAttribute("aria-describedby") as string) as HTMLElement;
  assert.equal(words(tip), HINTS["tuner.trackers"]);
});

// #2868. Mutation: a Help in Tuner.tsx given a hint's words as `text`: a backtick shows.
test("no Tuner help tip shows a backtick", async () => {
  await open();
  // A tip is drawn into the body, outside the page.
  const tips = [...document.querySelectorAll<HTMLElement>("[role=tooltip]")];
  assert.ok(tips.length > 5);
  assert.deepEqual(tips.filter((tip) => words(tip).includes("`")).map(words), []);
});

// Mutation: `Language upgrade` back to its key in TUNER_SETTING_NAMES.
test("no visible text on the page is a snake_case key", async () => {
  const page = await open();
  const shown = (node: Node): string[] => {
    if (node instanceof Text) return [node.data];
    if (!(node instanceof Element) || node.hasAttribute("hidden")) return [];
    return [...node.childNodes].flatMap(shown);
  };
  const keys = shown(document.body).flatMap((text) => text.match(/\b[a-z]+(?:_[a-z0-9]+)+\b/g) ?? []);
  assert.deepEqual(keys, []);
  assert.ok(page.find("Language upgrade", "code"));
});

// #2932. Mutation: the PageHead dropped for a hidden h1, or Reset or Apply moved out of it.
test("the page opens on the Settings page head: Tuner, the Titles that differ, Reset and Apply", async () => {
  const page = await open();
  const head = page.findAll((element) => element.matches(".page-head"))[0];
  assert.equal(words(head.querySelector("h1") as HTMLElement), "Tuner");
  assert.equal(differing(page), "0 of 10 Titles differ");
  assert.deepEqual([...head.querySelectorAll(".head-actions button")].map(words), ["Reset", "Apply"]);
  const sections = page.findAll((element) => element.matches("h2")).map((h2) => words(h2).replace(/(\?)$/, ""));
  assert.deepEqual(sections, ["Scoring", "Tracker Priority", "Languages", "Profiles", "Fitting"]);
});

// Mutation: a row's bin drawn as `×` again, or the Level's Add as `+` or `Add Level`.
test("a row deletes with the bin icon and a row adds with a button that reads Add", async () => {
  const page = await open();
  const buttons = page.findAll((element) => element.matches("button"));
  assert.deepEqual(buttons.filter((b) => words(b) === "×" || words(b) === "+").map((b) => b.outerHTML), []);
  const removes = buttons.filter((button) => (button.getAttribute("aria-label") ?? "").startsWith("Remove "));
  assert.ok(removes.length > 0);
  for (const remove of removes) assert.ok(remove.querySelector("svg") && words(remove) === "", remove.outerHTML);
  assert.equal(words(page.find("Add Level to hd", "button")), "Add");
  assert.equal(words(page.find("Add Profile", "button")), "Add");
});

/** A Profile's panel: its Level rows and a bin per row. */
const profilePanel = (page: Page, id: string) => {
  const group = page.findAll((element) => element.getAttribute("role") === "group" && element.getAttribute("aria-label") === id)[0];
  const rows = [...group.querySelectorAll<HTMLElement>(".tuner-levels tbody tr")];
  return {
    group,
    columns: [...group.querySelectorAll(".tuner-levels thead th")].map(words),
    levels: rows.map((row) => row.querySelector("select")?.getAttribute("aria-label")),
    bin: (n: number) => rows[n].querySelector("button.bin-button") as HTMLElement,
  };
};

// Mutation: the bin splicing the first row, an edit reaching every Profile, or a column head dropped.
test("each Profile is a panel: name, Band, its Levels as table rows, Add and the bin on that Profile only", async () => {
  const page = await open({
    profile_list: {
      new_want_profile_id: "hd", remove_refused: {}, titles: {},
      profiles: [
        { id: "hd", origin: "builtin", item: { levels: [{ resolution: "1080p" }, { resolution: "720p" }, { resolution: "sd" }] }, levels: [], choose_after: "1h", tolerance: "10%", description: null },
        { id: "uhd", origin: "added", item: { levels: [{ resolution: "2160p" }] }, levels: [], choose_after: "1h", tolerance: "10%", description: null },
      ],
    },
  });
  const shown = page.findAll((element) => element.getAttribute("role") === "group" && element.hasAttribute("data-profile")).map((group) => group.getAttribute("aria-label"));
  assert.deepEqual(shown, ["hd", "uhd"]);
  const hd = profilePanel(page, "hd");
  assert.ok(hd.group.querySelector("input[aria-label='hd band']"));
  assert.deepEqual(hd.columns, ["Level", "Resolution", "Min", "Target", "Max", "Prefer HDR", ""]);
  assert.deepEqual(hd.levels, ["hd Level 1 resolution", "hd Level 2 resolution", "hd Level 3 resolution"]);
  assert.deepEqual(profilePanel(page, "uhd").levels, ["uhd Level 1 resolution"]);

  await page.click(page.find("Add Level to uhd", "button"));
  assert.equal(profilePanel(page, "uhd").levels.length, 2);
  assert.equal(profilePanel(page, "hd").levels.length, 3);

  const resolutions = (id: string) => [...profilePanel(page, id).group.querySelectorAll<HTMLSelectElement>(".tuner-levels select")].map((select) => select.value);
  await page.click(profilePanel(page, "hd").bin(1));
  assert.deepEqual(resolutions("hd"), ["1080p", "sd"]);
  assert.deepEqual(resolutions("uhd"), ["2160p", "1080p"]);
});

/** Whether the row holding `input` carries the shared edited mark: a `.field` or a table row with `changed`. */
const marked = (input: HTMLElement) => (input.closest(".field, tr") as HTMLElement).classList.contains("changed");

// #2932. Mutation: `changed` dropped from Row, the Tracker row or the Level row; Reset keeping the draft.
test("an edited Scoring value, Tracker Priority value and Profile field each show the edited mark, gone on Reset", async () => {
  const page = await open();
  const inputs = () => ["HDR", "Made Up films", "hd band", "hd Level 1 target", "Minimum increase, shows"].map((name) => page.find<HTMLInputElement>(name, "input"));
  assert.deepEqual(inputs().map(marked), [false, false, false, false, false]);
  const [hdr, tracker, band, target, shows] = inputs();
  await page.type(hdr, "300");
  await page.type(tracker, "50");
  await page.type(band, "15");
  await page.type(target, "4");
  await page.type(shows, "150");
  assert.deepEqual(inputs().map(marked), [true, true, true, true, true]);
  assert.equal(page.find<HTMLInputElement>("Upscaled", "input").closest(".field")?.classList.contains("changed"), false, "an untouched row stays plain");
  await page.click(page.find("Reset", "button"));
  assert.deepEqual(inputs().map(marked), [false, false, false, false, false]);
});

// #2932. Mutation: `signs` left off a Scoring or Tracker box, or the blur not writing the sign; `signs` on Minimum increase.
test("a point typed as 200 reads +200 once left; -300 stays; a Minimum increase shows no sign", async () => {
  const page = await open();
  const hdr = page.find<HTMLInputElement>("HDR", "input");
  assert.equal(hdr.value, "+200");
  assert.equal(page.find<HTMLInputElement>("Recorded from TV", "input").value, "-300");
  await page.type(hdr, "250");
  assert.equal(hdr.value, "250", "not rewritten while typing");
  await page.leave(hdr);
  assert.equal(hdr.value, "+250");
  const tracker = page.find<HTMLInputElement>("Made Up films", "input");
  await page.type(tracker, "75");
  await page.leave(tracker);
  assert.equal(tracker.value, "+75");
  const recorded = page.find<HTMLInputElement>("Recorded from TV", "input");
  await page.type(recorded, "-400");
  await page.leave(recorded);
  assert.equal(recorded.value, "-400");
  assert.equal(page.find<HTMLInputElement>("Minimum increase, films", "input").value, "100");
  await page.click(apply(page));
  const values = (sent("settings_save")[0] as { values: Record<string, Record<string, number>> }).values;
  assert.equal(values["engine.points"].hdr, 250);
  assert.equal(values["engine.points"].recorded_from_tv, -400);
});

// #2932. Mutation: `shownNumber` returning the stored Rate, or the unit drawn inside the input.
test("a size or a percent is a bare number in its input, the unit after it", async () => {
  const page = await open();
  const target = page.find<HTMLInputElement>("hd Level 1 target", "input");
  assert.equal(target.value, "3");
  assert.equal(words(target.nextElementSibling as HTMLElement), "GB/h");
  const band = page.find<HTMLInputElement>("hd band", "input");
  assert.equal(words(band.nextElementSibling as HTMLElement), "%");
  const units = page.findAll((element) => element.matches("input")).filter((input) => /GB|%/.test((input as HTMLInputElement).value + (input as HTMLInputElement).placeholder));
  assert.deepEqual(units.map((input) => input.getAttribute("aria-label")), []);
  await page.type(target, "4.5");
  await page.type(band, "15");
  await page.click(apply(page));
  assert.deepEqual((sent("settings_save")[0] as { config: unknown[] }).config, [{ kind: "profile", id: "hd", item: { ...HD, levels: [{ ...HD.levels[0], target: "4.5GB/h" }], tolerance: "15%" } }]);
});

// #2932. Mutation: the search ask made on mount, a Title opening without one, or `held` dropped so a wanted-only Title is offered.
test("opening the page asks no Tracker; Fitting offers the 10 Titles whose files arrived last; a click searches that one", async () => {
  const page = await open();
  assert.deepEqual(sent("title_list").map(({ held, sort, limit }) => [held, sort, limit]), [[true, "added", 10]]);
  assert.deepEqual(cards(page), [...SHOWS, ...FILMS].map((t) => t.name), "no wanted-only Title");
  assert.deepEqual(searchAsks(), []);
  assert.ok(ranks().length >= 10, "each ranks its stored search");
  assert.equal(page.findAll((element) => element.matches(".tuner-releases")).length, 0, "no list open");
  await toggle(page, "Film 2");
  assert.deepEqual(searchAsks(), [{ title_id: FILMS[1].id, search: true }]);
  assert.equal(pick(page, "Film 2"), "Made.Up.HDTV");
  await toggle(page, "Film 2");
  assert.equal(page.findAll((element) => element.matches(".tuner-releases")).length, 0, "a second click closes it");
  await toggle(page, "Film 2");
  assert.equal(searchAsks().length, 1, "searched once");
  assert.equal(apply(page).disabled, true);
});

const LIST = [
  { ...release("Made.Up.2160p.WEB-DL.DV", 1270, true), level: 1, quality: { ...quality, resolution: "2160p", hdr: "dolby_vision_hdr10" }, bytes: 61.2e9, score: { total: 1270, parts: [{ point: "on_target", points: 870 }, { point: "hdr", points: 200 }, { point: "tracker", points: 200 }] } },
  { ...release("Made.Up.2160p.WEB-DL", 900, false), level: 1, held: true, cause: "not_upgrade", ruled_out: "Not better" },
  { ...release("Made.Up.1080p.BluRay", 1000, false), level: 2 },
  { ...release("Made.Up.1080p.CAM", -1000, false), level: null, cause: "no_level", ruled_out: "CAM", score: { total: -1000, parts: [{ point: "upscaled", points: -1000 }] } },
];
const listed = () => open({ release_rank: (args: Record<string, unknown>) => ({ ...ranked(args), releases: LIST }) });
const rows = (page: Page) => [...card(page, "Film 1").querySelectorAll<HTMLElement>(".tuner-releases tbody tr[data-release]")];

// #2932. Mutation: the rows sorted on the page, a score cell left out for a refused row, the pick or held mark dropped,
// the size per hour back in the Size column, Quality as one text, or the star on a row that is not `best`.
test("an open list keeps the engine's order, scores every row, stars the pick and marks the held Release", async () => {
  const page = await listed();
  await toggle(page, "Film 1");
  assert.deepEqual(rows(page).map((row) => row.getAttribute("data-release")), LIST.map((r) => r.name));
  const cells = (row: HTMLElement) => [...row.querySelectorAll("td")].map(words);
  assert.deepEqual(cells(rows(page)[0]), ["★", "Made.Up.2160p.WEB-DL.DV", "Made Up", "61.2GB", "2160pWEB-DLDVHDR10", "1", "+1270"]);
  assert.deepEqual(rows(page).map((row) => words(row.querySelector(".tuner-score") as HTMLElement)), ["+1270", "+900", "+1000", "-1000"]);
  assert.deepEqual([...rows(page)[0].querySelectorAll(".tuner-tag")].map(words), ["2160p", "WEB-DL", "DV", "HDR10"]);
  assert.ok(rows(page)[0].classList.contains("tuner-pick"));
  assert.deepEqual(rows(page).map((row) => row.querySelector("[aria-label=Pick]") !== null), [true, false, false, false]);
  assert.deepEqual(rows(page).map((row) => row.classList.contains("tuner-held") && row.querySelector("[aria-label=Held] svg") !== null), [false, true, false, false]);
  assert.deepEqual(rows(page).map((row) => row.classList.contains("off")), [false, false, false, true], "only a refused row is dimmed");
  assert.doesNotMatch(page.text(), /Not better/);
  assert.equal(words(rows(page)[3].querySelector(".tuner-out") as HTMLElement), "CAM");
  assert.equal(page.findAll((element) => element.matches(".tuner-releases th")).map(words).join(), ",Release,Tracker,Size,Quality,Level,Score");
  const kept = await open({ release_rank: (args: Record<string, unknown>) => ({ ...ranked(args), releases: LIST.slice(1) }) });
  await toggle(kept, "Film 1");
  assert.equal(pick(kept, "Film 1"), undefined, "no star while the held file stays");
});

// #2932. Mutation: a part's points left out of the expansion, the total not the row's, or on_target without its value.
test("a row opens a block of its score's parts, each with its points, adding up to the row's score", async () => {
  const page = await listed();
  await toggle(page, "Film 1");
  await page.click(rows(page)[0]);
  const block = card(page, "Film 1").querySelector(".tuner-why dl") as HTMLElement;
  const points = [...block.querySelectorAll<HTMLElement>("[data-points]")].map((cell) => Number(cell.dataset.points));
  const total = Number((block.querySelector("[data-total]") as HTMLElement).dataset.total);
  assert.equal(points.reduce((sum, n) => sum + n, 0), total);
  assert.equal(words(rows(page)[0].querySelector(".tuner-score") as HTMLElement), `+${total}`);
  assert.deepEqual([...block.children].map(words), ["on_target", "+870", "4GB/h of 3GB/h", "hdr", "+200", "", "tracker", "+200", "Made Up", "total", "+1270", ""]);
  await page.click(rows(page)[0]);
  assert.equal(card(page, "Film 1").querySelector(".tuner-why"), null, "a second click closes it");
});

// Mutation: the job nudge not ranking again: the Title spins on. The added Title not opened.
test("a Title added from the search bar comes first, opens with a spinner, searches once, and fills when its search ends", async () => {
  let searching = true;
  const page = await open({
    release_rank: (args: Record<string, unknown>) =>
      args.title_id === LANTERN.id ? (searching ? { ...ranked(args), searching: true, releases: [], searched_at: null } : ranked(args)) : ranked(args),
  });
  const box = page.find<HTMLInputElement>("Add a Title", "input");
  await page.type(box, "Lantern");
  await page.press(box, "Enter");
  assert.equal(cards(page)[0], "Paper Lanterns");
  assert.deepEqual(searchAsks(), [{ title_id: LANTERN.id, search: true }]);
  assert.equal(card(page, "Paper Lanterns").getAttribute("aria-busy"), "true");
  searching = false;
  await act(async () => emit({ kind: "nudge", nudge: { name: "tuner_search", title_id: LANTERN.id } }));
  await settle();
  assert.equal(card(page, "Paper Lanterns").getAttribute("aria-busy"), null);
  assert.equal(pick(page, "Paper Lanterns"), "Made.Up.HDTV");
  assert.equal(sent("want_search").length, 0, "no Job is started");
  await page.click(page.find("Remove Paper Lanterns", "button"));
  assert.equal(cards(page).includes("Paper Lanterns"), false);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "Remove Show 1").length, 0, "an offered Title has no bin");
});

// #2845: the search ask answers at once and the engine searches on. Mutation: the `tuner_search` nudge not ranking
// again: Film 3 spins on. Another Title's nudge ranking it: Film 3 stops while its search runs.
test("an opened Title spins until its search ends", async () => {
  let searching = true;
  const empty = { releases: [], searched_at: null, saved_best: null };
  const page = await open({
    release_rank: (args: Record<string, unknown>) => {
      if (args.title_id !== FILMS[2].id) return ranked(args);
      if (args.search || searching) return { ...ranked(args), ...empty, searching: !!args.search || searching };
      return ranked(args);
    },
  });
  await toggle(page, "Film 3");
  assert.equal(card(page, "Film 3").getAttribute("aria-busy"), "true");
  assert.equal(card(page, "Film 3").querySelector(".tuner-empty"), null);
  searching = false;
  await act(async () => emit({ kind: "nudge", nudge: { name: "tuner_search", title_id: FILMS[1].id } }));
  await settle();
  assert.equal(card(page, "Film 3").getAttribute("aria-busy"), "true", "another Title's search ended");
  await act(async () => emit({ kind: "nudge", nudge: { name: "tuner_search", title_id: FILMS[2].id } }));
  await settle();
  assert.equal(card(page, "Film 3").getAttribute("aria-busy"), null);
  assert.equal(pick(page, "Film 3"), "Made.Up.HDTV");
  assert.equal(searchAsks().filter((args) => (args as { title_id: string }).title_id === FILMS[2].id).length, 1);
});

// #2845. Mutation: the failure line dropped, or its Trackers shown by id; the page-wide box back.
test("a failed search shows on its open Title", async () => {
  const failed = { indexer_ids: ["made-up-tracker"], error: { kind: "unavailable", message: "not searched: made-up-tracker" } };
  const page = await open({
    release_rank: (args: Record<string, unknown>) =>
      args.title_id === FILMS[2].id ? { ...ranked(args), releases: [], searched_at: null, saved_best: null, search_failed: failed } : ranked(args),
  });
  await toggle(page, "Film 3");
  assert.equal(words(card(page, "Film 3").querySelector(".tuner-failed") as HTMLElement), "Not searched: Made Up");
  assert.equal(card(page, "Film 3").querySelector(".tuner-empty"), null);
  assert.equal(page.findAll((element) => element.matches(".error-box")).length, 0);
});

// Mutation: an empty list's word dropped.
test("an open Title whose search found nothing says so in one word", async () => {
  const page = await open({ release_rank: (args: Record<string, unknown>) => ({ ...ranked(args), releases: [], saved_best: null }) });
  await toggle(page, "Film 3");
  assert.equal(words(card(page, "Film 3").querySelector(".tuner-empty") as HTMLElement), "Nothing");
});

// Mutation: `rankInput` sending the saved numbers: the pick never moves.
test("an edit ranks every Title again through release_rank and writes nothing; each changed pick is marked and counted", async () => {
  const page = await open();
  await toggle(page, "Show 1");
  assert.equal(differing(page), "0 of 10 Titles differ");
  await page.type(page.find<HTMLInputElement>("Recorded from TV", "input"), "-800");
  const last = sent("release_rank").at(-1) as { engine: { points: typeof POINTS } };
  assert.equal(last.engine.points.recorded_from_tv, -800);
  assert.equal(pick(page, "Show 1"), "Made.Up.WEB-DL");
  assert.equal(card(page, "Show 1").querySelector(".tuner-mark")?.getAttribute("aria-label"), "Differs");
  assert.equal(differing(page), "10 of 10 Titles differ");
  assert.deepEqual(sent("settings_save"), []);
  assert.equal(words(apply(page)), "Apply · 1 change");
});

// Mutation: the Minimum increase boxes left out of Scoring, or their edit not put in `draft.engine`: the shows keep
// their pick.
test("Minimum increase is one number per kind in Scoring; an edit judges the rows by it before Apply", async () => {
  const page = await open();
  assert.equal(page.find<HTMLInputElement>("Minimum increase, films", "input").closest(".tuner-scoring") !== null, true);
  assert.equal(page.find<HTMLInputElement>("Minimum increase, films", "input").value, "100");
  await toggle(page, "Show 1");
  await page.type(page.find<HTMLInputElement>("Minimum increase, shows", "input"), "150");
  const last = sent("release_rank").at(-1) as { engine: { min_increase: Record<string, number> } };
  assert.deepEqual(last.engine.min_increase, { film: 100, show: 150 });
  assert.equal(card(page, "Show 1").querySelector(".tuner-mark")?.getAttribute("aria-label"), "Differs", "the held file stays");
  assert.deepEqual(sent("settings_save"), []);
  await page.click(apply(page));
  assert.deepEqual((sent("settings_save")[0] as { values: unknown }).values, { "engine.min_increase": { film: 100, show: 150 } });
});

// #2792. Mutation: `usePlannedSearches` sending no `plan`: the save is written; its count left out of Apply. Without
// the wait, a plan goes out while typing.
test("an edit's Apply says the searches the save would queue, counted by a plan that writes nothing", async () => {
  const page = await open({ settings_save: (args) => (args.plan ? { ...SAVED, change: null, searches: 14 } : SAVED) });
  await page.type(page.find<HTMLInputElement>("Made Up films", "input"), "50");
  assert.deepEqual(plans(), [], "no plan while typing");
  await act(async () => {
    await new Promise((done) => setTimeout(done, 450));
  });
  await settle();
  assert.equal(plans().length, 1, "one plan once typing stops");
  assert.equal(words(apply(page)), "Apply · 1 change · 14 searches");
  assert.deepEqual(plans().at(-1), {
    values: {},
    config: [{ kind: "tracker", id: "made-up-tracker", item: { adapter: "made-up", searching: { film_points: 50 } } }],
    reset: [],
    secrets: {},
    plan: true,
  });
  assert.deepEqual(sent("settings_save"), []);
});

// Mutation: Reset keeping the draft.
test("Reset goes back to what is saved", async () => {
  const page = await open();
  await toggle(page, "Show 1");
  await page.type(page.find<HTMLInputElement>("Recorded from TV", "input"), "-800");
  await page.click(page.find("Reset", "button"));
  assert.equal(page.find<HTMLInputElement>("Recorded from TV", "input").value, "-300");
  assert.equal(pick(page, "Show 1"), "Made.Up.HDTV");
  assert.equal(apply(page).disabled, true);
  assert.deepEqual(sent("settings_save"), []);
});

// Mutation: the Tracker's item sent without its other fields; `defaultTo` never sent.
test("Apply writes the numbers, a Tracker's item whole and a Profile, then the default", async () => {
  const page = await open();
  await page.type(page.find<HTMLInputElement>("HDR", "input"), "300");
  await page.type(page.find<HTMLInputElement>("Made Up films", "input"), "50");
  await page.type(page.find<HTMLInputElement>("hd Level 1 target", "input"), "4");
  await page.click(page.find("uhd", "button"));
  await page.click(inDialog("Make default"));
  await page.click(inDialog("Close"));
  assert.equal(words(apply(page)), "Apply · 4 changes");
  await page.click(apply(page));
  assert.deepEqual(sent("settings_save"), [
    {
      values: { "engine.points": { ...POINTS, hdr: 300 } },
      reset: [],
      config: [
        { kind: "tracker", id: "made-up-tracker", item: { adapter: "made-up", searching: { film_points: 50 } } },
        { kind: "profile", id: "hd", item: { levels: [{ ...HD.levels[0], target: "4GB/h" }] } },
      ],
      secrets: {},
    },
  ]);
  assert.deepEqual(sent("new_want_profile_set"), [{ profile_id: "uhd" }]);
});

// Mutation: `refusalKey` dropping the item's id: the refusal shows nowhere at its field.
test("a refused Apply shows each refusal at its field and sets no default", async () => {
  const refused = { ...SAVED, errors: [{ kind: "profile", id: "hd", field: "levels.0.target", message: "A size per hour, like 1.8GB/h" }] };
  const page = await open({ settings_save: refused });
  await page.type(page.find<HTMLInputElement>("hd Level 1 target", "input"), "lots");
  await page.click(page.find("uhd", "button"));
  await page.click(inDialog("Make default"));
  await page.click(inDialog("Close"));
  await page.click(apply(page));
  const at = page.find<HTMLInputElement>("hd Level 1 target", "input").closest("tr") as HTMLElement;
  assert.equal(words(at.querySelector(".field-error") as HTMLElement), "A size per hour, like 1.8GB/h");
  assert.deepEqual(sent("new_want_profile_set"), []);
  assert.equal(apply(page).disabled, false, "the draft stays");
});

// Mutation: the new Profile not put in the draft.
test("Add opens a dialog for a new Profile from another's Levels, ranked at once and written on Apply", async () => {
  const page = await open();
  await page.click(page.find("Add Profile", "button"));
  const name = dialog().querySelector<HTMLInputElement>("#tuner-new-id") as HTMLInputElement;
  await page.type(name, "HD");
  await page.click(inDialog("Add"));
  assert.equal(words(dialog().querySelector(".field-error") as HTMLElement), "Taken");
  await page.type(name, "Small TV");
  assert.equal(name.value, "small-tv");
  await page.click(inDialog("Add"));
  assert.equal(document.querySelector("[role=dialog]"), null);
  assert.ok(page.find("small-tv", "button"));
  await page.click(apply(page));
  assert.deepEqual((sent("settings_save")[0] as { config: unknown[] }).config, [{ kind: "profile", id: "small-tv", item: HD }]);
});

// Mutation: Remove offered while the server would refuse it; the removed Profile's head left unmarked.
test("a Profile's dialog removes it on Apply, and one in use says why and cannot be removed", async () => {
  const page = await open();
  await page.click(page.find("uhd", "button"));
  assert.equal((inDialog("Remove") as HTMLButtonElement).disabled, true);
  assert.match(words(dialog()), /2 Titles use it/);
  await page.click(inDialog("Make default"));
  await page.click(inDialog("Close"));
  await page.click(page.find("hd", "button"));
  await page.click(inDialog("Reset"));
  assert.ok(page.find("hd", "button").closest(".field")?.classList.contains("changed"));
  await page.click(apply(page));
  assert.deepEqual((sent("settings_save")[0] as { config: unknown[] }).config, [{ kind: "profile", id: "hd", item: null }]);
  assert.deepEqual(sent("new_want_profile_set"), [{ profile_id: "uhd" }]);
});

// Mutation: the Band placeholder a literal, or the Help text one.
test("an empty Band shows the served default tolerance and its schema help", async () => {
  const page = await open();
  const band = page.find<HTMLInputElement>("hd band", "input");
  assert.equal(band.value, "");
  assert.equal(band.placeholder, "25");
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "About Band").length, 2);
});

const FRAME = (html: string) => `<div class="settings-layout"><nav class="settings-side"><ul><li><a href="#">Tuner</a></li></ul></nav><div class="settings-page">${html}</div></div>`;

// #2868, #2932. Mutation: the Release column given a fixed width the others squeeze, or the list not scrolling inside itself.
test("at 1400 beside the Settings menu nothing scrolls sideways, a Release cell is at least 240 px and the list scrolls in its box", { skip: noChrome }, async () => {
  const page = await open({ release_rank: (args: Record<string, unknown>) => ({ ...ranked(args), releases: Array.from({ length: 40 }, (_, n) => release(`Made.Up.${n}.1080p.WEB-DL`, 1000 - n, n === 0)) }) });
  await toggle(page, "Film 1");
  const html = document.querySelector(".tuner-page")?.outerHTML ?? "";
  const seen = await measure<{ release: number[]; wide: number; list: number; scroll: number }>(
    FRAME(html),
    1400,
    `(() => ({ release: [...document.querySelectorAll(".tuner-releases tbody tr td:nth-child(2)")].map((cell) => Math.round(cell.getBoundingClientRect().width)), wide: document.documentElement.scrollWidth, list: document.querySelector(".tuner-list").clientHeight, scroll: document.querySelector(".tuner-list").scrollHeight }))()`,
    { height: 900 },
  );
  assert.ok(seen.wide <= 1400, JSON.stringify(seen));
  assert.ok(seen.release.length > 0 && seen.release.every((width) => width >= 240), JSON.stringify(seen));
  assert.ok(seen.scroll > seen.list && seen.list <= 480, JSON.stringify(seen));
});

// ---- Leaving, Saved, the Title's own Profile and a search that started nothing (#2731 to #2734).

const { Link, redirect } = await load<{ Link: ComponentType<{ to: string; children: ReactNode }>; redirect: (to: string) => void }>("router.tsx");
const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");
const Framed = () => createElement(Fragment, null, createElement("header", null, createElement(Link, { to: "/wants" }, "Wants")), createElement(Tuner), createElement(Notice));
const openFramed = async (more?: Answers) => {
  const page = await mount(Framed, "/settings/tuner", answers(more));
  redirect("/settings/tuner"); // The router learns the shown address as the app moves; a mount sets it directly.
  return page;
};
const said = (page: Page) => page.findAll((element) => element.classList.contains("action-notice")).map(words);
const edit = (page: Page) => page.type(page.find<HTMLInputElement>("Recorded from TV", "input"), "-800");

// Mutation: `useLeaveGuard(false)` in Board.
test("with an edit not applied, a link to Wants asks; Keep stays with the edit, Leave goes and drops it", async () => {
  const page = await openFramed();
  await edit(page);
  await page.click(page.find("Wants", "a"));
  assert.match(words(dialog()), /Leave without saving\?/);
  assert.equal(page.address(), "/settings/tuner");
  await page.click(inDialog("Keep"));
  assert.equal(page.find<HTMLInputElement>("Recorded from TV", "input").value, "-800");
  await page.click(page.find("Wants", "a"));
  await page.click(inDialog("Leave"));
  assert.equal(page.address(), "/wants");
});

// Mutation: the guard held with no edit.
test("with no edit, a link leaves with no question", async () => {
  const page = await openFramed();
  await page.click(page.find("Wants", "a"));
  assert.equal(document.querySelector("[role=dialog]"), null);
  assert.equal(page.address(), "/wants");
});

// Mutation: `setEdited(null)` dropped from Apply, or Reset.
test("after Apply or Reset, a link leaves with no question", async () => {
  const page = await openFramed();
  await edit(page);
  await page.click(apply(page));
  await page.click(page.find("Wants", "a"));
  assert.equal(document.querySelector("[role=dialog]"), null);
  const again = await openFramed();
  await edit(again);
  await again.click(again.find("Reset", "button"));
  await again.click(again.find("Wants", "a"));
  assert.equal(document.querySelector("[role=dialog]"), null);
});

// #2777. Mutation: `ruledOut` read from the first item only: the Profile's count after a Tracker's item is lost.
test("an Apply whose Profile edit rules out running Downloads says how many", async () => {
  const written = (kind: string, id: string, more = {}) => ({ action: "update", kind, id, ...more });
  const page = await openFramed({ settings_save: { ...SAVED, config: [written("tracker", "made-up-tracker"), written("profile", "hd", { ruled_out: 2 })] } });
  await edit(page);
  await page.click(apply(page));
  assert.deepEqual(said(page), ["Saved · Ruled out 2"]);
});

// Mutation: the `say` call dropped from `apply`, or made before the refusal return.
test("an Apply that saves says Saved; one the server refuses says nothing", async () => {
  const page = await openFramed();
  await edit(page);
  await page.click(apply(page));
  assert.deepEqual(said(page), ["Saved"]);
  const refused = await openFramed({ settings_save: { ...SAVED, errors: [{ kind: null, id: null, field: "engine.points.recorded_from_tv", message: "No" }] } });
  await edit(refused);
  await refused.click(apply(refused));
  assert.deepEqual(said(refused), []);
});

// Mutation: the counts without their nouns.
test("one edit with two Titles differing reads 2 Titles differ and Apply 1 change", async () => {
  const page = await open();
  await page.type(page.find<HTMLInputElement>("Recorded from TV", "input"), "-800");
  assert.equal(differing(page), "10 of 10 Titles differ");
  assert.equal(words(apply(page)), "Apply · 1 change");
  const two = await open({ release_rank: (args: Record<string, unknown>) => savedAs(ranked(args), (args.title_id as string) === SHOWS[0].id || args.title_id === SHOWS[1].id ? "Made.Up.WEB-DL" : "Made.Up.HDTV") });
  await two.type(two.find<HTMLInputElement>("Recorded from TV", "input"), "-800");
  assert.equal(differing(two), "8 of 10 Titles differ");
});

// Mutation: the head reading `rank.profile_id` alone.
test("a Title names its own Profile, None for one without, and the ranking Profile after it", async () => {
  const bare = { ...FILMS[0], profile_id: null };
  const page = await open({
    title_list: () => {
      const items = [...SHOWS, bare, ...FILMS.slice(1)];
      return { all: items.length, items: items.map((t) => ({ title: t })), media_paths: [], next_offset: null, total: items.length };
    },
  });
  const head = (name: string) => words(card(page, name).querySelector(".tuner-profile-name") as HTMLElement);
  assert.equal(head("Film 1"), "None · hd");
  assert.equal(head("Show 1"), "hd");
  await toggle(page, "Film 1");
  assert.equal(pick(page, "Film 1"), "Made.Up.HDTV", "still ranked under the default");
});

// #2775. Mutation: Enter taking only the answer already in (no wait): the card never comes.
test("Enter on a full name before the list arrives adds its card once the list does", async () => {
  let answer: () => void = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  const page = await openFramed({
    title_list: async (args: Record<string, unknown>) => {
      if (!args.name) return { all: 5, items: FILMS.map((t) => ({ title: t })), media_paths: [], next_offset: null, total: 5 };
      await held;
      return { all: 1, items: [{ title: LANTERN }], media_paths: [], next_offset: null, total: 1 };
    },
  });
  const box = page.find<HTMLInputElement>("Add a Title", "input");
  await page.type(box, "Paper Lanterns (2024)");
  await page.press(box, "Enter");
  assert.equal(cards(page).includes("Paper Lanterns"), false);
  assert.deepEqual(said(page), []);
  await act(async () => answer());
  await settle();
  assert.equal(cards(page).filter((name) => name === "Paper Lanterns").length, 1);
  assert.equal(box.value, "");
});

// Mutation: the notice left out, or the text cleared.
test("Enter on text no Title matches says so, adds no card and keeps the text", async () => {
  const page = await openFramed();
  const before = cards(page);
  const box = page.find<HTMLInputElement>("Add a Title", "input");
  await page.type(box, "Nothing Here");
  await page.press(box, "Enter");
  await settle();
  assert.deepEqual(said(page), ['No Title named "Nothing Here"']);
  assert.deepEqual(cards(page), before);
  assert.equal(box.value, "Nothing Here");
});

// Mutation: Enter taking the first of several offered.
test("Enter on a prefix that matches several Titles adds none and says the same", async () => {
  const two = [LANTERN, { ...LANTERN, id: "title_lamp", name: "Paper Lamps" }];
  const page = await openFramed({
    title_list: (args: Record<string, unknown>) => {
      const items = args.name ? two.filter((t) => t.name.includes(String(args.name))) : FILMS;
      return { all: items.length, items: items.map((t) => ({ title: t })), media_paths: [], next_offset: null, total: items.length };
    },
  });
  const before = cards(page);
  const box = page.find<HTMLInputElement>("Add a Title", "input");
  await page.type(box, "Paper");
  await page.press(box, "Enter");
  await settle();
  assert.deepEqual(said(page), ['No Title named "Paper"']);
  assert.deepEqual(cards(page), before);
});

// ---- #2986, #2952, #2985: the true count, refusals once, the Fitting columns, the Scoring labels, the red mark.

// #2986. Mutation: the count taken over every offered Title, Releases known or not: the header reads 1 of 10.
test("a pick moved to another Tracker is marked and counted over the Titles whose Releases are known", async () => {
  const page = await open({
    release_rank: (args: Record<string, unknown>) => {
      if (args.title_id === FILMS[4].id) return { ...ranked(args), releases: [], searched_at: null, saved_best: null, differs: false };
      // The engine's word: the same name from another Tracker is another pick.
      const moved = args.title_id === FILMS[0].id && (args.trackers as Record<string, { film_points: number }> | undefined)?.["made-up-tracker"]?.film_points === 50;
      return { ...ranked(args), differs: moved };
    },
  });
  await toggle(page, "Film 1");
  assert.equal(differing(page), "0 of 9 Titles differ");
  await page.type(page.find<HTMLInputElement>("Made Up films", "input"), "50");
  assert.equal(pick(page, "Film 1"), "Made.Up.HDTV", "the same name");
  assert.equal(card(page, "Film 1").querySelector(".tuner-mark")?.getAttribute("aria-label"), "Differs");
  assert.equal(card(page, "Film 2").querySelector(".tuner-mark"), null);
  assert.equal(differing(page), "1 of 9 Titles differ");
});

// #2952. Mutation: the top box filtered by keys gathered while the sections render: the field's refusal shows twice.
test("a refusal shown at its field is not repeated in the top box; one no field shows is", async () => {
  const errors = [
    { kind: "profile", id: "hd", field: "levels.0.target", message: "A size per hour, like 1.8GB/h" },
    { kind: null, id: null, field: "engine.points.hdr", message: "A whole number" },
    { kind: "profile", id: "hd", field: "levels.0.resolution", message: "Not a resolution" },
  ];
  const page = await open({ settings_save: { ...SAVED, errors } });
  await page.type(page.find<HTMLInputElement>("hd Level 1 target", "input"), "lots");
  await page.click(apply(page));
  const fieldErrors = page.findAll((element) => element.matches(".field-error")).map(words);
  assert.deepEqual(fieldErrors.sort(), ["A size per hour, like 1.8GB/h", "A whole number"]);
  const top = page.findAll((element) => element.matches(".tuner-page > .error-box")).map(words);
  assert.equal(top.length, 1);
  assert.match(top[0], /Not a resolution/);
  assert.doesNotMatch(top[0], /size per hour|whole number/);
});

// #2986. Mutation: the Tracker, Quality or Score column given back a fixed width, or Score's gutter padding dropped.
test("at 1400 Fitting shows a long Tracker name, the refusal words and every Score digit in full", { skip: noChrome }, async () => {
  const out = { ...release("Made.Up.1080p.WEB-DL.HUN", -12345, false), ruled_out: "Hungarian, English", cause: "wrong_language" };
  const rows = [...Array.from({ length: 30 }, (_, n) => release(`Made.Up.${n}.2026.1080p.AMZN.WEB-DL.DDP5.1.H.264-GROUP`, 100000 - n, n === 0)), out];
  const page = await open({
    tracker_list: { trackers: [{ id: "made-up-tracker", name: "Tracker One" }] },
    release_rank: (args: Record<string, unknown>) => ({ ...ranked(args), releases: rows }),
  });
  await toggle(page, "Film 1");
  const html = document.querySelector(".tuner-page")?.outerHTML ?? "";
  const seen = await measure<{ cut: string[]; under: number; release: number }>(
    FRAME(html),
    1400,
    `(() => {
      const list = document.querySelector(".tuner-list");
      // An overlay scrollbar is drawn over the last 12 px; a classic one takes them from clientWidth.
      const edge = list.getBoundingClientRect().left + Math.min(list.clientWidth, list.offsetWidth - 12);
      const right = (cell) => { const range = document.createRange(); range.selectNodeContents(cell); return range.getBoundingClientRect().right; };
      const rows = [...document.querySelectorAll(".tuner-releases tbody tr")];
      const cells = rows.flatMap((row) => [row.children[2], row.children[4], row.children[6], ...row.querySelectorAll(".tuner-tag")]);
      return {
        cut: cells.filter((cell) => cell.scrollWidth > cell.clientWidth).map((cell) => cell.textContent),
        under: rows.filter((row) => right(row.children[6]) > edge).length,
        release: Math.min(...rows.map((row) => row.children[1].getBoundingClientRect().width)),
      };
    })()`,
    { height: 900 },
  );
  assert.deepEqual(seen.cut, []);
  assert.equal(seen.under, 0);
  assert.ok(seen.release >= 240, JSON.stringify(seen));
});

// #2986. Mutation: the Scoring keys back in the code font, or allowed to wrap.
test("at 1400 every Scoring label is one line in the page's text font", { skip: noChrome }, async () => {
  await open();
  const html = document.querySelector(".tuner-page")?.outerHTML ?? "";
  const seen = await measure<{ label: string; lines: number; over: boolean; font: string }[]>(
    FRAME(html),
    1400,
    `[...document.querySelectorAll(".tuner-scoring .field")].map((row) => {
      const end = row.querySelector(".key-end");
      const word = end.querySelector("code");
      return { label: word.textContent, lines: end.getClientRects().length, over: end.getBoundingClientRect().right > row.querySelector("input").getBoundingClientRect().left, font: getComputedStyle(word).fontFamily };
    })`,
    { height: 900 },
  );
  assert.equal(seen.length, 11);
  assert.deepEqual(seen.filter((one) => one.lines !== 1 || one.over), []);
  assert.deepEqual(seen.filter((one) => !one.font.startsWith('"Inter"') && !one.font.startsWith("Inter")), []);
});

// Review of #3012. Mutation: a failed ranking leaving the Title's last answer in the count: it still reads 1 of 9.
test("a Title whose ranking fails after an edit leaves the count", async () => {
  const page = await open({
    release_rank: (args: Record<string, unknown>) => {
      if (args.title_id === FILMS[4].id) return { ...ranked(args), releases: [], searched_at: null, saved_best: null, differs: false };
      const tried = (args.trackers as Record<string, { film_points: number }> | undefined)?.["made-up-tracker"]?.film_points;
      if (args.title_id === FILMS[0].id && tried === 60) throw { kind: "internal", message: "Could not rank" };
      return { ...ranked(args), differs: args.title_id === FILMS[0].id && tried === 50 };
    },
  });
  await page.type(page.find<HTMLInputElement>("Made Up films", "input"), "50");
  assert.equal(differing(page), "1 of 9 Titles differ");
  await page.type(page.find<HTMLInputElement>("Made Up films", "input"), "60");
  assert.equal(differing(page), "0 of 8 Titles differ");
});
