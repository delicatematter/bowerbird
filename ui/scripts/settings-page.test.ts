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
const { ConfigItemForm } = await load<{ ConfigItemForm: ComponentType<{ kind: string; id?: string; back: { to: string; label: string }; onDone: () => void }> }>("pages/SettingsBlocks.tsx");
/** A Config item's form on a page of its own, as a Tracker's is; `new` adds one. */
const ProfilePage = ({ id }: { id: string }) =>
  createElement(ConfigItemForm, { kind: "profile", id: id === "new" ? undefined : id, back: { to: "/settings/storage", label: "Storage" }, onDone: () => {} });
const { TrackerPage } = await load<{ TrackerPage: ComponentType<{ id: string }> }>("pages/TrackerPage.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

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
  config_list: ({ kind }: Record<string, unknown>) => ({
    kinds: [{ kind, folder: `${kind}s`, items: kind === "jellyfin_sink" ? [{ id: "den", errors: [], item: SINK }] : [] }],
  }),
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
  assert.ok(heads.some((head) => /^Jellyfin servers\b/.test(head)), heads.join(" | "));
  assert.match(page.text(), /No Jellyfin servers/);
  assert.doesNotMatch(page.text(), /[Ss]ink/);
});

// A Profile and a Tracker: each on its own page.

test("a Profile's edit waits on its own page until Save", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/storage", {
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

// Media paths: a board on the Library page, a column per Kind ending in its Default (#2518).

const NONE = { bytes: 0, files: 0, titles: 0 };
type Rules = { kind: string; tags?: string[] }[];

// Direction B's seven Media paths: `standup` takes both Kinds by Tag, `films` and `shows` are the Defaults.
const SEVEN: [string, Rules][] = [
  ["standup", [{ kind: "film", tags: ["standup"] }, { kind: "show", tags: ["standup"] }]],
  ["documentaries", [{ kind: "film", tags: ["documentary"] }]],
  ["films-4k", [{ kind: "film", tags: ["4k"] }]],
  ["kids", [{ kind: "show", tags: ["kids"] }]],
  ["cartoons", [{ kind: "show", tags: ["kids", "animation"] }]],
  ["films", [{ kind: "film" }]],
  ["shows", [{ kind: "show" }]],
];
const DEFAULTS = { default_for_films: "films", default_for_shows: "shows" };

const status = (id: string, placement: Rules = []) => ({
  media_path_id: id,
  path: `/srv/${id}`,
  placement,
  covered_by: [],
  default_for: [],
  remove_refused: [],
  takes_untagged: [],
  effective_methods: ["hardlink"],
  storage: { filesystem: null },
  probe: null,
  held: NONE,
});

const MEDIA_PATH_FIELD = field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) });

// The page re-reads `config_list` after a save; answering the old item makes a slow run see the old order.
const library = (paths: [string, Rules][] = SEVEN, defaults: Record<string, string> = DEFAULTS): Answers => {
  let item: unknown = { media_paths: paths.map(([id, placement]) => ({ id, path: `/srv/${id}`, placement })), ...defaults };
  return {
    media_path_list: { held: NONE, media_paths: paths.map(([id, placement]) => status(id, placement)), tags: [] },
    config_list: () => ({ kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item }] }] }),
    config_schema: { fields: { library: [MEDIA_PATH_FIELD] }, kinds: {} },
    media_path_check: { folder: true },
    settings_get: NO_SETTINGS,
    settings_save: (args: Record<string, unknown>) => {
      item = (args.config as { item: unknown }[])[0].item;
      return SAVED;
    },
  };
};

// Three Media paths with no rule and no Default: each in the tray.
const bare = () => library(["films", "shows", "extra"].map((id) => [id, []]), {});

const orders = () =>
  saves().map((config) => ((config as { item: { media_paths: { id: string }[] } }[])[0]?.item.media_paths ?? []).map((entry) => entry.id));

const lastSaved = () => (saves().at(-1) as { item: Record<string, unknown> }[])[0]?.item ?? {};

const column = (kind: string) => document.querySelector<HTMLElement>(`.media-column[data-kind="${kind}"]`) as HTMLElement;
const cards = (kind: string) => [...column(kind).querySelectorAll<HTMLElement>(".media-card")].map((card) => card.dataset.mediaPath);
const card = (kind: string, id: string) => column(kind).querySelector<HTMLElement>(`.media-card[data-media-path="${id}"]`) as HTMLElement;
const fallback = (kind: string) => column(kind).querySelector<HTMLElement>(".media-default") as HTMLElement;
const named = (element: Element) => element.querySelector(".row-name")?.textContent;
const tray = () => [...document.querySelectorAll<HTMLElement>(".media-tray .media-card")].map((card) => card.dataset.mediaPath);

