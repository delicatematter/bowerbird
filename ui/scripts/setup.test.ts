// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { SessionState } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Setup } = await load<{ Setup: ComponentType<{ state: SessionState; onDone: () => void }> }>("pages/SignIn.tsx");

const sent: unknown[] = [];

const open = async () => {
  sent.length = 0;
  const page = await mount(() => createElement(Setup, { state: { oidc: null, setup: true, password_sign_in: true, user: null, by_oidc: false }, onDone: () => {} }), "/setup", {
    "/auth/setup": () => (sent.push(true), {}),
  });
  // A label's words run on into its refusal's.
  const label = (name: string) => page.find<HTMLLabelElement>(new RegExp(`^${name}`), "label");
  const input = (name: string) => label(name).querySelector("input") as HTMLInputElement;
  const refusal = (name: string) => label(name).querySelector(".field-error");
  return { page, input, refusal };
};

test("setup says At least 10 characters under a short password", async () => {
  const { page, input, refusal } = await open();
  const create = page.find<HTMLButtonElement>("Create and sign in", "button");
  await page.type(input("Your email"), "ada@example.org");
  await page.type(input("Password"), "ééééééééé");
  await page.leave(input("Password"));
  await page.type(input("Confirm password"), "ééééééééé");
  assert.equal(words(refusal("Password") as Element), "At least 10 characters");
  await page.type(input("Password"), "éééééééééé");
  await page.type(input("Confirm password"), "éééééééééé");
  assert.equal(refusal("Password"), null);
  assert.equal(create.disabled, false);
});

test("setup says Passwords differ only once Confirm password is left", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Password"), "correct horse");
  await page.leave(input("Password"));
  await page.type(input("Confirm password"), "c");
  assert.equal(refusal("Confirm password"), null, "nothing while typing");
  await page.leave(input("Confirm password"));
  assert.equal(words(refusal("Confirm password") as Element), "Passwords differ");
  await page.type(input("Confirm password"), "correct horse");
  assert.equal(refusal("Confirm password"), null);
});

test("setup says nothing of a half-typed email until the field is left", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Your email"), "ada");
  assert.equal(refusal("Your email"), null, "nothing while typing");
  await page.leave(input("Your email"));
  assert.equal(words(refusal("Your email") as Element), "An email address, like ada@example.org");
});

test("pressing Create shows every refusal on setup, in fields never left too", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Your email"), "ada");
  await page.click(page.find("Create and sign in", "button"));
  assert.equal(words(refusal("Your email") as Element), "An email address, like ada@example.org");
  assert.equal(words(refusal("Password") as Element), "Required");
});

// #2605. Mutations: Create disabled by a refusal (the click does nothing and says nothing); the submit sending past one.
test("Create is never off for a refusal: a click shows why and sends nothing", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Your email"), "ada@example.org");
  await page.type(input("Password"), "correct horse battery");
  await page.type(input("Confirm password"), "correct horse");
  const create = page.find<HTMLButtonElement>("Create and sign in", "button");
  assert.equal(create.disabled, false);
  await page.click(create);
  assert.equal(words(refusal("Confirm password") as Element), "Passwords differ");
  assert.equal(sent.length, 0);
  await page.type(input("Password"), "short");
  await page.click(create);
  assert.equal(words(refusal("Password") as Element), "At least 10 characters");
  assert.equal(sent.length, 0);
  await page.type(input("Password"), "correct horse battery");
  await page.type(input("Confirm password"), "correct horse battery");
  await page.click(create);
  assert.equal(sent.length, 1);
});

// #2605. Mutation: a refusal read from the field's last edit only (it clears when another field is edited).
test("a field's refusal stays until that field is fixed, whichever other field is edited", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Your email"), "ada");
  await page.leave(input("Your email"));
  await page.type(input("Password"), "correct horse battery");
  await page.type(input("Confirm password"), "correct horse battery");
  assert.equal(words(refusal("Your email") as Element), "An email address, like ada@example.org");
  await page.click(page.find("Create and sign in", "button"));
  await page.type(input("Password"), "another horse battery");
  assert.equal(words(refusal("Your email") as Element), "An email address, like ada@example.org");
  await page.type(input("Your email"), "ada@example.org");
  assert.equal(refusal("Your email"), null);
});

// #2634. Mutation: the refusal drawn before its input, or the form not holding its line.
test("the email refusal sits on its own line under the input, in a card wide enough for it", async () => {
  const { page, input, refusal } = await open();
  await page.type(input("Your email"), "notanemail");
  await page.leave(input("Your email"));
  const email = refusal("Your email") as Element;
  assert.equal(words(email), "An email address, like ada@example.org");
  assert.equal(email.previousElementSibling, input("Your email"));
  assert.ok(email.closest("form")?.classList.contains("steady"));
});
