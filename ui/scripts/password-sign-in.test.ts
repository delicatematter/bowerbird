// pnpm test
// #2694, #2944: with `auth.password.enabled` off the sign-in and setup pages show only the OIDC button and Settings hides
// every password box. Password sign-in turns off only from a Session made by OIDC, OIDC only from one made with a
// password, and on only with the DNS name; else the checkbox is disabled and its `?` says why.
// Mutations: the sign-in form drawn whatever the setting fails the sign-in test; the Setup form likewise fails the
// setup test; a pinned field not exempt fails the pinned test; the Password row drawn whatever the setting fails the
// Add User test; OIDC off writing null fails the password Session and kept-fields tests.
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
const PASSWORD = "auth.password.enabled";
const OIDC = "auth.oidc.enabled";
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
      field("auth.public_url", "text", { nullable: true }),
      field("auth.password", "group", { fields: [field("auth.password.enabled", "switch", { default: true, pinned, description: "Sign in with an email and password." })] }),
      field("auth.oidc", "group", {
        nullable: true,
        restarts: "Built once at start",
        fields: [
          field("auth.oidc.enabled", "switch", { default: true, restarts: "Built once at start", description: "Sign in with the provider below." }),
          field("auth.oidc.issuer", "text", { required: true, restarts: "Built once at start" }),
        ],
      }),
    ],
  }),
];

const OIDC_SET = { issuer: "https://id.example" };

const answers = (session: SessionState, auth: Record<string, unknown>, pinned: string | null = null): Answers => ({
  settings_get: { fields: fields(pinned), values: { auth }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  "/auth/session": { ...session, user: ADA },
  user_list: { users: [ADA] },
  token_list: { tokens: [], mcp_url: null },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const withOidc = (session: SessionState) => ({ public_url: "https://bowerbird.example", oidc: OIDC_SET, password: { enabled: session.password_sign_in } });

const open = (session: SessionState, auth: Record<string, unknown> = withOidc(session), pinned: string | null = null) =>
  mount(() => createElement(SettingsSubpage, { page: "account", user: ADA, onChanged: () => {} }), "/settings/account", answers(session, auth, pinned));
const toggle = (key: string) => document.body.querySelector<HTMLButtonElement>(`[data-key='${key}'] button[role=switch]`) as HTMLButtonElement;
/** The first line of a row's `?`: the key's own help, before any state's. */
const help = (key: string) => {
  const mark = document.body.querySelector(`[data-key='${key}'] .help-mark`);
  const tip = document.getElementById(mark?.getAttribute("aria-describedby") ?? "");
  return (tip?.querySelector(".tip-line") ?? tip)?.textContent;
};
const saved = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);

test("in a Session made with a password, password sign-in is disabled and OIDC turns off", async () => {
  const page = await open(state(true));
  assert.equal(toggle(PASSWORD).getAttribute("aria-checked"), "true");
  assert.equal(toggle(PASSWORD).disabled, true);
  assert.equal(help(PASSWORD), "Sign in with Example to turn it off.");
  assert.equal(toggle(OIDC).disabled, false);
  await page.click(toggle(OIDC));
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved().at(-1), { [OIDC]: false });
  assert.equal(/\bSSO\b/.test(document.body.textContent ?? ""), false);
});

test("in a Session made by OIDC, password sign-in turns off and OIDC is disabled", async () => {
  const page = await open(state(true, { by_oidc: true }));
  assert.equal(toggle(OIDC).disabled, true);
  assert.equal(help(OIDC), "Sign in with a password to turn it off.");
  assert.equal(toggle(PASSWORD).disabled, false);
  assert.equal(help(PASSWORD), "Sign in with an email and password.");
  await page.click(toggle(PASSWORD));
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved().at(-1), { [PASSWORD]: false });
});

test("with OIDC off password sign-in is disabled, and OIDC turned on again keeps its fields", async () => {
  const page = await open(state(true), { public_url: "https://bowerbird.example", oidc: { ...OIDC_SET, enabled: false } });
  assert.equal(toggle(PASSWORD).disabled, true);
  assert.equal(help(PASSWORD), "Turn OIDC on first.");
  assert.equal(toggle(OIDC).getAttribute("aria-checked"), "false");
  await page.click(toggle(OIDC));
  const issuer = document.body.querySelector<HTMLInputElement>("[data-key='auth.oidc.issuer'] input");
  assert.equal(issuer?.value, "https://id.example");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved().at(-1), { [OIDC]: true });
});

test("without the DNS name OIDC cannot be turned on", async () => {
  await open(state(true), {});
  assert.equal(toggle(OIDC).getAttribute("aria-checked"), "false");
  assert.equal(toggle(OIDC).disabled, true);
  assert.equal(help(OIDC), "Set the DNS name in Advanced first.");
});

test("set by the environment the switch reads pinned", async () => {
  await open(state(true, { by_oidc: true }), withOidc(state(true)), "set by BOWERBIRD_AUTH__PASSWORD__ENABLED");
  assert.equal(toggle(PASSWORD).disabled, true);
  assert.equal(document.body.querySelector(`[data-key='${PASSWORD}'] [data-origin=Pinned]`)?.textContent?.startsWith("Pinned"), true);
});

test("with password sign-in off Settings shows no Password row and Add User asks for no password", async () => {
  const page = await open(state(false, { by_oidc: true }));
  assert.equal(document.body.querySelector("[data-own='password']"), null);
  await page.click(page.find("Add user", "button"));
  assert.equal(passwordBoxes(), 0);
});