// Mutations: a column of every Media path with a rule (the Default's own untagged rule kept as a card): Films reads
// four cards; "also" dropped: the standup cards read no other column.
test("seven Media paths read as a Films column of three cards over its Default, and Shows the same", async () => {
  await mount(subpage("storage"), "/settings/storage", library());
  assert.deepEqual(cards("film"), ["standup", "documentaries", "films-4k"]);
  assert.deepEqual(cards("show"), ["standup", "kids", "cartoons"]);
  for (const [kind, id] of [["film", "films"], ["show", "shows"]]) {
    assert.match(words(fallback(kind)), new RegExp(`^Every other ${kind}`));
    assert.equal(named(fallback(kind)), id);
    assert.equal(fallback(kind).querySelector("code.path")?.textContent, `/srv/${id}`);
  }
  assert.match(words(card("film", "standup")), /also shows/);
  assert.match(words(card("show", "standup")), /also films/);
  assert.doesNotMatch(words(card("film", "documentaries")), /also/);
  assert.deepEqual(
    [...column("show").querySelectorAll(".position")].map(words),
    ["1st", "2nd", "3rd"],
  );
  assert.equal(words(column("film").querySelector("h3") as Element), "Films 3 by rule · 1 default");
  assert.deepEqual(tray(), []);
});

// #1823: a rule drawn as a chip read as the Title's own Tag `film`. The column names the Kind, so a chip is a Tag only.
// Mutation: RuleTags draws the rule's Kind too: a chip reads `film`.
test("a card's chips are its rule's Tags, joined by +, and never its Kind", async () => {
  await mount(subpage("storage"), "/settings/storage", library());
  const chips = (kind: string, id: string) => [...card(kind, id).querySelectorAll(".rule-tag")].map(words);
  assert.deepEqual(chips("show", "cartoons"), ["kids", "animation"]);
  assert.deepEqual(
    [...(card("show", "cartoons").querySelector(".media-tags")?.children ?? [])].map(words),
    ["kids", "+", "animation"],
  );
  const all = [...document.querySelectorAll(".media-board .tag")].map(words);
  assert.ok(!all.includes("film") && !all.includes("show"), all.join(" "));
});

// Mutation: ↑ swaps with the neighbor in the one order (`films-4k`, not `kids`, the card above in Shows): cartoons
// stays under kids.
test("↑ moves a card past the one above it in its column, saved at once in the one order, and a card in both columns moves in both", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library());
  await page.click(page.find("Move cartoons up in Shows", "button"));
  assert.deepEqual(orders(), [["standup", "documentaries", "films-4k", "cartoons", "kids", "films", "shows"]]);
  assert.deepEqual(cards("show"), ["standup", "cartoons", "kids"]);
  await page.click(page.find("Move standup down in Shows", "button"));
  assert.deepEqual(orders()[1], ["documentaries", "films-4k", "cartoons", "standup", "kids", "films", "shows"]);
  assert.deepEqual(cards("show"), ["cartoons", "standup", "kids"]);
  assert.deepEqual(cards("film"), ["documentaries", "films-4k", "standup"]);
});

// #2006: a hidden arrow left the order column ragged. Mutation: the end arrow `hidden` instead of disabled.
test("each card keeps both arrow slots, and an arrow that cannot move in its column shows disabled", async () => {
  await mount(subpage("storage"), "/settings/storage", library());
  const arrows = [...column("film").querySelectorAll(".move")].map((cell) =>
    [...cell.querySelectorAll("button")].map((button) => `${button.textContent}${button.disabled ? " disabled" : ""}`),
  );
  assert.deepEqual(arrows, [
    ["↑ disabled", "↓"],
    ["↑", "↓"],
    ["↑", "↓ disabled"],
  ]);
});

// Mutations: Change opens a dialog, or saves the whole Library without the new Default; the replaced Default kept out of
// the tray while it is no Default.
test("Change then a pick saves the Default at once, with no dialog, and the Default it replaced lands in Unsorted", async () => {
  const paths: [string, Rules][] = [["films-4k", [{ kind: "film", tags: ["4k"] }]], ["films", []], ["shows", [{ kind: "show" }]]];
  const page = await mount(subpage("storage"), "/settings/storage", library(paths));
  assert.deepEqual(tray(), []);
  await page.click(page.find("Change Every other film", "button"));
  assert.equal(dialog(), null);
  const picks = page.findAll((element) => element.matches(".media-default-pick"));
  assert.deepEqual(picks.map((pick) => pick.querySelector(".row-name")?.textContent), ["films-4k", "films", "shows"]);
  await page.click(picks[0] as HTMLElement);
  assert.equal(saves().length, 1);
  assert.equal(lastSaved().default_for_films, "films-4k");
  assert.equal(lastSaved().default_for_shows, "shows");
  assert.deepEqual(orders(), [["films-4k", "films", "shows"]]);
  assert.equal(named(fallback("film")), "films-4k");
  assert.deepEqual(tray(), ["films"]);
});

