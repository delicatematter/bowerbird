// pnpm test
// #1444, statement 9.4: on a Settings page, adding or editing an item opens its own form and waits for its Save; a
// removal you confirmed, and a Media path moved up or down, save at once.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const USER = { id: "u1", email: "someone@example.invalid", name: "Someone" } as unknown as User;
const SAVED = { change: "1 Config item", config: [], errors: [], restarts: [], secrets: [], settings: [] };
const NO_SETTINGS = { fields: [], values: {}, origins: {} };

const subpage = (page: string) => () => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} });

const saves = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args.config);

const dialog = () => document.body.querySelector<HTMLElement>("[role=dialog]");

const inDialog = (name: string) => {
  const found = [...(dialog()?.querySelectorAll<HTMLElement>("button, input") ?? [])].filter(
    (element) => element.getAttribute("aria-label") === name || element.textContent?.trim() === name,
  );
  assert.equal(found.length, 1, `one ${name} in the dialog`);
  return found[0] as HTMLElement;
};

const confirmed = (page: Page) => {
  const found = page.findAll((element) => element.matches(".confirm button.danger"));
  assert.equal(found.length, 1, "one confirm button");
  return found[0] as HTMLElement;
};

// Jellyfin servers: edited in a dialog over the Connections page.

const SINK = { url: "http://jellyfin.example:8096/" };
const connections = (): Answers => ({
  config_list: { kinds: [{ kind: "jellyfin_sink", folder: "jellyfin_sinks", items: [{ id: "den", errors: [], item: SINK }] }] },
  config_schema: { fields: { jellyfin_sink: [field("url", "text", { required: true })] }, kinds: {} },
  settings_get: NO_SETTINGS,
  settings_save: SAVED,
  jellyfin_test: { sinks: { den: "ready" } },
});

test("editing a Jellyfin server opens its own form, and its edit is sent only by that form's Save", async () => {
  const page = await mount(subpage("connections"), "/settings/connections", connections());
  assert.equal(dialog(), null);
  await page.click(page.find("Edit den", "button"));
  assert.ok(dialog());
  await page.type(inDialog("url") as HTMLInputElement, "http://jellyfin.example:9000/");
  assert.deepEqual(saves(), []);
  await page.click(inDialog("Save"));
  assert.deepEqual(saves(), [[{ kind: "jellyfin_sink", id: "den", item: { url: "http://jellyfin.example:9000/" } }]]);
  assert.equal(dialog(), null);
});

test("adding a Jellyfin server opens its own form, and nothing is sent before its Add", async () => {
  const page = await mount(subpage("connections"), "/settings/connections", connections());
  await page.click(page.find("Add Jellyfin server", "button"));
  await page.type(dialog()?.querySelector<HTMLInputElement>("#jellyfin_sink-new-name") as HTMLInputElement, "attic");
  await page.type(inDialog("url") as HTMLInputElement, "http://attic.example:8096/");
  assert.deepEqual(saves(), []);
  await page.click(inDialog("Add"));
  assert.deepEqual(saves(), [[{ kind: "jellyfin_sink", id: "attic", item: { url: "http://attic.example:8096/" } }]]);
});

test("a Jellyfin server's Remove asks first, Keep sends nothing, and a confirmed Remove saves at once", async () => {
  const page = await mount(subpage("connections"), "/settings/connections", connections());
  await page.click(page.find("Remove den", "button"));
  assert.match(page.text(), /Remove den\?/);
  await page.click(page.find("Keep", "button"));
  assert.deepEqual(saves(), []);
  await page.click(page.find("Remove den", "button"));
  await page.click(confirmed(page));
  assert.deepEqual(saves(), [[{ kind: "jellyfin_sink", id: "den", item: null }]]);
});

