// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const LOGIN = field("qbittorrent.login", "group", {
  nullable: true,
  fields: [
    field("qbittorrent.login.username", "text", { required: true, example: "admin" }),
    field("qbittorrent.login.password", "secret", { required: true }),
  ],
});
const QBITTORRENT = field("qbittorrent", "group", { fields: [field("qbittorrent.url", "text", { nullable: true }), LOGIN] });

const downloads = (login: unknown) =>
  mount(() => createElement(SettingsSubpage, { page: "downloads", user: {} as User, onChanged: () => {} }), "/settings/downloads", {
    settings_get: { fields: [QBITTORRENT], values: { qbittorrent: { url: null, login } }, origins: {} },
    secret_list: { secrets: [] },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
  });

const group = (page: Page) => page.findAll((element) => element.tagName === "FIELDSET" && element.dataset.key === "qbittorrent.login")[0];
const refusals = (page: Page) => page.findAll((element) => element.className === "field-error").map(words);
const changed = (page: Page) => page.findAll((element) => element.className === "changed-count").map(words);

test("the login editor lists the user name, then the password, with no refusal and no change on opening", async () => {
  const page = await downloads(null);
  await page.click(page.find("Edit qbittorrent.login", "button"));
  const keys = [...(group(page)?.querySelectorAll(".field") ?? [])].map((row) => row.getAttribute("data-key"));
  assert.deepEqual(keys, ["qbittorrent.login.username", "qbittorrent.login.password"]);
  assert.deepEqual(refusals(page), []);
  assert.deepEqual(changed(page), []);

  const username = page.find<HTMLInputElement>("qbittorrent.login.username", "input");
  await page.type(username, "admin");
  await page.type(username, "");
  assert.deepEqual(refusals(page), [], "not while it is typed in");
  await page.leave(username);
  assert.deepEqual(refusals(page), ["Required"]);
});

test("Remove comes after the login's keys, not where Edit was", async () => {
  const page = await downloads(null);
  await page.click(page.find("Edit qbittorrent.login", "button"));
  const fieldset = group(page);
  assert.ok(fieldset);
  assert.equal(fieldset.querySelector("legend button"), null, "the group's head, where Edit was, holds no button");
  const remove = page.find("Remove qbittorrent.login", "button");
  const lastInput = [...fieldset.querySelectorAll("input")].at(-1);
  assert.ok(lastInput && lastInput.compareDocumentPosition(remove) & Node.DOCUMENT_POSITION_FOLLOWING, "after the last key");

  await page.click(remove);
  assert.ok(page.find("Edit qbittorrent.login", "button"), "an opened login closes again");
  assert.deepEqual(changed(page), []);
});

test("a saved login's Remove drafts the removal", async () => {
  const page = await downloads({ username: "admin", password: "qbittorrent.login.password" });
  await page.click(page.find("Remove qbittorrent.login", "button"));
  assert.ok(page.find("Edit qbittorrent.login", "button"));
  assert.deepEqual(changed(page), ["1 changed", "1 changed"]);
});
