// Setup shows the hardlink check, and holds Next, only for a Media path whose files would be copied.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hardlinkRefusals } from "../src/hardlink-check.ts";
import type { HardlinkState } from "../src/types.ts";

const path = (id: string, state?: HardlinkState, reason?: string) => ({ id, path: `/${id}`, ...(state && { hardlink: { state, reason } }) });

test("works, shared, unchecked and a failed check are no refusal", () => {
  assert.deepEqual(hardlinkRefusals([path("films", "works"), path("shows", "not_needed"), path("kids", "not_checked", "why"), path("docs")]), []);
});

test("each cause comes once, with the Media paths it holds for", () => {
  const [films, shows, kids] = [path("films", "refused", "a"), path("shows", "refused", "b"), path("kids", "refused", "a")];
  assert.deepEqual(hardlinkRefusals([films, shows, path("docs", "works"), kids]), [
    { fix: "a", mediaPaths: [films, kids] },
    { fix: "b", mediaPaths: [shows] },
  ]);
});
