// pnpm test
// #2635: the head's Pick Release is drawn only while a search can run; a greyed button with no reason is not.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words } from "./page.ts";

after(done);

type Props = { title: unknown; want: unknown; parts: unknown[]; downloads: unknown[]; panel: undefined; onPanel: () => void };
const { HeadActions } = await load<{ HeadActions: ComponentType<Props> }>("title-head.tsx");

const title = { id: "title_oakridge00000000", ids: { tmdb_id: 7 }, kind: "film", name: "Oakridge", year: 2019, tags: [], needs_pick: false, removed: false, never_upgrade: false, profile_id: null };
const part = { id: "part_film", season: null, number: null, state: "missing", out: true };

const head = (not_searched: string | null) =>
  mount(
    () => createElement(HeadActions, { title, want: null, parts: [part], downloads: [], panel: undefined, onPanel: () => {} }),
    `/titles/${title.id}`,
    { want_search: { jobs: [], not_searched, part_ids: [] }, match_attempt_list: { items: [] } },
  );
const buttons = (page: Awaited<ReturnType<typeof head>>) => page.findAll((element) => element.tagName === "BUTTON").map(words);

// Mutation: the `!refused` test dropped: the second page draws a Pick Release too.
test("Pick Release is drawn where a search can run and left out where none can", async () => {
  assert.ok(buttons(await head(null)).includes("Pick Release"));
  assert.ok(!buttons(await head("no_tracker")).includes("Pick Release"));
});
