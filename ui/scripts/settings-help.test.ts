// pnpm test
// #2699, ui.md "A Settings row or group head has one question mark": state words start with a capital, and a row or group head
// shows one `?` after them, holding the key's help, then each state's.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, load, mount, words, type Answers } from "./page.ts";
import { HINTS } from "../src/hints.ts";

after(done);

const BOUNDED = { timeout: 20_000 };

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SETTINGS, SettingsSubpage } = await load<{ SETTINGS: { page: string; label: string }[]; SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: "Its help.", ...more }) as Field;

/** One section per prefix a subpage homes; its keys carry every state a row or group head can have. */
const HOMES = (await import("../src/settings-homes.json", { with: { type: "json" } })).default as Record<string, { settings: string[] }>;
const PREFIXES = [...new Set(Object.values(HOMES).flatMap((home) => home.settings))];
const section = (p: string) =>
  field(p, "group", {
    fields: [
      field(`${p}.category`, "text", { default: "1", pinned: "Set by BOWERBIRD_X", restarts: "Read once at start" }),
      field(`${p}.default`, "text", { default: "2" }),
      field(`${p}.file`, "text", { default: "3" }),
      field(`${p}.restarts`, "text", { restarts: "Read once at start" }),
      field(`${p}.plain`, "text"),
      field(`${p}.unset`, "group", { nullable: true, pinned: "Set by BOWERBIRD_Y", restarts: "Read once at start", fields: [field(`${p}.unset.a`, "text")] }),
      field(`${p}.set`, "group", { nullable: true, pinned: "Set by BOWERBIRD_Z", restarts: "Read once at start", fields: [field(`${p}.set.a`, "text", { pinned: "Set by BOWERBIRD_Z" })] }),
      field(`${p}.restart_group`, "group", { nullable: true, restarts: "Read once at start", fields: [field(`${p}.restart_group.a`, "text")] }),
    ],
  });
const nested = (p: string, leaf: object): object => p.split(".").reduceRight<object>((inner, name) => ({ [name]: inner }), leaf);
const values = Object.assign({}, ...PREFIXES.map((p) => nested(p, { category: "x", set: { a: "y" } })));
const origins = Object.fromEntries(PREFIXES.map((p) => [`${p}.file`, "file /state/settings.yaml"]));

const USER = { id: "user_1", email: "wren@example.invalid", display_name: "Wren", password: true } as unknown as User;
const NONE = { items: [], total: 0, next_offset: null };
const answers: Answers = {
  settings_get: { fields: PREFIXES.map(section), values, origins },
  config_list: (args: Record<string, unknown>) => ({ kinds: [{ kind: args.kind, folder: "x", items: [] }] }),
  config_schema: { fields: {}, kinds: {} },
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  adapter_list: { adapters: [] }, tracker_list: { trackers: [] },
  feed_list: { feeds: [] },
  download_list: { client: "ready", error: null, items: [], total: 0, next_offset: null },
  system_info: { hard_errors: [], mode: "live", version: "0.1.0", commit: "unknown", certificate: { state: "off" } },
  secret_list: { secrets: [] },
  compare_test: { radarr: null, sonarr: null },
  schedule_list: { schedules: [] },
  warning_list: NONE,
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: null },
  "/auth/session": { oidc: null, setup: false, user: USER },
};

const drawn = new Map<string, number>();
// Mutation: a state's `Help` drawn beside the key's `HelpMark` again, in `StateMarks`; or a state word in lowercase.
for (const { page: name, label } of SETTINGS.filter((entry) => entry.page !== "tuner")) {
  test(`Settings > ${label}: no row or group head shows two question marks or a lowercase state word`, BOUNDED, async () => {
    const page = await mount(() => createElement(SettingsSubpage, { page: name, user: USER, onChanged: () => {} }), `/settings/${name}`, answers);
    const lines = page.findAll((element) => element.matches(".field, legend"));
    drawn.set(name, lines.length);
    for (const line of lines) {
      const marks = [...line.querySelectorAll("button.help-mark")].filter((mark) => !mark.closest("[aria-hidden]"));
      assert.ok(marks.length <= 1, `${line.getAttribute("data-key") ?? words(line)}: ${marks.length} question marks`);
      for (const word of line.querySelectorAll(".origin-word, .pill-off")) {
        const text = words(word);
        assert.ok(/^[A-Z]/.test(text), `${text} starts with a capital`);
      }
    }
  });
}

// Mutation: `StateMarks` drops the key's help from its tip, or draws the key's `HelpMark` beside it.
test("the OIDC-style group head and a pinned row each show one question mark holding the key's help, then the state's", BOUNDED, async () => {
  const page = await mount(() => createElement(SettingsSubpage, { page: "downloads", user: USER, onChanged: () => {} }), "/settings/downloads", answers);
  const head = page.findAll((element) => element.matches("legend") && words(element).includes("Restarts"))[0];
  assert.ok(head);
  assert.match(words(head), /Pinned\s*Restarts\s*\?/);
  const pinned = page.findAll((element) => element.dataset.key === "qbittorrent.category")[0];
  assert.match(words(pinned.querySelector(".field-key") as Element), /qbittorrent\.category\s*Pinned\s*Restarts\s*\?$/);
  const mark = pinned.querySelector("button.help-mark") as HTMLElement;
  await page.click(mark);
  const tip = document.getElementById(mark.getAttribute("aria-describedby") ?? "") as HTMLElement;
  assert.deepEqual([...tip.children].map((line) => words(line)), [HINTS["qbittorrent.category"], "Set by BOWERBIRD_X", "Read once at start"]);
});

test("the pages that hold settings draw their rows", () => {
  for (const [name, home] of Object.entries(HOMES)) {
    if (home.settings.length > 0 && !["tuner", "connections"].includes(name)) assert.ok((drawn.get(name) ?? 0) > 0, `${name} drew no rows`);
  }
});
