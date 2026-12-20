// pnpm test
// design-check: every Settings page, drawn, against the rules of docs/design-language.md a drawn page can prove.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { done, isBin, load, mount, words, type Answers, type Page } from "./page.ts";

after(done);

const BOUNDED = { timeout: 20_000 };

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SETTINGS, SettingsSubpage } = await load<{ SETTINGS: { page: string; label: string }[]; SettingsSubpage: Subpage }>("pages/Settings.tsx");
const { ONBOARDING_PATH } = await load<{ ONBOARDING_PATH: string }>("onboarding.ts");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", description: "Says what it does.", ...more }) as Field;
const group = (key: string, ...fields: Field[]) => field(key, "group", { fields });

const USER = { id: "user_1", email: "wren@example.invalid", display_name: "Wren", password: true } as unknown as User;
const NONE = { items: [], total: 0, next_offset: null };
/** Enough for every Settings page to draw its rows: switches, numbers, Secrets, a list item. */
const answers: Answers = {
  settings_get: {
    fields: [
      group(
        "engine",
        field("engine.delete_removed_files", "switch", { default: false }),
        field("engine.place_unchecked", "switch"),
        group("engine.points", field("engine.points.hdr", "number")),
        group("engine.min_increase", field("engine.min_increase.film", "integer"), field("engine.min_increase.show", "integer")),
        field("engine.languages", "list", { item: field("", "choice", { choices: ["original", "english"] }) }),
        field("engine.upgrade_language_when_done", "switch"),
      ),
      group("qbittorrent", field("qbittorrent.url", "text"), field("qbittorrent.password", "secret")),
      group("downloads", field("downloads.replace_not_started_after", "span", { default: "12h" })),
      group("metadata", field("metadata.films", "text")),
      group("relay", field("relay.url", "text")),
      group("tmdb", field("tmdb.api_key", "secret", { nullable: true }), field("tmdb.rate_limit", "rate", { default: "1.8GB/h" })),
      group("compare", group("compare.sonarr", field("compare.sonarr.url", "text"), field("compare.sonarr.api_key", "secret", { nullable: true }))),
      group(
        "auth",
        field("auth.token_lifetime", "span", { default: "90d" }),
        field("auth.public_url", "text"),
        field("auth.oidc", "group", { nullable: true, fields: [field("auth.oidc.issuer", "text"), field("auth.oidc.client_secret", "secret")] }),
      ),
      group("wants", field("wants.ask_after", "span", { default: "1h" })),
      group("trackers", field("trackers.backlog_search", "switch")),
      group("matching", field("matching.refuse_extras", "switch")),
      group("observability", field("observability.level", "text")),
      group("retention", field("retention.events", "span", { default: "30d" })),
      group("serve", field("serve.port", "integer", { default: 9090, restarts: "A new port applies after a restart." })),
    ],
    values: { tmdb: { api_key: "tmdb.api_key" }, auth: { oidc: { issuer: "https://accounts.example/", client_secret: "auth.oidc.client_secret" } }, compare: { sonarr: { url: "http://sonarr.example:8989", api_key: "compare.sonarr.api_key" } }, engine: { points: { hdr: 200 }, min_increase: { film: 100, show: 150 }, languages: ["original"], upgrade_language_when_done: true } },
    origins: {},
  },
  config_schema: {
    fields: {
      library: [field("max_gone", "percent"), field("auto_adopt", "switch", { default: false }), field("adopted_follow", "switch", { default: false })],
      jellyfin_sink: [field("url", "text"), field("api_key", "secret"), field("sync_watch_data", "switch", { default: false })],
      profile: [field("tolerance", "percent")],
    },
    kinds: {},
  },
  config_list: ({ kind }: Record<string, unknown>) => ({
    kinds: [
      {
        kind,
        folder: `${kind}s`,
        items:
          kind === "library"
            ? [{ id: "library", errors: [], item: { media_paths: [] } }]
            : kind === "tracker"
              ? [{ id: "lanternhall", errors: [], item: { adapter: "lanternhall", site: { url: "https://lanternhall.example/" } } }]
              : kind === "jellyfin_sink"
              ? [{ id: "den", errors: [], item: { url: "http://jellyfin.example:8096/" } }]
              : [],
      },
    ],
  }),
  media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
  profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [], titles: {} },
  adapter_list: { adapters: [] },
  tracker_list: { trackers: [{ id: "lanternhall", name: "Lantern Hall", rate_limit: { calls: "10/m", burst: 5 }, seeding: { managed: false }, standing: "none" }] },
  feed_list: { feeds: [] },
  download_list: { client: "ready", error: null, items: [], total: 0, next_offset: null },
  system_info: { hard_errors: [], mode: "live", version: "0.1.0", commit: "unknown", install_id: "install" },
  secret_list: { secrets: ["compare.sonarr.api_key", "tmdb.api_key", "auth.oidc.client_secret"].map((name) => ({ name, set: true, used_by: [] })) },
  compare_test: { radarr: null, sonarr: "ready" },
  jellyfin_test: { sinks: { den: "ready" } },
  schedule_list: {
    schedules: [{ id: "schedule_scan", name: "library_scan", description: "Scans the Library.", on: true, when: "6h", next_run_at: "2026-12-16T10:00:00Z", running_since: null, runs: [] }],
  },
  warning_list: NONE,
  title_list: { ...NONE, items: [] },
  user_list: { users: [] },
  token_list: { tokens: [], mcp_url: null },
  relay_about: { url: "https://relay.example/", reached: null },
  "/auth/session": { oidc: null, setup: false, password_sign_in: true, user: USER, by_oidc: false },
};

