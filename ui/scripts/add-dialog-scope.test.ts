// pnpm test
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { done, load, mount, settle, words } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

// Two specials, three episodes in season 1, two in season 2, all out.
const numbers: [number, number][] = [
  [0, 1],
  [0, 2],
  [1, 1],
  [1, 2],
  [1, 3],
  [2, 1],
  [2, 2],
];
const ids = { tmdb_id: null, tvdb_id: 41, imdb_id: null };
const title_lookup = {
  known: null,
  media_path_choice: null,
  media_paths: [],
  out: numbers.map(() => true),
  out_dates: numbers.map(() => "2011-01-02"),
  suggested_tags: [],
  tags: ["show"],
  title: {
    kind: "show",
    name: "Larkspur Lane",
    year: 2011,
    ids,
    parts: numbers.map(([season, number]) => ({ season, number, name: `Part ${number}`, running_minutes: 30 })),
  },
};
const release_list = {
  out: true,
  unsearched: [],
  releases: [
    { best: true, held: false, indexer_id: "made-up", name: "Larkspur.Lane.S01.1080p.WEB-DL-X", pickable: true, quality: {}, ruled_out: null, seeders: 4, size: null },
  ],
};

async function open(held: { season: number; number: number }[] = []) {
  const added: unknown[] = [];
  await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "show", name: "Larkspur Lane", year: 2011, ids },
        held,
        onAdd: (...args: unknown[]) => added.push(args),
        onClose: () => {},
        adding: false,
      }),
    "/",
    { title_lookup, release_list, profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} } },
  );
  const dialog = () => document.querySelector<HTMLElement>("[role=dialog]")!;
  const named = (name: string) => {
    const found = [...dialog().querySelectorAll<HTMLElement>("button")].filter(
      (b) => b.getAttribute("aria-label") === name || words(b) === name,
    );
    assert.equal(found.length, 1, `one button named ${name}`);
    return found[0]!;
  };
  const click = async (name: string) => {
    await act(async () => named(name).click());
    await settle();
  };
  return {
    added,
    click,
    named,
    on: (name: string) => named(name).getAttribute("aria-checked") === "true",
    // Beside Add and Cancel.
    footer: () =>
      [...dialog().querySelector(".form-actions")!.children]
        .filter((element) => element.tagName !== "BUTTON")
        .map(words)
        .join(" "),
    add: () => named("Add") as HTMLButtonElement,
  };
}

// Mutation: `chosenStart` keeps season 0: the summary reads "5 episodes and 2 specials wanted".
test("choosing seasons leaves the specials off, and one episode counts no special", async () => {
  const dialog = await open();
  assert.match(dialog.footer(), /5 episodes wanted · 2 specials not wanted/);
  await dialog.click("Choose seasons or episodes");
  assert.match(dialog.footer(), /5 episodes wanted · 2 specials not wanted/);
  assert.equal(dialog.on("Specials"), false);
  await dialog.click("Clear episodes");
  await dialog.click("S02E01");
  assert.match(dialog.footer(), /^1 episode wanted · 4 episodes and 2 specials not wanted$/);
  await dialog.click("Add");
  assert.deepEqual((dialog.added[0] as unknown[])[2], { selection: { seasons: [], parts: [{ season: 2, number: 1 }] }, future: true });
});

// Mutation: `cleared` keeps the seasons: the footer still reads 5 episodes wanted.
test("Clear switches every season off at once, and Add refuses Nothing", async () => {
  const dialog = await open();
  await dialog.click("Choose seasons or episodes");
  await dialog.click("New episodes");
  await dialog.click("Clear episodes");
  assert.equal(dialog.on("Season 1"), false);
  assert.equal(dialog.on("Season 2"), false);
  assert.match(dialog.footer(), /^Nothing$/);
  assert.equal(dialog.add().disabled, true);
  assert.equal(dialog.named("Clear episodes").hasAttribute("disabled"), true);
  // New episodes alone are still something to ask for.
  await dialog.click("New episodes");
  assert.match(dialog.footer(), /New episodes only/);
  assert.equal(dialog.add().disabled, false);
});

