// node --test scripts/
// #1853: onboarding names its steps, adds a Media path with the Settings form, adds a Tracker, and shows the download client's state.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", description: null, ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };

const SCRIPT = { id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: ["api_key"], sign_in: [], url: "https://lanternhall.example/", rate_limit: { calls: "10/m", burst: 5 } };

const mediaPathField = field("media_paths", "list", {
  item: field("", "group", {
    fields: [
      field("id", "text", { description: "Its name." }),
      field("path", "text", { description: "Where it is on disk." }),
      field("placement", "list", { description: "What it takes." }),
      field("storage", "group", { fields: [field("storage.filesystem", "choice", { description: "The filesystem." })] }),
    ],
  }),
});

const answers = (client = "down", trackers: { id: string; item: unknown }[] = []): Answers => ({
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  config_list: ({ kind }) =>
    kind === "tracker"
      ? { kinds: [{ kind: "tracker", folder: "trackers", items: trackers.map((t) => ({ ...t, errors: [] })) }] }
      : { kinds: [{ kind: "library", folder: "library", items: [] }] },
  config_schema: {
    fields: {
      library: [mediaPathField],
      tracker: [
        field("script", "text"),
        field("site", "group", {
          required: true,
          fields: [
            field("site.url", "text", { required: true, description: "The site's address." }),
            field("site.access", "map", { description: "Its Secrets.", item: field("", "secret") }),
          ],
        }),
      ],
    },
    kinds: {},
  },
  settings_get: { fields: [], values: {}, origins: {} },
  secret_list: { secrets: [] },
  tracker_list: { scripts: [SCRIPT], trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: SCRIPT.rate_limit, seeding: { managed: false }, standing: "none" }] },
  feed_list: { feeds: [] },
  settings_save: SAVED,
  schedule_list: {
    schedules: [{ description: "", id: "schedule_1", name: "library_scan", next_run_at: null, on: false, running_since: null, runs: [], when: "6h" }],
  },
  download_list: { client, items: [], total: 0, offset: 0, limit: 100 },
});

const dialogKeys = () => [...document.body.querySelectorAll<HTMLElement>("[role=dialog] [data-key]")].map((element) => element.dataset.key);

test("the step line names every step and marks the one open", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers());
  const steps = page.findAll((element) => element.tagName === "LI" && element.closest(".onboarding-steps") !== null);
  assert.deepEqual(steps.map(words), ["Media paths", "Tracker", "Import", "First scan"]);
  assert.deepEqual(
    steps.map((step) => step.getAttribute("aria-current")),
    [null, "step", null, null],
  );
});

test("onboarding and Settings > Library add a Media path with the same form", async () => {
  const start = await mount(Onboarding, "/start", answers());
  await start.click(start.find("Add Media path", "button"));
  const onboarding = dialogKeys();
  const settings = await mount(() => createElement(SettingsSubpage, { page: "library", user: USER, onChanged: () => {} }), "/settings/library", answers());
  await settings.click(settings.find("Add Media path", "button"));
  assert.deepEqual(onboarding, ["id", "path", "placement", "storage.filesystem"]);
  assert.deepEqual(dialogKeys(), onboarding);
});

test("the Tracker step picks a site, takes its Secret and saves the Tracker", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers());
  assert.equal(page.find("Add", "button").hasAttribute("disabled"), true);
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "lanternhall");
  const secret = page.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")[0] as HTMLInputElement;
  await page.type(secret, "made-up-key");
  await page.click(page.find("Add", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args);
  assert.equal(saved.length, 1);
  assert.deepEqual((saved[0]?.config as { kind: string; id: string }[]).map(({ kind, id }) => [kind, id]), [["tracker", "lanternhall"]]);
  assert.deepEqual(Object.values(saved[0]?.secrets as Record<string, string>), ["made-up-key"]);
});

test("a saved Tracker is listed by name with its state", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers("down", [{ id: "lanternhall", item: { script: "lanternhall", site: { url: SCRIPT.url } } }]));
  const row = page.findAll((element) => element.tagName === "TR")[0];
  assert.deepEqual([...(row?.querySelectorAll("td") ?? [])].map(words), ["Lantern Hall", "Ready"]);
});

test("the last step says the download client does not answer and links to Downloads", async () => {
  const down = await mount(Onboarding, "/start?step=scan", answers("down"));
  const line = down.findAll((element) => element.className === "onboarding-client")[0] as HTMLElement;
  assert.equal(words(line), "qBittorrent Not answering");
  assert.equal(down.find("qBittorrent", "A").getAttribute("href"), "/settings/downloads");
  const ready = await mount(Onboarding, "/start?step=scan", answers("ready"));
  assert.equal(words(ready.findAll((element) => element.className === "onboarding-client")[0] as HTMLElement), "qBittorrent Answering");
});

// #2012: a help mark sits on the line of what it explains, as on every form.
test("the Media paths step's help mark sits in its heading, and no mark stands alone", async () => {
  const page = await mount(Onboarding, "/start", answers());
  const marks = page.findAll((element) => element.classList.contains("help-mark"));
  assert.deepEqual(
    marks.map((mark) => mark.getAttribute("aria-label")),
    ["About Media path order"],
  );
  assert.equal(marks[0]?.closest("h1")?.textContent, "Media paths?");
});

test("Skip is a button beside each step's own Next or Done", async () => {
  for (const [step, next] of [
    ["paths", "Next"],
    ["tracker", "Next"],
    ["scan", "Done"],
  ]) {
    const page = await mount(Onboarding, `/start?step=${step}`, answers());
    const row = page.find(next, "button").parentElement;
    assert.deepEqual(
      [...(row?.children ?? [])].map((button) => [button.tagName, words(button), button.className]),
      [
        ["BUTTON", next, "primary"],
        ["BUTTON", "Skip", ""],
      ],
      step,
    );
  }
});