/** The keys whose served type carries a unit, by the fixture's shapes: each must be a `UnitInput` (rule 43). */
const UNIT_SHAPES = new Set<Field["shape"]>(["span", "rate", "percent", "frequency"]);
const fixtureFields = (fields: Field[]): Field[] => fields.flatMap((one) => [one, ...fixtureFields(one.fields)]);
const UNIT_KEYS = new Set(
  [...fixtureFields((answers.settings_get as { fields: Field[] }).fields), ...Object.values((answers.config_schema as { fields: Record<string, Field[]> }).fields).flat()]
    .filter((one) => UNIT_SHAPES.has(one.shape))
    .map((one) => one.key),
);
/** A number with a unit in one value: `12h`, `1d12h`, `1.8GB/h`, `20%`, `10/m`, `5 GB`. */
const UNIT_IN_VALUE = /^\d+(\.\d+)?\s*(%|[KMGT]?B(\/[hs])?|min|\/[wdhms]|\/\d+[wdhms])$|^(\d+[wdhms])+$/i;

/** A rule of docs/design-language.md, by its number, and what breaks it on the drawn page. */
type Rule = { rule: number; name: string; broken: (root: HTMLElement) => string[] };

const keyOf = (row: Element) => [...row.querySelectorAll(":scope > .field-key code, :scope > .field-keys code")].map(words).join("");
const tipOf = (mark: Element) => document.getElementById(mark.getAttribute("aria-describedby") ?? "")?.textContent ?? "";
/** A `?` on `line` itself, not on a row nested in it. */
const ownMarks = (line: Element) => [...line.querySelectorAll(".help-mark")].filter((mark) => mark.parentElement?.closest(".field, tr, .panel-head, .list-head") === line);
const headerOf = (table: Element) => [...table.querySelectorAll(":scope > thead th")].map(words).join(" | ");
const named = (element: Element) => element.getAttribute("aria-label") ?? words(element);
/** `SecretBox` draws the one Secret field. */
const secretBoxes = (root: Element) => [...root.querySelectorAll("input[type=password][autocomplete=new-password]")];
const stateWords = (root: Element | null, said: RegExp) =>
  [...(root?.querySelectorAll("span, td") ?? [])].filter((element) => element.children.length === 0 && said.test(words(element))).map(words);
const removes = (element: HTMLElement) => isBin(element) || /^(remove|delete)\b/i.test(words(element));
/** The innermost sections: a `.panel` or `section` holding no other. */
const sections = (root: Element) => [...root.querySelectorAll(".panel, section")].filter((section) => !section.querySelector(".panel, section"));
/** A feature that can be off: its section's first row is its `<feature>.enabled` Switch. */
const featureSwitch = (section: Element) => {
  const first = section.querySelector(".field[data-key]");
  return first?.getAttribute("data-key")?.endsWith(".enabled") ? first.querySelector("[role=switch]") : null;
};

