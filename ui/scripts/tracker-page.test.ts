// node --test scripts/
// #1862: a Tracker's page tests it on a click only, reads the list's state word, and draws its access rows as fixed names.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { ConfigSchemaOutput, Field, ListedTracker, TrackerListOutput } from "../src/types.ts";
import { calls, done, load, mount, refusal, settle, words, type Answers, type Page } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const SCHEMA: ConfigSchemaOutput = {
  fields: {
    tracker: [
      field("site", "group", {
        required: true,
        fields: [
          field("site.url", "text", { required: true }),
          field("site.access", "map", { expects: "keys and values", item: field("", "secret", { expects: "a Secret's name" }) }),
        ],
      }),
    ],
  },
  kinds: {},
} as unknown as ConfigSchemaOutput;

const SCRIPT = {
  id: "quietarchive",
  name: "Quiet Archive",
  origin: "builtin",
  access: ["username", "password"],
  sign_in: [],
  url: "https://quietarchive.example/",
  rate_limit: { calls: "10/m", burst: 5 },
} as const;
const ACCESS = { username: "tracker.quietarchive.site.access.username", password: "tracker.quietarchive.site.access.password" };
const tracker = (standing: ListedTracker["standing"]): ListedTracker => ({
  id: "quietarchive",
  name: "Quiet Archive",
  rate_limit: SCRIPT.rate_limit,
  seeding: { managed: false },
  standing,
});

/** One saved Tracker; `standing` is read at each `tracker_list` call, so a test can move it. */
function answers(state: { standing: ListedTracker["standing"]; on?: boolean; access?: Record<string, string> }): Answers {
  return {
    tracker_list: (): TrackerListOutput => ({ scripts: [SCRIPT], trackers: [tracker(state.standing)] }),
    config_list: ({ kind }: Record<string, unknown>) => ({
      kinds: [
        {
          kind,
          folder: `${kind}s`,
          items:
            kind === "tracker"
              ? [{ id: "quietarchive", errors: [], item: { script: "quietarchive", site: { url: SCRIPT.url, on: state.on ?? true, access: state.access ?? ACCESS } } }]
              : [],
        },
      ],
    }),
    config_schema: SCHEMA,
    feed_list: { feeds: [] },
    media_path_list: { media_paths: [], tags: [] },
    secret_list: { secrets: [] },
    // Four Listings, one dropped by the Contract check: Test counts the three Releases.
    indexer_test: { dropped: { missing_field: 1 }, listings: [{}, {}, {}, {}], releases: [{}, {}, {}] },
  };
}

const page = (given: Answers) => mount(() => createElement(TrackerPage, { id: "quietarchive" }), "/settings/trackers/quietarchive", given);
const tests = () => calls.filter((call) => call.name === "indexer_test");
const head = (shown: Page) =>
  shown
    .findAll((element) => element.matches(".page-head > .head-summary, .page-head > .head-actions"))
    .map((element) => words(element as HTMLElement))
    .join(" ");

/** Lets the Live re-read come: it waits 150 ms after a change (`rereader`), so this waits on the read, not a time. */
async function reread(name: string, before: number, signal: AbortSignal) {
  while (!signal.aborted && calls.filter((call) => call.name === name).length === before) {
    await act(async () => new Promise((tick) => setTimeout(tick, 10)));
  }
  await settle();
}

test("opening the page calls no site; Test calls it once for one Feed page and shows the Releases it found", async () => {
  const shown = await page(answers({ standing: "none" }));
  assert.deepEqual(tests(), [], "a page open spends no call");
  await shown.click(shown.find("Test Quiet Archive", "button"));
  assert.deepEqual(tests(), [{ name: "indexer_test", args: { indexer_id: "quietarchive", feed: true } }]);
  assert.match(head(shown), /3 releases/);
});

test("a Test the site refuses reads Failed, its message behind the question mark", async () => {
  const given = { ...answers({ standing: "none" }), indexer_test: () => refusal("forbidden", "the key was refused", 403) };
  const shown = await page(given);
  await shown.click(shown.find("Test Quiet Archive", "button"));
  assert.match(head(shown), /Failed/);
  assert.doesNotMatch(head(shown), /releases/);
  const tip = shown.find("About Failed", "button").getAttribute("aria-describedby") ?? "";
  assert.equal(document.getElementById(tip)?.textContent, "the key was refused");
  assert.equal(tests().length, 1);
});

test("an off Tracker and one with unsaved edits are not tested", async () => {
  const off = await page(answers({ standing: "none", on: false }));
  assert.equal(off.find<HTMLButtonElement>("Test Quiet Archive", "button").disabled, true);
  const edited = await page(answers({ standing: "none" }));
  await edited.type(edited.find<HTMLInputElement>("site.url", "input"), "https://quietarchive.example/other/");
  assert.equal(edited.find<HTMLButtonElement>("Test Quiet Archive", "button").disabled, true);
});

test("the list and the page read one state word, and a poll's Nudge moves the open list's word", { timeout: 30_000 }, async (t) => {
  const state = { standing: "none" as ListedTracker["standing"] };
  const given = answers(state);
  const list = await mount(Trackers, "/settings/trackers", given);
  const word = () => words(list.findAll((element) => element.dataset.label === "State")[0] as HTMLElement);
  assert.equal(word(), "Ready");
  state.standing = "working";
  const before = calls.filter((call) => call.name === "tracker_list").length;
  await act(async () => emit({ kind: "nudge", nudge: { name: "feed", indexer_id: "quietarchive" } }));
  await reread("tracker_list", before, t.signal);
  assert.equal(word(), "Working");
  const shown = await page(given);
  assert.match(head(shown), /^Working/);
});

test("access names are the script's, as text, each on one row with its one Secret field", async () => {
  const shown = await page(answers({ standing: "none", access: { ...ACCESS, spare: "tracker.quietarchive.site.access.spare" } }));
  const rows = shown.findAll((element) => element.classList.contains("access-row"));
  assert.deepEqual(rows.map((row) => row.querySelector("code")?.textContent), ["username", "password", "spare"]);
  for (const row of rows) assert.equal(row.querySelectorAll("input:not([type=password])").length, 0, "no name box");
  assert.equal(shown.findAll((element) => element.tagName === "BUTTON" && /^Add key/.test(words(element))).length, 0);
  // Only a name the script does not give can go.
  const removes = rows.map((row) => row.querySelectorAll('button[aria-label^="Remove site.access."]').length);
  assert.deepEqual(removes, [0, 0, 1]);
});
