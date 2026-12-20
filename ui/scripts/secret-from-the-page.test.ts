// pnpm test
// #2700: the environment sets no Secret, so a Secret field is never drawn pinned: inside a group the environment
// locks, the client secret is still typed on the page and sent in `secrets`. The group reads Not set up while that
// Secret is neither set nor typed. The MCP address reads like the Redirect URL row, with Copy.
// Mutations: a field disabled while its group is pinned fails the typing test; NotSetUp ignoring a typed value fails
// the Not set up test; McpAddress back to a plain code element fails the MCP test.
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

// As the server draws a group the environment sets whole: every key pinned but its Secret.
const PINNED = "set by environment BOWERBIRD_AUTH__OIDC";
const OIDC = field("auth.oidc", "group", {
  nullable: true,
  pinned: PINNED,
  fields: [
    field("auth.oidc.enabled", "switch", { default: true, pinned: PINNED }),
    field("auth.oidc.issuer", "text", { required: true, pinned: PINNED }),
    field("auth.oidc.client_secret", "secret", { required: true, expects: "a Secret's name" }),
  ],
});
const PASSWORD = field("auth.password", "group", { fields: [field("auth.password.enabled", "switch", { default: true })] });
const FIELDS = [field("auth", "group", { fields: [field("auth.public_url", "text", { nullable: true }), PASSWORD, OIDC] })];

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };
const MCP = "https://bowerbird.example/mcp";

const answers = (secretSet: boolean): Answers => ({
  settings_get: {
    fields: FIELDS,
    values: { auth: { public_url: "https://bowerbird.example", oidc: { issuer: "https://id.example", client_secret: "auth.oidc.client_secret" } } },
    origins: { "auth.oidc": "environment BOWERBIRD_AUTH__OIDC" },
    restarting: false,
  },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: secretSet ? [{ name: "auth.oidc.client_secret", set: true, used_by: [] }] : [] },
  system_info: { version: "0.1.0", commit: "unknown", install_id: "made-up-install", certificate: { state: "off" } },
  "/auth/session": { setup_needed: false, oidc: null, user: ADA },
  user_list: { users: [ADA] },
  token_list: { tokens: [], mcp_url: MCP },
  settings_save: { change: "1 Secret", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const open = (secretSet: boolean) =>
  mount(() => createElement(SettingsSubpage, { page: "account", user: ADA, onChanged: () => {} }), "/settings/account", answers(secretSet));
/** The OIDC section's heading, where Not set up shows. */
const legend = (page: Awaited<ReturnType<typeof open>>) =>
  (page.findAll((element) => element.tagName === "H2" && !!element.textContent?.startsWith("OIDC"))[0] as HTMLElement).textContent ?? "";
const secretBox = (page: Awaited<ReturnType<typeof open>>) =>
  page.findAll((element) => element.matches("[data-key='auth.oidc.client_secret'] input"))[0] as HTMLInputElement | undefined;

test("with the rest of the group pinned, the client secret is typed on the page and sent as a Secret", async () => {
  const page = await open(false);
  assert.ok(page.findAll((element) => element.matches("[data-key='auth.oidc.issuer'] .pinned-value")).length > 0, "issuer pinned");
  const box = secretBox(page);
  assert.ok(box, "a box to type the client secret in");
  assert.equal(box.disabled, false);
  await page.type(box, "typed-on-the-page");
  await page.click(page.find("Save", "button"));
  const save = calls.find((call) => call.name === "settings_save")?.args;
  assert.deepEqual(save?.secrets, { "auth.oidc.client_secret": "typed-on-the-page" });
  assert.equal(Object.keys((save?.values as Record<string, unknown> | undefined) ?? {}).length, 0, "the group stays as the environment set it");
});

test("the group reads Not set up while its client secret is neither set nor typed", async () => {
  const unset = await open(false);
  assert.match(legend(unset), /Not set up/);
  await unset.type(secretBox(unset) as HTMLInputElement, "x");
  assert.doesNotMatch(legend(unset), /Not set up/, "typed");
  const set = await open(true);
  assert.doesNotMatch(legend(set), /Not set up/, "set");
});

test("the MCP address reads like the Redirect URL row, and Copy copies it", async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  const written: string[] = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => void written.push(text) } });
  try {
    const page = await open(true);
    const row = page.findAll((element) => element.tagName === "DT" && element.textContent === "MCP")[0]?.nextElementSibling as HTMLElement;
    assert.equal(row.querySelector(".pinned-value")?.textContent, MCP);
    await page.click(page.find("Copy MCP", "button"));
    assert.deepEqual(written, [MCP]);
  } finally {
    if (before) Object.defineProperty(navigator, "clipboard", before);
    else delete (navigator as { clipboard?: Clipboard }).clipboard;
  }
});