const RULES: Rule[] = [
  { rule: 1, name: "one h1", broken: (root) => (root.querySelectorAll("h1").length === 1 ? [] : [`${root.querySelectorAll("h1").length} h1`]) },
  {
    rule: 2,
    name: "every setting sits under an h2 in its section",
    broken: (root) =>
      [...root.querySelectorAll<HTMLElement>(".field[data-key]")].flatMap((row) => {
        const section = row.parentElement?.closest(".panel, section");
        const above = section && [...section.querySelectorAll("h2")].some((h2) => h2.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING);
        return above ? [] : [row.dataset.key ?? ""];
      }),
  },
  {
    rule: 3,
    name: "no collapsible section",
    broken: (root) => [...root.querySelectorAll("details, [aria-expanded]")].map((element) => words(element) || element.tagName),
  },
  {
    rule: 4,
    name: "no link to Onboarding",
    broken: (root) => [...root.querySelectorAll<HTMLAnchorElement>("a[href]")].filter((a) => new URL(a.href).pathname === ONBOARDING_PATH).map(words),
  },
  {
    rule: 5,
    name: "a setting key has a base",
    broken: (root) => [...root.querySelectorAll(".field[data-key]")].map(keyOf).filter((key) => !key.includes(".")),
  },
  {
    rule: 6,
    name: "on or off is the Switch",
    broken: (root) => [
      ...[...root.querySelectorAll("select")]
        .map((select) => [...select.options].map((option) => option.text.toLowerCase()).sort().join("/"))
        .filter((options) => ["off/on", "no/yes", "false/true"].includes(options)),
      ...[...root.querySelectorAll("input[type=checkbox]")].map((input) => input.getAttribute("aria-label") ?? "checkbox"),
    ],
  },
  {
    rule: 8,
    name: "one ? per line; a hint never mentions a default or that nothing is saved",
    broken: (root) => [
      ...[...root.querySelectorAll(".field, tr, .panel-head, .list-head")].filter((line) => ownMarks(line).length > 1).map((line) => `two ? on ${words(line)}`),
      ...[...root.querySelectorAll(".help-mark")].map(tipOf).filter((tip) => /\bdefault\b|nothing (is )?saved/i.test(tip)),
    ],
  },
  {
    rule: 10,
    name: "add reads Add, delete is the bin, lists in one section share their columns",
    broken: (root) => [
      ...[...root.querySelectorAll("button")].map(words).filter((said) => /^(\+|add\b)/i.test(said) && said !== "Add"),
      ...[...root.querySelectorAll<HTMLElement>("button")].filter((button) => !isBin(button) && /^(remove|delete)\b/i.test(words(button))).map(words),
      ...[...root.querySelectorAll("section")].flatMap((section) => {
        const heads = new Set([...section.querySelectorAll("table.config-rows")].filter((table) => table.closest("section") === section).map(headerOf));
        return heads.size > 1 ? [[...heads].join(" ≠ ")] : [];
      }),
    ],
  },
  {
    rule: 11,
    name: "a state is one capitalized word",
    broken: (root) => [...root.querySelectorAll(".pill, .origin-word, td[data-label=State]")].map(words).filter((said) => said !== "" && !/^[A-Z][a-z]*$/.test(said)),
  },
  {
    rule: 13,
    name: "a red button deletes",
    broken: (root) => [...root.querySelectorAll("button.danger")].map(words).filter((said) => !/^(remove|delete)\b/i.test(said)),
  },
  {
    rule: 19,
    name: "a Secret is the one Secret field, with no state word and no control beside it",
    broken: (root) => [
      ...[...root.querySelectorAll("input[type=password]:not([autocomplete=new-password])")].map(named),
      ...stateWords(root, /^(Set|Not set|Missing)$/),
      ...secretBoxes(root).flatMap((input) => [
        ...stateWords(input.closest(".field") ?? input.parentElement, /^(Set|Unset|Not set|Missing)$/),
        ...[...((input.closest(".field-value") ?? input.parentElement)?.querySelectorAll("button") ?? [])].filter((button) => !button.classList.contains("help-mark")).map(named),
      ]),
    ],
  },
  {
    rule: 20,
    name: "a password is a field of its own; a list names its Secrets in one Secrets column",
    broken: (root) => [
      ...secretBoxes(root).filter((input) => (input.closest(".field")?.querySelectorAll("input:not([type=hidden])").length ?? 1) > 1).map(named),
      ...[...root.querySelectorAll("table")].flatMap((table) =>
        [...table.querySelectorAll(":scope > thead th")].map(words).filter((head) => head !== "Secrets" && /\b(secret|password|api key)s?\b/i.test(head)),
      ),
    ],
  },
  {
    rule: 21,
    name: "a feature that can be off is its own section, its Switch first, no Remove, its fields hidden while off",
    broken: (root) => [
      ...[...root.querySelectorAll<HTMLElement>(".group-end button")].filter(removes).map(named),
      ...sections(root).flatMap((section) => {
        const on = featureSwitch(section);
        if (!on) return [];
        const removing = [...section.querySelectorAll<HTMLElement>("button")].filter((button) => !button.closest("tr") && removes(button)).map(named);
        const shown = on.getAttribute("aria-checked") === "true" ? [] : [...section.querySelectorAll("input:not([type=hidden]), select, textarea, [role=switch]")].filter((control) => control !== on).map(named);
        return [...removing, ...shown];
      }),
    ],
  },
  {
    rule: 23,
    name: "beside a key only its control and its ?; a title is the thing's own name",
    broken: (root) => {
      const page = words(root.querySelector("h1") ?? root);
      return [
        ...[...root.querySelectorAll(".field-key, .field-group > legend")].flatMap((key) => [...key.querySelectorAll(".badge, .tag")].map(words)),
        ...[...root.querySelectorAll("h2")].map(words).filter((title) => page !== "" && title.toLowerCase().startsWith(`${page.toLowerCase()} `)),
      ];
    },
  },
  {
    rule: 30,
    name: "a ? only where there is no room: none in an error box, none with no text",
    broken: (root) => [
      ...[...root.querySelectorAll(".error-box .help-mark")].map(tipOf),
      ...[...root.querySelectorAll(".help-mark")].filter((mark) => tipOf(mark).trim() === "").map(named),
    ],
  },
  {
    rule: 36,
    name: "a button is a word",
    broken: (root) => [...root.querySelectorAll<HTMLElement>("button")].filter((button) => /^[^\p{L}\p{N}?]+$/u.test(words(button))).map(named),
  },
  {
    rule: 43,
    name: "an input never contains a unit",
    broken: (root) => [
      ...[...root.querySelectorAll<HTMLInputElement>("input:not([type=hidden]):not([type=password])")].filter((input) => UNIT_IN_VALUE.test(input.value.trim()) || UNIT_IN_VALUE.test(input.placeholder.trim())).map(named),
      ...[...root.querySelectorAll<HTMLElement>(".field[data-key]")].filter((row) => UNIT_KEYS.has(row.dataset.key ?? "") && !row.querySelector(".unit-input input")).map((row) => row.dataset.key ?? ""),
    ],
  },
  {
    rule: 44,
    name: "a field with a unit is as wide as its value",
    broken: (root) => [...root.querySelectorAll(".unit-input input")].filter((input) => !/\bdigits-(4|6|10)\b/.test(input.className)).map(named),
  },
  {
    rule: 28,
    name: "a list's heading carries its ?",
    broken: (root) => [...root.querySelectorAll(".list-head")].filter((head) => !head.querySelector(".help-mark")).map(words),
  },
];

