// pnpm test
// #2520: Explain… on Settings > Storage traces a Title down its Kind's column to where it lands. Every verdict is
// `placement_explain`'s; the page never judges a rule.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, PlacementStep, User } from "../src/types.ts";
import { calls, done, load, mount, words, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;
const NONE = { bytes: 0, files: 0, titles: 0 };
type Rules = { kind: string; tags?: string[] }[];

// Direction B's seven Media paths; `films` and `shows` are the Defaults, folded into their Default cards.
const SEVEN: [string, Rules][] = [
  ["standup", [{ kind: "film", tags: ["standup"] }, { kind: "show", tags: ["standup"] }]],
  ["documentaries", [{ kind: "film", tags: ["documentary"] }]],
  ["films-4k", [{ kind: "film", tags: ["4k"] }]],
  ["kids", [{ kind: "show", tags: ["kids"] }]],
  ["cartoons", [{ kind: "show", tags: ["kids", "animation"] }]],
  ["films", [{ kind: "film" }]],
  ["shows", [{ kind: "show" }]],
];

const summary = (id: string, name: string, kind: string, tags: string[]) => ({
  title: { id, kind, name, year: 2024, tags, poster: null, ids: {}, aliases: [] },
  downloads: [],
  parts_available: 1,
  parts_out_all: 1,
  parts_unreleased: 0,
  parts_processing: 0,
  parts_needs_help: 0,
  not_found: 0,
  bytes: 0,
  want_state: null,
});

const ORBIT = summary("t-orbit", "The Long Orbit", "film", ["space"]);
const GRAVITY = summary("t-gravity", "Laughing at Gravity", "film", ["standup"]);
const HARBOR = summary("t-harbor", "Small Harbor", "show", ["kids"]);

const step = (media_path_id: string, verdict: PlacementStep["verdict"], tags: string[] = []): PlacementStep => ({ media_path_id, verdict, tags });

// As the server answers: each Media path with a rule for the Kind, in order, then the Default, folded as the board does.
const BY_RULES: Record<string, unknown> = {
  "t-orbit": {
    steps: [step("standup", "lacks", ["standup"]), step("documentaries", "lacks", ["documentary"]), step("films-4k", "lacks", ["4k"])],
    default: step("films", "takes"),
    lands: { media_path_id: "films", by: "default" },
    folder: "/srv/films/The Long Orbit (2024)",
  },
  "t-gravity": {
    steps: [step("standup", "takes", ["standup"]), step("documentaries", "not_reached"), step("films-4k", "not_reached")],
    default: step("films", "not_reached"),
    lands: { media_path_id: "standup", by: "tag" },
    folder: "/srv/standup/Laughing at Gravity (2024)",
  },
  "t-harbor": {
    steps: [step("standup", "lacks", ["standup"]), step("kids", "takes", ["kids"]), step("cartoons", "not_reached")],
    default: step("shows", "not_reached"),
    lands: { media_path_id: "kids", by: "tag" },
    folder: "/srv/kids/Small Harbor (2023)",
  },
};

const answers = (paths: [string, Rules][] = SEVEN, examples = [ORBIT, GRAVITY, HARBOR], defaults: Record<string, string> = { default_for_films: "films", default_for_shows: "shows" }): Answers => ({
  media_path_list: {
    held: NONE,
    media_paths: paths.map(([id, placement]) => ({
      media_path_id: id,
      path: `/srv/${id}`,
      placement,
      covered_by: [],
      default_for: [],
      remove_refused: [],
      takes_untagged: [],
      effective_methods: ["hardlink"],
      storage: { filesystem: "ext4" },
      probe: null,
      held: NONE,
    })),
    tags: [],
  },
  config_list: {
    kinds: [{ kind: "library", folder: "library", items: [{ id: "library", errors: [], item: { media_paths: paths.map(([id, placement]) => ({ id, path: `/srv/${id}`, placement })), ...defaults } }] }],
  },
  config_schema: { fields: { library: [field("media_paths", "list", { item: field("", "group", { fields: [field("id", "text"), field("path", "text")] }) })] }, kinds: {} },
  settings_get: { fields: [], values: {}, origins: {} },
  title_list: { items: examples, total: examples.length, all: examples.length, media_paths: [] },
  placement_explain: (args: Record<string, unknown>) => ({ title: {}, choice: null, by_rules: BY_RULES[args.title_id as string] }),
});

const settings = () => createElement(SettingsSubpage, { page: "storage", user: {} as User, onChanged: () => {} });
const panel = () => document.querySelector<HTMLElement>(".explain");
/** A step's cells, a space apart. */
const cells = (element: Element) => [...element.children].map(words).filter(Boolean).join(" ");
const lit = () => [...(panel()?.querySelectorAll<HTMLElement>(".explain-rung.lit") ?? [])].map(cells);
const dest = () => [...(panel()?.querySelectorAll(".explain-dest :is(b, .muted, code)") ?? [])].map(words).join(" ");
const lane = (kind: string) => panel()?.querySelector<HTMLElement>(`.explain-lane[data-kind="${kind}"]`) as HTMLElement;
const rung = (kind: string, id: string) => cells(lane(kind).querySelector(`[data-media-path="${id}"]`) as HTMLElement);

// Mutations: the panel in a dialog; the picker's choice ignored (Traced always the first example); a lit step judged on
// the page (the first card whose Tags the Title has) in place of the answer's verdict: Small Harbor lights standup.
test("Explain… opens the panel in place above the board, the Example picker swaps the Title, and the lit step is the answer's", async () => {
  const page = await mount(settings, "/settings/storage", answers());
  assert.equal(panel(), null);
  await page.click(page.find("Explain…", "button"));
  assert.equal(document.querySelector("[role=dialog]"), null);
  assert.ok(panel()?.nextElementSibling?.matches(".media-board"), "the panel sits right above the board");
  assert.ok(page.find("Hide", "button"));
  assert.equal(calls.filter((call) => call.name === "title_list")[0]?.args.sort, "added");

  assert.deepEqual(lit(), ["Every other film → films Every film ✓"]);
  assert.equal(rung("film", "standup"), "1st standup standup No standup ×");
  assert.equal(dest(), "films Default /srv/films/The Long Orbit (2024) Hard link");
  assert.ok(lane("show").matches(".off"));

  await page.click(page.find("Laughing at Gravity", "button"));
  assert.deepEqual(lit(), ["1st standup standup Has standup ✓"]);
  assert.equal(rung("film", "films-4k"), "3rd films-4k 4k Not reached ·");
  assert.equal(dest(), "standup By Tag /srv/standup/Laughing at Gravity (2024) Hard link");

  await page.click(page.find("Small Harbor", "button"));
  assert.deepEqual(lit(), ["2nd kids kids Has kids ✓"]);
  assert.ok(lane("film").matches(".off"));

  await page.click(page.find("Hide", "button"));
  assert.equal(panel(), null);
});

// Mutation: the lanes from a literal film and show pair: no Books lane.
test("a board fed three Kinds draws three lanes and three Kind pills", async () => {
  const { MediaPaths } = await load<{ MediaPaths: ComponentType<{ kinds: readonly string[] }> }>("pages/SettingsBlocks.tsx");
  const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: unknown }> }>("fields.tsx");
  const paths: [string, Rules][] = [["comics", [{ kind: "book", tags: ["comics"] }]], ...SEVEN, ["books", [{ kind: "book" }]]];
  const board = () => createElement(DraftProvider, null, createElement(MediaPaths, { kinds: ["film", "show", "book"] }));
  const page = await mount(board, "/settings/storage", answers(paths, undefined, { default_for_films: "films", default_for_shows: "shows", default_for_books: "books" }));
  await page.click(page.find("Explain…", "button"));
  assert.deepEqual(
    [...document.querySelectorAll<HTMLElement>(".explain-lane")].map((section) => section.dataset.kind),
    ["film", "show", "book"],
  );
  assert.deepEqual([...document.querySelectorAll(".explain-kind")].map(words), ["Film", "Show", "Book"]);
  assert.equal(rung("book", "comics"), "1st comics comics");
});

// Mutation: Explain… enabled whatever `title_list` answers: it opens on nothing.
test("with an empty Library Explain… is disabled", async () => {
  const page = await mount(settings, "/settings/storage", answers(SEVEN, []));
  assert.equal(page.find<HTMLButtonElement>("Explain…", "button").disabled, true);
});
