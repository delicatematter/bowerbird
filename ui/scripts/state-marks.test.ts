// pnpm test
// #2003: red means only a refusal. A Draft's edit is marked one way on every form, never red, and a
// pressed filter is filled, so on reads apart from off without color.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import type { Field, User } from "../src/types.ts";
import { contrast, cssVars, styleCss } from "./css.ts";
import { done, load, mount, type Page } from "./page.ts";
import { listed, titleList } from "./listed.ts";

after(done);

const { Schedules } = await load<{ Schedules: ComponentType }>("pages/Schedules.tsx");
const { DraftProvider } = await load<{ DraftProvider: ComponentType<{ children: ReactNode }> }>("fields.tsx");
const { SettingsSubpage } = await load<{ SettingsSubpage: ComponentType<{ page: string; user: User; onChanged: () => void }> }>(
  "pages/Settings.tsx",
);
const { Library } = await load<{ Library: ComponentType }>("pages/Library.tsx");

// style.css's rules, @media ones included; the page's elements are matched against them.
const rules = [...styleCss.matchAll(/([^{}@]+)\{([^{}]*)\}/g)].map(([, selectors, body]) => ({
  selectors: selectors.split(",").map((s) => s.trim()),
  body,
}));

/** The selectors and bodies that draw `element` in any state (hover, focus) and its ::before and ::after. */
function drawing(element: Element) {
  const found: { selector: string; body: string }[] = [];
  for (const { selectors, body } of rules) {
    for (const selector of selectors) {
      const plain = selector.replace(/::?(before|after)\b|:(hover|active|focus-visible|focus-within|focus)\b/g, "");
      let hit = false;
      try {
        hit = plain !== "" && element.matches(plain);
      } catch {
        // A selector happy-dom cannot parse (`:has`) draws no state mark here.
      }
      if (hit) found.push({ selector, body });
    }
  }
  return found;
}

/** The rules that draw `element` as changed: each names `changed` and none is red. */
function assertChangedMark(element: Element, what: string) {
  const marks = drawing(element).filter(({ selector }) => /\.changed\b|\.changed-count\b/.test(selector));
  assert.ok(marks.length > 0, `${what}: no rule draws it as changed`);
  for (const { selector, body } of marks) assert.doesNotMatch(body, /--red/, `${what}: ${selector} is drawn red`);
}

const schedule = (name: string, id: string) => ({
  id,
  name,
  description: `What ${name} does.`,
  on: true,
  when: "15m",
  next_run_at: "2026-12-16T10:00:00Z",
  running_since: null,
  runs: [],
});

test("an edited Schedule row is marked changed, and the pending count is not an error", async () => {
  const page = await mount(() => createElement(DraftProvider, null, createElement(Schedules)), "/settings/schedules", {
    schedule_list: { schedules: [schedule("feed_poll", "schedule_feed"), schedule("library_scan", "schedule_scan")] },
  });
  await page.type(page.find<HTMLInputElement>("feed_poll every", "input"), "30m");
  const row = (name: string) => page.findAll((element) => element.dataset.schedule === name)[0]!;
  assertChangedMark(row("feed_poll"), "the edited row");
  assert.equal(drawing(row("library_scan")).filter(({ selector }) => selector.includes(".changed")).length, 0);
  const counts = page.findAll((element) => element.classList.contains("changed-count"));
  assert.ok(counts.length > 0);
  for (const count of counts) {
    assert.equal(count.textContent, "1 changed");
    assertChangedMark(count, "the pending count");
  }
});

test("an edited Field in an item's form wears the same mark", async () => {
  const url = { key: "url", shape: "text", nullable: false, required: true, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text" } as unknown as Field;
  const page = await mount(
    () => createElement(SettingsSubpage, { page: "connections", user: { id: "u1" } as unknown as User, onChanged: () => {} }),
    "/settings/connections",
    {
      config_list: ({ kind }: Record<string, unknown>) => ({
        kinds: [{ kind, folder: `${kind}s`, items: kind === "jellyfin_sink" ? [{ id: "den", errors: [], item: { url: "http://den.example:8096/" } }] : [] }],
      }),
      config_schema: { fields: { jellyfin_sink: [url] }, kinds: {} },
      settings_get: { fields: [], values: {}, origins: {} },
    },
  );
  await page.click(page.find("Edit den", "button"));
  const input = document.body.querySelector<HTMLInputElement>("[role=dialog] [data-key=url] input")!;
  await page.type(input, "http://den.example:9000/");
  assertChangedMark(input.closest(".field")!, "the edited Field");
});

/** The one color a `background` declaration in `found` resolves to. */
function background(found: { body: string }[], what: string) {
  const values = found.flatMap(({ body }) => [...body.matchAll(/(?:^|[;\s])background:\s*([^;]+);/g)].map(([, value]) => value.trim()));
  const hexes = new Set(values.map((value) => value.replace(/var\((--[\w-]+)\)/, (_, name) => cssVars.get(name) ?? name)).filter((v) => v.startsWith("#")));
  assert.equal(hexes.size, 1, `${what}: backgrounds ${[...hexes]}`);
  return [...hexes][0]!;
}

test("a pressed tab is filled: 3:1 against its group, so it reads apart from off in grayscale", async () => {
  const page: Page = await mount(Library, "/", {
    title_list: titleList([listed("title_a", 1, { media_path_id: "movies" }), listed("title_b", 2, { media_path_id: "series" })], ["movies", "series"]),
    media_path_list: { media_paths: [], held: { files: 0, bytes: 0 }, tags: [] },
    onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
    library_unmatched: { ignored: {}, items: [], media_paths: {}, next_offset: null, reasons: {}, total: 0, waiting: 0 },
    match_attempt_list: { adopted_needs_pick: 0, adopted_waiting: 0, library_matched: 0, items: [], total: 0, next_offset: null },
    library_scan: { started_at: "2026-01-01T00:00:00Z", media_paths: [] },
    warning_list: { items: [], total: 0, next_offset: null },
    profile_list: { new_want_profile_id: "hd", new_want_users: {}, profiles: [{ id: "hd" }], titles: {} },
  });
  const tab = (name: string) => page.find(name, "span").closest("button") as HTMLElement;
  await page.click(tab("movies"));
  const on = tab("movies");
  const off = tab("series");
  assert.equal(on.getAttribute("aria-pressed"), "true");
  assert.equal(off.getAttribute("aria-pressed"), "false");
  const offRules = new Set(drawing(off).map(({ selector }) => selector));
  const onOnly = drawing(on).filter(({ selector }) => !offRules.has(selector));
  const filled = background(onOnly, "pressed");
  const group = background(drawing(on.closest(".segmented")!).filter(({ selector }) => selector === ".segmented"), "group");
  assert.ok(contrast(filled, group) >= 3, `pressed ${filled} on ${group} is ${contrast(filled, group).toFixed(2)}:1`);
});
