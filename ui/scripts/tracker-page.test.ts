// pnpm test
// #1862: a Tracker's page tests it on a click only, reads the list's state word, and draws its access rows as fixed names.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, Fragment, type ComponentType } from "react";
import type { ConfigSchemaOutput, Field, ListedTracker, TrackerListOutput } from "../src/types.ts";
import { calls, done, load, mount, refusal, settle, until, words, type Answers, type Page } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");
const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");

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
      field("searching", "group", { fields: [field("searching.used_for", "list"), field("searching.preferred_for", "list")] }),
    ],
  },
  kinds: {},
} as unknown as ConfigSchemaOutput;

const ADAPTER = {
  id: "quietarchive",
  name: "Quiet Archive",
  origin: "builtin",
  access: ["username", "password"],
  sign_in: [],
  url: "https://quietarchive.example/",
  rate_limit: { calls: "10/m", burst: 5 },
  used_for: ["show"],
} as const;
const ACCESS = { username: "tracker.quietarchive.site.access.username", password: "tracker.quietarchive.site.access.password" };
const tracker = (standing: ListedTracker["standing"]): ListedTracker => ({
  id: "quietarchive",
  name: "Quiet Archive",
  rate_limit: ADAPTER.rate_limit,
  seeding: { managed: false },
  standing,
});

const FEED = { worked_at: "2026-12-13T04:00:00Z", dropped: {}, error: null, failing: null, gap_open: false, gap_opened_at: null, has_feed: true, matched: 0, polled_at: "2026-12-13T04:00:00Z", seen: 3, unanswered_since: null };

