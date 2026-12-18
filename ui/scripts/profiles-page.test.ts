// pnpm test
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
  ({ id, origin, levels, item: { levels: [] }, choose_after: "1h", tolerance: "20%", description: null }) as ProfileSummary;

const PROFILES = [
  profile("made-up-hd", [level("1080p", "2GB", "5GB", "10GB")]),
  profile("made-up-small", [level("720p", null, null, "3GB")], "added"),
];

/** The Profiles page, the signed-in user's default first `made-up-hd`; `new_want_profile_set` moves it. */
async function profilesPage(): Promise<Page> {
  let chosen = "made-up-hd";
  return mount(Profiles, "/settings/profiles", {
    profile_list: () => ({ profiles: PROFILES, new_want_profile_id: chosen, titles: { "made-up-hd": 3 }, remove_refused: {} }),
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

/** The Profiles page with `made-up-small`, a file of its own, had by `titles` Titles; the server refuses its removal as `refused` says. */
const removable = (titles: number, refused?: string[]) =>
  mount(Profiles, "/settings/profiles", {
    profile_list: {
      profiles: PROFILES,
      new_want_profile_id: "made-up-hd",
      titles: titles ? { "made-up-small": titles } : {},
      remove_refused: refused ? { "made-up-small": refused } : {},
    },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-small", errors: [], item: { levels: [] } }] }] },
    settings_save: { errors: [], config: [], settings: [], secrets: [], restarting: false, change: "1 Config item" },
  });

const saves = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args.config);

// #2219, #2310: the save refuses it, as its Titles would be left on a Profile that is gone; the server says so.
// #2448: a confirm that cannot act offers Keep alone, as a Media path's does.
// Mutation: the row ignores `remove_refused`: it asks "Remove made-up-small?" and Remove is live.
test("Remove on a Profile the save refuses says the server's reason and offers Keep alone", async () => {
  const page = await removable(2, ["used by 2 Titles: A Film (2001), Another Film (2001)"]);
  await page.click(page.find("Remove made-up-small", "button"));
  const confirm = page.findAll((element) => element.classList.contains("confirm"))[0];
  assert.ok(confirm);
  assert.match(words(confirm), /^Used by 2 Titles: A Film \(2001\), Another Film \(2001\) Keep$/);
  assert.equal(confirm.querySelector("button.danger"), null);
  assert.deepEqual(saves(), []);
});

// The confirm in the actions cell squeezed the bars: it opens in a row of its own.
test("Remove on a Profile no Title has asks in a row of its own, then removes it", async () => {
  const page = await removable(0);
  await page.click(page.find("Remove made-up-small", "button"));
  assert.equal(row(page, "made-up-small").querySelector(".confirm"), null);
  assert.match(page.text(), /Remove made-up-small\?/);
  await page.click(page.find("Remove", "button"));
  assert.deepEqual(saves(), [[{ kind: "profile", id: "made-up-small", item: null }]]);
});

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, ...more }) as Field;
const rate = (key: string) => field(key, "rate", { nullable: true });
const LEVELS = field("levels", "list", {
  item: field("", "group", { fields: [field("resolution", "choice", { required: true, choices: ["1080p", "720p"] }), rate("min"), rate("max"), rate("target"), field("prefer_hdr", "switch")] }),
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

// #2018: a saved built-in Profile puts the built-in back with Reset; a Profile of a new id goes with Remove. A reset's
// confirm names the Titles that use it; #2219: a Profile Titles use is never removed.
test("a saved built-in reads Reset, one of a new id Remove, and a reset's confirm names its Titles", async () => {
  const item = (id: string) => ({ id, errors: [], item: { levels: [] } });
  const page = await mount(Profiles, "/settings/profiles", {
    profile_list: {
      profiles: [profile("made-up-hd", [], "replaces_builtin"), profile("made-up-small", [], "added")],
      new_want_profile_id: "made-up-hd",
      titles: { "made-up-hd": 3 },
      remove_refused: {},
    },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [item("made-up-hd"), item("made-up-small")] }] },
    settings_save: { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] },
  });
  assert.equal(row(page, "made-up-hd").querySelector("[aria-label='Remove made-up-hd']"), null);
  await page.click(page.find("Reset made-up-hd", "button"));
  const confirm = () => words(page.findAll((element) => element.classList.contains("confirm"))[0]!);
  assert.match(confirm(), /^Reset made-up-hd to built-in\? Used by 3 Titles Reset Keep$/);
  await page.click(page.find("Keep", "button"));

  assert.equal(row(page, "made-up-small").querySelector("[aria-label='Reset made-up-small']"), null);
  await page.click(page.find("Remove made-up-small", "button"));
  assert.match(confirm(), /^Remove made-up-small\? Remove Keep$/);
  await page.click(page.find("Remove", "button"));
  assert.deepEqual(
    calls.filter((call) => call.name === "settings_save").map((call) => call.args.config),
    [[{ kind: "profile", id: "made-up-small", item: null }]],
  );
});

