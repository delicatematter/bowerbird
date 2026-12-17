// pnpm test
// #1481: the first start's pages say what they mean, with no input names and no doubled heading.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const { Onboarding } = await load<{ Onboarding: ComponentType }>("pages/Onboarding.tsx");
const { ScopePreview } = await load<{ ScopePreview: ComponentType<object> }>("scope.tsx");

const counts = {
  done: 0,
  files_absent: 0,
  files_adopted: 0,
  files_known: 0,
  files_moved: 0,
  files_not_found: 0,
  files_outside: 0,
  films: 0,
  never_upgrade: 0,
  shows: 0,
  skipped_by: {},
  tags_added: 0,
  titles_added: 0,
  wants_added: 0,
};

const importGet = (error: object | null) => ({
  counts,
  error,
  finished_at: error ? "2026-12-14T10:00:00Z" : null,
  outside: [],
  running: false,
  skipped: [],
  started_at: null,
});

const profile = (id: string) => ({ choose_after: "1d", description: null, id, item: {}, levels: [], origin: "builtin", tolerance: "20%" });

const answers = (error: object | null = null): Answers => ({
  profile_list: { new_want_profile_id: "any", profiles: [profile("any"), profile("1080p")], titles: {} },
  import_get: importGet(error),
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  schedule_list: {
    schedules: [
      { description: "", id: "schedule_1", name: "library_scan", next_run_at: null, on: false, running_since: null, runs: [], when: "6h" },
    ],
  },
});

/** The words of each field-error, as the page shows them beside their field. */
const besides = (page: Awaited<ReturnType<typeof mount>>) =>
  page.findAll((element) => element.className === "field-error").map((element) => element.firstChild?.textContent);

test("the Import step's Profile picker is named Profile", async () => {
  const page = await mount(Onboarding, "/start?step=import", answers());
  assert.doesNotMatch(page.text(), /Other Profile/);
  assert.ok(page.find("About Profile", "button"));
});

test("an Import that could not reach Radarr says Unavailable beside its address, the cause behind Help", async () => {
  const chain = "radarr_url: 192.0.2.7:7878: error sending request: tcp connect error: Connection refused";
  const page = await mount(Onboarding, "/start?step=import", answers({ kind: "unavailable", message: chain }));
  assert.deepEqual(besides(page), ["Unavailable"]);
  assert.doesNotMatch(page.text(), /error sending request/);
  assert.ok(page.find("About Unavailable", "button"));
});

test("a refused field says its words beside it, with nothing behind Help", async () => {
  const page = await mount(Onboarding, "/start?step=import", answers({ kind: "invalid_input", message: "sonarr_api_key: refused" }));
  assert.deepEqual(besides(page), ["Refused"]);
  assert.equal(page.findAll((element) => element.getAttribute("aria-label") === "About Refused").length, 0);
});

test("First scan has one heading and no frames", async () => {
  const page = await mount(Onboarding, "/start?step=scan", answers());
  assert.equal(page.findAll((element) => /^(LEGEND|FIELDSET)$/.test(element.tagName)).length, 0);
  assert.equal(page.findAll((element) => /^H[1-6]$/.test(element.tagName) && /First scan/.test(element.textContent ?? "")).length, 1);
  assert.ok(page.find("Now", "label"));
  assert.ok(page.find("Every", "input"));
});

const special = (number: number) => ({ season: 0, number });
const episode = (number: number) => ({ season: 1, number });

test("the add dialog counts the specials it leaves out as specials", async () => {
  const preview = (wanted: object[], skipped: object[]) => () => createElement(ScopePreview, { wanted, skipped });
  const page = await mount(preview([episode(1), episode(2)], [special(1), special(2), special(3)]), "/", answers());
  assert.equal(page.text(), "2 episodes wanted · 3 specials not wanted");
  const mixed = await mount(preview([episode(1)], [episode(2), special(1)]), "/", answers());
  assert.equal(mixed.text(), "1 episode wanted · 1 episode and 1 special not wanted");
});

test("a Want's rescope counts specials apart too", async () => {
  const page = await mount(
    () => createElement(ScopePreview, { wanted: [], skipped: [special(1), special(2)], existing: { changed: true, future: false, wasFuture: false, scope: "Season 1" } }),
    "/",
    answers(),
  );
  assert.match(page.text(), /^Saving stops wanting 2 specials/);
});
