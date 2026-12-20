// pnpm test
// #2201, ui.md "A Settings subpage reads one way". happy-dom draws the pages; headless Chrome lays out Account.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { measure, noChrome } from "./chrome-frame.ts";
import { done, load, mount, words, type Answers } from "./page.ts";

after(done);

const BOUNDED = { timeout: 20_000 };

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SETTINGS, SettingsSubpage } = await load<{ SETTINGS: { page: string; label: string }[]; SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

/** One section per settings prefix a subpage homes, each with one key, so every subpage draws its settings. */
const SECTIONS: Record<string, string[]> = {
  engine: ["engine.delete_removed_files", "engine.languages"],
  qbittorrent: ["qbittorrent.url"],
  metadata: ["metadata.films"],
  auth: ["auth.token_lifetime"],
  wants: ["wants.ask_after"],
  trackers: ["trackers.backlog_search"],
  observability: ["observability.level"],
};
const SETTINGS_GET = {
  fields: Object.entries(SECTIONS).map(([key, keys]) => field(key, "group", { fields: keys.map((k) => field(k, "text", { description: "A key." })) })),
  values: {},
  origins: {},
};

const USER = { id: "user_1", email: "wren@example.invalid", display_name: "Wren", password: true } as unknown as User;
const subpage = (page: string) => () => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} });

const NONE = { items: [], total: 0, next_offset: null };
const answers: Answers = {
  settings_get: SETTINGS_GET,
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: "x", items: [] }] }),
  config_schema: { fields: {}, kinds: {} },
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  feed_list: { feeds: [] },
  download_list: { client: "ready", error: null, items: [], total: 0, next_offset: null },
  system_info: { hard_errors: [], mode: "live", version: "0.1.0", commit: "unknown" },
  secret_list: { secrets: [] },
  compare_test: { radarr: null, sonarr: null },
  schedule_list: { schedules: [] },
  warning_list: NONE,
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: null },
  "/auth/session": { oidc: null, setup: false, password_sign_in: true, user: USER, by_oidc: false },
};

// Mutation: `Values` draws `<h2>Settings</h2>` above its sections again; or Account's head says "Account"; or
// Account's user list is headed "Sign-in" again, the name of the `auth` group below it (#2462).
// The Tuner has no title (tuner.test.ts).
for (const { page: name, label } of SETTINGS.filter((entry) => entry.page !== "tuner")) {
  test(`Settings > ${label}: one heading, its side-list name, none under it says Settings, no two alike`, BOUNDED, async () => {
    const page = await mount(subpage(name), `/settings/${name}`, answers);
    const heads = page.findAll((element) => element.matches("h1"));
    assert.deepEqual(
      heads.map((head) => words(head)),
      [label],
    );
    const settings = page.findAll((element) => element.matches("h2, h3") && words(element) === "Settings");
    assert.equal(settings.length, 0, "no heading reads Settings");
    const names = page.findAll((element) => element.matches("h2, h3")).map((head) => words(head));
    assert.deepEqual(names.filter((head, at) => names.indexOf(head) !== at), [], "no two headings share a name");
  });
}

// Mutation: the Compare connections heading drops its `Help`, or its tip runs over 60 characters.
test("the Compare connections heading has a help mark with a short tip", BOUNDED, async () => {
  const page = await mount(subpage("connections"), "/settings/connections", answers);
  const head = page.findAll((element) => element.matches(".list-head h2") && words(element).startsWith("Compare connections"))[0];
  const mark = head?.querySelector<HTMLElement>("button.help-mark");
  assert.equal(mark?.getAttribute("aria-label"), "About Compare connections");
  const tip = document.getElementById(mark?.getAttribute("aria-describedby") ?? "")?.textContent ?? "";
  assert.ok(tip.length > 0 && tip.length <= 60, `a tip of 1 to 60 characters: "${tip}"`);
});

/** For each Account row: px from its value's last letter to its button. */
const GAPS = `[...document.querySelectorAll(".account-rows dd")].map((dd) => {
  const range = document.createRange();
  range.selectNodeContents(dd.firstElementChild);
  return Math.round(dd.querySelector("button").getBoundingClientRect().left - range.getBoundingClientRect().right);
})`;

// Mutation: `.account-rows dd` sets one value column again (grid-template-columns: 16rem auto).
for (const width of [1440, 390]) {
  test(`at ${width} px Account's Edit and Change sit right after the name and the password state`, { ...BOUNDED, skip: noChrome }, async () => {
    const page = await mount(subpage("account"), "/settings/account", answers);
    const section = page.findAll((element) => element.tagName === "SECTION")[0];
    const gaps = await measure<number[]>(section?.outerHTML ?? "", width, GAPS);
    assert.equal(gaps.length, 2, "two rows");
    for (const gap of gaps) assert.ok(gap >= 0 && gap <= 16, `a button ${gap} px after its value`);
  });
}

const { SettingsLayout } = await load<{ SettingsLayout: ComponentType<{ path: string; children?: unknown }> }>("pages/Settings.tsx");

/** The open entry's look; the strip's frame line (read from its background) against the items: after which items it falls in the gap. */
const FILM = `(() => {
  const side = document.querySelector(".settings-side");
  const links = [...side.querySelectorAll("a")];
  const top = side.getBoundingClientRect().top;
  const style = getComputedStyle(side);
  const start = Number.parseInt(style.backgroundPositionY.split(", ")[2], 10);
  const lines = Array.from({ length: 4 }, (_, n) => [start + 106 + 108 * n, start + 108 + 108 * n]);
  const lit = getComputedStyle(links.find((a) => a.getAttribute("aria-current") === "page"));
  const box = (a) => [a.getBoundingClientRect().top - top, a.getBoundingClientRect().bottom - top];
  return {
    lit: [lit.backgroundColor, lit.color, lit.fontWeight, lit.borderRadius],
    drawn: /rgb\\(58, 59, 67\\) 106px(, rgb\\(58, 59, 67\\))? 108px/.test(style.backgroundImage),
    after: links.flatMap((a, at) => at + 1 < links.length && lines.some(([from, to]) => from >= box(a)[1] - 0.01 && to <= box(links[at + 1])[0] + 0.01) ? [at + 1] : []),
    across: links.some((a) => lines.some(([from, to]) => from < box(a)[1] && to > box(a)[0])),
  };
})()`;

// #2980. Mutation: the open entry's background back to `--raised`, or the frame line's period changed from 108 px.
test("the Settings side list is a film strip: the open entry is lit, and a frame line follows every third item", { ...BOUNDED, skip: noChrome }, async () => {
  const page = await mount(() => createElement(SettingsLayout, { path: "/settings/metadata" }), "/settings/metadata", answers);
  const nav = page.findAll((element) => element.matches("nav.settings-side"))[0];
  const seen = await measure<{ lit: string[]; drawn: boolean; after: number[]; across: boolean }>(`<div class="settings-layout">${nav?.outerHTML ?? ""}</div>`, 1400, FILM, { height: 900 });
  assert.deepEqual(seen.lit, ["rgb(255, 241, 214)", "rgb(11, 11, 13)", "600", "2px"]);
  assert.ok(seen.drawn, "a 2 px line in the frame color every 108 px");
  assert.deepEqual(seen.after, [3, 6, 9], "a line after the third, sixth and ninth item");
  assert.equal(seen.across, false, "no line crosses an item");
});
