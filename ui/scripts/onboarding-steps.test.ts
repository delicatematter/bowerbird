// pnpm test
// #1853: onboarding names its steps, adds a Media path with the Settings form, adds a Tracker, and shows the download client's state.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, Fragment, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, settle, until, words, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");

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

// The qbittorrent section as settings_get serves it (#2024).
const qbittorrent = field("qbittorrent", "group", {
  fields: [
    field("qbittorrent.category", "text"),
    field("qbittorrent.login", "group", {
      nullable: true,
      fields: [
        field("qbittorrent.login.password", "secret", { required: true, expects: "a Secret's name" }),
        field("qbittorrent.login.username", "text", { required: true }),
      ],
    }),
    field("qbittorrent.url", "text", { nullable: true }),
  ],
});

/** Each download_list answers the next of `states`, then the last again. */
const clientStates = (...states: { client: string; error?: string }[]) => {
  let asked = 0;
  return () => {
    const { client, error = null } = states[Math.min(asked++, states.length - 1)] ?? { client: "off" };
    return { client, error, items: [], total: 0, next_offset: null };
  };
};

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
  settings_get: { fields: [qbittorrent], values: { qbittorrent: { category: "bowerbird", login: null, url: null } }, origins: {} },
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
  assert.deepEqual(steps.map(words), ["Media paths", "Tracker", "Import", "Download client", "First scan"]);
  assert.deepEqual(
    steps.map((step) => step.getAttribute("aria-current")),
    [null, "step", null, null, null],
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

// #2208: nothing has read from it yet, so it is not Ready.
test("a saved Tracker is listed by name with its state", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers("down", [{ id: "lanternhall", item: { script: "lanternhall", site: { url: SCRIPT.url } } }]));
  const row = page.findAll((element) => element.tagName === "TR")[0];
  assert.deepEqual([...(row?.querySelectorAll("td") ?? [])].map(words), ["Lantern Hall", "Not read yet"]);
});

// #2208, mutation: `namesOf`'s `tracker` falling back to the id: the notice reads "Added lanternhall".
test("adding a Tracker says Added and its site's name, though it is not listed yet", async () => {
  const given = { ...answers(), tracker_list: { scripts: [SCRIPT], trackers: [] } };
  const page = await mount(() => createElement(Fragment, null, createElement(Onboarding), createElement(Notice)), "/start?step=tracker", given);
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "lanternhall");
  const secret = page.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")[0] as HTMLInputElement;
  await page.type(secret, "made-up-key");
  await page.click(page.find("Add", "button"));
  assert.equal(words(page.findAll((element) => element.classList.contains("action-notice"))[0] as HTMLElement), "Added Lantern Hall");
});

const head = (page: Page) => words(page.findAll((element) => element.classList.contains("head-summary"))[0] as HTMLElement);
const keys = (page: Page) => page.findAll((element) => element.dataset.key !== undefined).map((element) => element.dataset.key);

// #2024: the download client step.
test("the client step shows the client's state, and Test asks the client again", async () => {
  const given = { ...answers(), download_list: clientStates({ client: "off" }, { client: "refused", error: "qBittorrent refused the login" }) };
  const page = await mount(Onboarding, "/start?step=client", given);
  assert.equal(head(page), "qBittorrent Not set up");
  await page.click(page.find("Test", "button"));
  assert.equal(head(page), "qBittorrent Refused?");
  assert.ok(page.find("About Refused", "button"), "the cause sits behind a help mark");
  assert.equal(calls.filter((call) => call.name === "download_list").length, 2);
});

test("the client step's Next saves the address, and the password as a Secret the setting only names", async () => {
  const page = await mount(Onboarding, "/start?step=client", answers("off"));
  await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), "http://client.example:8080/");
  await page.click(page.find("Edit", "button"));
  await page.type(page.find<HTMLInputElement>("qbittorrent.login.username", "input"), "admin");
  await page.type(page.find<HTMLInputElement>("qbittorrent.login.password", "input"), "made-up-pass");
  await page.click(page.find("Next", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args);
  assert.equal(saved.length, 1);
  assert.deepEqual(saved[0]?.values, {
    "qbittorrent.url": "http://client.example:8080/",
    "qbittorrent.login": { password: "qbittorrent.login.password", username: "admin" },
  });
  assert.deepEqual(saved[0]?.secrets, { "qbittorrent.login.password": "made-up-pass" });
});

test("the client step and Settings > Downloads draw the same fields and the same Test", async () => {
  const step = await mount(Onboarding, "/start?step=client", answers("ready"));
  const stepKeys = keys(step);
  assert.deepEqual(stepKeys, ["qbittorrent.url", "qbittorrent.login"]);
  assert.equal(head(step), "qBittorrent Answering");
  assert.ok(step.find("Test", "button"));
  const settings = await mount(() => createElement(SettingsSubpage, { page: "downloads", user: USER, onChanged: () => {} }), "/settings/downloads", answers("ready"));
  for (const key of stepKeys) assert.ok(keys(settings).includes(key), key);
  assert.equal(head(settings), "qBittorrent Answering");
  assert.ok(settings.find("Test", "button"));
});

