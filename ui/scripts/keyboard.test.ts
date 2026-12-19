// pnpm test
// #1890, #1870: a dialog keeps focus inside and gives it back to its opener; Escape and Back close it; unsaved edits
// ask in place, first focused on Keep; a destructive button is drawn one way; the focus ring is not red; a skip link
// leads past the header.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { contrast, cssVars, styleCss } from "./css.ts";
import { calls, done, load, mount, settle, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");
const { App } = await load<{ App: ComponentType }>("App.tsx");
const { redirect } = await load<{ redirect: (to: string) => void }>("router.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };

const connections = (): Answers => ({
  config_list: ({ kind }: Record<string, unknown>) => ({
    kinds: [{ kind, folder: `${kind}s`, items: kind === "jellyfin_sink" ? [{ id: "den", errors: [], item: { url: "http://jellyfin.example:8096/" } }] : [] }],
  }),
  config_schema: { fields: { jellyfin_sink: [field("url", "text", { required: true })] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
  settings_save: SAVED,
  jellyfin_test: { sinks: { den: "ready" } },
});
const Connections = () => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} });

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const focused = () => document.activeElement as HTMLElement | null;
const nameOf = (element: Element) => element.getAttribute("aria-label") ?? element.textContent?.trim() ?? "";
const stops = (box: HTMLElement) => [...box.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href]")].filter((e) => !(e as HTMLButtonElement).disabled);

async function key(key: string, shiftKey = false) {
  const at = focused() ?? document.body;
  await act(async () => at.dispatchEvent(new KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true })));
  await settle();
}

// The browser's own confirm would answer yes in a test; a page that calls it fails here instead.
window.confirm = () => assert.fail("window.confirm called");

// Mutations: the Tab handler in `Modal` removed: the first two fail; Escape left to the form's own keys: Escape from
// the body leaves it open; the opener not focused on close: the last check fails.
test("Tab never leaves an open dialog, and Escape from anywhere closes it, focus back on its opener", async () => {
  const page = await mount(Connections, "/settings/connections", connections());
  const opener = page.find("Edit den", "button");
  opener.focus();
  await page.click(opener);
  const box = dialog();
  assert.ok(box);
  const [first, last] = [stops(box)[0], stops(box).at(-1)];
  last?.focus();
  await key("Tab");
  assert.equal(focused(), first, "Tab on the last stop goes to the first");
  await key("Tab", true);
  assert.equal(focused(), last, "Shift+Tab on the first goes to the last");
  focused()?.blur();
  await key("Tab");
  assert.ok(box.contains(focused()), "Tab from the page body goes into the dialog");
  focused()?.blur();
  await key("Escape");
  assert.equal(dialog(), null, "Escape with focus on the body closes it");
  assert.equal(focused(), opener);
});

// Mutation: `Dialog.close` back to `window.confirm`: the stub fails it; Keep not focused first: the focus check fails.
test("closing with unsaved edits asks in place, focused on Keep, and Keep goes back to the field", async () => {
  const page = await mount(Connections, "/settings/connections", connections());
  await page.click(page.find("Edit den", "button"));
  const url = dialog()?.querySelector<HTMLInputElement>("input");
  assert.ok(url);
  await page.type(url, "http://jellyfin.example:9000/");
  url.focus();
  await key("Escape");
  assert.match(dialog()?.textContent ?? "", /Close without saving\?/);
  assert.equal(nameOf(focused() as HTMLElement), "Keep", "the first focus is the safe choice");
  await act(async () => focused()?.click());
  await settle();
  assert.equal(focused(), url);
  await key("Escape");
  const close = [...(dialog()?.querySelectorAll("button.danger") ?? [])];
  assert.deepEqual(close.map(nameOf), ["Close"]);
  await act(async () => (close[0] as HTMLElement).click());
  await settle();
  assert.equal(dialog(), null);
  assert.deepEqual(calls.filter((call) => call.name === "settings_save"), []);
});

// Mutation: the popstate handler ignoring `closing`: the page's address moves and the dialog stays.
test("Back with a dialog open closes the dialog and keeps the page", async () => {
  const page = await mount(Connections, "/settings/connections", connections());
  // The router learns the shown address as the app moves; a test's mount sets it directly.
  redirect("/settings/connections");
  await page.click(page.find("Edit den", "button"));
  assert.ok(dialog());
  // What Back does: the browser has moved, then says so.
  history.replaceState(null, "", "/settings/storage");
  await act(async () => window.dispatchEvent(new PopStateEvent("popstate")));
  await settle();
  const [open, address] = [dialog() !== null, page.address()];
  // A dialog left open keeps the page inert and hangs the tests after this one.
  if (open) await key("Escape");
  assert.equal(open, false);
  assert.equal(address, "/settings/connections");
});

