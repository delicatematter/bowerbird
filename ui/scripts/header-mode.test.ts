// pnpm test
// #2907: the header draws neither Activity nor Compare until the mode is known.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { done, load, mount, settle, words, type Answers } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");

const AT = "2026-12-14T10:00:00Z";

const answers = (info: Promise<unknown>): Answers => ({
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: AT, display_name: "Wren", email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: () => info,
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  want_list: { items: [], total: 0, next_offset: null, by_state: [], open: 0 },
  job_list: { items: [], total: 0, next_offset: null },
  warning_list: { items: [], total: 0, next_offset: null },
});

const links = () => [...document.querySelectorAll(".site-header nav a")].map(words);

async function header(mode: string) {
  let known: (info: unknown) => void = () => {};
  const info = new Promise((resolve) => (known = resolve));
  await mount(App, "/wants", answers(info));
  const before = links();
  known({ hard_errors: [], mode, started_at: AT });
  await settle();
  return { before, after: links() };
}

// Mutation: `mode &&` dropped from the header: Activity is drawn while the mode is unknown.
test("in Shadow the header holds Compare and never held Activity", async () => {
  const { before, after } = await header("shadow");
  assert.ok(!before.includes("Activity") && !before.includes("Compare"), before.join(", "));
  assert.ok(after.includes("Compare") && !after.includes("Activity"), after.join(", "));
});

test("in Active the header holds Activity once the mode loads", async () => {
  const { before, after } = await header("active");
  assert.ok(!before.includes("Activity") && !before.includes("Compare"), before.join(", "));
  assert.ok(after.includes("Activity") && !after.includes("Compare"), after.join(", "));
});
