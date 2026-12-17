// pnpm test
// #1872: an item's address with a malformed or unknown id reads Not found, never a parser's message or an
// empty editor that can be saved.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, refusal, type Answers } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");

/** Shaped as the server makes ids, and naming nothing. */
const UNKNOWN = "0000000Made0Up000";

/** As the server answers a get: its parser refuses a malformed id. */
const get = (key: string) => (args: Record<string, unknown>) => {
  const id = String(args[key]);
  const entity = key.replace(/_id$/, "");
  return id === `${entity}_${UNKNOWN}`
    ? refusal("not_found", `${id} not found`, 404)
    : refusal("invalid_input", `${key}: "${id}" is not a ${entity} id: expected ${entity}_ followed by 17 letters and digits`);
};

const empty = { items: [], total: 0, next_offset: null };

const ANSWERS: Answers = {
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: "2026-01-01T00:00:00Z", display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { mode: "live", started_at: "2026-01-01T00:00:00Z" },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  warning_list: empty,
  library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
  match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, ...empty },
  media_path_list: { held: { bytes: 0, files: 0, titles: 0 }, media_paths: [], tags: [] },
  profile_list: {
    new_want_profile_id: "made-up-hd",
    profiles: [{ choose_after: "1d", description: null, id: "made-up-hd", item: {}, levels: [], origin: "builtin", tolerance: "20%" }],
    titles: {},
  },
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: `${String(args.kind)}s`, items: [] }] }),
  config_schema: { fields: {} },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  feed_list: { feeds: [] },
  title_get: get("title_id"),
  want_get: get("want_id"),
  warning_get: get("warning_id"),
};

/** Each item's address, with its id malformed and with one that names nothing. */
const ADDRESSES = [
  "/titles/title_x",
  `/titles/title_${UNKNOWN}`,
  "/wants/want_x",
  `/wants/want_${UNKNOWN}`,
  "/settings/warnings/warning_x",
  `/settings/warnings/warning_${UNKNOWN}`,
  "/settings/profiles/made-up-none",
  "/settings/trackers/made-up-none",
  // No page shows one Job: its address is an unknown path.
  "/jobs/job_x",
  `/jobs/job_${UNKNOWN}`,
];

for (const address of ADDRESSES) {
  test(`${address} reads Not found, with nothing to save`, async () => {
    const page = await mount(App, address, ANSWERS);
    assert.ok(page.find("Not found", "H1"));
    assert.equal(page.findAll((element) => element.tagName === "BUTTON" && /^(Save|Add)$/.test(element.textContent ?? "")).length, 0);
    assert.doesNotMatch(page.text(), /is not a|expected/);
  });
}
