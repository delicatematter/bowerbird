// pnpm test
// #2117: a Config item the process leaves out reads Ignored, a space after the word before it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount } from "./page.ts";

after(done);

const { Trackers } = await load<{ Trackers: ComponentType }>("pages/Trackers.tsx");

const REFUSED = [{ field: "site.access.username", message: "the script lanternhall needs it: name a Secret" }];

const answers = (item: object | null) => ({
  adapter_list: { adapters: [{ id: "lanternhall", name: "Lantern Hall", origin: "builtin", access: [], sign_in: [], url: null, rate_limit: { calls: "10/m", burst: 5 } }] },
  tracker_list: {
    trackers: [],
  },
  config_list: (args: Record<string, unknown>) => ({
    kinds: [{ kind: args.kind, folder: "trackers", items: args.kind === "tracker" ? [{ id: "lanternhall", errors: REFUSED, item }] : [] }],
  }),
  feed_list: { feeds: [] },
});

const stateCell = () => document.querySelector("[data-item='tracker/lanternhall'] td[data-label='State']")?.textContent;

// Mutation: `ItemTrouble` without its leading space: the cell reads "Not set upIgnored".
test("a Tracker the process leaves out reads its state, a space, then Ignored", async () => {
  await mount(Trackers, "/settings/trackers", answers({ adapter: "lanternhall", site: { url: "https://lanternhall.example/", on: false } }));
  assert.equal(stateCell(), "Not set up Ignored");
});

// Mutation: `itemTroubleWord` reading `errors` before `item === null`: the cell reads Ignored.
test("a Tracker whose file is not YAML says so", async () => {
  await mount(Trackers, "/settings/trackers", answers(null));
  assert.match(stateCell() ?? "", / Not valid YAML$/);
});