const TRACKER = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" } };
const tracker = (): Answers => ({
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
  tracker_list: {
    trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
  },
  config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item: TRACKER }] }] },
  config_schema: { fields: { tracker: [field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] })] }, kinds: {} },
  feed_list: { feeds: [] },
  media_path_list: { media_paths: [], tags: [] },
  settings_save: SAVED,
});

// Mutation: the Draft's guard back to `window.confirm(LEAVE)`: the stub fails it; `go` not called on Leave: the
// address stays.
test("leaving unsaved edits by a link asks in a dialog, focused on Keep; Leave goes", async () => {
  const page = await mount(() => createElement(TrackerPage, { id: "lanternhall" }), "/settings/trackers/lanternhall", tracker());
  await page.type(page.find<HTMLInputElement>("site.url", "input"), "https://lanternhall.example/new/");
  await page.click(page.find(/Trackers$/, "a"));
  assert.equal(page.address(), "/settings/trackers/lanternhall");
  assert.match(dialog()?.textContent ?? "", /Leave without saving\?/);
  assert.equal(nameOf(focused() as HTMLElement), "Keep");
  await key("Escape");
  assert.equal(dialog(), null);
  assert.equal(page.address(), "/settings/trackers/lanternhall");
  await page.click(page.find(/Trackers$/, "a"));
  const leave = dialog()?.querySelector<HTMLElement>("button.danger");
  assert.ok(leave);
  await act(async () => leave.click());
  await settle();
  assert.equal(page.address(), "/settings/trackers");
});

const src = new URL("../src/", import.meta.url).pathname;
const sources = readdirSync(src, { recursive: true, encoding: "utf8" })
  .filter((file) => /\.tsx?$/.test(file) && file !== "types.ts")
  .map((file) => ({ file, code: readFileSync(join(src, file), "utf8") }));

// Mutation: `window.confirm(` put back in form.tsx: the first fails; `className="danger"` on an opener: the second.
test("no page asks through the browser's confirm, and only Confirm draws a destructive button", () => {
  assert.deepEqual(sources.filter(({ code }) => /\bconfirm\(/.test(code)).map(({ file }) => file), []);
  assert.deepEqual(sources.filter(({ code, file }) => file !== "confirm.tsx" && /["'\s]danger["'\s]/.test(code)).map(({ file }) => file), []);
});

// Mutation: `:focus-visible` back to --redhi, or `input:focus` given its own glow: each fails.
test("one focus ring for every control, not the error color, visible on the ground", () => {
  const rings = [...styleCss.matchAll(/([^{}]*:focus(?:-visible)?[^{}]*)\{([^}]*)\}/g)].map(([, selector, body]) => ({ selector: selector.trim(), body }));
  const global = rings.find((ring) => ring.selector === ":focus-visible");
  const color = global?.body.match(/outline:\s*2px solid var\((--[\w-]+)\)/)?.[1];
  assert.ok(color, "the global ring is an outline in a token");
  assert.ok(!["--red", "--redhi"].includes(color), "not the error color");
  assert.ok(contrast(cssVars.get(color) ?? "", cssVars.get("--ground") ?? "") >= 3, "3:1 on the ground");
  const others = rings.filter((ring) => ring !== global && /outline|box-shadow/.test(ring.body) && !/level-handle|\.dialog|^main|^\.site-header nav a:focus-visible$/.test(ring.selector));
  assert.deepEqual(others.map((ring) => ring.selector), [], "no control draws a focus of its own");
  assert.ok(rings.every((ring) => !/var\(--red/.test(ring.body)), "no focus rule is red");
});

const ANSWERS: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: "2026-01-01T00:00:00Z" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  warning_list: { items: [], total: 0, next_offset: null },
  want_list: { items: [], total: 0, next_offset: null, counts: {} },
};

// Mutation: `SkipLink` dropped from the shell: the first stop is the brand; its click not focusing main: the last fails.
test("the first stop on a page is a skip link, and it moves focus past the header", async () => {
  await mount(App, "/settings/unknown-page", ANSWERS);
  const first = stops(document.body)[0];
  assert.equal(nameOf(first), "Skip to content");
  await act(async () => first.click());
  assert.equal(focused()?.tagName, "MAIN");
});
