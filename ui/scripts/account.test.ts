// pnpm test
// #2944: Sign-in and Tokens is five sections; Username and Password are edited in their rows and sent by the page's Save.
// Mutation: the Password row drawn whatever `auth.password.enabled` fails the hidden test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, SessionState, User } from "../src/types.ts";
import { calls, done, isBin, load, mount, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const FIELDS = [
  field("auth", "group", {
    fields: [
      field("auth.public_url", "text", { nullable: true }),
      field("auth.password", "group", { fields: [field("auth.password.enabled", "switch", { default: true, description: "Sign in with an email and password." })] }),
      field("auth.oidc", "group", {
        nullable: true,
        fields: [field("auth.oidc.enabled", "switch", { default: true, description: "Sign in with the provider below." }), field("auth.oidc.issuer", "text", { required: true })],
      }),
      field("auth.token_lifetime", "span", { default: "90d" }),
    ],
  }),
];

const SESSION: SessionState = { setup: false, oidc: null, password_sign_in: true, user: ADA, by_oidc: false };

const answers = (auth: Record<string, unknown> = {}, more: Answers = {}): Answers => ({
  settings_get: { fields: FIELDS, values: { auth }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  "/auth/session": SESSION,
  "/auth/sign-in": { session: "a-new-session" },
  user_list: { users: [ADA] },
  user_set: ADA,
  token_list: { tokens: [], mcp_url: "http://127.0.0.1:7979/mcp" },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
  ...more,
});

const open = (auth: Record<string, unknown> = {}, more: Answers = {}) =>
  mount(() => createElement(SettingsSubpage, { page: "account", user: ADA, onChanged: () => {} }), "/settings/account", answers(auth, more));

const row = (key: string) => document.body.querySelector<HTMLElement>(`[data-key="${key}"], [data-own="${key}"]`);
const box = (key: string) => row(key)?.querySelector("input") as HTMLInputElement;
const refusal = (key: string) => row(key)?.querySelector(".field-error")?.textContent;
const sets = () => calls.filter((call) => call.name === "user_set").map((call) => call.args);
const dialogs = () => document.body.querySelectorAll("[role=dialog]").length;

test("the page is five sections: Account, Password, OIDC, Users, Tokens", async () => {
  const page = await open();
  const heads = page.findAll((element) => element.tagName === "H2").map((head) => head.firstChild?.textContent?.trim());
  assert.deepEqual(heads, ["Account", "Password", "OIDC", "Users", "Tokens"]);
});

test("Username saves from its row by the page's Save, with no dialog", async () => {
  const page = await open();
  assert.equal(box("username").value, "Ada");
  await page.type(box("username"), "Ada L");
  assert.equal(dialogs(), 0);
  assert.ok(row("username")?.classList.contains("changed"));
  await page.click(page.find("Save", "button"));
  assert.deepEqual(sets(), [{ display_name: "Ada L" }]);
});

test("a Username over 64 characters reads At most 64 characters and is not sent", async () => {
  const page = await open();
  await page.type(box("username"), "é".repeat(65));
  await page.leave(box("username"));
  assert.equal(refusal("username"), "At most 64 characters");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(sets(), []);
});

test("Password is the shared Secret field: dots when stored, a typed one sent by Save, with no dialog", async () => {
  const page = await open();
  assert.equal(box("password").type, "password");
  assert.equal(box("password").value, "••••••••");
  assert.equal(page.findAll((element) => element.matches("input[type=password]")).length, 1, "no second box");
  await page.type(box("password"), "new white horse");
  assert.equal(dialogs(), 0);
  await page.click(page.find("Save", "button"));
  assert.deepEqual(sets(), [{ password: "new white horse" }]);
});

test("a password under 10 characters is refused at its field and not sent", async () => {
  const page = await open();
  await page.type(box("password"), "ééééééééé");
  await page.leave(box("password"));
  assert.equal(refusal("password"), "At least 10 characters");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(sets(), []);
  assert.equal(refusal("password"), "At least 10 characters");
});

test("with password sign-in off the Password row is not drawn", async () => {
  await open({ password: { enabled: false }, oidc: { issuer: "https://id.example" } });
  assert.equal(row("password"), null);
  assert.ok(row("auth.password.enabled"));
});

test("OIDC has no Remove and the page never says SSO", async () => {
  const page = await open({ public_url: "https://bowerbird.example", oidc: { issuer: "https://id.example" } });
  assert.ok(row("auth.oidc.issuer"));
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && /Remove/.test(element.textContent ?? "") && !!element.closest(".settings-form")).length, 0);
  assert.equal(page.findAll((element) => element.tagName === "BUTTON" && /auth\.oidc/.test(element.getAttribute("aria-label") ?? "") && /^Remove/.test(element.getAttribute("aria-label") ?? "")).length, 0);
  assert.equal(/\bSSO\b/.test(document.body.textContent ?? ""), false);
});

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const input = (label: string) => {
  const found = [...(dialog()?.querySelectorAll("label") ?? [])].find((element) => element.firstChild?.textContent?.trim() === label);
  return found?.control as HTMLInputElement;
};
const button = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((element) => element.textContent?.trim() === name) as HTMLButtonElement;
const dialogRefusal = (label: string) => input(label).closest(".field")?.querySelector(".field-error")?.textContent;

