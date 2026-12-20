// pnpm test
// #1853: onboarding names its steps, adds a Media path with the Settings form, adds a Tracker, and shows the download client's state.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { act, createElement, Fragment, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, refusal, settle, stepped, stopped, until, words, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: null, ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };

const ADAPTER = { id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: ["api_key"], sign_in: [], url: "https://lanternhall.example/", rate_limit: { calls: "10/m", burst: 5 } };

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
        field("adapter", "text"),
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
  adapter_list: { adapters: [ADAPTER] }, tracker_list: { trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: ADAPTER.rate_limit, seeding: { managed: false }, standing: "none" }] },
  feed_list: { feeds: [] },
  settings_save: SAVED,
  schedule_list: {
    schedules: [{ description: "", id: "schedule_1", name: "library_scan", next_run_at: null, on: false, running_since: null, runs: [], when: "6h" }],
  },
  download_list: { client, items: [], total: 0, offset: 0, limit: 100 },
  token_list: { tokens: [], mcp_url: null },
});

test("the step line names every step and marks the one open", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers());
  const steps = page.findAll((element) => element.tagName === "LI" && element.closest(".onboarding-steps") !== null);
  assert.deepEqual(
    steps.map((step) => words(step.querySelector("a") as HTMLElement)),
    ["Media paths", "Tracker", "Import", "Download client", "First scan", "Agent"],
  );
  assert.deepEqual(
    steps.map((step) => step.getAttribute("aria-current")),
    [null, "step", null, null, null, null],
  );
});

test("the Tracker step picks a site, takes its Secret and Next saves the Tracker", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers());
  // #2024, #2605: Next is the one way to commit, picked or not. Mutation: SaveCancel drawn again.
  const formButtons = () => page.findAll((element) => element.tagName === "BUTTON" && element.closest(".tracker-step") !== null).map(words).filter((word) => word !== "?");
  assert.deepEqual(formButtons(), []);
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "lanternhall");
  assert.deepEqual(formButtons(), []);
  const secret = page.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")[0] as HTMLInputElement;
  await page.type(secret, "made-up-key");
  await page.click(page.find("Next", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args);
  assert.equal(saved.length, 1);
  assert.deepEqual((saved[0]?.config as { kind: string; id: string }[]).map(({ kind, id }) => [kind, id]), [["tracker", "lanternhall"]]);
  assert.deepEqual(Object.values(saved[0]?.secrets as Record<string, string>), ["made-up-key"]);
});

// #2208: nothing has read from it yet, so it is not Ready.
test("a saved Tracker is listed by name with its state", async () => {
  const page = await mount(Onboarding, "/start?step=tracker", answers("down", [{ id: "lanternhall", item: { adapter: "lanternhall", site: { url: ADAPTER.url } } }]));
  const row = page.findAll((element) => element.tagName === "TR")[0];
  assert.deepEqual([...(row?.querySelectorAll("td") ?? [])].slice(0, 2).map(words), ["Lantern Hall", "Not read yet"]);
});

// #2024. Mutations: the row without its Test or Remove; Remove saving without the confirm.
test("a saved Tracker's row offers Test, which reads its Feed, and Remove, which asks first", async () => {
  const saved = [{ id: "lanternhall", item: { adapter: "lanternhall", site: { url: ADAPTER.url } } }];
  const given = { ...answers("down", saved), indexer_test: { releases: [{}, {}] } };
  const page = await mount(Onboarding, "/start?step=tracker", given);
  await page.click(page.find("Test Lantern Hall", "button"));
  assert.deepEqual(
    calls.filter((call) => call.name === "indexer_test").map((call) => call.args),
    [{ indexer_id: "lanternhall", feed: true }],
  );
  await page.click(page.find("Remove Lantern Hall", "button"));
  assert.equal(calls.filter((call) => call.name === "settings_save").length, 0, "asks before it removes");
  await page.click(page.find("Remove", "button"));
  const removed = calls.filter((call) => call.name === "settings_save").map((call) => call.args.config);
  assert.deepEqual(removed, [[{ kind: "tracker", id: "lanternhall", item: null }]]);
});

