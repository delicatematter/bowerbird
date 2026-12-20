// pnpm test
// #1868, BEHAVIORS.md 5.30: running downloads are one click from the header, and the client's
// name sits beside its state; Settings > Downloads keeps the client's settings, not the list.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { User } from "../src/types.ts";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { done, load, mount, words, type Answers } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const title = { id: "title_larkspur0000000000", name: "Larkspur", year: 2020, kind: "film" };

const running = {
  bytes: 4_000_000_000,
  bytes_done: 1_200_000_000,
  bytes_downloaded: null,
  bytes_per_second: null,
  bytes_uploaded: null,
  client_download_id: "a",
  job_id: "job_running0000000000",
  leechers: null,
  message: null,
  name: "Larkspur.2020.1080p.WEB-DL-GRP",
  needs_help: false,
  progress: 0.3,
  ratio: null,
  reported_state: null,
  seconds_left: null,
  seeders: null,
  seeding: null,
  seeding_since: null,
  state: "downloading",
  title,
  upload_bytes_per_second: null,
};

const listed = (client: string, items: object[] = []) => ({ client, error: null, items, total: items.length, next_offset: null });

const shell: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  warning_list: { items: [], total: 0, next_offset: null },
  want_list: { items: [], total: 0, next_offset: null, by_state: [], open: 0 },
  job_list: { items: [], total: 0, next_offset: null },
  download_list: listed("ready", [running]),
};

// Mutation: the header entry pointed elsewhere: the click lands on another page.
test("a running download is one click from the header", async () => {
  const page = await mount(App, "/wants", shell);
  const link = page.find("Downloads", "A");
  assert.equal(link.getAttribute("href"), "/downloads");
  await page.click(link);
  assert.equal(page.address(), "/downloads");
  assert.equal(page.find("Larkspur (2020)", "A").getAttribute("href"), `/titles/${title.id}`);
  assert.equal(page.find("Downloads", "A").getAttribute("aria-current"), "page");
});

// Mutation: `ClientPill` draws the state alone: the head reads "Downloads Answering".
test("the head names the client beside its state, and the name opens its settings", async () => {
  const page = await mount(App, "/downloads", shell);
  const head = page.findAll((element) => element.matches("main .page-head .client-state"))[0];
  assert.ok(head);
  assert.equal(words(head), "qBittorrent Answering");
  assert.equal(page.find("qBittorrent", "A").getAttribute("href"), "/settings/downloads");
});

// Mutation: Settings > Downloads draws the list again: the download's name shows there.
test("Settings > Downloads heads its settings with the client's state, and lists no download", async () => {
  const user = shell["/auth/session"] as { user: User };
  const settings = () => createElement(SettingsSubpage, { page: "downloads", user: user.user, onChanged: () => {} });
  const page = await mount(settings, "/settings/downloads", {
    ...shell,
    settings_get: { fields: [], values: {}, origins: {} },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
  });
  const head = page.findAll((element) => element.matches(".page-head .client-state"))[0];
  assert.ok(head);
  assert.equal(words(head), "qBittorrent Answering");
  assert.deepEqual(
    page.findAll((element) => element.tagName === "A" && words(element) === "qBittorrent"),
    [],
    "no link to the page already open",
  );
  assert.doesNotMatch(page.text(), /Larkspur/);
});

/** The tip a help mark named `About <about>` opens. */
function tipOf(page: Awaited<ReturnType<typeof mount>>, about: string): string {
  const tip = page.find(`About ${about}`, "button").getAttribute("aria-describedby") ?? "";
  return words(document.getElementById(tip) as Element);
}

// #2025. Mutation: `clientSays` reading only `message`: the tip says "qBittorrent: stalled".
test("a stalled download shows its Tracker's error behind its mark", async () => {
  const stalled = {
    ...running,
    message: "stalled",
    stuck: { kind: "stalled", since: "2026-01-01T00:00:00Z", reason: "Tracker: Host is unreachable" },
  };
  const page = await mount(App, "/downloads", { ...shell, download_list: listed("ready", [stalled]) });
  assert.equal(tipOf(page, "Stalled"), "qBittorrent: Tracker: Host is unreachable");
});

