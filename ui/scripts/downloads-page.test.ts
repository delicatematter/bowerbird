// node --test scripts/
// #1868, BEHAVIORS.md 5.30: running downloads are one click from the header, and the client's
// name sits beside its state; Settings > Downloads keeps the client's settings, not the list.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { User } from "../src/types.ts";
import { done, load, mount, words, type Answers } from "./page.ts";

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
  want_list: { items: [], total: 0, next_offset: null },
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
  assert.equal(page.find("Downloads", "A").className, "on");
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