// #1824. Mutation: `jellyfin_sink`'s plural written apart as "Jellyfin sinks" again: this fails.
test("the Jellyfin list's heading, its empty line and its Add name it one way", async () => {
  const empty = { ...connections(), config_list: { kinds: [{ kind: "jellyfin_sink", folder: "jellyfin_sinks", items: [] }] } };
  const page = await mount(subpage("connections"), "/settings/connections", empty);
  assert.ok(page.find("Add Jellyfin server", "button"));
  const heads = page.findAll((element) => element.matches(".list-head h2, .list-head h3")).map(words);
  assert.ok(heads.includes("Jellyfin servers"), heads.join(" | "));
  assert.match(page.text(), /No Jellyfin servers/);
  assert.doesNotMatch(page.text(), /[Ss]ink/);
});

// A Profile and a Tracker: each on its own page.

test("a Profile's edit waits on its own page until Save", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/profiles/made-up", {
    profile_list: { profiles: [], titles: {} },
    config_schema: { fields: { profile: [field("note", "text")] }, kinds: {} },
    config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: { note: "old" } }] }] },
    settings_save: SAVED,
  });
  await page.type(page.find<HTMLInputElement>("note", "input"), "new");
  assert.deepEqual(saves(), []);
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saves(), [[{ kind: "profile", id: "made-up", item: { note: "new" } }]]);
});

const TRACKER = { adapter: "lanternhall", site: { url: "https://lanternhall.example/" } };
const tracker = (): Answers => ({
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
  tracker_list: {
    trackers: [{ id: "lanternhall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }],
  },
  config_list: { kinds: [{ kind: "tracker", folder: "trackers", items: [{ id: "lanternhall", errors: [], item: TRACKER }] }] },
  config_schema: { fields: { tracker: [field("site", "group", { required: true, fields: [field("site.url", "text", { required: true })] })] }, kinds: {} },
  feed_list: { feeds: [] },
  media_path_list: { media_paths: [], tags: [] },
  settings_save: SAVED,
});
const LanternHall = () => createElement(TrackerPage, { id: "lanternhall" });

test("a Tracker's edit waits on its own page until Save", async () => {
  const page = await mount(LanternHall, "/settings/trackers/lanternhall", tracker());
  await page.type(page.find<HTMLInputElement>("site.url", "input"), "https://lanternhall.example/new/");
  assert.deepEqual(saves(), []);
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saves(), [[{ kind: "tracker", id: "lanternhall", item: { ...TRACKER, site: { url: "https://lanternhall.example/new/" } } }]]);
});

test("a confirmed Remove of a Tracker saves at once", async () => {
  const page = await mount(LanternHall, "/settings/trackers/lanternhall", tracker());
  await page.type(page.find<HTMLInputElement>("site.url", "input"), "https://lanternhall.example/new/");
  await page.click(page.find("Remove…", "button"));
  assert.deepEqual(saves(), []);
  await page.click(confirmed(page));
  assert.deepEqual(saves(), [[{ kind: "tracker", id: "lanternhall", item: null }]]);
});

// Media paths: rows on the Library page.

const path = (id: string) => ({ id, path: `/srv/${id}` });
const status = (id: string) => ({
  media_path_id: id,
  path: `/srv/${id}`,
  placement: [],
  default_for: [],
  takes_untagged: ({ films: ["film"], shows: ["show"] } as Record<string, string[]>)[id] ?? [],
  effective_methods: ["hardlink"],
  storage: { filesystem: null },
  probe: null,
  held: { bytes: 0, files: 0, titles: 0 },
});
// The page re-reads `config_list` after a save; answering the old item makes a slow run see the old order.
const library = (): Answers => {
  let item: unknown = { media_paths: ["films", "shows", "extra"].map(path) };
  return {
    media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: ["films", "shows", "extra"].map(status), tags: [] },
    config_list: () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item }] }] }),
    config_schema: {
      fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] },
      kinds: {},
    },
    settings_get: NO_SETTINGS,
    settings_save: (args: Record<string, unknown>) => {
      item = (args.config as { item: unknown }[])[0].item;
      return SAVED;
    },
  };
};

const orders = () =>
  saves().map((config) => ((config as { item: { media_paths: { id: string }[] } }[])[0]?.item.media_paths ?? []).map((entry) => entry.id));

