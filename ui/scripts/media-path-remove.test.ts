// pnpm test
// #2222: a Media path's Remove the save would refuse says why in place of its confirm, and no refusal prints a backtick.
// #2518: a Default goes in one save that names the next Default; the last Media path stays.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, SaveFieldError, User } from "../src/types.ts";
import { calls, done, isBin, load, mount, words, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const NONE = { bytes: 0, files: 0, titles: 0 };

/**
 * Settings > Storage with `ids` as Media paths taking films, each refusing its Remove as `refused` says; every save
 * answers `errors`. `films` is the Default of both Kinds.
 */
function library(ids: string[], refused: Record<string, string[]>, errors: SaveFieldError[] = []) {
  const media_paths = ids.map((id) => ({ id, path: `/srv/media/${id}`, placement: [{ kind: "film" }] }));
  let saves = 0;
  return {
    saves: () => saves,
    answers: {
      media_path_list: {
        held: NONE,
        media_paths: media_paths.map(({ id, path, placement }) => ({
          media_path_id: id,
          path,
          placement,
          covered_by: [],
          default_for: [],
          remove_refused: refused[id] ?? [],
          takes_untagged: [],
          effective_methods: ["hardlink"],
          storage: { filesystem: null },
          probe: { found: "hardlink" },
          held: NONE,
        })),
        tags: [],
      },
      config_list: {
        kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths, default_for_films: "films", default_for_shows: "films" } }] }],
      },
      config_schema: {
        fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
        kinds: {},
      },
      media_path_check: { folder: true },
      settings_get: { fields: [], values: {}, origins: {} },
      settings_save: () => {
        saves++;
        return { change: "1 Config item", config: [], errors, restarts: [], secrets: [], settings: [] };
      },
    },
  };
}

const subpage = () => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} });

async function clickRemove(page: Page, id: string) {
  await page.click(page.find(`Remove Media path ${id}`, "button"));
  const open = page.findAll((element) => element.classList.contains("confirm"));
  assert.equal(open.length, 1, "Remove opens its confirm");
  return open[0] as HTMLElement;
}

/** The confirm's destructive buttons. */
const removeAction = (confirm: Element) => [...confirm.querySelectorAll<HTMLButtonElement>("button.danger")];

const saved = () => (calls.filter((call) => call.name === "settings_save").at(-1)?.args.config as { item: Record<string, unknown> }[])[0]?.item;

// Mutations: the confirm leaves out the next Default, or the save sends it apart from the removal: the saved item still
// names `films`, or two saves go.
test("Remove on a Default asks for the next one and saves both in one save", async () => {
  const fixture = library(["standup", "films", "documentaries"], {});
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const confirm = await clickRemove(page, "films");
  const selects = [...confirm.querySelectorAll<HTMLSelectElement>("select")];
  assert.deepEqual(
    selects.map((select) => select.getAttribute("aria-label")),
    ["Every other film then", "Every other show then"],
  );
  assert.deepEqual([...(selects[0] as HTMLSelectElement).options].map((option) => option.value), ["standup", "documentaries"]);
  await page.choose(selects[0] as HTMLSelectElement, "documentaries");
  await page.click(removeAction(confirm)[0] as HTMLElement);
  assert.equal(fixture.saves(), 1);
  const item = saved();
  assert.deepEqual(
    (item?.media_paths as { id: string }[]).map((entry) => entry.id),
    ["standup", "documentaries"],
  );
  assert.deepEqual([item?.default_for_films, item?.default_for_shows], ["documentaries", "standup"]);
});

// Mutation: the last Media path's Remove opens its confirm: the button is live.
test("Remove on the last Media path is disabled", async () => {
  const fixture = library(["films"], { films: ["at least one Media path"] });
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const removes = page.findAll((element) => isBin(element) && (element.getAttribute("aria-label") ?? "").startsWith("Remove ")) as HTMLButtonElement[];
  assert.ok(removes.length > 0);
  for (const remove of removes) assert.equal(remove.disabled, true);
  assert.equal(fixture.saves(), 0);
});

// #2448. Mutations: `withCode` returns the text as it is: the confirm reads the backticks; the refused confirm draws its
// Remove disabled: a Remove button is there.
test("a refused Remove shows the reason, with no backtick, and Keep only", async () => {
  const fixture = library(["films", "standup"], { standup: ["`standup` holds `films`"] });
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const confirm = await clickRemove(page, "standup");
  assert.equal(words(confirm), "standup holds films Keep");
  assert.equal(confirm.querySelector("code")?.textContent, "standup");
  assert.deepEqual(removeAction(confirm), []);
});

test("Remove on a Media path the save takes still asks", async () => {
  const fixture = library(["films", "standup"], {});
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const confirm = await clickRemove(page, "standup");
  assert.match(words(confirm), /^Remove standup\?/);
  assert.equal(confirm.querySelector("select"), null, "no Default to pick");
  assert.equal(removeAction(confirm).length, 1);
});

// Mutation: `withCode` returns the text as it is: the box reads the backticks.
test("a refused save's box shows code in code font, never a backtick", async () => {
  const fixture = library(["films", "standup"], {}, [{ kind: "library", id: "library", field: "media_paths", message: "`standup` holds `films`" }]);
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const confirm = await clickRemove(page, "standup");
  await page.click(removeAction(confirm)[0] as HTMLElement);
  const box = page.findAll((element) => element.classList.contains("error-box"))[0];
  assert.ok(box, "the save's refusal shows");
  assert.doesNotMatch(box.textContent ?? "", /`/);
  assert.equal(box.querySelector("code")?.textContent, "standup");
});

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");

// Mutation: the dialog lists every refusal not at its own fields: the other half of the overlap reads again, keyed.
test("an Edit refusal of a path reads without media_paths.", async () => {
  const inside = "Media path films is inside Media path shows";
  const fixture = library(["films", "shows"], {}, [
    { kind: "library", id: "library", field: "media_paths.films.path", message: inside },
    { kind: "library", id: "library", field: "media_paths.shows.path", message: inside },
  ]);
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  await page.click(page.find("Edit Media path films", "button"));
  const path = [...(dialog()?.querySelectorAll<HTMLInputElement>("input") ?? [])].find((input) => input.getAttribute("aria-label") === "path");
  assert.ok(path);
  await page.type(path, "/srv/media/shows/films");
  await page.leave(path);
  const save = [...(dialog()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((button) => button.textContent?.trim() === "Save");
  assert.ok(save);
  await page.click(save);
  const refusals = [...(dialog()?.querySelectorAll(".field-error") ?? [])].map(words);
  assert.deepEqual(refusals, [inside]);
});

// #2823. Mutation: the Media path's Remove draws a text button again: this fails.
test("a Media path's Remove is the bin", async () => {
  const fixture = library(["films", "standup"], {});
  const page = await mount(subpage, "/settings/storage", fixture.answers);
  const bin = page.find("Remove Media path standup", "button");
  assert.ok(isBin(bin), "the bin");
});
