// pnpm test
// #1821. The Adapter page: problem marks, Copy for agent, a read-only built-in, a Duplicate's save, and Keep.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { calls, done, isBin, load, mount, words } from "./page.ts";
import type {
  AdapterContractOutput,
  AdapterFixture,
  AdapterListOutput,
  AdapterProblem,
  ConfigListOutput,
  IndexerResponseOutput,
  ListedAdapter,
  SettingsSaveOutput,
  TrackerListOutput,
} from "../src/types.ts";

after(done);

const { AdapterPage } = await load<{ AdapterPage: ComponentType<{ id: string }> }>("pages/AdapterPage.tsx");
const page = (id: string) => () => createElement(AdapterPage, { id });

const SOURCE = ["fn feed_request(input) {", "  #{ url: input.url }", "}", "fn parse(response) {", "  #{ listings: [] }", "}"].join("\n");
const HASH = "a1b2c3";
const listed = (id: string, origin: ListedAdapter["origin"]): ListedAdapter => ({
  id,
  name: `Site ${id}`,
  origin,
  access: [],
  sign_in: [],
  url: null,
  rate_limit: { calls: "10/m", burst: 5 },
  used_by: [],
  used_for: [],
  check: { passes: true, total: 0 },
  built_in_changed: false,
});
const item = { source: SOURCE, access: [], categories: {}, hosts: [], search: [], sign_in: [] };
const fixture = (name: string): AdapterFixture => ({
  name,
  function: "feed_request",
  response: { body: "", headers: {}, state: null, status: 200, url: "https://lantern.example/feed" },
});
const PROBLEM: AdapterProblem = { at: "source:5:3", kind: "runtime", message: "fixture feed: no such property", line: "  #{ listings: [] }", fixture: "feed" };
const TEXT = "# Adding an Adapter\n\n# The contract\n\n# The Adapter lanternhall\n";

function answers(problems: AdapterProblem[] = []) {
  const contract = (args: Record<string, unknown>): AdapterContractOutput => {
    if (args.text === true) return { text: TEXT };
    const id = String(args.adapter);
    const origin = id === "lanternhall" ? "builtin" : "added";
    return {
      built_in: [{ id: "lanternhall", name: "Site lanternhall", hash: HASH, size: "1 KB" }],
      adapter: { id, origin, item, fixtures: ["feed", "signed-out"], check: { passes: problems.length === 0, total: problems.length }, problems, used_by: [] },
    };
  };
  const configList: ConfigListOutput = { kinds: [{ kind: "adapter", folder: "adapters", items: [{ id: "lanternhall-own", errors: [], item }] }] };
  const trackerList: TrackerListOutput = { trackers: [] };
  const saved: SettingsSaveOutput = { change: "1 Config item", config: [], errors: [], restarting: false, secrets: [], settings: [] };
  return {
    adapter_list: { adapters: [listed("lanternhall", "builtin"), listed("lanternhall-own", "added"), listed("lanternhall-copy", "added")] } satisfies AdapterListOutput,
    tracker_list: trackerList,
    config_list: configList,
    config_schema: { fields: {}, kinds: {} },
    adapter_contract: contract,
    adapter_fixture_list: { fixtures: [fixture("feed"), fixture("signed-out")] },
    settings_save: saved,
    adapter_fixture_keep: {},
  };
}

// Mutation: the gutter marks `index` in place of `index + 1`: this fails.
test("a problem marks the line it names, and no other", async () => {
  const shown = await mount(page("lanternhall-own"), "/settings/adapters/lanternhall-own", answers([PROBLEM]));
  const marked = shown.findAll((e) => e.tagName === "LI" && e.classList.contains("problem")).map((e) => e.dataset.line);
  assert.deepEqual(marked, ["5"]);
});

// Mutation: Copy for agent copies the Config item (`adapter.item`) alone: this fails.
test("Copy for agent copies exactly adapter_contract's text", async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  const copied: string[] = [];
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: (text: string) => Promise.resolve(void copied.push(text)) },
  });
  try {
    const shown = await mount(page("lanternhall"), "/settings/adapters/lanternhall", answers());
    await shown.click(shown.find("Copy for agent", "button"));
    assert.deepEqual(copied, [TEXT]);
    assert.ok(calls.some((c) => c.name === "adapter_contract" && c.args.adapter === "lanternhall" && c.args.text === true));
  } finally {
    if (before) Object.defineProperty(navigator, "clipboard", before);
    else delete (navigator as { clipboard?: Clipboard }).clipboard;
  }
});

// Mutation: a built-in draws Save: this fails.
test("a built-in shows no Save, and its source is read only", async () => {
  const shown = await mount(page("lanternhall"), "/settings/adapters/lanternhall", answers());
  assert.equal(shown.findAll((e) => e.tagName === "BUTTON" && e.textContent === "Save").length, 0);
  assert.ok(shown.find("Duplicate", "a"));
  assert.equal(shown.find<HTMLTextAreaElement>("source", "textarea").readOnly, true);
});

