// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { SessionState } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Setup } = await load<{ Setup: ComponentType<{ state: SessionState; onDone: () => void }> }>("pages/SignIn.tsx");

test("setup says At least 10 characters under a short password and keeps Create off", async () => {
  const page = await mount(() => createElement(Setup, { state: { oidc: null, setup: true, user: null }, onDone: () => {} }), "/setup", {});
  // A label's words run on into its refusal's.
  const label = (name: string) => page.find<HTMLLabelElement>(new RegExp(`^${name}`), "label");
  const input = (name: string) => label(name).querySelector("input") as HTMLInputElement;
  const refusal = (name: string) => label(name).querySelector(".field-error");
  const create = page.find<HTMLButtonElement>("Create and sign in", "button");
  await page.type(input("Your email"), "ada@example.org");
  await page.type(input("Password"), "ééééééééé");
  await page.type(input("Confirm password"), "ééééééééé");
  assert.equal(words(refusal("Password") as Element), "At least 10 characters");
  assert.equal(create.disabled, true);
  await page.type(input("Password"), "éééééééééé");
  await page.type(input("Confirm password"), "éééééééééé");
  assert.equal(refusal("Password"), null);
  assert.equal(create.disabled, false);
});
