// pnpm test
// The Jellyfin servers and Plex servers headings carry the one hint on why Bowerbird connects and what it keeps;
// their Add and Edit dialogs carry none but Jellyfin's API key, which says where Jellyfin shows it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, type Answers } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const fields = [
  field("url", "text", { required: true, description: "Its address." }),
  field("sync_watch_data", "switch", { default: false, description: "Reads what was watched." }),
];

const jellyfin = [...fields, field("api_key", "secret", { description: "An API key." })];

const answers: Answers = {
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: `${args.kind}s`, items: [] }] }),
  config_schema: { fields: { jellyfin_sink: jellyfin, plex_server: fields }, kinds: {} },
  secret_list: { secrets: [] },
  settings_get: { fields: [], values: {}, origins: {} },
  compare_test: { sonarr: null, radarr: null },
  jellyfin_test: { sinks: {} },
  plex_test: { servers: {} },
};

const connections = () => createElement(SettingsSubpage, { page: "connections", user: USER, onChanged: () => {} });
const marks = (root: ParentNode) => [...root.querySelectorAll<HTMLElement>("button[aria-label^='About']")].map((mark) => mark.getAttribute("aria-label"));
const tips = () => [...document.querySelectorAll("[role=tooltip]")].map((tip) => tip.textContent ?? "");

// Mutation: a heading left without its mark, or a dialog field drawing its description again: this fails.
test("Jellyfin servers and Plex servers each have a mark, and their Add dialogs only Jellyfin's API key", async () => {
  const first = await mount(connections, "/settings/connections", answers);
  const all = marks(document.body);
  assert.ok(all.includes("About Jellyfin servers"), all.join(" | "));
  assert.ok(all.includes("About Plex servers"), all.join(" | "));
  assert.ok(!tips().some((tip) => /saved|default/i.test(tip)), "no Default explainer in a tip");
  assert.ok(tips().includes(HINTS["connections.jellyfin_sink"]));
  assert.ok(tips().includes(HINTS["connections.plex_server"]));
  for (const kind of ["Jellyfin server", "Plex server"]) {
    const shown = kind === "Jellyfin server" ? first : await mount(connections, "/settings/connections", answers);
    await shown.click(shown.find(`Add ${kind}`, "button"));
    const dialog = document.body.querySelector<HTMLElement>("[role=dialog]");
    assert.ok(dialog?.querySelector("input"), `${kind}: the dialog has its inputs`);
    assert.deepEqual(marks(dialog), kind === "Jellyfin server" ? ["About api_key"] : [], `${kind}: the dialog's hints`);
    assert.doesNotMatch(dialog?.textContent ?? "", /Reads what was watched|Its address/);
  }
});