// #2208, mutation: `namesOf`'s `tracker` falling back to the id: the notice reads "Added lanternhall".
test("adding a Tracker says Added and its site's name, though it is not listed yet", async () => {
  const given = { ...answers(), adapter_list: { adapters: [ADAPTER] }, tracker_list: { trackers: [] } };
  const page = await mount(() => createElement(Fragment, null, createElement(Onboarding), createElement(Notice)), "/start?step=tracker", given);
  await page.choose(page.find<HTMLSelectElement>("Site", "select"), "lanternhall");
  const secret = page.findAll((element) => element.tagName === "INPUT" && (element as HTMLInputElement).type === "password")[0] as HTMLInputElement;
  await page.type(secret, "made-up-key");
  await page.click(page.find("Next", "button"));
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
  // One read for the head and the step line together, one for the Test.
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

const PROFILES = { profiles: [], new_want_profile_id: "hd", new_want_users: {}, titles: {} };
const IMPORT_IDLE = { counts: {}, error: null, finished_at: null, outside: [], running: false, skipped: [], started_at: null };
const withNotice = () => createElement(Fragment, null, createElement(Onboarding), createElement(Notice));
const notice = (page: Page) => words(page.findAll((element) => element.classList.contains("action-notice"))[0] as HTMLElement);

// #2024: onboarding needs a Media path. Mutation: `Paths` drawing a Skip again.
test("the Media paths step has no Skip, and Next waits for a Media path", async () => {
  const page = await mount(withNotice, "/start", answers());
  const buttons = page.findAll((element) => element.tagName === "BUTTON" && element.closest(".actions") !== null).map(words);
  assert.deepEqual(buttons, ["Next"]);
  assert.equal(page.find("Next", "button").hasAttribute("disabled"), true);
});

// #2024: `onboarding_skip` is refused with no Media path; the last step shows why and stays.
test("Skip on the last step with no Media path shows the refusal and stays", async () => {
  const given = {
    ...answers(),
    onboarding_get: { media_paths: 0, trackers: 0, skipped: false, unfinished: true, metadata: null },
    onboarding_skip: () => refusal("conflict", "the Library has no Media path", 409),
  };
  const page = await mount(withNotice, "/start?step=agent", given);
  await page.click(page.find("Skip", "button"));
  assert.match(page.text(), /the Library has no Media path/i);
  assert.equal(page.address(), "/start?step=agent");
});

const ONBOARDING = { media_paths: 1, trackers: 0, skipped: false, unfinished: false, metadata: null };
const scanCalls = () => calls.filter((call) => call.name.startsWith("schedule_") && call.name !== "schedule_list").map((call) => call.name);

// #2432: home sends an onboarding with no Media path back to step 1, so Done on the last step says why and stays.
// Mutation: AgentStep ignoring `pathless` (the page goes to "/").
test("Done on the last step with no Media path links to the Media paths step and stays", async () => {
  const given = { ...answers(), onboarding_get: { ...ONBOARDING, media_paths: 0, unfinished: true } };
  const page = await mount(Onboarding, "/start?step=agent", given);
  await page.click(page.find("Done", "button"));
  assert.equal(page.address(), "/start?step=agent");
  const alert = page.findAll((element) => element.getAttribute("role") === "alert");
  assert.deepEqual(alert.map(words), ["No Media path"]);
  await page.click(alert[0]?.querySelector("a") as HTMLElement);
  assert.equal(page.address(), "/start?step=paths");
});

// #2432, #2351, #2634. Mutations: FirstScan's Next going home (the address reads "/"); Next starting a scan (schedule_run is called).
test("Next on First scan times the scan and goes on to the Agent step, starting no scan of its own", async () => {
  const page = await mount(Onboarding, "/start?step=scan", { ...answers(), onboarding_get: ONBOARDING, schedule_set: {}, schedule_run: {} });
  await page.click(page.find("Next", "button"));
  assert.deepEqual(scanCalls(), ["schedule_set"]);
  assert.equal(page.address(), "/start?step=agent");
});

const scanned = (media_paths: unknown[]) => ({ held: { bytes: 5, files: 2, titles: 1 }, media_paths, tags: [] });
const FOLDER = { media_path_id: "films", path: "/media/films", scanning: false, held: { bytes: 5, files: 2, titles: 1 }, last_scan: { at: "2026-01-01T00:00:00Z", adopted: 1, known: 0, unmatched: 1, gone: 0 } };

// #2634. Mutations: the Now switch back (it is a control that does nothing: the scan ran when the Media path was saved); the step not reading media_path_list.
test("First scan has no switch that does nothing: it shows the scan its Media paths started", async () => {
  const running = await mount(Onboarding, "/start?step=scan", { ...answers(), onboarding_get: ONBOARDING, media_path_list: scanned([{ ...FOLDER, scanning: true, last_scan: null }]) });
  assert.deepEqual(running.findAll((element) => element.getAttribute("role") === "switch").length, 0);
  assert.ok(running.find("Running", "button"));
  const found = await mount(Onboarding, "/start?step=scan", { ...answers(), onboarding_get: ONBOARDING, media_path_list: scanned([FOLDER]) });
  assert.match(found.text(), /2 files/);
  assert.match(found.text(), /scanned/);
});

// #2351. Mutation: `pathless` always true (the page stays).
test("Done on the Agent step with a Media path goes home, with no Token too", async () => {
  const page = await mount(Onboarding, "/start?step=agent", { ...answers(), onboarding_get: ONBOARDING });
  await page.click(page.find("Done", "button"));
  assert.equal(page.address(), "/");
  assert.equal(page.findAll((element) => element.getAttribute("role") === "alert").length, 0);
});

const marks = (page: Page) =>
  page.findAll((element) => element.tagName === "LI" && element.closest(".onboarding-steps") !== null).map((step) => [words(step), step.dataset.mark ?? null]);

// #2024. Mutations: `stepMark` ignoring `done` (Media paths reads Skipped); marking every unset step Skipped (the client, after the open step, reads Skipped).
test("the step line marks a step with its setting Done and one passed without it Skipped", async () => {
  const settings = { fields: [qbittorrent], values: { qbittorrent: { category: "bowerbird", login: null, url: null } }, origins: {} };
  const page = await mount(Onboarding, "/start?step=import", { ...answers("off"), onboarding_get: ONBOARDING, settings_get: settings });
  assert.deepEqual(marks(page), [
    ["Media paths Done", "done"],
    ["Tracker Skipped", "skipped"],
    ["Import", null],
    ["Download client", null],
    ["First scan", null],
    ["Agent", null],
  ]);
  const set = { ...settings, values: { qbittorrent: { ...settings.values.qbittorrent, url: "http://client.example:8080/" } } };
  const later = await mount(Onboarding, "/start?step=tracker", { ...answers("ready"), onboarding_get: ONBOARDING, settings_get: set });
  assert.deepEqual(marks(later), [
    ["Media paths Done", "done"],
    ["Tracker", null],
    ["Import", null],
    ["Download client Done", "done"],
    ["First scan", null],
    ["Agent", null],
  ]);
  // The scan is the Media paths' own: Done once one has been scanned, never by a Schedule's run.
  // Mutation: a Media path with no scan yet reading Done.
  const unread = await mount(Onboarding, "/start?step=client", { ...answers(), onboarding_get: ONBOARDING, media_path_list: scanned([{ ...FOLDER, last_scan: null }]) });
  assert.deepEqual(marks(unread)[4], ["First scan", null]);
  const read = await mount(Onboarding, "/start?step=client", { ...answers(), onboarding_get: ONBOARDING, media_path_list: scanned([FOLDER]) });
  assert.deepEqual(marks(read)[4], ["First scan Done", "done"]);
  // Mutation: a failed import run counting (the refused import reads Done).
  const finished = { counts: {}, error: null, finished_at: "2026-01-01T00:00:00Z", outside: [], running: false, skipped: [], started_at: "2026-01-01T00:00:00Z" };
  const imported = await mount(Onboarding, "/start?step=client", { ...answers(), onboarding_get: ONBOARDING, import_get: finished });
  assert.deepEqual(marks(imported)[2], ["Import Done", "done"]);
  const refused = { ...finished, error: { kind: "unavailable", message: "Radarr refused the API key" } };
  const failed = await mount(Onboarding, "/start?step=client", { ...answers(), onboarding_get: ONBOARDING, import_get: refused });
  assert.deepEqual(marks(failed)[2], ["Import Skipped", "skipped"]);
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
    const page = await mount(withNotice, "/start?step=agent", given);
    const reads = () => calls.filter((call) => call.name === "onboarding_get").length;
    const before = reads();
    await page.click(page.find("Skip", "button"));
    if (unfinished) {
      assert.equal(page.address(), "/start?step=agent", "not home before the re-read");
      const tick = () => act(async () => new Promise((done) => setTimeout(done, 10)));
      await until("an onboarding_get read", () => reads() > before, tick);
      await settle();
    }
    assert.equal(page.address(), "/");
    assert.equal(calls.filter((call) => call.name === "onboarding_skip").length, unfinished ? 1 : 0, `unfinished: ${unfinished}`);
    assert.equal(notice(page), "Skipped Agent · 0 Tokens");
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

// The Media paths step has no Skip (#2024).
test("Skip is a button beside each step's own Next or Done", async () => {
  for (const [step, next] of [
    ["tracker", "Next"],
    ["client", "Next"],
    ["scan", "Next"],
    ["agent", "Done"],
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

// #2427: Test answers for the address in the field, never for a saved one behind it.
const TYPED = "http://client.example:8080/";
/** The client answers once the typed address is saved, and is not set up before. */
const clientAtSaved = (): Answers => {
  let url: unknown = null;
  return {
    ...answers(),
    settings_save: (args) => ((url = (args.values as Record<string, unknown>)["qbittorrent.url"] ?? url), SAVED),
    download_list: () => ({ client: url ? "ready" : "off", error: null, items: [], total: 0, next_offset: null }),
  };
};
const settingsDownloads = () =>
  createElement(Fragment, null, createElement(SettingsSubpage, { page: "downloads", user: USER, onChanged: () => {} }), createElement(Notice));
const testButton = (page: Page) => page.find<HTMLButtonElement>("Test", "button");

// Mutation: ClientHead's Test without its save first (the notice reads Not set up, no settings_save).
test("on the client step, Test saves the typed address, then answers for it and stays", async () => {
  const page = await mount(withNotice, "/start?step=client", clientAtSaved());
  await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), TYPED);
  const before = calls.length;
  await page.click(testButton(page));
  const asked = calls.slice(before).filter((call) => call.name === "settings_save" || call.name === "download_list");
  assert.deepEqual(
    asked.map((call) => call.name),
    ["settings_save", "download_list"],
  );
  assert.deepEqual(asked[0]?.args.values, { "qbittorrent.url": TYPED });
  assert.equal(notice(page), "Tested qBittorrent · Answering");
  assert.equal(head(page), "qBittorrent Answering");
  assert.equal(page.address(), "/start?step=client");
});

// Mutation: ClientHead's Test never disabled (it stays enabled with the edit).
test("on Settings > Downloads, Test is disabled while the address holds an unsaved edit", async () => {
  const page = await mount(settingsDownloads, "/settings/downloads", clientAtSaved());
  const url = () => page.find<HTMLInputElement>("qbittorrent.url", "input");
  await page.type(url(), TYPED);
  assert.equal(testButton(page).disabled, true, "with the edit");
  await page.click(page.find("Cancel", "button"));
  assert.equal(testButton(page).disabled, false, "after Cancel");
  await page.type(url(), TYPED);
  await page.click(page.find("Save", "button"));
  assert.equal(testButton(page).disabled, false, "after Save");
  await page.click(testButton(page));
  assert.equal(notice(page), "Tested qBittorrent · Answering");
});


// #2497: a save re-reads `download_list`, the client's Test; the step line reads Done only when it answers.
const UNANSWERED = "http://client.example:1/";
/** The client answers on `TYPED` only, once it is saved. */
const clientAnswersOn = (): Answers => {
  let url: unknown = null;
  return {
    ...answers(),
    onboarding_get: ONBOARDING,
    settings_save: (args) => ((url = (args.values as Record<string, unknown>)["qbittorrent.url"] ?? url), SAVED),
    download_list: () => ({ client: url === TYPED ? "ready" : url ? "down" : "off", error: null, items: [], total: 0, next_offset: null }),
  };
};
/** Clicks `button` with the clock stepped past the re-read a save starts. */
const saveAndReread = async (page: Page, button: HTMLElement) => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(page.click(button));
    mock.timers.tick(1000);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  await settle();
};

// Mutations: `rereadsDownloadList` ignoring `reload` (the step line keeps Skipped); Done from a set address (Not
// answering reads Done).
test("Next on the client step saves, and the step line reads Done only when the client answers", async () => {
  for (const [typed, mark] of [
    [UNANSWERED, ["Download client Not answering", "down"]],
    [TYPED, ["Download client Done", "done"]],
  ] as const) {
    const page = await mount(Onboarding, "/start?step=client", clientAnswersOn());
    await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), typed);
    await saveAndReread(page, page.find("Next", "button"));
    assert.equal(page.address(), "/start?step=scan", "a client that does not answer does not hold the person back");
    assert.deepEqual(marks(page)[3], mark, typed);
  }
});

// Mutation: `rereadsDownloadList` ignoring `reload` (the head keeps Not set up until a Test).
test("on Settings > Downloads, a saved address is tested at once and its state shows above the fields", async () => {
  for (const [typed, word] of [
    [UNANSWERED, "qBittorrent Not answering"],
    [TYPED, "qBittorrent Answering"],
  ] as const) {
    const page = await mount(settingsDownloads, "/settings/downloads", clientAnswersOn());
    assert.equal(head(page), "qBittorrent Not set up");
    await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), typed);
    await saveAndReread(page, page.find("Save", "button"));
    assert.equal(head(page), word, typed);
  }
});

// #2351: the last step shows where an agent connects and how many Tokens there are.
const TOKEN = { id: "token_1", name: "Made-up Agent", user: "Someone", added_at: "2026-01-01T00:00:00Z", expires_at: "2026-02-01T00:00:00Z" };
const MCP = "http://bowerbird.example/mcp";
const agentRows = (page: Page) => page.findAll((element) => element.tagName === "DT" || element.tagName === "DD").map(words);

// Mutations: none read as 0 (the row reads 0); McpAddress without Copy (the row reads the address alone).
test("the Agent step shows the MCP address with Copy and the Token count, none and some", async () => {
  for (const [tokens, count] of [
    [[], "None"],
    [[TOKEN, { ...TOKEN, id: "token_2" }], "2"],
  ] as const) {
    const page = await mount(Onboarding, "/start?step=agent", { ...answers(), onboarding_get: ONBOARDING, token_list: { tokens, mcp_url: MCP } });
    assert.deepEqual(agentRows(page), ["MCP", `${MCP}Copy`, "Tokens ?", count]);
    assert.equal(page.find(count, "a").getAttribute("href"), "/settings/account");
    // #2700: read-only, as the Redirect URL row reads.
    assert.ok(page.find(MCP, "span").classList.contains("pinned-value"));
  }
});

// Mutation: `agent` done at `length >= 0` (the step reads Done with none).
test("the step line marks Agent Done once a Token exists", async () => {
  for (const [tokens, mark] of [
    [[], ["Agent", null]],
    [[TOKEN], ["Agent Done", "done"]],
  ] as const) {
    const page = await mount(Onboarding, "/start?step=scan", { ...answers(), onboarding_get: ONBOARDING, token_list: { tokens, mcp_url: MCP } });
    assert.deepEqual(marks(page).at(-1), mark);
  }
});

// #2605. Mutations: Next enabled with nothing picked (the step goes on, marked Skipped); Next never going on past a saved Tracker.
test("Next on the Tracker step with no site picked does nothing, and Skip skips", async () => {
  const page = await mount(withNotice, "/start?step=tracker", { ...answers(), onboarding_get: ONBOARDING });
  assert.equal(page.find<HTMLButtonElement>("Next", "button").disabled, true);
  await page.click(page.find("Next", "button"));
  assert.equal(page.address(), "/start?step=tracker");
  assert.deepEqual(calls.filter((call) => call.name === "settings_save"), []);
  await page.click(page.find("Skip", "button"));
  assert.equal(page.address(), "/start?step=import");
  assert.equal(notice(page), "Skipped Tracker · 0 Trackers");
  const saved = [{ id: "lanternhall", item: { adapter: "lanternhall", site: { url: ADAPTER.url } } }];
  const later = await mount(withNotice, "/start?step=tracker", { ...answers("down", saved), onboarding_get: { ...ONBOARDING, trackers: 1 } });
  await later.click(later.find("Next", "button"));
  assert.equal(later.address(), "/start?step=import");
  assert.deepEqual(calls.filter((call) => call.name === "settings_save"), []);
});

// #2605. Mutation: the Import step's refusal at the start of the walk only (Done reads nothing on the open step).
test("opened again, every step shows its mark, the open one included", async () => {
  const settings = { fields: [qbittorrent], values: { qbittorrent: { category: "bowerbird", login: null, url: "http://client.example:8080/" } }, origins: {} };
  const page = await mount(Onboarding, "/start?step=paths", { ...answers("ready"), onboarding_get: ONBOARDING, settings_get: settings, token_list: { tokens: [TOKEN], mcp_url: MCP } });
  assert.deepEqual(marks(page), [
    ["Media paths Done", "done"],
    ["Tracker", null],
    ["Import", null],
    ["Download client Done", "done"],
    ["First scan", null],
    ["Agent Done", "done"],
  ]);
});

// #2605. Mutation: the schedule rule differing from Settings (`abc`, `0`, `-5h` read no refusal).
test("First scan's Every refuses what Settings refuses, once the field is left, and Next sends nothing", async () => {
  const page = await mount(Onboarding, "/start?step=scan", { ...answers(), onboarding_get: ONBOARDING, schedule_set: {}, schedule_run: {} });
  const every = () => page.find<HTMLInputElement>("Every", "input");
  const refusal = () => page.findAll((element) => element.classList.contains("field-error")).map(words);
  for (const typed of ["abc", "0", "-5h"]) {
    await page.type(every(), typed);
    await page.leave(every());
    assert.equal(refusal().length, 1, typed);
    await page.click(page.find("Next", "button"));
    assert.equal(scanCalls().length, 0, typed);
    assert.equal(page.address(), "/start?step=scan", typed);
  }
  await page.type(every(), "6h");
  assert.deepEqual(refusal(), []);
});

// #2605. Mutations: Import sending with nothing given (an import_run call); Check's failure word returned for it (a toast).
test("Import and Check with both addresses empty show the refusal only: no request, no notice", async () => {
  const page = await mount(withNotice, "/start?step=import", { ...answers(), onboarding_get: ONBOARDING, import_get: IMPORT_IDLE, profile_list: PROFILES, import_run: {}, import_check: {} });
  for (const button of ["Import", "Check"]) {
    await page.click(page.find(button, "button"));
    assert.match(page.text(), /give an address and API key for Radarr, Sonarr or both/i, button);
    assert.deepEqual(
      calls.filter((call) => call.name === "import_run" || call.name === "import_check"),
      [],
      button,
    );
    assert.equal(page.findAll((element) => element.classList.contains("action-notice")).length, 0, button);
  }
});

// #2605. Mutation: the old tip, "For Titles whose own Profile has no match".
test("the Import step's Profile tip reads as a whole sentence", async () => {
  const page = await mount(Onboarding, "/start?step=import", { ...answers(), onboarding_get: ONBOARDING, import_get: IMPORT_IDLE, profile_list: PROFILES });
  const mark = page.find("About Profile", "button");
  const tip = words(document.getElementById(mark.getAttribute("aria-describedby") ?? "") as HTMLElement);
  assert.match(tip, /^Used when an imported Title's own Profile has no match$/);
  assert.ok(tip.length <= 60, tip);
});

const tipOf = (page: Page, about: string) => {
  const mark = page.find(`About ${about}`, "button");
  return words(document.getElementById(mark.getAttribute("aria-describedby") ?? "") as HTMLElement);
};

// #2634: an agent signs in at the MCP address (BEHAVIORS 9.2); there is no button that makes a Token. Mutation: a tip over 60 characters, or the mark gone.
test("the Tokens tip on the Agent step says how a Token comes to be, in at most 60 characters", async () => {
  const page = await mount(Onboarding, "/start?step=agent", { ...answers(), onboarding_get: ONBOARDING, token_list: { tokens: [], mcp_url: MCP } });
  const tip = tipOf(page, "Tokens");
  assert.match(tip, /signing in at the MCP address/);
  assert.ok(tip.length <= 60, tip);
});

const focused = () => document.activeElement?.closest("section.onboarding") && (document.activeElement as HTMLElement).tagName;

// #2634. Mutation: no focus on a step (the active element stays the body, where a typed `/` opens the header search).
test("each step with a field puts the focus in it", async () => {
  const saved = [{ id: "lanternhall", item: { adapter: "lanternhall", site: { url: ADAPTER.url } } }];
  for (const step of ["paths", "tracker", "import", "client", "scan"]) {
    (document.activeElement as HTMLElement | null)?.blur();
    const page = await mount(Onboarding, `/start?step=${step}`, { ...answers("down", saved), onboarding_get: ONBOARDING, import_get: IMPORT_IDLE, profile_list: PROFILES });
    await settle();
    assert.ok(["INPUT", "SELECT"].includes(String(focused())), `${step}: ${focused()}`);
    assert.equal(page.address(), `/start?step=${step}`);
  }
});

// #2634, #2639. Mutations: Done recording `onboarding_skip`; Agent reading Done with no Token; `skipped` ignored by the step line.
test("Done records no Skip, and a skipped onboarding reads Skipped on every step not set, Agent too", async () => {
  const page = await mount(Onboarding, "/start?step=agent", { ...answers("off"), onboarding_get: ONBOARDING, onboarding_skip: {} });
  await page.click(page.find("Done", "button"));
  assert.deepEqual(calls.filter((call) => call.name === "onboarding_skip"), []);
  const again = await mount(Onboarding, "/start?step=paths", { ...answers("off"), onboarding_get: { ...ONBOARDING, skipped: true } });
  assert.deepEqual(marks(again).map(([, mark]) => mark), ["done", "skipped", "skipped", "skipped", "skipped", "skipped"]);
});

// #2634. Mutation: the refusal not drawn at the field (the step reads no error and goes on).
test("a typed address that is no address is refused at its field, and the step stays", async () => {
  const refused = { ...SAVED, errors: [{ kind: null, id: null, field: "qbittorrent.url", message: "an address starting http:// or https://" }] };
  const page = await mount(Onboarding, "/start?step=client", { ...answers(), settings_save: refused });
  await page.type(page.find<HTMLInputElement>("qbittorrent.url", "input"), "not a url");
  await page.click(page.find("Next", "button"));
  assert.match(page.text(), /An address starting http:\/\/ or https:\/\//);
  assert.equal(page.address(), "/start?step=client");
});
