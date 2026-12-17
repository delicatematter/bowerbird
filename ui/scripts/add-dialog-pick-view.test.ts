// pnpm test
// #2430: in the add dialog for a show, Pick Release's list sits under every episode, so it comes into view.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { done, load, mount, settle, words } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

const numbers: [number, number][] = [];
for (let season = 1; season <= 3; season++) for (let number = 1; number <= 8; number++) numbers.push([season, number]);
const ids = { tmdb_id: null, tvdb_id: 52, imdb_id: null };
const title_lookup = {
  known: null,
  media_path_choice: null,
  media_paths: [],
  out: numbers.map(() => true),
  out_dates: numbers.map(() => "2012-04-05"),
  suggested_tags: [],
  tags: ["show"],
  title: {
    kind: "show",
    name: "Paper Town",
    year: 2010,
    ids,
    status: "continuing",
    parts: numbers.map(([season, number]) => ({ season, number, name: `Chapter ${number}`, running_minutes: 22 })),
  },
};
const row = (name: string) => ({
  best: false, held: false, indexer_id: "juniperbay", name, pickable: true, per_hour: null,
  quality: { resolution: "1080p", source: "web_dl", modifier: null }, ruled_out: null, reason: null, seeders: 7, size: null,
});
const listOf = (name: string) => ({ out: true, releases: [row(name)], unsearched: [], terms: [], running_release: null });

const scrolled: Element[] = [];
Element.prototype.scrollIntoView = function (this: Element) {
  scrolled.push(this);
};

// Mutation: no scroll in the effect (fails as the first list arrives).
test("Pick Release on one episode brings its list into view when the list arrives, and again for another episode", async () => {
  const answers: Record<string, (value: unknown) => void> = {};
  await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "show", name: "Paper Town", year: 2010, ids },
        onAdd: () => Promise.resolve(false),
        onClose: () => {},
        adding: false,
      }),
    "/",
    {
      title_lookup,
      profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
      release_list: (input: { season: number; episode: number }) =>
        new Promise((resolve) => (answers[`S0${input.season}E0${input.episode}`] = resolve)),
    },
  );
  const dialog = document.querySelector<HTMLElement>("[role=dialog]")!;
  const click = async (name: string) => {
    const found = [...dialog.querySelectorAll<HTMLElement>("button")].filter((b) => b.getAttribute("aria-label") === name || words(b) === name);
    assert.equal(found.length, 1, `one button named ${name}`);
    await act(async () => found[0]!.click());
    await settle();
  };
  const listIn = () => [...scrolled].some((element) => element.querySelector(".pick-list"));

  await click("Choose seasons or episodes");
  await click("Clear episodes");
  await click("S03E07");
  scrolled.length = 0;
  await click("Pick Release");
  assert.equal(listIn(), false, "nothing to show while it searches");
  await act(async () => answers.S03E07!(listOf("Paper.Town.S03E07.1080p.WEB-DL-Fernbrook")));
  await settle();
  assert.ok(listIn(), "the list is brought into view as it arrives");

  await click("S03E07");
  await click("S02E04");
  scrolled.length = 0;
  await act(async () => answers.S02E04!(listOf("Paper.Town.S02E04.1080p.WEB-DL-Kestrel")));
  await settle();
  assert.match(words(dialog), /S02E04\.1080p/);
  assert.ok(listIn(), "another episode's list comes into view too");
});
