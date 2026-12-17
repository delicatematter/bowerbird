// pnpm test
// #2192: every Test and Check reads busy while it asks, then the Notice says its answer, even one the page already
// showed; a refused input says nothing there.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, Fragment, type ComponentType, type ReactNode } from "react";
import { parseSync } from "vite";
import type { Field, ProfileCheckOutput, User } from "../src/types.ts";
import { calls, done, load, mount, refusal, settle, words, type Page } from "./page.ts";

after(done);

const { Notice } = await load<{ Notice: ComponentType }>("notice.tsx");
const { ClientHead } = await load<{ ClientHead: ComponentType<{ title: ReactNode }> }>("pages/Downloads.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");
/** The head as Settings > Downloads draws it, inside the page's Draft. */
const clientHead = () => createElement(DraftProvider, null, createElement(ClientHead, { title: "Downloads" }));
const { SettingsSubpage } = await load<{ SettingsSubpage: ComponentType<{ page: string; user: User; onChanged: () => void }> }>("pages/Settings.tsx");
const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

/** The page with the app frame's Notice beside it, as `App` draws them. */
const withNotice = (page: () => ReturnType<typeof createElement>) => () => createElement(Fragment, null, page(), createElement(Notice));

const notice = (page: Page) => {
  const said = page.findAll((element) => element.classList.contains("action-notice"))[0];
  return said && words(said);
};

/** An answer held until `answer` is called, so a test sees the page while it waits. */
function held<T>(value: T) {
  let answer = () => {};
  const asked = new Promise<T>((resolve) => (answer = () => resolve(value)));
  return { asked, answer: async () => (answer(), await settle()) };
}

const busy = (button: HTMLButtonElement) => ({ text: words(button), busy: button.getAttribute("aria-busy"), disabled: button.disabled });

// Mutation: `TestButton` never calls `say`: no notice, so this fails.
// Mutation: it sets `disabled` while it asks: the busy read fails.
test("Test on the download client reads Testing while it asks, then says the same answer as before", async () => {
  const off = { client: "off", error: null, items: [], total: 0, next_offset: null };
  const later = held(off);
  let asked = 0;
  const page = await mount(withNotice(clientHead), "/settings/downloads", {
    download_list: () => (asked++ === 0 ? off : later.asked),
  });
  const button = page.find<HTMLButtonElement>("Test", "button");
  await page.click(button);
  assert.deepEqual(busy(button), { text: "Testing", busy: "true", disabled: false });
  assert.equal(notice(page), undefined);
  await later.answer();
  assert.deepEqual(busy(button), { text: "Test", busy: null, disabled: false });
  assert.equal(notice(page), "Tested qBittorrent · Not set up");
  assert.equal(calls.filter((call) => call.name === "download_list").length, 2);
});

test("a Test whose call fails says Failed", async () => {
  const off = { client: "off", error: null, items: [], total: 0, next_offset: null };
  let asked = 0;
  const page = await mount(withNotice(clientHead), "/settings/downloads", {
    download_list: () => (asked++ === 0 ? off : refusal("unavailable", "no answer", 503)),
  });
  await page.click(page.find("Test", "button"));
  assert.equal(notice(page), "Tested qBittorrent · Failed");
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: true, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", description: null, ...more }) as Field;

// Mutation: the row's state shows Testing while it asks: the kept Answering fails.
test("Test on a Compare connection keeps its state word while it asks, then says the answer", async () => {
  const connection = field("compare.sonarr", "group", { fields: [field("compare.sonarr.api_key", "secret"), field("compare.sonarr.url", "text")] });
  const later = held({ sonarr: "ready", radarr: null });
  let asked = 0;
  const user = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
  const page = await mount(withNotice(() => createElement(SettingsSubpage, { page: "connections", user, onChanged: () => {} })), "/settings/connections", {
    settings_get: { fields: [field("compare", "group", { fields: [connection] })], values: { compare: { sonarr: { url: "http://sonarr.example:8989", api_key: "compare.sonarr.api_key" } } }, origins: {} },
    secret_list: { secrets: [{ name: "compare.sonarr.api_key", set: true, used_by: [] }] },
    compare_test: () => (asked++ === 0 ? { sonarr: "ready", radarr: null } : later.asked),
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
  });
  const state = () => words(document.querySelector('[data-connection="sonarr"] [data-label="State"]') as HTMLElement);
  await page.click(page.find("Test Sonarr", "button"));
  assert.equal(state(), "Answering");
  assert.equal(words(page.find("Test Sonarr", "button")), "Testing");
  await later.answer();
  assert.equal(notice(page), "Tested Sonarr · Answering");
});

const CHECKED: ProfileCheckOutput = {
  quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: null, source: "webdl" },
  running: { length: "2h", assumed: true },
  per_hour: null,
  level: 2,
  on_target: false,
  lacked: null,
  rule_reason: null,
  language_judged: true,
  levels: [],
  warnings: [],
};

const profile = (check: unknown) =>
  mount(withNotice(() => createElement(ProfilePage, { id: "made-up" })), "/settings/profiles/made-up", {
    profile_list: { profiles: [{ id: "made-up", origin: "config", item: {}, levels: [] }], titles: {} },
    config_schema: { fields: { profile: [] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: {} }] }] },
    profile_check: check,
  });

const releaseName = (page: Page) => document.getElementById(page.find<HTMLLabelElement>("Release name", "label").htmlFor) as HTMLInputElement;

test("a Profile's Check says its answer in the result's words, by its button and by Enter", async () => {
  const page = await profile(CHECKED);
  await page.type(releaseName(page), "Film.2020.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.equal(notice(page), "Checked Film.2020.1080p.WEB-DL-A · Taken, Level 2");
  assert.match(page.text(), /Taken, Level 2/);

  const again = await profile({ ...CHECKED, level: null, lacked: "no Level fits" });
  await again.type(releaseName(again), "Film.2020.480p.WEB-DL-A");
  await again.press(releaseName(again), "Enter");
  assert.equal(notice(again), "Checked Film.2020.480p.WEB-DL-A · Not taken");
});

// Mutation: a refused input says Failed: the notice shows.
test("a Check whose running time is refused says nothing in the notice", async () => {
  const page = await profile(() => refusal("invalid_input", "running: a length of time, like 1w2d, 6h or 90s"));
  await page.type(releaseName(page), "Film.2020.1080p.WEB-DL-A");
  await page.click(page.find("Check", "button"));
  assert.equal(notice(page), undefined);
});

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

// Mutation: a plain `<button>Test</button>` on any page fails this.
test("every Test and Check button is the one TestButton", () => {
  const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
  const faults: string[] = [];
  for (const file of readdirSync(src, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".tsx"))) {
    walk(parseSync(file, readFileSync(join(src, file), "utf8")).program, (node) => {
      if (node.type !== "JSXElement") return;
      const name = ((node.openingElement as Node).name as Node).name;
      const text = (node.children as Node[]).map((child) => (child.type === "JSXText" ? String(child.value) : "")).join("").trim();
      if (name === "button" && /^(Test|Check)$/.test(text)) faults.push(`${file}: <button>${text}</button>`);
    });
  }
  assert.deepEqual(faults, []);
});
