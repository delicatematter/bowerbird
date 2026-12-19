// pnpm test
// #2769: each Plex server on Settings > Connections says whether it answers, tested when the page opens and by its
// Test, in the words Jellyfin servers use.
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
const item = (id: string) => ({ id, errors: [], item: { url: `http://${id}.example:32400/`, token: `plex_server.${id}.token` } });

const page = (tested: Record<string, unknown>): Answers => ({
  config_list: (args: Record<string, unknown>) =>
    args.kind === "plex_server"
      ? { kinds: [{ kind: "plex_server", folder: "plex_servers", items: Object.keys(tested).map(item) }] }
      : { kinds: [{ kind: args.kind, folder: `${args.kind}s`, items: [] }] },
  config_schema: { fields: { plex_server: [field("url", "text", { required: true })], jellyfin_sink: [] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
  compare_test: { sonarr: null, radarr: null },
  jellyfin_test: { sinks: {} },
  plex_test: { servers: tested },
});

const connections = () => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} });
const state = (id: string) => document.querySelector(`[data-item="plex_server/${id}"] [data-label="State"] .pill`);
const tests = () => calls.filter((call) => call.name === "plex_test").length;

// Mutation: `plex_server` left out of the tested kinds in SettingsBlocks.tsx: no state shows and no test is called.
test("opening the page lists Plex servers and tests each once: one answers, one is refused, one is not set up", async () => {
  const shown = await mount(connections, "/settings/connections", page({ den: "ready", attic: "refused", loft: null }));
  assert.ok(shown.text().includes("Plex servers"));
  assert.equal(tests(), 1);
  assert.equal(state("den")?.textContent, "Answering");
  assert.equal(state("attic")?.textContent, "Refused");
  assert.equal(state("loft")?.textContent, "Not set up");
});

test("a Plex row's Test asks again", async () => {
  const shown = await mount(connections, "/settings/connections", page({ den: "ready" }));
  await shown.click(shown.find("Test den", "button"));
  assert.equal(tests(), 2);
});