/** Rule 15: each Edit or Change, clicked on a fresh page, opens no dialog of a single field. */
const DIALOG = { rule: 15, name: "no dialog for a single field" };
async function singleFieldDialogs(draw: () => Promise<Page>): Promise<string[]> {
  const openers = (page: Page) => page.findAll((element) => element.tagName === "BUTTON" && /^(Edit|Change|Rename)$/.test(words(element)));
  const found: string[] = [];
  for (let at = 0; at < openers(await draw()).length; at++) {
    const page = await draw();
    const opener = openers(page)[at];
    if (!opener) continue;
    await page.click(opener);
    const dialog = document.querySelector("[role=dialog]");
    const inputs = dialog?.querySelectorAll("input:not([type=hidden]), select, textarea").length ?? 2;
    if (inputs < 2) found.push(opener.getAttribute("aria-label") ?? words(opener));
  }
  return found;
}

/**
 * Each page that breaks a rule today, by rule number, with the open issue that fixes it. It only shrinks: a page
 * that passes a rule listed here fails, so the pull request that fixes it removes the entry.
 */
const ALLOWED: Record<string, Partial<Record<number, number>>> = {
  storage: { 36: 2991 },
  trackers: { 28: 2976 },
  downloads: { 36: 2991 },
  metadata: { 19: 2975, 36: 2975 },
  account: { 10: 2944, 15: 2944, 21: 2944, 28: 2976, 36: 2991 },
  schedules: { 36: 2991 },
  warnings: { 36: 2991 },
  tuner: { 28: 2976 },
  advanced: { 36: 2991 },
};