// #1921. Mutations: `seasonToggled` taking a season with held episodes whole (the first Add
// names season 1); switching it off leaving its held episodes in (the second names them).
test("on a held show the Add dialog sends only the episodes ticked", async () => {
  const held = [
    { season: 1, number: 1 },
    { season: 1, number: 2 },
  ];
  const dialog = await open(held);
  await dialog.click("Choose seasons or episodes");
  await dialog.click("Season 1");
  await dialog.click("Season 1");
  await dialog.click("Add");
  assert.deepEqual((dialog.added[0] as unknown[])[2], {
    selection: { seasons: [2], parts: [{ season: 1, number: 3 }] },
    future: true,
  });

  const again = await open(held);
  await again.click("Choose seasons or episodes");
  await again.click("S02E01");
  await again.click("Season 1");
  await again.click("Add");
  assert.deepEqual((again.added[0] as unknown[])[2], {
    selection: { seasons: [], parts: [{ season: 2, number: 2 }] },
    future: true,
  });
});

// Mutation: `episodeToggled` ignores a whole season: S01E02 stays on and 5 episodes are wanted.
test("an episode of a whole season goes off without switching the season off first", async () => {
  const dialog = await open();
  await dialog.click("Choose seasons or episodes");
  await dialog.click("S01E02");
  assert.equal(dialog.on("S01E02"), false);
  assert.equal(dialog.on("S01E01"), true);
  assert.equal(dialog.on("S01E03"), true);
  assert.equal(dialog.on("Season 1"), false);
  assert.match(dialog.footer(), /4 episodes wanted/);
  // Ticked back one by one, the season's switch reads on again.
  await dialog.click("S01E02");
  assert.equal(dialog.on("Season 1"), true);
});

// Mutation: `kept` is false: Release reads Best Release once nothing is chosen, and Add goes.
test("Pick Release stays chosen when nothing is chosen, and Add names what it waits for", async () => {
  const dialog = await open();
  await dialog.click("Choose seasons or episodes");
  await dialog.click("Clear episodes");
  await dialog.click("New episodes");
  await dialog.click("Season 1");
  assert.equal(dialog.on("Pick Release"), false);
  await dialog.click("Pick Release");
  assert.equal(dialog.on("Pick Release"), true);
  assert.match(dialog.footer(), /Unpicked/);
  assert.equal(dialog.add().disabled, true);
  await dialog.click("Season 1");
  assert.equal(dialog.on("Pick Release"), true);
  assert.match(dialog.footer(), /^Nothing$/);
  assert.equal(dialog.add().disabled, true);
  await dialog.click("New episodes");
  assert.match(dialog.footer(), /^New episodes only\s*Nothing to pick$/);
  assert.equal(dialog.add().disabled, true);
  await dialog.click("Season 1");
  await dialog.click("Season 2");
  assert.equal(dialog.on("Pick Release"), true);
  assert.match(dialog.footer(), /Too many/);
  await dialog.click("Best Release");
  assert.equal(dialog.add().disabled, false);
});

// #2004: the dialog grew by its episode tree once the lookup came. Mutation: AddDialog without `loading`: the dialog is
// there before the lookup answers.
test("the Add dialog opens once its lookup is read, with its episodes", async () => {
  let answer: (value: unknown) => void = () => {};
  const later = new Promise((resolve) => (answer = resolve));
  const other = { ...ids, tvdb_id: 42 };
  await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "show", name: "Fernhollow", year: 2012, ids: other },
        onAdd: () => Promise.resolve(false),
        onClose: () => {},
        adding: false,
      }),
    "/",
    {
      title_lookup: () => later.then(() => ({ ...title_lookup, title: { ...title_lookup.title, name: "Fernhollow", ids: other } })),
      profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
    },
  );
  const waiting = document.querySelector<HTMLElement>("[role=dialog][aria-busy=true]");
  assert.ok(waiting, "busy while the lookup is out");
  assert.doesNotMatch(words(waiting), /Choose seasons or episodes/);
  await act(async () => answer(undefined));
  await settle();
  const dialog = document.querySelector<HTMLElement>("[role=dialog]:not([aria-busy])");
  assert.ok(dialog, "open once read");
  assert.match(words(dialog), /Choose seasons or episodes/);
});