// #2025. Mutation: `clientTone` leaving `down` plain: no trouble pill; `ClientPill` dropping the mark: no tip.
test("a client that does not answer reads in the trouble tone, its reason behind the mark", async () => {
  const down = { ...listed("down"), error: "127.0.0.1:8080: Connection refused" };
  const page = await mount(App, "/downloads", { ...shell, download_list: down });
  const word = page.find("Not answering", "SPAN");
  assert.equal(word.className, "pill pill-trouble");
  assert.equal(tipOf(page, "Not answering"), "127.0.0.1:8080: Connection refused");
});

// #2025. Mutation: `SeedingWords` without its mark, or without the link to the Tracker.
test("Unmanaged carries a mark and opens its Tracker's page", async () => {
  const seeding = {
    ...running,
    state: "completed",
    progress: 1,
    seeding_since: "2026-01-01T00:00:00Z",
    seeding: { managed: false },
    indexer_id: "nimbus",
  };
  const page = await mount(App, "/downloads", { ...shell, download_list: listed("ready", [seeding]) });
  assert.equal(tipOf(page, "Unmanaged"), HINTS["seeding.unmanaged"]);
  assert.equal(page.find("Unmanaged", "A").getAttribute("href"), "/settings/trackers/nimbus");
});

/** The figure cells that wrap, whether the table outgrows its box or the window, and whether the head shows. */
const ROWS = `(() => {
  const lines = (cell) => {
    const range = document.createRange();
    range.selectNodeContents(cell);
    return new Set([...range.getClientRects()].map((rect) => Math.round(rect.top))).size;
  };
  const table = document.querySelector("table.data");
  const box = table.getBoundingClientRect();
  return {
    wrapped: [...document.querySelectorAll("tbody td.num")].filter((cell) => lines(cell) > 1).map((cell) => cell.dataset.label),
    wide: box.width > table.parentElement.clientWidth + 0.5 || box.right > innerWidth + 0.5,
    heads: getComputedStyle(document.querySelector("thead")).display !== "none",
  };
})()`;

// #2228. Mutations: the Speed cell holding every figure of `downloadWords`: the table outgrows its box at 1024 and
// Speed wraps at 390; the table without `stack`: it outgrows the window at 390.
test("a Downloads row with its speed and seeders stays on its line", { skip: noChrome }, async () => {
  const moving = {
    ...running,
    name: "Larkspur.2020.1080p.WEB-DL.DDP5.1.Atmos.H.264-LONGGROUPNAME",
    bytes_per_second: 12_500_000,
    seeders: 148,
    upload_bytes_per_second: 300_000,
    leechers: 9,
    seconds_left: 840,
  };
  await mount(App, "/downloads", { ...shell, download_list: listed("ready", [moving, { ...running, client_download_id: "b" }]) });
  const body = document.body.innerHTML;
  const widths = [390, 1024, 1440, 2560];
  const seen = await measureAll<{ wrapped: string[]; wide: boolean; heads: boolean }[]>(widths.map((width) => ({ body, width, expression: ROWS, whole: true })));
  assert.deepEqual(
    seen,
    widths.map((width) => ({ wrapped: [], wide: false, heads: width > 390 })),
  );
});

// #2620. Mutation: `Settings` lit again on /start: its link is the page.
test("on /start the header lights no entry, as no entry is the page", async () => {
  const page = await mount(App, "/start", { ...shell, media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] } });
  assert.equal(page.address(), "/start");
  assert.deepEqual(page.findAll((element) => element.matches(".site-header nav [aria-current]")), []);
  const settings = await mount(App, "/settings/storage", shell);
  assert.equal(settings.find("Settings", "A").getAttribute("aria-current"), "page");
});
