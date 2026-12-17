// pnpm test
// #2085, #2094, #2112, #2079, #2154, #2198: the shared controls' states with color off, and red kept for a refusal.
// happy-dom draws the pages; headless Chrome lays them out with style.css, in forced colors or not.
// Sibling of bars-color-off.test.ts, which reads the CSS text: pressed and current need real layout.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { measure, measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount, type Answers, type Page } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
const { say } = await load<{ say: (said: { word: string }) => void }>("notice.tsx");
const { DONE_LABEL } = await load<{ DONE_LABEL: { Save: string } }>("words.ts");

const AT = "2026-12-14T10:00:00Z";

const card = (id: string, kind: "film" | "show", name: string, more: Record<string, unknown> = {}) => ({
  title: { id, kind, name, year: 2019, ids: {}, poster: null, profile_id: null, never_upgrade: false, removed: false, needs_pick: false, tags: [] },
  bytes: 2_000_000_000,
  downloads: [],
  held: true,
  not_found: 0,
  parts_available: 1,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 1,
  parts_out_all: 1,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: "1080p",
  unchecked: null,
  upgrading: false,
  want_state: null,
  ...more,
});

const download = {
  bytes: 4e9, bytes_done: 1.6e9, bytes_downloaded: null, bytes_per_second: null, bytes_uploaded: null, client_download_id: "d1",
  leechers: null, message: null, part_ids: ["p1", "p2"], progress: 0.4, ratio: null, reported_at: AT, reported_state: null,
  seconds_left: null, seeders: null, seeding: null, seeding_since: null, state: "downloading", upload_bytes_per_second: null,
};

// A show fetching two episodes, in frames and past MAX_FRAMES in the plain bar.
const fetching = (id: string, name: string, out: number) =>
  card(id, "show", name, {
    downloads: [download], parts_available: out - 5, parts_missing: 5, parts_out: out, parts_out_all: out, want_state: "downloading",
  });

const schedule = (name: string, on: boolean) => ({
  id: `schedule_${name}`,
  name,
  description: `What ${name} does.`,
  on,
  when: "6h",
  next_run_at: on ? AT : null,
  running_since: null,
  runs: [],
});

const answers: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: AT },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  media_path_list: { held: { bytes: 4_000_000_000, files: 2, titles: 2 }, media_paths: [], tags: [] },
  title_list: {
    all: 4,
    items: [
      card("title_a", "film", "Quiet Orchard"),
      card("title_b", "show", "Copper Harbor"),
      fetching("title_c", "Lantern Row", 12),
      fetching("title_d", "Salt Meadow", 120),
    ],
    media_paths: [{ media_path_id: "movies", titles: 4 }],
    total: 4,
    next_offset: null,
  },
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
  library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
  warning_list: { items: [], total: 0, next_offset: null },
  schedule_list: { schedules: [schedule("feed_poll", true), schedule("retention", false)] },
};

// A wanted film's page, for a head button pressed while its panel is open.
const TITLE_ID = "title_wrenfield00000000";
const title = {
  id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind: "film", name: "Wrenfield", needs_pick: false,
  never_upgrade: false, profile_id: "hd", removed: false, tags: [], year: 2021,
};
const part = {
  absolute: null, choosing: false, id: "part_film", name: null, number: null, out: true, out_date: "2021-06-01", queued: false,
  release_dates: { cinema: null, digital: "2021-06-01", physical: null, air: null }, season: null, shadowed: false,
  state: "missing", title_id: TITLE_ID, running: "1h50m",
};
const counts = { parts_available: 0, parts_missing: 1, parts_needs_help: 0, parts_out: 1, parts_out_all: 1, parts_processing: 0, parts_unreleased: 0 };
const season = { ...counts, bytes: 0, first_out_date: "2021-06-01", last_out_date: "2021-06-01", parts: [part], parts_total: 1, season: null };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 1, needs_help: 0, parts: 1, processing: 0, queued: 0, searching: 0, unreleased: 0, wants_better: 0 };
const want = { added_at: AT, id: "want_wrenfield000000000", matched: true, progress, scope: { selection: "all", specials: false, future: false }, state: "missing", title };
const empty = { items: [], total: 0, next_offset: null };