/** A hand-made break of each rule, so a check that stops seeing its rule fails here instead of passing every page. */
const BREAKS: Record<number, string> = {
  1: "<h1>Storage</h1><h1>Library</h1>",
  2: `<section><div class="panel"><div class="field" data-key="engine.x"></div></div></section>`,
  3: `<div class="panel"><h2><button aria-expanded="true">Engine</button></h2></div>`,
  4: `<a href="${ONBOARDING_PATH}">Onboarding</a>`,
  5: `<div class="field" data-key="auto_adopt"><span class="field-key"><span class="key-end"><code>auto_adopt</code></span></span></div>`,
  6: "<select><option>On</option><option>Off</option></select>",
  8: `<div class="field"><button class="help-mark">?</button><button class="help-mark">?</button></div>`,
  10: "<button>Add Tracker</button>",
  11: `<span class="pill">Not read yet</span>`,
  13: `<button class="danger">Save</button>`,
  19: `<div class="field-value"><input type="password" autocomplete="new-password"><button>Replace</button></div>`,
  20: "<table><thead><tr><th>Name</th><th>API key</th></tr></thead></table>",
  21: `<div class="panel"><div class="field" data-key="auth.oidc.enabled"><button role="switch" aria-checked="true"></button></div><button>Remove</button></div>`,
  23: `<span class="field-key"><code>auth.oidc</code><span class="badge">New</span></span>`,
  28: `<div class="list-head"><h2>Users</h2></div>`,
  36: "<button>+</button>",
  30: `<div class="error-box"><p>Error <button class="help-mark">?</button></p></div>`,
  43: `<div class="field" data-key="wants.ask_after"><input type="text" value="12h"></div>`,
  44: `<span class="unit-input"><input type="text" aria-label="wants.ask_after"><span class="unit">h</span></span>`,
};

test("design-check sees a hand-made break of each rule it checks, and allows only Settings pages", () => {
  assert.deepEqual(Object.keys(ALLOWED).filter((page) => !SETTINGS.some((entry) => entry.page === page)), []);
  for (const { rule, broken } of RULES) {
    const box = document.createElement("div");
    box.innerHTML = BREAKS[rule] ?? "";
    document.body.appendChild(box);
    try {
      assert.notDeepEqual(broken(box), [], `rule ${rule}`);
    } finally {
      box.remove();
    }
  }
});

/** Rule 42: each top-level name homed on two pages, with the reason a person using them would give. */
const SPLITS: Record<string, string> = {
  auth: "The DNS name and Let's Encrypt (auth.public_url, auth.lets_encrypt) are the server's address, so they sit under Advanced (#2681).",
  engine: "engine names no thing on a page: Storage holds what happens to files, the Tuner how Releases rank.",
};

function splitNames(homes: Record<string, { settings: string[] }>): Record<string, string[]> {
  const pages = new Map<string, Set<string>>();
  for (const [page, home] of Object.entries(homes)) {
    for (const prefix of home.settings) {
      const name = prefix.split(".")[0];
      pages.set(name, (pages.get(name) ?? new Set()).add(page));
    }
  }
  return Object.fromEntries([...pages].filter(([, on]) => on.size > 1).map(([name, on]) => [name, [...on].sort()]));
}

test("design-check: rule 42, the settings of one top-level name sit on one page unless SPLITS gives the reason", () => {
  assert.deepEqual(splitNames({ metadata: { settings: ["tmdb"] }, advanced: { settings: ["tmdb.rate_limit", "serve"] } }), { tmdb: ["advanced", "metadata"] });
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8")) as Record<string, { settings: string[] }>;
  assert.deepEqual(Object.keys(splitNames(homes)).sort(), Object.keys(SPLITS).sort(), "docs/design-language.md rule 42");
});

for (const { page, label } of SETTINGS) {
  test(`design-check: Settings > ${label}`, BOUNDED, async () => {
    const draw = () => mount(() => createElement(SettingsSubpage, { page, user: USER, onChanged: () => {} }), `/settings/${page}`, answers);
    await draw();
    const found = RULES.map(({ rule, name, broken }) => ({ rule, name, said: broken(document.body) }));
    found.push({ ...DIALOG, said: await singleFieldDialogs(draw) });
    for (const { rule, name, said } of found) {
      const issue = ALLOWED[page]?.[rule];
      if (issue === undefined) assert.deepEqual(said, [], `rule ${rule}, ${name} (docs/design-language.md)`);
      else assert.notDeepEqual(said, [], `rule ${rule} passes: remove its entry for #${issue} from ALLOWED`);
    }
  });
}
