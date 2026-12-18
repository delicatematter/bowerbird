// pnpm test
// #1886: a refused value looks one way on a Settings page, in a dialog and on sign-in.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, type ComponentType } from "react";
import type { Field, SessionState, User } from "../src/types.ts";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { SignIn } = await load<{ SignIn: ComponentType<{ state: SessionState; onDone: () => void }> }>("pages/SignIn.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");

test("only FieldError draws a refusal's look", () => {
  const files = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".tsx"));
  const drawn = files.flatMap((file) =>
    readFileSync(join(src, file), "utf8")
      .split("\n")
      .flatMap((line, index) => (line.includes('"field-error"') ? [`${file}:${index + 1}`] : [])),
  );
  assert.deepEqual(drawn.filter((at) => !at.startsWith("fields.tsx")), []);
  assert.equal(drawn.length, 1, "fields.tsx draws it once, in FieldError");
});

/** A refusal's place: its tag and class, its parent's, and whether it is the last thing there. */
const shape = (refusal: Element) => ({
  tag: refusal.tagName,
  className: refusal.className,
  parent: refusal.parentElement?.className,
  row: refusal.closest(".field")?.className.replace(/ changed/, ""),
  last: refusal.nextElementSibling === null,
});

const refusals = (where: Element | Page) =>
  "findAll" in where ? where.findAll((element) => element.className === "field-error") : [...where.querySelectorAll(".field-error")];

const SAVED = { change: "1 Config item", config: [], errors: [], restarting: false, secrets: [], settings: [] };
const STALLED = field("downloads.replace_stalled_after", "span", { default: "1d", expects: "a length of time, like 1w2d, 6h or 90s" });
const MEDIA_PATHS = field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text", { required: true }), field("path", "text", { required: true })] }) });

test("a refusal on a Settings page and one in a dialog have one markup and one case", async () => {
  const settings = await mount(() => createElement(SettingsSubpage, { page: "downloads", user: {} as User, onChanged: () => {} }), "/settings/downloads", {
    settings_get: { fields: [field("downloads", "group", { fields: [STALLED] })], values: { downloads: { replace_stalled_after: "1d" } }, origins: {} },
    config_list: { kinds: [] },
    config_schema: { fields: {}, kinds: {} },
  });
  const stalled = settings.find<HTMLInputElement>("downloads.replace_stalled_after", "input");
  await settings.type(stalled, "soon");
  await settings.leave(stalled);
  const [onPage] = refusals(settings);
  assert.ok(onPage, "the Settings page refuses soon");
  assert.equal(words(onPage), "A length of time, like 1w2d, 6h or 90s");
  const page = shape(onPage);

  const library = await mount(() => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} }), "/settings/storage", {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    config_list: { kinds: [{ kind: "library", folder: "library", items: [] }] },
    config_schema: { fields: { library: [MEDIA_PATHS] }, kinds: {} },
    settings_get: { fields: [], values: {}, origins: {} },
    media_path_check: { folder: true },
    settings_save: { ...SAVED, errors: [{ kind: "library", id: "library", field: "media_paths.films.path", message: "a folder apart from Media path movies" }] },
  });
  await library.click(library.find("Add Media path", "button"));
  const dialog = document.querySelector("[role=dialog]");
  assert.ok(dialog);
  const input = (name: string) => [...dialog.querySelectorAll("input")].find((element) => element.getAttribute("aria-label") === name) as HTMLInputElement;
  await library.type(input("id"), "films");
  await library.type(input("path"), "/srv/films");
  await library.leave(input("path"));
  await library.click([...dialog.querySelectorAll("button")].find((button) => words(button) === "Add") as HTMLElement);
  const [inDialog] = refusals(dialog);
  assert.ok(inDialog, "the dialog shows the save's refusal");
  assert.equal(words(inDialog), "A folder apart from Media path movies");
  assert.deepEqual(shape(inDialog), page);
  assert.deepEqual(page, { tag: "SPAN", className: "field-error", parent: "field-value", row: "field invalid", last: true });
});

test("#2206, #2435: Add Media path shows what the path takes, naming the save path, under the path", async () => {
  const overlap = "A folder that does not hold the save path (/library/downloads)";
  const library = await mount(() => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} }), "/settings/storage", {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    config_list: { kinds: [{ kind: "library", folder: "library", items: [] }] },
    config_schema: { fields: { library: [MEDIA_PATHS] }, kinds: {} },
    settings_get: { fields: [], values: {}, origins: {} },
    media_path_check: { folder: true },
    settings_save: { ...SAVED, errors: [{ kind: "library", id: "library", field: "media_paths.all.path", message: overlap }] },
  });
  await library.click(library.find("Add Media path", "button"));
  const dialog = document.querySelector("[role=dialog]");
  assert.ok(dialog);
  const input = (name: string) => [...dialog.querySelectorAll("input")].find((element) => element.getAttribute("aria-label") === name) as HTMLInputElement;
  await library.type(input("id"), "all");
  await library.type(input("path"), "/library");
  await library.leave(input("path"));
  await library.click([...dialog.querySelectorAll("button")].find((button) => words(button) === "Add") as HTMLElement);
  const shown = refusals(dialog);
  assert.deepEqual(shown.map(words), [overlap], "one refusal, as served");
  assert.equal(shown[0]?.closest(".field")?.getAttribute("data-key"), "path");
});

test("sign-in sent empty says Required at each field, with no browser bubble", async () => {
  const page = await mount(() => createElement(SignIn, { state: { oidc: null, setup: false, password_sign_in: true, user: null, by_oidc: false }, onDone: () => {} }), "/", {});
  const form = page.findAll((element) => element.tagName === "FORM")[0] as HTMLFormElement;
  assert.equal(form.noValidate, true, "the browser's own check is off");
  await page.click(page.find("Sign in", "button"));
  assert.deepEqual(refusals(page).map((refusal) => words(refusal.parentElement as Element)), ["EmailRequired", "PasswordRequired"]);
  await page.type(page.find<HTMLInputElement>("EmailRequired", "label").querySelector("input") as HTMLInputElement, "ada@example.org");
  assert.deepEqual(refusals(page).map(words), ["Required"], "the filled field's refusal goes");
});

// #2607: `max_gone`'s bound is its Field's, so the typed check says what a save would. Mutation: `invalid` reads only the
// percent's form, not `maximum`: 150% passes until Save.
test("max_gone over 100% is refused once its field is left, in the save's words", async () => {
  const library = await mount(() => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} }), "/settings/storage", {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
    config_list: { kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: [], max_gone: "10%" } }] }] },
    config_schema: { fields: { library: [MEDIA_PATHS, field("max_gone", "percent", { default: "10%", maximum: 100, expects: "a percentage, at most 100%" })] }, kinds: {} },
    settings_get: { fields: [], values: {}, origins: {} },
  });
  const input = library.find<HTMLInputElement>("max_gone", "input");
  for (const [typed, refused] of [
    ["150%", ["A percentage, at most 100%"]],
    ["12.5%", []],
  ] as const) {
    await library.type(input, typed);
    await library.leave(input);
    assert.deepEqual(refusals(library).map(words), refused, typed);
  }
});