// Mutation: the board's Kinds read from a literal pair: no Books column.
test("a board fed three Kinds draws three columns, each over its own Default", async () => {
  const { MediaPaths } = await load<{ MediaPaths: ComponentType<{ kinds: readonly string[] }> }>("pages/SettingsBlocks.tsx");
  const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: unknown }> }>("fields.tsx");
  const paths: [string, Rules][] = [["comics", [{ kind: "book", tags: ["comics"] }]], ...SEVEN, ["books", [{ kind: "book" }]]];
  const board = () => createElement(DraftProvider, null, createElement(MediaPaths, { kinds: ["film", "show", "book"] }));
  await mount(board, "/settings/storage", library(paths, { ...DEFAULTS, default_for_books: "books" }));
  assert.deepEqual(
    [...document.querySelectorAll<HTMLElement>(".media-column")].map((section) => section.dataset.kind),
    ["film", "show", "book"],
  );
  assert.deepEqual(cards("book"), ["comics"]);
  for (const kind of ["film", "show", "book"]) assert.match(words(fallback(kind)), new RegExp(`^Every other ${kind}`));
  assert.equal(named(fallback("book")), "books");
});

// #1945
test("adding a Media path puts it last in the one order", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library());
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "anime");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/anime");
  await page.leave(inDialog("path") as HTMLInputElement);
  await page.click(inDialog("Add"));
  assert.deepEqual(orders(), [[...SEVEN.map(([id]) => id), "anime"]]);
});

// #2127: a save without both defaults is refused, so Add asks for those the Library lacks. Mutation: `unset` always empty.
test("adding a Media path to a Library without defaults picks them in the same dialog", async () => {
  const answers = bare();
  const defaults = [field("default_for_films", "media_path", { nullable: true }), field("default_for_shows", "media_path", { nullable: true })];
  answers.config_schema = { fields: { library: [MEDIA_PATH_FIELD, ...defaults] }, kinds: {} };
  const page = await mount(subpage("storage"), "/settings/storage", answers);
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "media");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/media");
  await page.leave(inDialog("path") as HTMLInputElement);
  const select = (key: string) => dialog()?.querySelector<HTMLSelectElement>(`select[aria-label="${key}"]`) as HTMLSelectElement;
  await page.choose(select("default_for_films"), "media");
  await page.choose(select("default_for_shows"), "films");
  await page.click(inDialog("Add"));
  assert.deepEqual([lastSaved().default_for_films, lastSaved().default_for_shows], ["media", "films"]);
  assert.deepEqual(orders(), [["films", "shows", "extra", "media"]]);
});

// #2604, statement 5.31. Mutation: the dialog starting with a rule for each Kind: the saved entry holds a placement.
test("a Media path added with only an id and a folder takes nothing new", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library());
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "comedy");
  await page.type(inDialog("path") as HTMLInputElement, "/srv/comedy");
  await page.leave(inDialog("path") as HTMLInputElement);
  await page.click(inDialog("Add"));
  const saved = lastSaved();
  assert.deepEqual((saved.media_paths as unknown[]).at(-1), { id: "comedy", path: "/srv/comedy" });
  assert.deepEqual([saved.default_for_films, saved.default_for_shows], ["films", "shows"]);
});

// #2604, statement 8.10: the Add dialog checks the folder as onboarding's step does. Mutation: `folderReady` always true:
// Add is on for the relative path.
test("the Add dialog checks the folder as typed, and Add waits until it is found", async () => {
  const answers = library();
  answers.media_path_check = ({ path }) =>
    path === "/srv/comedy"
      ? { folder: true, found: { filesystem: "zfs", methods: ["hardlink"], fell_back: [], read_only: false } }
      : { folder: false, error: "an absolute path, like /media/films" };
  const page = await mount(subpage("storage"), "/settings/storage", answers);
  await page.click(page.find("Add Media path", "button"));
  await page.type(inDialog("id") as HTMLInputElement, "comedy");
  const path = inDialog("path") as HTMLInputElement;
  await page.type(path, "comedy");
  await page.leave(path);
  assert.match(words(dialog() as HTMLElement), /No folder/);
  assert.equal((inDialog("Add") as HTMLButtonElement).disabled, true);
  await page.type(path, "/srv/comedy");
  await page.leave(path);
  assert.match(words(dialog() as HTMLElement), /Found/);
  // #2946: the probe's method is not what placement uses, so none is shown.
  assert.doesNotMatch(words(dialog() as HTMLElement), /Hard link/);
  assert.equal((inDialog("Add") as HTMLButtonElement).disabled, false);
});

