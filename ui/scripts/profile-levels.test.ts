// pnpm test
// #1474: a refused Level shows the refusal on its row, and a refused value beside its key.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field } from "../src/types.ts";
import { calls, done, load, mount, words, type Page } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, ...more }) as Field;

const RATE = "a size per hour, like 1.8GB/h";
const rate = (key: string) => field(key, "rate", { nullable: true, expects: RATE });
const LEVELS = field("levels", "list", {
  required: true,
  item: field("", "group", { fields: [field("resolution", "choice", { required: true, choices: ["2160p", "1080p", "720p", "sd", "any"] }), rate("min"), rate("max"), rate("target"), field("prefer_hdr", "switch")] }),
});
const ITEM = { levels: [{ resolution: "1080p", max: "10GB/h" }, { resolution: "720p" }] };

type Refused = { field: string; message: string };

const answers = (refused: Refused[]) => ({
  profile_list: { profiles: [], titles: {} },
  config_schema: { fields: { profile: [LEVELS] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: ITEM }] }] },
  settings_save: { errors: refused.map((error) => ({ kind: "profile", id: "made-up", ...error })) },
});

const MadeUp = () => createElement(ProfilePage, { id: "made-up" });

/** The page after typing `text` into the input named `name` and saving, answered with `refused`. */
async function saved(refused: Refused[], name: string, text: string): Promise<Page> {
  const page = await mount(MadeUp, "/settings/profiles/made-up", answers(refused));
  await page.type(page.find<HTMLInputElement>(name, "input"), text);
  await page.click(page.find("Save", "button"));
  assert.equal(page.findAll((element) => element.className === "field-error").length, 1, "one refusal");
  return page;
}

/** A Level's row, counted from 1 as its inputs are named. */
const level = (page: Page, n: number) => words(page.findAll((element) => element.tagName === "TR")[n]);

test("min over max reads on that Level's row and no other", async () => {
  const page = await saved([{ field: "levels.0", message: "min over max" }], "levels 1 min", "20GB/h");
  assert.match(level(page, 1), /Min over max/);
  assert.doesNotMatch(level(page, 2), /Min over max/);
});

// #1886: as the ends cross, before any Save.
test("a min typed over its max is refused on its row at once", async () => {
  const page = await mount(MadeUp, "/settings/profiles/made-up", answers([]));
  await page.type(page.find<HTMLInputElement>("levels 1 min", "input"), "20GB/h");
  assert.match(level(page, 1), /Min over max/);
  await page.type(page.find<HTMLInputElement>("levels 1 min", "input"), "5GB/h");
  assert.doesNotMatch(level(page, 1), /Min over max/);
});

test("a refused target reads beside that Level's target", async () => {
  const page = await saved([{ field: "levels.1.target", message: RATE }], "levels 2 target", "lots");
  const cell = page.find<HTMLInputElement>("levels 2 target", "input").closest("td");
  assert.ok(cell);
  assert.equal(words(cell), "A size per hour, like 1.8GB/h");
  assert.doesNotMatch(level(page, 1), /size per hour/i);
});

// #2252: each Level's Prefer HDR is the shared switch, saved on that Level alone.
// Mutation: `prefer_hdr` left out of the editor's columns: no switch is found.
test("a Level's prefer_hdr switch saves on that Level", async () => {
  const page = await mount(MadeUp, "/settings/profiles/made-up", answers([]));
  const on = page.find<HTMLButtonElement>("levels 1 prefer_hdr", "button");
  assert.equal(on.getAttribute("role"), "switch");
  await page.click(on);
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.config);
  assert.deepEqual(saved, [[{ kind: "profile", id: "made-up", item: { levels: [{ resolution: "1080p", max: "10GB/h", prefer_hdr: true }, { resolution: "720p" }] } }]]);
});