/** One saved Tracker; `standing` is read at each `tracker_list` call, so a test can move it. */
function answers(state: { standing: ListedTracker["standing"]; on?: boolean; access?: Record<string, string>; polled?: boolean; feed?: Record<string, unknown> }): Answers {
  return {
    tracker_list: (): TrackerListOutput => ({ trackers: [tracker(state.standing)] }),
    adapter_list: { adapters: [ADAPTER] },
    config_list: ({ kind }: Record<string, unknown>) => ({
      kinds: [
        {
          kind,
          folder: `${kind}s`,
          items:
            kind === "tracker"
              ? [{ id: "quietarchive", errors: [], item: { adapter: "quietarchive", site: { url: ADAPTER.url, on: state.on ?? true, access: state.access ?? ACCESS } } }]
              : [],
        },
      ],
    }),
    config_schema: SCHEMA,
    feed_list: { feeds: state.polled ? [{ ...FEED, ...state.feed, indexer_id: "quietarchive" }] : [] },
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
async function reread(name: string, before: number) {
  const tick = () => act(async () => new Promise((done) => setTimeout(done, 10)));
  await until(`a \`${name}\` read`, () => calls.filter((call) => call.name === name).length > before, tick);
  await settle();
}

test("opening the page calls no site; Test calls it once for one Feed page and shows the Releases it found", async () => {
  const shown = await page(answers({ standing: "none" }));
  assert.deepEqual(tests(), [], "a page open spends no call");
  await shown.click(shown.find("Test Quiet Archive", "button"));
  assert.deepEqual(tests(), [{ name: "indexer_test", args: { indexer_id: "quietarchive", feed: true } }]);
  assert.match(head(shown), /3 Releases/);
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

test("the list and the page read one state word, and a poll's Nudge moves the open list's word", async () => {
  const state = { standing: "none" as ListedTracker["standing"], polled: true };
  const given = answers(state);
  const list = await mount(Trackers, "/settings/trackers", given);
  const word = () => words(list.findAll((element) => element.dataset.label === "State")[0] as HTMLElement);
  assert.equal(word(), "Ready");
  state.standing = "working";
  const before = calls.filter((call) => call.name === "tracker_list").length;
  await act(async () => emit({ kind: "nudge", nudge: { name: "feed", indexer_id: "quietarchive" } }));
  await reread("tracker_list", before);
  assert.equal(word(), "Working");
  const shown = await page(given);
  assert.match(head(shown), /^Working/);
});

test("access names are the Adapter's, as text, each on one row with its one Secret field", async () => {
  const shown = await page(answers({ standing: "none", access: { ...ACCESS, spare: "tracker.quietarchive.site.access.spare" } }));
  const rows = shown.findAll((element) => element.classList.contains("access-row"));
  assert.deepEqual(rows.map((row) => row.querySelector("code")?.textContent), ["username", "password", "spare"]);
  for (const row of rows) assert.equal(row.querySelectorAll("input:not([type=password])").length, 0, "no name box");
  assert.equal(shown.findAll((element) => element.tagName === "BUTTON" && /^Add key/.test(words(element))).length, 0);
  // Only a name the Adapter does not give can go.
  const removes = rows.map((row) => row.querySelectorAll('button[aria-label^="Remove site.access."]').length);
  assert.deepEqual(removes, [0, 0, 1]);
});

// #2208, mutation: `trackerState` without its `unread` step: both read Ready.
test("a Tracker nothing has read from yet reads Not read yet, never Ready, on the list and its page", async () => {
  const given = answers({ standing: "none" });
  const list = await mount(Trackers, "/settings/trackers", given);
  assert.equal(words(list.findAll((element) => element.dataset.label === "State")[0] as HTMLElement), "Not read yet");
  assert.match(head(await page(given)), /^Not read yet/);
});

// #2237, mutation: `trackerState` reading `polled_at` for `worked_at`: this reads Not read yet.
test("a Tracker with no Feed and no Site session reads Ready once a search answered, on the list and its page", async () => {
  const given = answers({ standing: "none", polled: true, feed: { has_feed: false, polled_at: null } });
  const list = await mount(Trackers, "/settings/trackers", given);
  assert.equal(words(list.findAll((element) => element.dataset.label === "State")[0] as HTMLElement), "Ready");
  assert.match(head(await page(given)), /^Ready/);
});

const ruleField = (shown: Page, key: string) => words(shown.findAll((element) => element.dataset.key === key)[0] as HTMLElement);

// #2208, mutation: `RuleRows` dropping `empty`: used_for reads None.
test("an empty used_for reads what the Tracker is searched for; an empty preferred_for reads None", async () => {
  const shown = await page(answers({ standing: "none" }));
  assert.match(ruleField(shown, "searching.used_for"), /Shows/);
  assert.doesNotMatch(ruleField(shown, "searching.used_for"), /None/);
  assert.match(ruleField(shown, "searching.preferred_for"), /None/);
});

const noTracker = (given: Answers): Answers => ({
  ...given,
  adapter_list: { adapters: [ADAPTER] }, tracker_list: { trackers: [] },
  config_list: ({ kind }: Record<string, unknown>) => ({ kinds: [{ kind, folder: `${kind}s`, items: [] }] }),
});

// #2208, mutation: Trackers drawing nothing with no Tracker saved.
test("Settings > Trackers with no Tracker reads No Trackers", async () => {
  const list = await mount(Trackers, "/settings/trackers", noTracker(answers({ standing: "none" })));
  assert.match(list.text(), /No Trackers/);
});

// #2208, mutation: the add page's submit back to "Save": the notice reads "Saved Quiet Archive".
test("the add page says Added and the site's name", async () => {
  const given = { ...noTracker(answers({ standing: "none" })), settings_save: { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] } };
  const shown = await mount(() => createElement(Fragment, null, createElement(TrackerPage, { id: "new" }), createElement(Notice)), "/settings/trackers/new", given);
  await shown.choose(shown.find<HTMLSelectElement>("Site", "select"), "quietarchive");
  for (const secret of shown.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")) {
    await shown.type(secret as HTMLInputElement, "made-up");
  }
  await shown.click(shown.findAll((element) => element.tagName === "BUTTON" && words(element) === "Add")[0] as HTMLElement);
  assert.equal(words(shown.findAll((element) => element.classList.contains("action-notice"))[0] as HTMLElement), "Added Quiet Archive");
});

// #2618, mutation: the Feed column's "Not read yet" put back as "Never": this reads Never.
test("a Feed never read reads Not read yet in the Trackers list, as Activity says it", async () => {
  const list = await mount(Trackers, "/settings/trackers", answers({ standing: "none", polled: true, feed: { polled_at: null } }));
  const [cell] = list.findAll((element) => element.dataset.label === "Feed");
  assert.equal(words(cell as HTMLElement), "Not read yet");
});