const titlePage: Answers = {
  ...answers,
  title_get: {
    ...counts, bytes: 0, downloads: [], file_gone: [], held: false, jobs: [], media_files: [], not_found: 0, resolution: null,
    seasons: [season], title, unchecked: null, upgrades: [], upgrading: false, want, want_state: "missing",
  },
  want_get: { needs_help: [], want: { ...want, best_seen: [], choosing: [], last_attempt: null, picked: [], not_searched: null, refusals: 0, missed: [] }, seasons: [season] },
  release_list: { out: true, releases: [], running_release: null, terms: [], unsearched: [] },
  tag_list: { tags: [] },
  refusal_list: { refusals: [], seeding: [] },
  job_list: empty,
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  profile_list: { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} },
};

// A Profile's editor, its one Level with every end set.
const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: true, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, ...more }) as Field;
const LEVELS = field("levels", "list", {
  item: field("", "group", { fields: [field("resolution", "choice", { choices: ["1080p"] }), field("min", "rate"), field("max", "rate"), field("target", "rate")] }),
});
const profilePage: Answers = {
  ...answers,
  profile_list: { profiles: [], titles: {} },
  config_schema: { fields: { profile: [LEVELS] } },
  config_list: {
    kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: { levels: [{ resolution: "1080p", min: "2GB/h", target: "5GB/h", max: "10GB/h" }] } }] }],
  },
};

/**
 * What an element and its `::before` and `::after` paint, each color read as the system color it
 * is: with color off a theme color is replaced, so a state told by it alone looks the same here.
 * Paint on the page's own ground counts as none. `unseen`: a theme color kept, or text that does
 * not show. `reds`: states drawn in an error token, of the pairs and of `calm`.
 */
const LOOK = (pairs: [string, string, string][], paints: string[], calm: string[] = []) => `(() => {
  const probe = document.createElement("i");
  document.body.append(probe);
  const rgb = (color) => { probe.style.color = color; return getComputedStyle(probe).color; };
  const ground = rgb("Canvas");
  const reds = ["--red", "--redhi", "--red-dim", "--red-ground"].map((token) => rgb("var(" + token + ")"));
  const shows = (color) => color !== ground && !/rgba\\(.*, 0\\)$/.test(color) && color !== "transparent";
  const roles = ["CanvasText", "ButtonFace", "ButtonText", "Highlight", "HighlightText", "GrayText", "LinkText"].map((name) => [name, rgb(name)]);
  const role = (color) => color === ground ? "Canvas" : roles.find(([, value]) => value === color)?.[0] ?? "other";
  const boxes = (element) => [null, "::before", "::after"].map((pseudo) => [pseudo, getComputedStyle(element, pseudo)]);
  const look = (element) => boxes(element).map(([pseudo, s]) => {
    if (pseudo && (s.content === "none" || s.display === "none")) return null;
    const paint = {};
    if (shows(s.backgroundColor) || s.backgroundImage !== "none") paint.fill = [shows(s.backgroundColor) ? role(s.backgroundColor) : "none", s.backgroundImage, s.maskImage];
    for (const side of ["Top", "Right", "Bottom", "Left"]) {
      const color = s["border" + side + "Color"];
      if (parseFloat(s["border" + side + "Width"]) > 0 && s["border" + side + "Style"] !== "none" && shows(color)) paint["border" + side] = [s["border" + side + "Width"], role(color)];
    }
    if (s.outlineStyle !== "none" && parseFloat(s.outlineWidth) > 0 && shows(s.outlineColor)) paint.outline = [s.outlineWidth, role(s.outlineColor)];
    if (Object.keys(paint).length > 0 && pseudo) Object.assign(paint, { transform: s.transform, left: s.left, width: s.width });
    // Chrome draws text on a Canvas backplate unless the element opts out, so Canvas text there is unseen.
    const text = element.textContent.trim() !== "";
    const hidden = role(s.color) === "Canvas" && s.forcedColorAdjust === "auto";
    if (!pseudo) Object.assign(paint, { weight: s.fontWeight, line: s.textDecorationLine, text: text ? (hidden ? "hidden" : role(s.color)) : undefined });
    return Object.keys(paint).length > 0 ? paint : null;
  });
  // Chrome computes no style for a range input's thumb, so its rules are read instead.
  const rules = (list) => [...list].flatMap((rule) => [rule, ...(rule.cssRules ? rules(rule.cssRules) : [])]);
  const thumbs = rules([...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]))
    .filter((rule) => rule.selectorText?.includes("::-webkit-slider-thumb"));
  const redThumb = (element) => thumbs.some((rule) => /var\\(--red/.test(rule.style.cssText) &&
    rule.selectorText.split(",").some((one) => one.includes("::-webkit-slider-thumb") && element.matches(one.replace("::-webkit-slider-thumb", ""))));
  const red = (element) => redThumb(element) || boxes(element).filter(([, s]) =>
    [s.color, s.backgroundColor, s.backgroundImage, s.borderTopColor, s.borderLeftColor, s.borderBottomColor, s.outlineStyle === "none" ? "" : s.outlineColor, s.boxShadow]
      .some((color) => reds.some((r) => color.includes(r)))).length > 0;
  const one = (selector) => {
    const found = document.querySelector(selector);
    if (!found) throw new Error("nothing at " + selector);
    return found;
  };
  const seen = { pairs: {}, blank: [], unseen: [], reds: [] };
  for (const [name, a, b] of ${JSON.stringify(pairs)}) {
    const first = one(a);
    const before = look(first);
    let after;
    if (b === "focus") {
      first.focus();
      after = look(first);
      if (red(first)) seen.reds.push(name + " focused");
      first.blur();
    } else {
      after = look(one(b));
      if (red(first)) seen.reds.push(name);
    }
    seen.pairs[name] = [JSON.stringify(before), JSON.stringify(after)];
    if (/"(other|hidden)"/.test(seen.pairs[name].join())) seen.unseen.push(name);
  }
  for (const selector of ${JSON.stringify(paints)}) {
    const drawn = look(one(selector));
    if (drawn.every((box) => box === null || Object.keys(box).every((key) => ["weight", "line", "text"].includes(key)))) seen.blank.push(selector);
    if (/"(other|hidden)"/.test(JSON.stringify(drawn))) seen.unseen.push(selector);
  }
  for (const selector of ${JSON.stringify(calm)}) if (red(one(selector))) seen.reds.push(selector);
  return seen;
})()`;