// #2092: a refused file is not in force, so only the built-in of its id is listed. Its row still offers Reset, as
// deleting the file logs a reset.
// Mutation: `hasBuiltin` reading `origin === "replaces_builtin"`: the refused built-in row reads Remove.
test("a refused file at a built-in's id reads Reset, one at a new id Remove", async () => {
  const refused = (id: string) => ({ id, errors: [{ field: "levels.0.min", message: "not a rate" }], item: { levels: [] } });
  const page = await mount(Profiles, "/settings/profiles", {
    profile_list: { profiles: [profile("made-up-hd", [])], new_want_profile_id: "made-up-hd", titles: {}, remove_refused: {} },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [refused("made-up-hd"), refused("made-up-gone")] }] },
  });
  assert.ok(page.find("Reset made-up-hd", "button"));
  assert.equal(row(page, "made-up-hd").querySelector("[aria-label='Remove made-up-hd']"), null);
  assert.ok(page.find("Remove made-up-gone", "button"));
  assert.equal(row(page, "made-up-gone").querySelector("[aria-label='Reset made-up-gone']"), null);
});

// Mutation: `ItemErrors` drawing a file's refusals as its own list: none is a `.field-error`.
test("a refused file's reason on its page looks like any other refusal", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-hd" }), "/settings/profiles/made-up-hd", {
    profile_list: { profiles: [profile("made-up-hd", [])], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [LEVELS] } },
    config_list: {
      kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up-hd", errors: [{ field: "levels.0.min", message: "a size per hour, like 1.8GB/h" }], item: { levels: [{ resolution: "1080p" }] } }] }],
    },
  });
  const refusals = page.findAll((element) => element.className === "field-error");
  assert.deepEqual(refusals.map(words), ["levels.0.min a size per hour, like 1.8GB/h"]);
});

test("a save over a built-in leaves its description out, so it names no Level it lost", async () => {
  const builtin = {
    ...profile("made-up-hd", [level("1080p", null, "5GB", null), level("720p", null, "2GB", null)]),
    item: { description: "Takes 1080p, and 720p until 1080p is out.", levels: [{ resolution: "1080p", target: "5GB/h" }, { resolution: "720p", target: "2GB/h" }] },
  } as ProfileSummary;
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-hd" }), "/settings/profiles/made-up-hd", {
    profile_list: { profiles: [builtin], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [field("description", "text", { nullable: true }), LEVELS] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [] }] },
    settings_save: { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] },
  });
  await page.click(page.find("Remove levels 2", "button"));
  await page.click(page.find("Save", "button"));
  assert.deepEqual(
    calls.filter((call) => call.name === "settings_save").map((call) => call.args.config),
    [[{ kind: "profile", id: "made-up-hd", item: { levels: [{ resolution: "1080p", target: "5GB/h" }] } }]],
  );
});