test("Add user says a bad email at the field once it is left", async () => {
  const page = await open();
  await page.click(page.find("Add user", "button"));
  await page.type(input("Email"), "bob");
  assert.equal(dialogRefusal("Email"), undefined, "nothing while typing");
  await act(async () => input("Email").dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
  assert.equal(dialogRefusal("Email"), "An email address, like ada@example.org");
  await page.type(input("Password"), "bobs horse");
  await page.type(input("Confirm password"), "bobs horse");
  assert.equal(button("Add").disabled, true);
  await page.type(input("Email"), "bob@example.com");
  assert.equal(dialogRefusal("Email"), undefined);
  assert.equal(button("Add").disabled, false);
});

test("a refused Copy reads Failed", async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: () => Promise.reject(new Error("refused")) },
  });
  try {
    const page = await open();
    await page.click(page.find("Copy", "button"));
    assert.ok(page.find("Failed", "button"));
  } finally {
    if (before) Object.defineProperty(navigator, "clipboard", before);
    else delete (navigator as { clipboard?: Clipboard }).clipboard;
  }
});

const BEA: User = { id: "usr_bea", email: "bea@example.com", display_name: "Bea", password: true, added_at: "2026-01-03T03:04:05Z" };

// #2823. Mutation: AskFirst draws a text button again: both rows fail.
test("a user row and a token row delete with the bin, each after its confirm", async () => {
  const token = { id: "tok_1", name: "desk", user: "ada@example.com", added_at: "2026-01-02T03:04:05Z", expires_at: null };
  const page = await open({}, {
    user_list: { users: [ADA, BEA] },
    token_list: { tokens: [token], mcp_url: "http://127.0.0.1:7979/mcp" },
    user_remove: BEA,
    token_remove: token,
  });
  for (const [label, call] of [
    ["Remove bea@example.com", "user_remove"],
    ["Revoke desk", "token_remove"],
  ]) {
    const bin = page.find(label, "button");
    assert.ok(isBin(bin), `${label}: the bin`);
    await page.click(bin);
    assert.equal(calls.filter((c) => c.name === call).length, 0, `${label}: asks first`);
    await page.click(page.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
    assert.equal(calls.filter((c) => c.name === call).length, 1, `${label}: sent`);
  }
});

// Mutation: AskFirst drops disabled={busy}: this fails.
test("while a user removal is in flight, the other rows' bins are disabled", async () => {
  const CAL: User = { ...BEA, id: "usr_cal", email: "cal@example.com", display_name: "Cal" };
  let answer: (user: User) => void = () => {};
  const page = await open({}, {
    user_list: { users: [ADA, BEA, CAL] },
    user_remove: () => new Promise<User>((resolve) => (answer = resolve)),
  });
  await page.click(page.find("Remove bea@example.com", "button"));
  await page.click(page.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
  assert.equal(page.find<HTMLButtonElement>("Remove cal@example.com", "button").disabled, true);
  answer(BEA);
});