// #2604. Mutations: no Escape on the picker, or the picker taking no focus: it stays open; `OtherKinds` dropped: the shows path reads no Kind.
test("Escape closes the Change picker, and a pick that takes only the other Kind says so", async () => {
  const paths: [string, Rules][] = [["films", []], ["shows", [{ kind: "show" }]]];
  const page = await mount(subpage("storage"), "/settings/storage", library(paths));
  // A browser focuses a clicked button; happy-dom does not.
  page.find<HTMLButtonElement>("Change Every other film", "button").focus();
  await page.click(page.find("Change Every other film", "button"));
  const picks = page.findAll((element) => element.matches(".media-default-pick"));
  assert.deepEqual(
    picks.map((pick) => /· shows$/.test(words(pick))),
    [false, true],
  );
  assert.equal(document.activeElement, picks[0], "the picker takes focus, on the Default it has");
  await page.press(document.activeElement as HTMLElement, "Escape");
  assert.deepEqual(page.findAll((element) => element.matches(".media-default-picks")), []);
  assert.equal(document.activeElement, page.find("Change Every other film", "button"));
  assert.deepEqual(saves(), []);
});

// #2604. Mutation: `PathState` without the refusal: the card reads no Scan refused.
test("a Media path whose scan is refused says so on its card", async () => {
  const answers = library();
  const listed = answers.media_path_list as { media_paths: { media_path_id: string; refused?: unknown }[] };
  const kids = listed.media_paths.find((entry) => entry.media_path_id === "kids");
  if (kids) kids.refused = { cause: "empty", recorded: 10 };
  await mount(subpage("storage"), "/settings/storage", answers);
  assert.match(words(card("show", "kids")), /Scan refused/);
  assert.doesNotMatch(words(card("show", "cartoons")), /Scan refused/);
});

// #2604, statement 8.13. Mutation: the confirm without what happens to the Titles.
test("a Media path's Remove says its Titles and files stay on disk and in the Library, no longer scanned", async () => {
  const answers = library();
  const listed = answers.media_path_list as { media_paths: { media_path_id: string; held: unknown }[] };
  const kids = listed.media_paths.find((entry) => entry.media_path_id === "kids");
  if (kids) kids.held = { bytes: 3, files: 3, titles: 3 };
  const page = await mount(subpage("storage"), "/settings/storage", answers);
  await page.click(page.find("Remove Media path kids", "button"));
  assert.match(page.text(), /Remove kids\? 3 Titles · 3 files · on disk · in Library · not scanned/);
});

// #2144: an edit is refused while a default is missing, so a Media path's own dialog picks the missing one; a set one
// is not drawn. Mutation: `unset` empty unless adding.
test("editing a Media path in a Library missing a default picks it in the same dialog", async () => {
  const answers = library(["films", "shows", "extra"].map((id) => [id, []]), { default_for_shows: "shows" });
  const defaults = [field("default_for_films", "media_path", { nullable: true }), field("default_for_shows", "media_path", { nullable: true })];
  answers.config_schema = { fields: { library: [MEDIA_PATH_FIELD, ...defaults] }, kinds: {} };
  const page = await mount(subpage("storage"), "/settings/storage", answers);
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
  assert.deepEqual([lastSaved().default_for_films, lastSaved().default_for_shows], ["extra", "shows"]);
});

// Mutation: the fields panel keeps every Library field: `default_for_films` shows as a select there too.
test("the Defaults leave the fields panel: they are the cards that end each column", async () => {
  const answers = library();
  const defaults = [field("default_for_films", "media_path", { nullable: true }), field("default_for_shows", "media_path", { nullable: true })];
  answers.config_schema = { fields: { library: [MEDIA_PATH_FIELD, ...defaults, field("max_gone", "number")] }, kinds: {} };
  const page = await mount(subpage("storage"), "/settings/storage", answers);
  assert.ok(page.find("max_gone", "input"));
  assert.deepEqual(page.findAll((element) => element.dataset.key?.startsWith("default_for_") ?? false), []);
});

test("a Media path's Remove asks first, Keep sends nothing, and a confirmed Remove saves at once", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", bare());
  await page.click(page.find("Remove Media path shows", "button"));
  assert.match(page.text(), /Remove shows\?/);
  await page.click(page.find("Keep", "button"));
  assert.deepEqual(saves(), []);
  await page.click(page.find("Remove Media path shows", "button"));
  await page.click(confirmed(page));
  assert.deepEqual(orders(), [["films", "extra"]]);
});

// #2448. Mutation: `useConfirm` keeps no record of the one open: both confirms stay.
test("opening a second confirm closes the first", async () => {
  const page = await mount(subpage("storage"), "/settings/storage", library());
  await page.click(page.find("Remove Media path kids", "button"));
  await page.click(page.find("Remove Media path documentaries", "button"));
  const open = page.findAll((element) => element.matches(".confirm"));
  assert.deepEqual(open.map(words), ["Remove documentaries? Remove Keep"]);
});