type Seen = { pairs: Record<string, [string, string]>; blank: string[]; unseen: string[]; reds: string[] };

// Each pair: a state and its opposite; only the state is checked for the error tokens. Then what must
// draw at all, the page's answers, what else must not be red, and what to do before it is read.
const PAGES: [string, [string, string, string][], string[], Answers, string[]?, ((page: Page) => Promise<void>)?][] = [
  [
    "/settings/schedules",
    [
      // Passes on the knob's position alone; `blank` and `unseen` below prove the Switch draws.
      ["a Switch on against off", 'button.switch[aria-checked="true"]', 'button.switch[aria-checked="false"]'],
      ["the current nav entry against another", ".site-header nav a[aria-current=\"page\"]", ".site-header nav a:not([aria-current])"],
      ["the current Settings entry against another", ".settings-side a[aria-current=\"page\"]", ".settings-side a:not([aria-current])"],
      ["a Switch", 'button.switch[aria-checked="true"]', "focus"],
    ],
    ['button.switch[aria-checked="true"]', 'button.switch[aria-checked="false"]'],
    answers,
  ],
  [
    "/",
    [
      ["a pressed filter against one not pressed", '.segmented button[aria-pressed="true"]', '.segmented button[aria-pressed="false"]'],
      ["a film's mark against a show's", ".kind-mark-film", ".kind-mark-show"],
      ["a show's card against a film's", ".card-show .gate", ".card-film .gate"],
      ["a button", ".site-header .account button", "focus"],
      ["a fetching frame against a held one", ".frame-fetching", ".frame-held"],
      ["a wanted frame against a held one", ".frame-wanted", ".frame-held"],
      ["a bar's fetching part against its held part", ".bar-fill.fetching", '.bar-fill[data-mark="held"]'],
    ],
    [".kind-mark-film", ".kind-mark-show", ".poster.drawn", ".action-notice"],
    answers,
    [".action-notice"],
    async () => act(async () => say({ word: DONE_LABEL.Save })),
  ],
  [
    `/titles/${TITLE_ID}`,
    [["a pressed head button against one not pressed", '.head-actions button[aria-pressed="true"]', '.head-actions button[aria-pressed="false"]']],
    [],
    titlePage,
    [],
    (page) => page.click(page.find("Pick Release", "button")),
  ],
  [
    "/settings/profiles/made-up",
    [["a Level's target against its range", ".level-target", ".level-range"]],
    [],
    profilePage,
    [".level-handle-target"],
  ],
];

/** Every page drawn in one frame, each in its own box, so Chrome starts once per test. */
async function drawAll() {
  let html = "";
  for (const [at, [address, , , given, , before]] of PAGES.entries()) {
    const page = await mount(App, address, given);
    await before?.(page);
    html += `<div id="page${at}">${document.body.innerHTML}</div>`;
  }
  return html;
}