// #2205: Skip goes on to the next step; it ends nothing.
test("Skip on the client step sets no client and goes on to the first scan", async () => {
  const page = await mount(Onboarding, "/start?step=client", answers("off"));
  await page.click(page.find("Skip", "button"));
  assert.deepEqual(
    calls.filter((call) => call.name === "onboarding_skip" || call.name === "settings_save").map((call) => call.name),
    [],
  );
  assert.equal(page.address(), "/start?step=scan");
});

const withNotice = () => createElement(Fragment, null, createElement(Onboarding), createElement(Notice));
const notice = (page: Page) => words(page.findAll((element) => element.classList.contains("action-notice"))[0] as HTMLElement);

// #2205, mutation: Skip calling `onboarding_skip` and going home on every step: the address reads "/" and the call is made.
test("Skip on Media paths goes on to the Tracker step and says what stays unset", async () => {
  const page = await mount(withNotice, "/start", answers());
  await page.click(page.find("Skip", "button"));
  assert.equal(page.address(), "/start?step=tracker");
  assert.equal(calls.filter((call) => call.name === "onboarding_skip").length, 0);
  assert.equal(notice(page), "Skipped Media paths · 0 Media paths");
  assert.equal(page.find("Media paths", "A").getAttribute("href"), "/settings/library");
});

// #2205: home sends an unfinished onboarding back, so the page goes home only once `onboarding_get` reads it ended.
// Mutations: `unfinished` ignored on the last step (onboarding_skip called with a Media path saved); going home
// before the re-read (the address reads "/" while the skip is still unread).
test("Skip on the last step ends onboarding: it is marked skipped only while unfinished", async () => {
  for (const unfinished of [true, false]) {
    let skipped = false;
    const given = {
      ...answers(),
      onboarding_get: () => ({ media_paths: unfinished ? 0 : 1, trackers: 0, skipped, unfinished: unfinished && !skipped, metadata: null }),
      onboarding_skip: () => {
        skipped = true;
        return {};
      },
    };
    const page = await mount(withNotice, "/start?step=scan", given);
    const reads = () => calls.filter((call) => call.name === "onboarding_get").length;
    const before = reads();
    await page.click(page.find("Skip", "button"));
    if (unfinished) {
      assert.equal(page.address(), "/start?step=scan", "not home before the re-read");
      const tick = () => act(async () => new Promise((done) => setTimeout(done, 10)));
      await until("an onboarding_get read", () => reads() > before, tick);
      await settle();
    }
    assert.equal(page.address(), "/");
    assert.equal(calls.filter((call) => call.name === "onboarding_skip").length, unfinished ? 1 : 0, `unfinished: ${unfinished}`);
    assert.equal(notice(page), "Skipped First scan");
  }
});

// #2205, mutation: Next only navigating (no settings_save; the leave question opens instead).
test("Next on the client step saves the typed address once and shows the first scan", async () => {
  const page = await mount(withNotice, "/start?step=client", answers("off"));
  await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), "http://client.example:8080/");
  await page.click(page.find("Next", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);
  assert.deepEqual(saved, [{ "qbittorrent.url": "http://client.example:8080/" }]);
  assert.equal(page.address(), "/start?step=scan");
  assert.equal(notice(page), "Saved qBittorrent");
  assert.doesNotMatch(page.text(), /Leave without saving/);
});

// #2205, mutation: the client step's DraftProvider without `onSaved` (its Save bars come back).
test("the client step with an edit has no Save of its own: Next is the one action", async () => {
  const page = await mount(Onboarding, "/start?step=client", answers("off"));
  await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), "http://client.example:8080/");
  const buttons = page.findAll((element) => element.tagName === "BUTTON").map(words);
  assert.ok(!buttons.includes("Save"), buttons.join(", "));
  assert.equal(page.findAll((element) => element.classList.contains("save-bar")).length, 0);
});

// #2205, mutation: Tracker's Next only navigating (no settings_save).
test("Next on the Tracker step adds the Tracker filled in, then goes on", async () => {
  const page = await mount(withNotice, "/start?step=tracker", answers());
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "lanternhall");
  const secret = page.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")[0] as HTMLInputElement;
  await page.type(secret, "made-up-key");
  await page.click(page.find("Next", "button"));
  assert.equal(calls.filter((call) => call.name === "settings_save").length, 1);
  assert.equal(page.address(), "/start?step=import");
  assert.equal(notice(page), "Added Lantern Hall");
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
    ["client", "Next"],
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
