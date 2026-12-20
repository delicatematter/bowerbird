// pnpm test
// #2502, #2567: Settings > Metadata holds one relay address with Reset, and this install's id.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

/** Stands in for the project's relay: the page shows whatever default the schema serves. */
const PROJECT = "https://relay.example.net";
const OWN = "https://relay.example.org";
const ADDRESS = field("relay.address", "text", { default: PROJECT, expects: "an address" });

test("Settings > Metadata shows one relay address with Reset, which puts the project's back, and the install id", async () => {
  const page = await mount(() => createElement(SettingsSubpage, { page: "metadata", user: {} as User, onChanged: () => {} }), "/settings/metadata", {
    settings_get: { fields: [field("metadata", "group", { fields: [field("metadata.films", "choice", { choices: ["relay"], default: "relay" }), field("metadata.shows", "choice", { choices: ["relay"], default: "relay" })] }), field("relay", "group", { fields: [ADDRESS] })], values: { metadata: { films: "relay", shows: "relay" }, relay: { address: OWN } }, origins: { "relay.address": "file /state/settings.yaml" } },
    secret_list: { secrets: [] },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
    system_info: { films_source: "radarr_metadata", shows_source: "skyhook", install_id: "made-up-install", certificate: { state: "off" } },
  });
  const rows = page.findAll((element) => element.dataset.key?.startsWith("relay.") ?? false);
  assert.deepEqual(
    rows.map((row) => row.dataset.key),
    ["relay.address"],
    "one address",
  );
  const input = () => page.find<HTMLInputElement>("relay.address", "input");
  assert.equal(input().value, OWN);

  await page.click(page.find(`Reset relay.address to: ${PROJECT}`, "button"));

  assert.equal(input().value, PROJECT);
  const id = page.findAll((element) => element.tagName === "CODE" && words(element) === "made-up-install");
  assert.equal(id.length, 1, "the install id");
});
