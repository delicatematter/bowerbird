// node --test scripts/
// #1803: each Level is a bar with its minimum, target and maximum; Default marks the user's New Want Profile, and any
// other Profile becomes it in one action. The editor's handles and numbers move together.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import type { Field, LevelSummary, ProfileSummary } from "../src/types.ts";
import { calls, done, load, mount, settle, words, type Page } from "./page.ts";

after(done);

const { Profiles, ProfilePage } = await load<{ Profiles: ComponentType; ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

/** Sizes per hour, as `two_hours` serves them: twice the Rate. */
const level = (resolution: LevelSummary["resolution"], min: string | null, target: string | null, max: string | null): LevelSummary => {
  const twice = (rate: string | null) => (rate == null ? null : `${Number(rate.replace(/GB$/, "")) * 2}GB`);
  return {
    resolution,
    two_hours: { min: twice(min), target: twice(target), max: twice(max), on_target_min: null, on_target_max: null },
  };
};

const profile = (id: string, levels: LevelSummary[], origin: ProfileSummary["origin"] = "builtin") =>
  ({ id, origin, levels, item: { levels: [] }, choose_after: "1h", tolerance: "10%", description: null }) as ProfileSummary;

const PROFILES = [
  profile("made-up-hd", [level("1080p", "2GB", "5GB", "10GB")]),
  profile("made-up-small", [level("720p", null, null, "3GB")], "config"),
];

/** The Profiles page, the signed-in user's default first `made-up-hd`; `new_want_profile_set` moves it. */
async function profilesPage(): Promise<Page> {
  let chosen = "made-up-hd";
  return mount(Profiles, "/settings/profiles", {
    profile_list: () => ({ profiles: PROFILES, new_want_profile_id: chosen, titles: { "made-up-hd": 3 } }),
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-small", errors: [], item: { levels: [] } }] }] },
    new_want_profile_set: (args: Record<string, unknown>) => {
      chosen = String(args.profile_id);
      return { new_want_profile_id: chosen };
    },
  });
}

const row = (page: Page, id: string) => {
  const found = page.findAll((element) => element.dataset.item === `profile/${id}`)[0];
  assert.ok(found, id);
  return found;
};

/** A mark's place along the track, in percent. */
const leftOf = (element: Element | null) => parseFloat((element as HTMLElement | null)?.style.left ?? "NaN");

test("a Level's bar shows its minimum, target and maximum at their places", async () => {
  const page = await profilesPage();
  const bar = row(page, "made-up-hd").querySelector(".level-bar");
  assert.ok(bar);
  assert.equal(words(bar.querySelector(".level-label-min")!), "min 2GB/h");
  assert.equal(words(bar.querySelector(".level-label-target")!), "target 5GB/h");
  assert.equal(words(bar.querySelector(".level-label-max")!), "max 10GB/h");
  const range = bar.querySelector<HTMLElement>("[data-mark=range]");
  const from = leftOf(range);
  const to = from + parseFloat(range?.style.width ?? "NaN");
  const target = leftOf(bar.querySelector("[data-mark=target]"));
  assert.ok(from < target && target < to, `${from} < ${target} < ${to}`);
  assert.match(words(row(page, "made-up-hd")), /1080p/);
});

test("a Level with no minimum runs open to the left and shows no minimum", async () => {
  const page = await profilesPage();
  const bar = row(page, "made-up-small").querySelector(".level-bar");
  assert.ok(bar);
  assert.equal(bar.querySelector(".level-label-min"), null);
  assert.equal(bar.querySelector("[data-mark=target]"), null);
  assert.equal(words(bar.querySelector(".level-label-max")!), "max 3GB/h");
  const range = bar.querySelector<HTMLElement>("[data-mark=range]");
  assert.ok(range?.classList.contains("open-start"));
  assert.equal(leftOf(range), 0);
});

test("Default marks the user's Profile alone, and every row reads the same whatever its origin", async () => {
  const page = await profilesPage();
  assert.match(words(row(page, "made-up-hd")), /Default/);
  assert.doesNotMatch(words(row(page, "made-up-small")), /Default/);
  assert.equal(row(page, "made-up-hd").querySelector("[aria-label='Make made-up-hd default']"), null);
  assert.match(words(row(page, "made-up-hd")), /3 Titles/);
  assert.doesNotMatch(page.text(), /Built in|new Wants for/);
});

test("Make default saves at once and moves the badge", async () => {
  const page = await profilesPage();
  await page.click(page.find("Make made-up-small default", "button"));
  assert.deepEqual(
    calls.filter((call) => call.name === "new_want_profile_set").map((call) => call.args),
    [{ profile_id: "made-up-small" }],
  );
  // The page reads profile_list again a moment after the action.
  await new Promise((resolve) => setTimeout(resolve, 300));
  await settle();
  assert.match(words(row(page, "made-up-small")), /Default/);
  assert.doesNotMatch(words(row(page, "made-up-hd")), /Default/);
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, ...more }) as Field;
const rate = (key: string) => field(key, "rate", { nullable: true });
const LEVELS = field("levels", "list", {
  item: field("", "group", { fields: [field("resolution", "choice", { required: true, choices: ["1080p", "720p"] }), rate("min"), rate("max"), rate("target")] }),
});

test("in the editor a handle writes its number, and a typed number moves its handle", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-small" }), "/settings/profiles/made-up-small", {
    profile_list: { profiles: [], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [LEVELS] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-small", errors: [], item: { levels: [{ resolution: "720p", max: "3GB/h" }] } }] }] },
  });
  const handle = page.find<HTMLInputElement>("levels 1 max handle", "input");
  const unset = page.find<HTMLInputElement>("levels 1 min handle", "input");
  assert.ok(unset.classList.contains("unset"));
  assert.equal(unset.value, "0");

  // The scale runs 250MB/h to 250GB/h on a log: the middle is 7.9GB/h, 1GB/h a fifth of the way.
  await page.type(handle, "500");
  assert.equal(page.find<HTMLInputElement>("levels 1 max", "input").value, "7.9GB/h");

  const before = Number(page.find<HTMLInputElement>("levels 1 target handle", "input").value);
  await page.type(page.find<HTMLInputElement>("levels 1 target", "input"), "1GB/h");
  const after = page.find<HTMLInputElement>("levels 1 target handle", "input");
  assert.ok(!after.classList.contains("unset"));
  assert.equal(Number(after.value), 201, `moved from ${before}`);
});

test("a handle's end stops at the other end", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-small" }), "/settings/profiles/made-up-small", {
    profile_list: { profiles: [], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [LEVELS] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-small", errors: [], item: { levels: [{ resolution: "720p", min: "1GB/h", max: "2.5GB/h" }] } }] }] },
  });
  await page.type(page.find<HTMLInputElement>("levels 1 min handle", "input"), "900");
  assert.equal(page.find<HTMLInputElement>("levels 1 min", "input").value, "2.5GB/h");
});

test("an arrow key moves a handle one two-digit value", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-small" }), "/settings/profiles/made-up-small", {
    profile_list: { profiles: [], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [LEVELS] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-small", errors: [], item: { levels: [{ resolution: "720p", max: "23GB/h" }] } }] }] },
  });
  const press = async (key: string) => {
    const handle = page.find<HTMLInputElement>("levels 1 max handle", "input");
    await act(async () => handle.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));
    return page.find<HTMLInputElement>("levels 1 max", "input").value;
  };
  assert.equal(await press("ArrowRight"), "24GB/h");
  assert.equal(await press("ArrowDown"), "23GB/h");
  assert.equal(await press("ArrowLeft"), "22GB/h");
});
