// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { User } from "../src/types.ts";
import { calls, done, isBin, load, mount } from "./page.ts";

after(done);

const { Account } = await load<{ Account: ComponentType<{ user: User; onChanged: () => void }> }>("pages/Account.tsx");

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };

const open = () =>
  mount(() => createElement(Account, { user: ADA, onChanged: () => {} }), "/settings/account", {
    "/auth/session": { setup: false, oidc: null, password_sign_in: true, user: ADA, by_oidc: false },
    user_list: { users: [ADA] },
    token_list: { tokens: [], mcp_url: "http://127.0.0.1:7979/mcp" },
  });

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");
const input = (label: string) => {
  const found = [...(dialog()?.querySelectorAll("label") ?? [])].find((element) => element.firstChild?.textContent?.trim() === label);
  return found?.control as HTMLInputElement;
};
const button = (name: string) =>
  [...(dialog()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((element) => element.textContent?.trim() === name) as HTMLButtonElement;
const refusal = (label: string) => input(label).closest(".field")?.querySelector(".field-error")?.textContent;

test("Change password names its fields and refuses two different new passwords", async () => {
  const page = await open();
  await page.click(page.find("Change", "button"));
  await page.type(input("Current password"), "correct horse");
  await page.type(input("New password"), "new white horse");
  await page.type(input("Confirm new password"), "new white hose");
  assert.equal(refusal("Confirm new password"), undefined, "nothing while typing");
  await page.leave(input("Confirm new password"));
  assert.equal(refusal("Confirm new password"), "Passwords differ");
  assert.equal(button("Save").disabled, true);
  await act(async () => dialog()?.querySelector("form")?.requestSubmit());
  assert.deepEqual(
    calls.filter((call) => call.name === "user_set"),
    [],
  );

  await page.type(input("Confirm new password"), "new white horse");
  assert.equal(refusal("Confirm new password"), undefined);
  assert.equal(button("Save").disabled, false);
});

test("a new password under 10 characters reads At least 10 characters and keeps Save off", async () => {
  const page = await open();
  await page.click(page.find("Change", "button"));
  await page.type(input("Current password"), "correct horse");
  await page.type(input("New password"), "ééééééééé");
  assert.equal(refusal("New password"), undefined, "nothing while typing");
  await page.leave(input("New password"));
  await page.type(input("Confirm new password"), "ééééééééé");
  assert.equal(refusal("New password"), "At least 10 characters");
  assert.equal(button("Save").disabled, true);
  await page.type(input("New password"), "éééééééééé");
  await page.type(input("Confirm new password"), "éééééééééé");
  assert.equal(refusal("New password"), undefined);
  assert.equal(button("Save").disabled, false);
});

test("a display name over 64 characters reads At most 64 characters and keeps Save off", async () => {
  const page = await open();
  await page.click(page.find("Edit", "button"));
  await page.type(input("Name"), "é".repeat(65));
  await page.leave(input("Name"));
  assert.equal(refusal("Name"), "At most 64 characters");
  assert.equal(button("Save").disabled, true);
  await page.type(input("Name"), "é".repeat(64));
  assert.equal(refusal("Name"), undefined);
  assert.equal(button("Save").disabled, false);
});

test("Add user says a bad email at the field once it is left", async () => {
  const page = await open();
  await page.click(page.find("Add user", "button"));
  await page.type(input("Email"), "bob");
  assert.equal(refusal("Email"), undefined, "nothing while typing");
  await act(async () => input("Email").dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
  assert.equal(refusal("Email"), "An email address, like ada@example.org");
  await page.type(input("Password"), "bobs horse");
  await page.type(input("Confirm password"), "bobs horse");
  assert.equal(button("Add").disabled, true);
  await page.type(input("Email"), "bob@example.com");
  assert.equal(refusal("Email"), undefined);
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
  const page = await mount(() => createElement(Account, { user: ADA, onChanged: () => {} }), "/settings/account", {
    "/auth/session": { setup: false, oidc: null, password_sign_in: true, user: ADA, by_oidc: false },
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
  const page = await mount(() => createElement(Account, { user: ADA, onChanged: () => {} }), "/settings/account", {
    "/auth/session": { setup: false, oidc: null, password_sign_in: true, user: ADA, by_oidc: false },
    user_list: { users: [ADA, BEA, CAL] },
    token_list: { tokens: [], mcp_url: "http://127.0.0.1:7979/mcp" },
    user_remove: () => new Promise<User>((resolve) => (answer = resolve)),
  });
  await page.click(page.find("Remove bea@example.com", "button"));
  await page.click(page.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
  assert.equal(page.find<HTMLButtonElement>("Remove cal@example.com", "button").disabled, true);
  answer(BEA);
});
