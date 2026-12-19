// pnpm test
// #2227: each Jellyfin server on Settings > Connections says whether it answers, tested when the page opens, after
// a save, and by its Test, in the words Compare connections use.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };
const item = (id: string) => ({ id, errors: [], item: { url: `http://${id}.example:8096/`, api_key: `jellyfin_sink.${id}.api_key` } });

const page = (tested: Record<string, unknown>): Answers => ({
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: `${args.kind}s`, items: args.kind === "jellyfin_sink" ? Object.keys(tested).map(item) : [] }],
  }),
  config_schema: { fields: { jellyfin_sink: [field("url", "text", { required: true })] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
  settings_save: SAVED,
  compare_test: { sonarr: null, radarr: null },
  jellyfin_test: { sinks: tested },
});

const connections = () => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} });
const state = (id: string) => document.querySelector(`[data-item="jellyfin_sink/${id}"] [data-label="State"] .pill`);
const tests = () => calls.filter((call) => call.name === "jellyfin_test").length;
const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const inDialog = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLElement>("button, input") ?? [])].find(
    (element) => element.getAttribute("aria-label") === name || element.textContent?.trim() === name,
  ) as HTMLElement;

// Mutation: JellyfinRows drawn without its state cell: this fails.
test("opening the page tests each server once, without a click: one answers, one does not", async () => {
  await mount(connections, "/settings/connections", page({ den: "ready", attic: "down" }));
  assert.equal(tests(), 1);
  assert.equal(state("den")?.textContent, "Answering");
  assert.ok(!state("den")?.classList.contains("pill-trouble"));
  assert.equal(state("attic")?.textContent, "Not answering");
  assert.ok(state("attic")?.classList.contains("pill-trouble"));
});

test("a refused key reads Refused, and an unset one Not set up", async () => {
  await mount(connections, "/settings/connections", page({ den: "refused", attic: null }));
  assert.equal(state("den")?.textContent, "Refused");
  assert.equal(state("attic")?.textContent, "Not set up");
});

// Mutation: ConfigItemForm's `onSaved` not called: this fails.
test("saving a Jellyfin server tests it once", async () => {
  const shown = await mount(connections, "/settings/connections", page({ den: "ready" }));
  await shown.click(shown.find("Edit den", "button"));
  await shown.type(inDialog("url") as HTMLInputElement, "http://den.example:9000/");
  await shown.click(inDialog("Save"));
  assert.equal(dialog(), null);
  assert.equal(tests(), 2);
});

test("a row's Test asks again", async () => {
  const shown = await mount(connections, "/settings/connections", page({ den: "ready" }));
  await shown.click(shown.find("Test den", "button"));
  assert.equal(tests(), 2);
});