const within = (at: number, selector: string) => (selector === "focus" ? selector : `#page${at} ${selector}`);
const PAIRS = PAGES.flatMap(([address, pairs], at) =>
  pairs.map(([name, state, other]): [string, string, string] => [`${address}: ${name}`, within(at, state), within(at, other)]),
);
const PAINTS = PAGES.flatMap(([, , paints], at) => paints.map((selector) => within(at, selector)));
const CALM = PAGES.flatMap(([, , , , calm = []], at) => calm.map((selector) => within(at, selector)));

test("with color off every state differs from its opposite by more than color", { skip: noChrome }, async () => {
  const seen = await measure<Seen>(await drawAll(), 1440, LOOK(PAIRS, PAINTS), { whole: true, colorOff: true });
  for (const [name, [state, other]] of Object.entries(seen.pairs)) assert.notEqual(state, other, `${name}: ${state}`);
  assert.deepEqual(seen.blank, [], "drawn with color off");
  assert.deepEqual(seen.unseen, [], `in system colors, text shown: ${JSON.stringify(seen.unseen.map((name) => seen.pairs[name]))}`);
});

test("on, current, pressed, focused, fetching, wanted, a target and a notice never wear the error color", { skip: noChrome }, async () => {
  const seen = await measure<Seen>(await drawAll(), 1440, LOOK(PAIRS, PAINTS, CALM), { whole: true });
  assert.deepEqual(seen.reds, []);
});

// #2198: a show's page with one season open and one closed, each episode's frame numbered.
const SHOW_ID = "title_harrowgate0000000";
const show = { ...title, id: SHOW_ID, kind: "show", name: "Harrowgate", status: "ended" };
const episode = (season: number, number: number, state: string) => ({
  ...part, id: `part_${season}_${number}`, name: `Episode ${number}`, number, season, state, title_id: SHOW_ID,
});
const showSeason = (number: number) => ({
  ...season, season: number, parts: [episode(number, 1, "available"), episode(number, 2, "missing")], parts_total: 2,
  parts_available: 1, parts_missing: 1, parts_out: 2, parts_out_all: 2,
});
const showWant = { ...want, title: show, scope: { selection: "all", specials: false, future: true } };
const showPage: Answers = {
  ...titlePage,
  title_get: { ...(titlePage.title_get as object), seasons: [showSeason(1), showSeason(2)], title: show, want: showWant },
  want_get: { ...(titlePage.want_get as object), want: { ...(titlePage.want_get as { want: object }).want, title: show }, seasons: [showSeason(1), showSeason(2)] },
};

/** With color off: a caret's clear sides stay clear, the logo keeps its picture, and a frame's number differs from its frame. */
const MARKS = `(() => {
  const caret = (selector) => getComputedStyle(document.querySelector(selector), "::before").borderTopColor;
  const numbers = [...document.querySelectorAll(".strip .frames i > span")];
  const probe = document.createElement("i");
  document.body.append(probe);
  probe.style.color = "Canvas";
  const canvas = getComputedStyle(probe).color;
  return {
    open: caret(".season[open] > summary"),
    closed: caret(".season:not([open]) > summary"),
    logo: getComputedStyle(document.querySelector(".port")).backgroundImage !== "none",
    numbers: numbers.length,
    // On its frame's color, or Canvas on the Canvas backplate Chrome draws unless the text opts out.
    unreadable: numbers
      .filter((span) => {
        const s = getComputedStyle(span);
        return s.color === getComputedStyle(span.parentElement).backgroundColor || (s.color === canvas && s.forcedColorAdjust === "auto");
      })
      .map((span) => span.textContent),
  };
})()`;

// Mutation: drop the forced-colors rules for the caret, `.port` or the frame numbers in style.css.
test("with color off the season markers, the logo and the strip's numbers show", { skip: noChrome }, async () => {
  await mount(App, `/titles/${SHOW_ID}`, showPage);
  const body = document.body.innerHTML;
  const widths = [1440, 390];
  const all = await measureAll<{ open: string; closed: string; logo: boolean; numbers: number; unreadable: string[] }[]>(
    widths.map((width) => ({ body, width, expression: MARKS, whole: true })),
    { colorOff: true },
  );
  const clear = "rgba(0, 0, 0, 0)";
  for (const [at, seen] of all.entries()) {
    const where = `at ${widths[at]}`;
    assert.deepEqual([seen.open, seen.closed], [clear, clear], `${where}: a caret is a triangle, not a bar`);
    assert.equal(seen.logo, true, `${where}: the logo draws`);
    assert.equal(seen.numbers, 4, where);
    assert.deepEqual(seen.unreadable, [], where);
  }
});