// #2442. Mutation: `seed` without `defaults`: the description reads empty, the example in its place.
test("a built-in Profile's page draws its served item, its description marked default", async () => {
  const description = "Takes 1080p near 5 GB/h, HDR first.";
  const builtin = {
    ...profile("made-up-hd", [level("1080p", "2GB", "5GB", "10GB")]),
    description,
    item: { description, levels: [{ resolution: "1080p", min: "2GB/h", max: "10GB/h", target: "5GB/h", prefer_hdr: true }], choose_after: "2h", tolerance: "10%" },
  } as ProfileSummary;
  const page = await mount(() => createElement(ProfilePage, { id: "made-up-hd" }), "/settings/profiles/made-up-hd", {
    profile_list: { profiles: [builtin], new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: {
      fields: {
        profile: [
          field("description", "text", { nullable: true, example: "Small files for the TV" }),
          LEVELS,
          field("choose_after", "span", { nullable: true, default: "1h" }),
          field("tolerance", "percent", { nullable: true, default: "20%" }),
        ],
      },
    },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [] }] },
  });
  const value = (label: string) => page.find<HTMLInputElement | HTMLTextAreaElement>(label, label === "description" ? "textarea" : "input").value;
  assert.equal(value("description"), description);
  const mark = page.findAll((element) => element.dataset.key === "description")[0]?.querySelector(".origin-mark");
  assert.equal(mark && words(mark), "default?");
  assert.equal(value("levels 1 min"), "2GB/h");
  assert.equal(value("levels 1 target"), "5GB/h");
  assert.equal(value("levels 1 max"), "10GB/h");
  assert.equal(page.find("levels 1 prefer_hdr", "button").getAttribute("aria-checked"), "true");
  assert.equal(value("choose_after"), "2h");
  assert.equal(value("tolerance"), "10%");
});

const editorWith = (id: string, saved: Record<string, unknown>[], profiles: ProfileSummary[] = []) =>
  mount(() => createElement(ProfilePage, { id }), `/settings/profiles/${id}`, {
    profile_list: { profiles, new_want_profile_id: "made-up-hd", titles: {} },
    config_schema: { fields: { profile: [LEVELS] } },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: saved }] },
  });

/** The axis label a help mark follows, with the mark. */
const axisLabel = (page: Page) => words(page.find("About GB/h", "button").closest(".level-axis > span")!);

// #2199. Mutation: `LevelAxis` without its mark.
test("the GB/h help mark follows the scale's last label, on the list and in the editor", async () => {
  const list = await profilesPage();
  assert.equal(axisLabel(list), "100GB/h?");
  const editor = await editorWith("made-up-small", [{ id: "made-up-small", errors: [], item: { levels: [{ resolution: "720p", max: "3GB/h" }] } }]);
  assert.equal(axisLabel(editor), "100GB/h?");
});

// #2199. Mutation: `LevelsInput` drawing its column labels with no row.
test("Add Profile's Levels show no column labels before a Level", async () => {
  const page = await editorWith("new", []);
  const levels = () => page.find("levels", "DIV");
  assert.equal(levels().querySelectorAll("th").length, 0);
  await page.click(page.find("Add to levels", "button"));
  assert.equal(levels().querySelectorAll("th").length, 7);
});

// #2199. Mutation: `FormPage` drawing `after` above Save.
test("on a Profile's page Save follows the fields, and Check follows Save", async () => {
  const page = await editorWith("made-up-hd", [], [profile("made-up-hd", [])]);
  const follows = (a: Node, b: Node) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
  const save = page.find("Save", "button");
  assert.ok(follows(page.find("levels", "DIV"), save), "Save follows the fields");
  assert.ok(follows(save, page.find("Check", "button")), "Check follows Save");
});

// #2618, mutation: the placeholder dropped from the default row: its Edit sits further left than the others'.
test("every row's buttons take the same room: the default row holds Make default's place unseen", async () => {
  const page = await profilesPage();
  const buttons = (id: string) => [...row(page, id).querySelectorAll<HTMLElement>(".row-actions > button, .row-actions > a")];
  const [room, edit] = buttons("made-up-hd");
  assert.equal(room?.getAttribute("aria-hidden"), "true");
  assert.equal(room?.tabIndex, -1);
  assert.equal(words(room!), words(buttons("made-up-small")[0]!));
  assert.equal(words(edit!), "Edit");
  assert.equal(page.findAll((e) => e.getAttribute("aria-label") === "Make made-up-hd default").length, 0);
});