// Mutation: the save keeps no fixture on the copy: this fails.
test("Duplicate saves under a new id with based_on and the fixtures", async () => {
  const shown = await mount(page("new"), "/settings/adapters/new?from=lanternhall", answers());
  await shown.click(shown.findAll((e) => e.tagName === "BUTTON" && e.textContent === "Save")[0]!);
  const save = calls.find((c) => c.name === "settings_save");
  assert.ok(save, "a save");
  const [written] = save.args.config as { kind: string; id: string; item: Record<string, unknown> }[];
  assert.equal(written?.id, "lanternhall-copy-2", "lanternhall-copy is taken");
  assert.deepEqual(written?.item.based_on, { id: "lanternhall", hash: HASH });
  assert.equal(written?.item.source, SOURCE);
  const kept = calls.filter((c) => c.name === "adapter_fixture_keep").map((c) => c.args);
  assert.deepEqual(
    kept,
    ["feed", "signed-out"].map((name) => ({ adapter: "lanternhall-copy-2", name, from: { fixture: { adapter: "lanternhall", name } } })),
  );
  assert.equal(shown.address(), "/settings/adapters/lanternhall-copy-2");
});

// Mutation: Recent answers drops the built-in's Trackers, or Keep sends `index + 1`: this fails.
test("Keep makes a built-in's Tracker's recent answer a fixture of the copy", async () => {
  const given = answers();
  const copy: ListedAdapter = { ...listed("lanternhall-own", "added"), based_on: { id: "lanternhall", hash: HASH } };
  const builtIn: ListedAdapter = { ...listed("lanternhall", "builtin"), used_by: ["lantern-tracker"] };
  const recent: IndexerResponseOutput = {
    responses: [
      {
        at: "2026-12-17T20:00:00Z",
        cut: false,
        function: "feed_request",
        request: { body: null, form: null, headers: {}, json: null, method: "GET", query: {}, state: null, terms: null, url: "https://lantern.example/feed" },
        response: { body: "", headers: {}, state: null, status: 200, url: "https://lantern.example/feed" },
      },
    ],
  };
  const shown = await mount(page("lanternhall-own"), "/settings/adapters/lanternhall-own", {
    ...given,
    adapter_list: { adapters: [builtIn, copy] },
    indexer_response: recent,
  });
  await shown.click(shown.find("Keep as feed_request-1", "button"));
  const kept = calls.filter((c) => c.name === "adapter_fixture_keep").map((c) => c.args);
  assert.deepEqual(kept, [{ adapter: "lanternhall-own", name: "feed_request-1", from: { recent: { indexer_id: "lantern-tracker", index: 0 } } }]);
});

// #2618, mutation: the copy keeps the name it was copied from: the heading and the saved name differ. A bottom set of buttons back: two Saves.
test("a Duplicate's heading and name agree, and its page draws one Save, Check and Cancel", async () => {
  const given = answers();
  const named = { ...item, name: "Lantern Hall" };
  const contract = given.adapter_contract;
  const shown = await mount(page("new"), "/settings/adapters/new?from=lanternhall", {
    ...given,
    adapter_contract: (args: Record<string, unknown>) => {
      const answer = contract(args);
      return "adapter" in answer ? { ...answer, adapter: { ...answer.adapter, item: named } } : answer;
    },
  });
  const buttons = (name: string) => shown.findAll((e) => e.tagName === "BUTTON" && words(e).startsWith(name));
  assert.equal(buttons("Save").length, 1);
  assert.equal(buttons("Cancel").length, 1);
  assert.equal(buttons("Check").length, 1);
  assert.equal(words(shown.findAll((e) => e.tagName === "H1")[0] as HTMLElement), "Lantern Hall copy");
  await shown.click(buttons("Save")[0]!);
  const [written] = calls.find((c) => c.name === "settings_save")?.args.config as { item: Record<string, unknown> }[];
  assert.equal(written?.item.name, "Lantern Hall copy");
});

// #2823. Mutation: RemoveFixture draws a text Remove button again: this fails.
test("a fixture row removes with the bin, and a confirmed Remove sends adapter_fixture_remove", async () => {
  const shown = await mount(page("lanternhall-own"), "/settings/adapters/lanternhall-own", answers());
  const bin = shown.find("Remove feed", "button");
  assert.ok(isBin(bin), "the bin");
  await shown.click(bin);
  assert.equal(calls.filter((c) => c.name === "adapter_fixture_remove").length, 0, "asks first");
  await shown.click(shown.findAll((element) => element.matches(".confirm button.danger"))[0] as HTMLElement);
  assert.deepEqual(calls.filter((c) => c.name === "adapter_fixture_remove").map((c) => c.args), [{ adapter: "lanternhall-own", name: "feed" }]);
});
