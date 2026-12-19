// pnpm test
// #2694: with `auth.password_sign_in` off the sign-in and setup pages show only the OIDC button and Settings hides every
// password box; the switch turns off only from a Session made by OIDC, else it is disabled and says SSO.
// Mutations: the sign-in form drawn whatever the setting fails the sign-in test; the Setup form likewise fails the
// setup test; `by_oidc` ignored fails the OIDC switch test; a pinned field not exempt fails the pinned test; the Add
// User password drawn always fails the Add User test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, SessionState, User } from "../src/types.ts";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

type Pages = { SignIn: ComponentType<{ state: SessionState; onDone: () => void }>; Setup: ComponentType<{ state: SessionState; onDone: () => void }> };
const { SignIn, Setup } = await load<Pages>("pages/SignIn.tsx");
type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };
const state = (password_sign_in: boolean, more: Partial<SessionState> = {}): SessionState => ({ setup: false, oidc: "Example", password_sign_in, user: null, by_oidc: false, ...more });
const passwordBoxes = () => document.body.querySelectorAll("input[type=password]").length;

test("with password sign-in off the sign-in page shows only the OIDC button", async () => {
  const on = await mount(() => createElement(SignIn, { state: state(true), onDone: () => {} }), "/sign-in", {});
  assert.equal(passwordBoxes(), 1);
  on.find("Sign in with Example", "button");
  const off = await mount(() => createElement(SignIn, { state: state(false), onDone: () => {} }), "/sign-in", {});
  assert.equal(passwordBoxes(), 0);
  off.find("Sign in with Example", "button");
});

test("with password sign-in off the setup page shows only the OIDC button", async () => {
  await mount(() => createElement(Setup, { state: state(true, { setup: true }), onDone: () => {} }), "/setup", {});
  assert.equal(passwordBoxes(), 2);
  const off = await mount(() => createElement(Setup, { state: state(false, { setup: true }), onDone: () => {} }), "/setup", {});
  assert.equal(passwordBoxes(), 0);
  off.find("Sign in with Example", "button");
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const fields = (pinned: string | null) => [
  field("auth", "group", {
    fields: [
      field("auth.oidc", "group", { nullable: true, restarts: "Built once at start", fields: [field("auth.oidc.issuer", "text", { required: true })] }),
      field("auth.password_sign_in", "switch", { default: true, pinned }),
    ],
  }),
];

const answers = (session: SessionState, pinned: string | null = null): Answers => ({
  settings_get: { fields: fields(pinned), values: { auth: { public_url: "https://bowerbird.example", oidc: { issuer: "https://id.example" }, password_sign_in: session.password_sign_in } }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  "/auth/session": { ...session, user: ADA },
  user_list: { users: [ADA] },
  token_list: { tokens: [], mcp_url: null },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const open = (session: SessionState, pinned: string | null = null) =>
  mount(() => createElement(SettingsSubpage, { page: "account", user: ADA, onChanged: () => {} }), "/settings/account", answers(session, pinned));
const row = () => document.body.querySelector<HTMLElement>("[data-key='auth.password_sign_in']") as HTMLElement;
const toggle = () => row().querySelector<HTMLButtonElement>("button[role=switch]") as HTMLButtonElement;
const sso = () => row().querySelector(".field-value .origin-word")?.textContent;

test("from a Session made with a password the switch is disabled and says SSO", async () => {
  await open(state(true));
  assert.equal(toggle().getAttribute("aria-checked"), "true");
  assert.equal(toggle().disabled, true);
  assert.equal(sso(), "SSO");
});

test("from a Session made by OIDC the switch turns password sign-in off", async () => {
  const page = await open(state(true, { by_oidc: true }));
  assert.equal(toggle().disabled, false);
  assert.equal(sso(), undefined);
  await page.click(toggle());
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);
  assert.deepEqual(saved.at(-1), { "auth.password_sign_in": false });
});

test("set by the environment the switch reads pinned, not SSO", async () => {
  await open(state(true), "set by BOWERBIRD_AUTH__PASSWORD_SIGN_IN");
  assert.equal(toggle().disabled, true);
  assert.equal(sso(), undefined);
  assert.equal(row().querySelector("[data-origin=Pinned]")?.textContent?.startsWith("Pinned"), true);
});

test("with password sign-in off Settings shows no Password row and Add User asks for no password", async () => {
  const page = await open(state(false, { by_oidc: true }));
  assert.equal(page.findAll((element) => element.tagName === "DT" && element.textContent === "Password").length, 0);
  await page.click(page.find("Add User", "button"));
  assert.equal(passwordBoxes(), 0);
});
