// pnpm test
// #1806: Settings > Connections lists each Compare connection as a row with its state, and adds,
// changes and removes one through its own form.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: true, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: null, ...more }) as Field;

const connection = (source: string) =>
  field(`compare.${source}`, "group", {
    fields: [
      field(`compare.${source}.api_key`, "secret", { description: "Its API key, from its Settings > General." }),
      field(`compare.${source}.url`, "text", { description: "Its web address, with its port." }),
    ],
  });
const FIELDS = [field("compare", "group", { fields: [connection("radarr"), connection("sonarr")] })];

const SONARR = { url: "http://sonarr.example:8989", api_key: "compare.sonarr.api_key" };
const SAVED = { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] };

const page = (stored: Record<string, unknown>, reached: Record<string, unknown>): Answers => ({
  settings_get: { fields: FIELDS, values: { compare: stored }, origins: {} },
  // Once a connection is reset nothing names its key.
  secret_list: () => ({
    secrets: Object.entries(stored).map(([source, c]) => {
      const reset = calls.some((call) => call.name === "settings_save" && Array.isArray(call.args.reset));
      const name = (c as { api_key: string }).api_key;
      return { name, set: true, used_by: reset ? [] : [{ by: "settings", field: `compare.${source}.api_key` }] };
    }),
  }),
  compare_test: { sonarr: null, radarr: null, ...reached },
  config_list: { kinds: [{ kind: "jellyfin_sink", folder: "jellyfin_sinks", items: [] }] },
  config_schema: { fields: { jellyfin_sink: [] }, kinds: {} },
  settings_save: SAVED,
  secret_remove: null,
});

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const connections = () => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} });

const row = (source: string) => document.querySelector<HTMLElement>(`[data-connection="${source}"]`);
const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const saves = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args);
const inDialog = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLElement>("button") ?? [])].find((button) => button.textContent?.trim() === name) as HTMLElement;

test("no connection: one empty line and Add, no row", async () => {
  const shown = await mount(connections, "/settings/connections", page({}, {}));
  assert.match(shown.text(), /No Compare connections/);
  assert.equal(row("sonarr"), null);
  assert.ok(shown.find("Add Compare connection", "button"));
});

test("a ready connection: its name, the Secret it names, address and Answering, tested on load without a click", async () => {
  const shown = await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "ready" }));
  assert.equal(row("sonarr")?.querySelector(".row-name")?.textContent, "Sonarr");
  assert.match(row("sonarr")?.textContent ?? "", /compare\.sonarr\.api_key.*http:\/\/sonarr\.example:8989.*Answering/);
  assert.equal(row("radarr"), null);
  assert.equal(calls.filter((call) => call.name === "compare_test").length, 1);
  assert.doesNotMatch(shown.text(), /No Compare connections/);
});

test("a refused key reads Refused in trouble on its own row", async () => {
  await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "refused" }));
  const state = row("sonarr")?.querySelector(".pill-trouble");
  assert.equal(state?.textContent, "Refused");
});

test("another app at the address reads Wrong app, and Test asks again", async () => {
  const shown = await mount(connections, "/settings/connections", page({ radarr: { url: "http://radarr.example:7878", api_key: "compare.radarr.api_key" } }, { radarr: "wrong_app" }));
  assert.equal(row("radarr")?.querySelector(".pill-trouble")?.textContent, "Wrong app");
  await shown.click(shown.find("Test Radarr", "button"));
  assert.equal(calls.filter((call) => call.name === "compare_test").length, 2);
});