const rows = (page: Page) => page.findAll((element) => element.dataset.mediaPath !== undefined).map((row) => row.dataset.mediaPath);

test("moving a Media path up or down saves the new order at once, each move building on the last", async () => {
  const page = await mount(subpage("library"), "/settings/library", library());
  await page.click(page.find("Move films down", "button"));
  assert.deepEqual(orders(), [["shows", "films", "extra"]]);
  assert.deepEqual(rows(page), ["shows", "films", "extra"]);
  await page.click(page.find("Move extra up", "button"));
  assert.deepEqual(orders(), [
    ["shows", "films", "extra"],
    ["shows", "extra", "films"],
  ]);
});

// #1823: the order decides where a new Title goes, so each row shows its position, and it moves with the row.
test("each Media path shows its position in the order", async () => {
  const page = await mount(subpage("library"), "/settings/library", library());
  const positions = () => page.findAll((element) => element.classList.contains("position")).map((position) => position.textContent);
  assert.deepEqual(positions(), ["1st", "2nd", "3rd"]);
  await page.click(page.find("Move films down", "button"));
  assert.deepEqual(rows(page), ["shows", "films", "extra"]);
  assert.deepEqual(positions(), ["1st", "2nd", "3rd"]);
  assert.equal(page.find("Add Media path", "button").textContent, "Add");
});

// #2006: a hidden arrow left the order column ragged. Mutation: the end arrow `hidden` instead of disabled.
test("every Media path row keeps both arrow slots, and an arrow that cannot move shows disabled", async () => {
  const page = await mount(subpage("library"), "/settings/library", library());
  const arrows = page.findAll((element) => element.matches("td.move")).map((cell) =>
    [...cell.querySelectorAll("button")].map((button) => `${button.textContent}${button.disabled ? " disabled" : ""}`),
  );
  assert.deepEqual(arrows, [
    ["↑ disabled", "↓"],
    ["↑", "↓"],
    ["↑", "↓ disabled"],
  ]);
});

// #1823: a rule drawn as a chip read as the Title's own Tag `film`.
test("a Media path's placement rules read as words, and none reads None", async () => {
  const answers = library();
  const placed = { films: [{ kind: "film" }], shows: [{ kind: "show", tags: ["standup"] }], extra: [] };
  answers.config_list = {
    kinds: [
      {
        kind: "library",
        folder: "library",
        items: [{ id: "library", errors: [], item: { media_paths: ["films", "shows", "extra"].map((id) => ({ ...path(id), placement: placed[id as keyof typeof placed] })) } }],
      },
    ],
  };
  const page = await mount(subpage("library"), "/settings/library", answers);
  const cells = page.findAll((element) => element.dataset.label === "Placement");
  assert.deepEqual(cells.map(words), ["Films", "Shows + standup", "None"]);
  assert.equal(cells.flatMap((cell) => [...cell.querySelectorAll(".tag")]).length, 0);
});

// #1945
test("adding a Media path puts it last, so each Kind's catch-all stays", async () => {
  const answers = library();
  const placed = { films: [{ kind: "film" }], shows: [{ kind: "show" }], extra: [] };
  const saved = () => {
    const last = saves().at(-1) as { item: unknown }[] | undefined;
    return last?.[0]?.item ?? { media_paths: ["films", "shows", "extra"].map((id) => ({ ...path(id), placement: placed[id as keyof typeof placed] })) };
  };
  answers.config_list = () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: saved() }] }] });
  const page = await mount(subpage("library"), "/settings/library", answers);
  const summary = () => page.findAll((element) => element.parentElement?.classList.contains("placement-catch-alls") ?? false).map(words);
  assert.deepEqual(summary(), ["Films → films", "Shows → shows"]);
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "standup");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/standup");
  await page.click(inDialog("Add"));
  assert.deepEqual(orders(), [["films", "shows", "extra", "standup"]]);
  const added = (saved() as { media_paths: { id: string; placement: unknown }[] }).media_paths.at(-1);
  assert.deepEqual(added?.placement, [{ kind: "film" }, { kind: "show" }]);
  assert.deepEqual(summary(), ["Films → films", "Shows → shows"]);
});

