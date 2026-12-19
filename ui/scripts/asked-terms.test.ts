// pnpm test
// #2783: each Tracker's asked words are followed by how many Releases it brought, as a counted word.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { AskedTerms } = await load<{ AskedTerms: ComponentType<{ terms: { indexer_id: string; releases: number; terms: string }[] }> }>("tracker-names.tsx");

// Mutation: the count drawn bare (`· 0`) fails all three.
test("a Tracker's asked words are followed by a counted Release", async () => {
  const at = (releases: number) =>
    mount(() => createElement(AskedTerms, { terms: [{ indexer_id: "juniperbay", releases, terms: "Lantern Field S01E08" }] }), "/", {
      adapter_list: { adapters: [] },
      tracker_list: { trackers: [{ id: "juniperbay", name: "Juniper Bay" }] },
    });
  assert.equal((await at(0)).text(), "Juniper Bay Lantern Field S01E08 · 0 Releases");
  assert.equal((await at(1)).text(), "Juniper Bay Lantern Field S01E08 · 1 Release");
  assert.equal((await at(3)).text(), "Juniper Bay Lantern Field S01E08 · 3 Releases");
});