test("Add asks for the address and the key, each with a placeholder and a help mark, and saves the key as a Secret", async () => {
  const shown = await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "ready" }));
  await shown.click(shown.find("Add Compare connection", "button"));
  const url = dialog()?.querySelector<HTMLInputElement>('input[aria-label="url"]') as HTMLInputElement;
  const key = dialog()?.querySelector<HTMLInputElement>('input[aria-label="api_key"]') as HTMLInputElement;
  assert.equal(url.placeholder, "http://radarr:7878");
  assert.equal(key.placeholder, "");
  assert.equal(key.value, "");
  assert.equal(key.type, "password");
  const marks = [...(dialog()?.querySelectorAll(".help-mark") ?? [])].map((mark) => mark.getAttribute("aria-label"));
  assert.deepEqual(marks, ["About api_key"]);
  await shown.type(url, "http://radarr.example:7878");
  await shown.type(key, "made-up-radarr-key");
  await shown.click(inDialog("Add"));
  assert.deepEqual(saves(), [
    {
      values: { "compare.radarr.url": "http://radarr.example:7878", "compare.radarr.api_key": "compare.radarr.api_key" },
      secrets: { "compare.radarr.api_key": "made-up-radarr-key" },
    },
  ]);
  assert.equal(dialog(), null);
});

test("Edit shows the key as dots, and saves it unchanged when none is typed", async () => {
  const shown = await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "ready" }));
  await shown.click(shown.find("Edit Sonarr", "button"));
  const key = dialog()?.querySelector<HTMLInputElement>('input[aria-label="api_key"]') as HTMLInputElement;
  assert.equal(key.value, "••••••••");
  await shown.type(dialog()?.querySelector<HTMLInputElement>('input[aria-label="url"]') as HTMLInputElement, "http://sonarr.example:9999");
  await shown.click(inDialog("Save"));
  assert.deepEqual(saves(), [{ values: { "compare.sonarr.url": "http://sonarr.example:9999" }, secrets: {} }]);
});

test("a confirmed Remove drops the connection and its key's Secret", async () => {
  const shown = await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "ready" }));
  const bin = shown.find("Remove Sonarr", "button");
  // Mutation: the row draws a text Remove button again: this fails.
  assert.ok(bin.classList.contains("bin-button"), "the bin");
  assert.equal(words(bin), "", "no text");
  await shown.click(bin);
  await shown.click(shown.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
  assert.deepEqual(saves(), [{ reset: ["compare.sonarr"] }]);
  assert.deepEqual(
    calls.filter((call) => call.name === "secret_remove").map((call) => call.args),
    [{ name: "compare.sonarr.api_key" }],
  );
});

// #2934. Mutation: SecretBox shows the mask while focused: the click-empties line fails; the dialog sends the mask: the unchanged-save line fails.
test("the key field is dots when stored, empty when a click opens it, dots again on leaving, and sends nothing for dots", async () => {
  const shown = await mount(connections, "/settings/connections", page({ sonarr: SONARR }, { sonarr: "ready" }));
  await shown.click(shown.find("Edit Sonarr", "button"));
  const key = () => dialog()?.querySelector<HTMLInputElement>('input[aria-label="api_key"]') as HTMLInputElement;
  assert.equal(key().value, "••••••••");
  await act(async () => key().dispatchEvent(new FocusEvent("focusin", { bubbles: true })));
  assert.equal(key().value, "");
  await shown.leave(key());
  assert.equal(key().value, "••••••••");
  await shown.type(dialog()?.querySelector<HTMLInputElement>('input[aria-label="url"]') as HTMLInputElement, "http://sonarr.example:9999");
  await shown.click(inDialog("Save"));
  assert.deepEqual(saves().map((args) => (args as { secrets: unknown }).secrets), [{}]);
});

test("no page of a stored or missing key says Set, Unset, Missing or the key's format", async () => {
  for (const stored of [{ sonarr: SONARR }, {}]) {
    const shown = await mount(connections, "/settings/connections", page(stored, { sonarr: "ready" }));
    if (Object.keys(stored).length === 0) await shown.click(shown.find("Add Compare connection", "button"));
    else await shown.click(shown.find("Edit Sonarr", "button"));
    assert.doesNotMatch(document.body.textContent ?? "", /\bSet\b|\bUnset\b|Missing|hex/);
    assert.doesNotMatch([...document.querySelectorAll("input")].map((input) => input.placeholder).join(" "), /hex|characters/);
  }
});
