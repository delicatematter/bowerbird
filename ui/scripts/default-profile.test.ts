// pnpm test
// #1880: the Add dialog preselects the Title's own Profile, else the Default, and marks the Default; Make default in
// another tab moves its preselection.
import assert from "node:assert/strict";
import { after, mock, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { calls, done, load, mount, settle, stopped, type Page } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");
const { emit } = await load<{ emit: (change: unknown) => void }>("live.ts");

const profile = (id: string) => ({ id, origin: "builtin", levels: [], item: { levels: [] }, choose_after: "1h", tolerance: "10%", description: null });
const ids = { tmdb_id: 7, tvdb_id: null, imdb_id: null };
const title_lookup = {
  known: null,
  media_path_choice: { matches: ["films"], media_path_id: "films", path: "/media/films", reason: "rule", rule: null },
  media_paths: [{ media_path_id: "films", read_only: false }],
  out: [true],
  out_dates: ["2019-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Quillmere", year: 2019, ids, parts: [{ season: null, number: null, running_minutes: 110 }] },
};

let defaultId = "made-up-4k";
const added: string[] = [];

async function dialog(profileId?: string): Promise<Page> {
  defaultId = "made-up-4k";
  added.length = 0;
  return mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "film", name: "Quillmere", year: 2019, ids },
        profileId,
        onAdd: (_pick: unknown, chosen: string) => {
          added.push(chosen);
          return Promise.resolve(true);
        },
        onClose: () => {},
        adding: false,
      }),
    "/",
    {
      title_lookup,
      profile_list: () => ({ profiles: [profile("made-up-hd"), profile("made-up-4k")], new_want_profile_id: defaultId, titles: {} }),
    },
  );
}

// The dialog draws outside the mounted root.
const select = () => document.getElementById("add-profile") as HTMLSelectElement;
const optionWords = () => [...select().options].map((option) => option.textContent);

test("the dialog preselects the Default and marks it, and a pick is sent for this Title only", async () => {
  const page = await dialog();
  assert.equal(select().value, "made-up-4k");
  assert.deepEqual(optionWords(), ["made-up-hd", "made-up-4k · Default"]);
  await page.choose(select(), "made-up-hd");
  await page.click([...document.querySelectorAll("button")].find((button) => button.textContent === "Add")!);
  assert.deepEqual(added, ["made-up-hd"]);
  assert.equal(calls.filter((call) => call.name === "new_want_profile_set").length, 0);
});

test("on a Title with its own Profile the dialog preselects that one", async () => {
  const page = await dialog("made-up-hd");
  assert.equal(select().value, "made-up-hd");
  assert.deepEqual(optionWords(), ["made-up-hd", "made-up-4k · Default"]);
});

test("Make default in another tab moves an open dialog's preselection and mark", async () => {
  const page = await dialog();
  defaultId = "made-up-hd";
  // Pages re-read a moment after a change; the clock is stepped past it.
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await act(async () => emit({ kind: "nudge", nudge: { name: "new_want_profile" } }));
    mock.timers.tick(1000);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  await settle();
  assert.equal(select().value, "made-up-hd");
  assert.deepEqual(optionWords(), ["made-up-hd · Default", "made-up-4k"]);
});