// #2127, #2205: the summary reads where `media_path_list` sends an untagged Title. Mutation: `takes_untagged` ignored.
test("a Kind no rule takes reads its default Media path", async () => {
  const answers = library();
  answers.media_path_list = {
    held: { bytes: 0, files: 0, titles: 0 },
    media_paths: ["films", "shows", "extra"].map((id) => ({ ...status(id), default_for: id === "extra" ? ["film", "show"] : [], takes_untagged: id === "extra" ? ["film", "show"] : [] })),
    tags: [],
  };
  const page = await mount(subpage("library"), "/settings/library", answers);
  const summary = page.findAll((element) => element.parentElement?.classList.contains("placement-catch-alls") ?? false).map(words);
  assert.deepEqual(summary, ["Films → extra", "Shows → extra"]);
});

// #2127: a save without both defaults is refused, so Add asks for those the Library lacks. Mutation: `unset` always empty.
test("adding a Media path to a Library without defaults picks them in the same dialog", async () => {
  const answers = library();
  const defaults = [field("default_for_films", "media_path", { nullable: true }), field("default_for_shows", "media_path", { nullable: true })];
  answers.config_schema = {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) }), ...defaults] },
    kinds: {},
  };
  const page = await mount(subpage("library"), "/settings/library", answers);
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "media");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/media");
  const select = (key: string) => dialog()?.querySelector<HTMLSelectElement>(`select[aria-label="${key}"]`) as HTMLSelectElement;
  await page.choose(select("default_for_films"), "media");
  await page.choose(select("default_for_shows"), "films");
  await page.click(inDialog("Add"));
  const item = (saves().at(-1) as { item: Record<string, unknown> }[])[0]?.item;
  assert.deepEqual([item?.default_for_films, item?.default_for_shows], ["media", "films"]);
  assert.deepEqual(orders(), [["films", "shows", "extra", "media"]]);
});

// #2144: an edit is refused while a default is missing, so a Media path's own dialog picks the missing one; a set one
// is not drawn. Mutation: `unset` empty unless adding.
test("editing a Media path in a Library missing a default picks it in the same dialog", async () => {
  const answers = library();
  const defaults = [field("default_for_films", "media_path", { nullable: true }), field("default_for_shows", "media_path", { nullable: true })];
  answers.config_schema = {
    fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) }), ...defaults] },
    kinds: {},
  };
  let item: Record<string, unknown> = { media_paths: ["films", "shows", "extra"].map(path), default_for_shows: "shows" };
  answers.config_list = () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item }] }] });
  answers.settings_save = (args: Record<string, unknown>) => {
    item = (args.config as { item: Record<string, unknown> }[])[0].item;
    return SAVED;
  };
  const page = await mount(subpage("library"), "/settings/library", answers);
  await page.click(page.find("Edit Media path extra", "button"));
  const select = (key: string) => dialog()?.querySelector<HTMLSelectElement>(`select[aria-label="${key}"]`);
  assert.equal(select("default_for_shows"), null);
  const films = select("default_for_films") as HTMLSelectElement;
  assert.deepEqual(
    [...films.options].map((option) => option.value).filter((value) => value !== ""),
    ["films", "shows", "extra"],
  );
  await page.choose(films, "extra");
  await page.click(inDialog("Save"));
  assert.deepEqual([item.default_for_films, item.default_for_shows], ["extra", "shows"]);
});

test("a Media path's Remove asks first, Keep sends nothing, and a confirmed Remove saves at once", async () => {
  const page = await mount(subpage("library"), "/settings/library", library());
  await page.click(page.find("Remove Media path shows", "button"));
  assert.match(page.text(), /Remove shows\?/);
  await page.click(page.find("Keep", "button"));
  assert.deepEqual(saves(), []);
  await page.click(page.find("Remove Media path shows", "button"));
  await page.click(confirmed(page));
  assert.deepEqual(orders(), [["films", "extra"]]);
});
