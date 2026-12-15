// node --test scripts/
// #1620: the Check takes a running time as a Span and shows the one it was measured against.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { ProfileCheckOutput } from "../src/types.ts";
import { calls, done, load, mount } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");

const CHECKED: ProfileCheckOutput = {
  quality: { audio: null, codec: null, hdr: null, modifier: null, resolution: "1080p", size: null, source: "webdl" },
  running: { length: "2h", assumed: true },
  per_hour: null,
  level: 1,
  on_target: false,
  lacked: null,
  levels: [],
  warnings: [],
};

const answers = {
  profile_list: { profiles: [{ id: "made-up", origin: "config", item: {}, levels: [] }], new_want_users: {}, titles: {} },
  config_schema: { fields: { profile: [] } },
  config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: {} }] }] },
  profile_check: CHECKED,
};

test("a typed running time goes as typed, and the answer's shows with the result", async () => {
  const page = await mount(() => createElement(ProfilePage, { id: "made-up" }), "/settings/profiles/made-up", answers);
  await page.type(page.find("Release name to check", "input"), "Film.2020.1080p.WEB-DL-A");
  await page.type(page.find("Running time", "input"), "2h10m");
  await page.click(page.find("Check", "button"));
  assert.equal(calls.find((call) => call.name === "profile_check")?.args.running, "2h10m");
  assert.match(page.text(), /2h, running time assumed/);
});
