// pnpm test
// #2661: Settings > Metadata has one Relay switch over `metadata.films` and `metadata.shows`, which shows the relay
// address when on and the TMDB and TheTVDB keys when off, and Rotate, which makes a new Install ID.
// Mutations: the switch writing only `metadata.films` fails the save test; both key boxes drawn with the switch on
// fails the on test; Rotate not setting the answer's id fails the Rotate test.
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

const FIELDS = [
  field("metadata", "group", { fields: [field("metadata.films", "choice", { choices: ["tmdb", "relay"], default: "relay" }), field("metadata.shows", "choice", { choices: ["tmdb", "skyhook", "relay"], default: "relay" })] }),
  field("relay", "group", { fields: [field("relay.address", "text", { default: "https://relay.example.net" })] }),
  field("tmdb", "group", { fields: [field("tmdb.api_key", "secret", { nullable: true })] }),
  field("tvdb", "group", { fields: [field("tvdb.api_key", "secret", { nullable: true })] }),
];

const answers = (films: string, shows: string): Answers => ({
  settings_get: { fields: FIELDS, values: { metadata: { films, shows }, relay: { address: "https://relay.example.net" } }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  system_info: { films_source: films, shows_source: shows, install_id: "made-up-install", certificate: { state: "off" } },
  install_rotate: { install_id: "made-up-rotated" },
  settings_save: { change: "2 settings", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const open = (films: string, shows: string) =>
  mount(() => createElement(SettingsSubpage, { page: "metadata", user: {} as User, onChanged: () => {} }), "/settings/metadata", answers(films, shows));
const keys = (page: Awaited<ReturnType<typeof open>>) =>
  page.findAll((element) => element.matches(".field") && element.dataset.key !== undefined).map((row) => row.dataset.key);

test("with the Relay switch on, the relay address shows and no credential box does", async () => {
  const page = await open("relay", "relay");
  assert.equal(page.find("Relay", "button").getAttribute("aria-checked"), "true");
  assert.deepEqual(keys(page), ["metadata.films", "relay.address"]);
});

test("with the Relay switch off, the two credential boxes show and the relay address does not", async () => {
  const page = await open("tmdb", "skyhook");
  assert.equal(page.find("Relay", "button").getAttribute("aria-checked"), "false");
  assert.deepEqual(keys(page), ["metadata.films", "tmdb.api_key", "tvdb.api_key"]);
  assert.equal(page.findAll((element) => element.classList.contains("required-mark")).length, 1, "only the TMDB key is missing");
});

test("the switch sets both sources, and Save sends them", async () => {
  const page = await open("relay", "relay");
  await page.click(page.find("Relay", "button"));
  assert.deepEqual(keys(page), ["metadata.films", "tmdb.api_key", "tvdb.api_key"]);
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);
  assert.deepEqual(saved, [{ "metadata.films": "tmdb", "metadata.shows": "skyhook" }]);
});

test("Rotate asks for a new Install ID and shows it", async () => {
  const page = await open("relay", "relay");
  const shown = () => page.findAll((element) => element.tagName === "CODE" && element.textContent === "made-up-install");
  assert.equal(shown().length, 1);
  await page.click(page.find("Rotate", "button"));
  assert.equal(calls.filter((call) => call.name === "install_rotate").length, 1);
  assert.equal(page.findAll((element) => element.tagName === "CODE" && element.textContent === "made-up-rotated").length, 1);
  assert.equal(shown().length, 0, "the old id is gone");
});

test("a TMDB key that is set is not missing", async () => {
  const given = answers("tmdb", "skyhook");
  given.secret_list = { secrets: [{ name: "tmdb.api_key", set: true, used_by: [] }] };
  const page = await mount(() => createElement(SettingsSubpage, { page: "metadata", user: {} as User, onChanged: () => {} }), "/settings/metadata", given);
  assert.equal(page.findAll((element) => element.classList.contains("required-mark")).length, 0);
});

test("tvdb.pin and tmdb.rate_limit are drawn under Advanced, raw, and not on Metadata", async () => {
  const given = answers("tmdb", "skyhook");
  const limit = (key: string) => field(key, "group", { fields: [field(`${key}.burst`, "number", { default: 10 })] });
  const fields = [
    field("tmdb", "group", { fields: [field("tmdb.api_key", "secret", { nullable: true }), limit("tmdb.rate_limit")] }),
    field("tvdb", "group", { fields: [field("tvdb.api_key", "secret", { nullable: true }), field("tvdb.pin", "secret", { nullable: true })] }),
  ];
  given.settings_get = { ...(given.settings_get as object), fields } as never;
  given.system_info = { ...(given.system_info as object), version: "0.1.0", commit: "unknown" };
  const row = (page: Awaited<ReturnType<typeof open>>) =>
    page.findAll((element) => element.matches(".field") && element.dataset.key !== undefined).map((found) => found.dataset.key);
  const advanced = await mount(() => createElement(SettingsSubpage, { page: "advanced", user: {} as User, onChanged: () => {} }), "/settings/advanced", given);
  const drawn = row(advanced);
  assert.ok(["tvdb.pin", "tmdb.rate_limit"].every((key) => drawn.includes(key)), `drawn: ${drawn}`);
  assert.ok(!drawn.includes("tmdb.api_key") && !drawn.includes("tvdb.api_key"), "the keys stay on Metadata");
  const metadata = await mount(() => createElement(SettingsSubpage, { page: "metadata", user: {} as User, onChanged: () => {} }), "/settings/metadata", given);
  assert.deepEqual(row(metadata), ["metadata.films", "tmdb.api_key", "tvdb.api_key"]);
});
