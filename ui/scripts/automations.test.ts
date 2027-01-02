// How the pages of Automations hold their form and code, order them and read a test. Run by scripts/run.ts under node --test, from pnpm check.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  areWholeHeaders,
  automationFile,
  blankAutomation,
  changedParts,
  codeState,
  countChanged,
  errorMarks,
  filledAutomation,
  headerRefusal,
  headerRows,
  importedFrom,
  inRunOrder,
  isWholeForm,
  movedAutomations,
  orderSave,
  needsUrl,
  nextPriority,
  opensIn,
  outcomeOf,
  barredAt,
  isBarred,
  factsAt,
  resetCode,
  showsWebhook,
  toSave,
  withActions,
  withCode,
  withHeaders,
  withTriggers,
  type Automation,
} from "../src/automations.ts";
import type { Trigger } from "../src/types.ts";
import { unnamedCaller, warningReason } from "../src/words.ts";

const MADE = "fn run(event) { [] }";
const family: Automation = { name: "Family", enabled: true, priority: 1, triggers: ["title.metadata_refreshed"], conditions: [{ fact: "genre", test: "is", values: ["Family"] }], actions: { tag_add: ["family"] } };

test("an unedited switch to code changes nothing", () => {
  assert.equal(codeState(family, "form"), "form");
  assert.equal(codeState(family, "code"), "unedited");
  const same = withCode(family, MADE, MADE);
  assert.equal(countChanged(changedParts(same, family)), 0);
  assert.equal(toSave(same).code, undefined);
});

test("an edit holds the code beside its form, and typing it back or a reset drops it", () => {
  const edited = withCode(family, `${MADE}\n`, MADE);
  assert.equal(codeState(edited, "code"), "edited");
  assert.deepEqual(toSave(edited), { ...family, code: `${MADE}\n` });
  assert.equal(countChanged(changedParts(edited, family)), 1);
  assert.deepEqual(withCode(edited, MADE, MADE), family);
  assert.deepEqual(resetCode(edited), family);
  // Saved so, it opens in code, and its reset is a change to save.
  assert.equal(opensIn(edited), "code");
  assert.equal(countChanged(changedParts(resetCode(edited), edited)), 1);
});

test("code with no form is its own, whatever is typed", () => {
  const { conditions: _, actions: __, ...rest } = family;
  const own = { ...rest, code: MADE };
  assert.equal(codeState(own, "code"), "own");
  assert.equal(opensIn(own), "code");
  assert.equal(withCode(own, MADE, MADE).code, MADE);
});

test("at an add, a condition on a fact not known then holds the save until it is set again", () => {
  const year = { fact: "year", test: "to", values: ["1980"] };
  const from: Automation = { ...family, conditions: [...(family.conditions ?? []), year], actions: { tag_add: ["old"] } };
  for (const triggers of [["title.requested"], ["title.placed", "title.requested"]] as Trigger[][]) {
    const moved = withTriggers(from, triggers);
    assert.deepEqual(moved.conditions, [{ fact: "", test: "is", values: [], cleared: "Genre cleared: not known at New want added" }, year]);
    assert.ok(!isWholeForm(moved));
  }
  const placed = withTriggers(from, ["title.placed", "title.matched"]);
  assert.deepEqual(placed, { ...from, triggers: ["title.matched", "title.placed"] });
});

test("what is held is tested, and marked, only where every trigger is of one thing held", () => {
  const at = (...triggers: Trigger[]) => factsAt(triggers);
  assert.ok(at("title.enumerated").includes("days_since_played") && at("season.enumerated").includes("size_gb"));
  assert.ok(!at("title.enumerated", "title.placed").includes("days_since_played"));
  assert.ok(at("season.enumerated").includes("ongoing") && !at("season.enumerated").includes("new_episodes"));
  assert.ok(at("title.enumerated").includes("new_episodes") && !at("title.enumerated").includes("ongoing"));
  assert.ok(!at("title.enumerated", "season.enumerated").some((fact) => fact === "ongoing" || fact === "new_episodes"));
  assert.deepEqual(at("title.requested", "title.enumerated"), at("title.requested"));
  assert.equal(barredAt(["title.enumerated", "season.enumerated"], "cleanup_mark"), undefined);
  assert.ok(barredAt(["title.enumerated", "title.placed"], "cleanup_mark"));
  assert.equal(barredAt(["title.placed"], "webhook_send"), undefined);
});

test("a trigger that cannot mark leaves Mark for cleanup in the form, which is then not saved", () => {
  const automation: Automation = { name: "Big", triggers: ["title.enumerated"], conditions: [{ fact: "size_gb", test: "from", values: ["40"] }], actions: { tag_add: ["big"], cleanup_mark: true } };
  const both: Trigger[] = ["title.enumerated", "season.enumerated"];
  assert.deepEqual(withTriggers(automation, both), { ...automation, triggers: both });
  const placed: Trigger[] = ["title.placed", "title.enumerated"];
  const moved = { ...automation, triggers: placed, conditions: [{ fact: "", test: "is", values: [], cleared: "Size cleared: not known at Files placed" }] };
  assert.deepEqual(withTriggers(automation, placed), moved);
  assert.ok(isBarred(moved) && !isBarred(automation));
  assert.ok(!isBarred({ actions: { tag_add: ["big"] }, triggers: ["title.placed"] }));
});

test("Mark for cleanup alone makes a form whole, is saved, read back, and counts as a change", () => {
  const automation: Automation = { name: "Old", triggers: ["title.enumerated"], actions: { cleanup_mark: true } };
  assert.ok(isWholeForm(automation));
  assert.equal(toSave(automation).actions?.cleanup_mark, true);
  assert.deepEqual(importedFrom(automationFile(automation)), { ...automation, enabled: true });
  assert.ok(changedParts(automation, { ...automation, actions: {} }).actions);
  assert.ok(outcomeOf([{ action: "cleanup_mark" }]).cleanup_mark);
});

test("beside code a changed When leaves the form, and Reset fits it", () => {
  const edited = withTriggers({ ...family, code: MADE }, ["title.requested"]);
  assert.deepEqual(toSave(edited).conditions, family.conditions);
  assert.deepEqual(resetCode(edited).conditions, [{ fact: "", test: "is", values: [], cleared: "Genre cleared: not known at New want added" }]);
  assert.deepEqual(resetCode(withTriggers(edited, family.triggers)), family);
});

test("an exported automation reads back as the same one, and another file as none", () => {
  const described = { ...family, enabled: false, description: "Kids" };
  const own: Automation = { name: "Own", enabled: true, priority: 7, triggers: ["title.matched", "title.placed"], code: MADE };
  for (const one of [family, described, withCode(described, `${MADE}\n`, MADE), own]) {
    const { priority: _, ...kept } = one;
    assert.deepEqual(importedFrom(automationFile(one)), kept);
  }
  const none = [
    { name: "x", rules: [{ name: "a", add: ["a"] }] },
    { name: "x" },
    { name: "x", triggers: ["title.metadata_refreshed"] },
    { name: "x", triggers: ["title.lost"], code: "" },
    { name: "x", triggers: [], code: "" },
    { name: "x", triggers: "title.placed", code: "" },
    { triggers: ["title.metadata_refreshed"], code: "" },
    { name: "x", triggers: ["title.metadata_refreshed"], code: 1 },
    { name: "x", triggers: ["title.metadata_refreshed"], conditions: [1], actions: {} },
    { name: "x", triggers: ["title.metadata_refreshed"], actions: { tag_add: "kids" } },
  ];
  for (const text of ["", "{", "null", "[]", ...none.map((one) => JSON.stringify(one))]) assert.equal(importedFrom(text), undefined, text);
});

const SECRET = "automation.tell.webhook.headers.authorization";
const tell: Automation = { name: "Tell", enabled: true, priority: 0, triggers: ["title.identified"], actions: { webhook_send: true }, webhook: { url: "https://receiver.example/", headers: { authorization: SECRET } } };

test("a webhook filled in stays in the save beside code, and goes with its action in a form", () => {
  const { webhook: _, ...untold } = tell;
  const tagging: Automation = { ...tell, triggers: ["title.metadata_refreshed"], actions: { tag_add: ["a"] } };
  for (const one of [tell, tagging, { ...tell, code: MADE }, { ...tell, actions: undefined, code: MADE }]) {
    assert.deepEqual(withHeaders(toSave(one), headerRows(one.webhook), "tell").automation.webhook, tell.webhook);
    for (const state of ["unedited", "edited", "own"] as const) assert.ok(showsWebhook(one, state));
  }
  assert.ok(showsWebhook(tell, "form"));
  assert.ok(!showsWebhook(tagging, "form"));
  assert.deepEqual(withActions(tell, { tag_add: ["a"] }).webhook, tell.webhook);
  const swapped = withActions(tell, { webhook_send: undefined, tag_add: ["a"] });
  assert.equal(swapped.webhook, undefined);
  assert.deepEqual(toSave(swapped).actions, { tag_add: ["a"] });
  const plain: Automation = { ...untold, triggers: tagging.triggers, actions: tagging.actions };
  assert.ok(!showsWebhook(plain, "form"));
  for (const code of [MADE, "fn run(event) { [webhook_send()] }"]) assert.ok(showsWebhook({ ...plain, code }, "edited"));
  // Only a person who empties it drops it.
  const emptied: Automation = { ...tagging, webhook: { ...tell.webhook, url: " " } };
  assert.equal(withHeaders(toSave(emptied), [], "tell").automation.webhook, undefined);
  assert.deepEqual(withHeaders(toSave(emptied), headerRows(tell.webhook), "tell").automation.webhook, { ...tell.webhook, url: "" });
});

test("a URL is asked for by the form's action and by a header, not by code", () => {
  assert.ok(needsUrl(tell, []));
  const own: Automation = { ...tell, actions: undefined, code: "fn run(event) { [webhook_send()] }" };
  assert.ok(!needsUrl(own, []));
  assert.ok(needsUrl(own, headerRows(tell.webhook)));
  assert.ok(!needsUrl({ ...own, actions: tell.actions }, []));
});

test("a header's value goes to its secret beside the item, never into it", () => {
  const rows = [...headerRows(tell.webhook), { name: "x-team", typed: "films" }];
  assert.ok(areWholeHeaders(rows));
  const { automation, secrets } = withHeaders(tell, rows, "tell");
  assert.deepEqual(automation.webhook?.headers, { authorization: SECRET, "x-team": "automation.tell.webhook.headers.x-team" });
  assert.deepEqual(secrets, { "automation.tell.webhook.headers.x-team": "films" });
  assert.equal(countChanged(changedParts(tell, tell, rows)), 1);
  assert.equal(countChanged(changedParts(tell, tell, headerRows(tell.webhook))), 0);
  // A new value under a stored header is a change, though the item stays the same.
  const again = [{ name: "authorization", secret: SECRET, typed: "new" }];
  assert.deepEqual(withHeaders(tell, again, "tell"), { automation: tell, secrets: { [SECRET]: "new" } });
  assert.equal(countChanged(changedParts(tell, tell, again)), 1);
  assert.equal(withHeaders(tell, [], "tell").automation.webhook?.headers, undefined);
});

test("a header without a value, or with a name that cannot be sent, holds the save", () => {
  assert.ok(!areWholeHeaders([{ name: "x-team", typed: "" }]));
  for (const name of ["", "x team", "host", "x-bb-sig", "X-BB-Sig", "Content-Type", "é"]) assert.ok(headerRefusal([{ name, typed: "a" }], 0), name);
  for (const name of ["x-a", "X-A"]) assert.ok(headerRefusal([{ name: "x-a", typed: "a" }, { name, typed: "b" }], 1), name);
});

test("a header's name can have capitals, and its secret has none", () => {
  const rows = [{ name: "X-Pass", typed: "a" }];
  assert.ok(areWholeHeaders(rows));
  const { automation, secrets } = withHeaders(tell, rows, "tell");
  assert.deepEqual(automation.webhook?.headers, { "X-Pass": "automation.tell.webhook.headers.x-pass" });
  assert.deepEqual(secrets, { "automation.tell.webhook.headers.x-pass": "a" });
});

test("an exported webhook holds its header names, and an import asks for each value", () => {
  const file = automationFile(tell);
  assert.ok(!file.includes(SECRET));
  const read = importedFrom(file.replace('"authorization": ""', '"authorization": "typed by hand"'));
  assert.ok(read);
  assert.deepEqual(read.webhook, { url: tell.webhook?.url, headers: { authorization: "" } });
  assert.deepEqual(headerRows(read.webhook), [{ name: "authorization", typed: "" }]);
  assert.equal(importedFrom(JSON.stringify({ ...tell, webhook: "https://receiver.example/" })), undefined);
});

test("a form is whole with a value in each condition and an action", () => {
  const blank = blankAutomation(1);
  assert.ok(!isWholeForm(blank));
  assert.ok(isWholeForm({ conditions: [], actions: { tag_add_facts: ["decade"] } }));
  assert.ok(!isWholeForm({ conditions: [], actions: { tag_add: ["a"], tag_remove: ["a"] } }));
});

test("a file with a value the server left out still reads", () => {
  assert.deepEqual(filledAutomation({ name: "a", triggers: ["title.identified"], conditions: null, actions: null, code: MADE, priority: 2 }), { name: "a", triggers: ["title.identified"], code: MADE, priority: 2 });
  assert.deepEqual(filledAutomation({ conditions: [null] }).conditions, [{ fact: "", test: "is", values: [] }]);
});

test("a move swaps two in the order they run and renumbers the rest", () => {
  const all = [{ id: "b", automation: { ...family, priority: 0 } }, { id: "a", automation: { ...family, priority: 0 } }, { id: "c", automation: { ...family, priority: 7 } }];
  const moved = movedAutomations(all, "c", -1);
  assert.ok(moved);
  assert.deepEqual(inRunOrder(moved).map((one) => one.id), ["a", "c", "b"]);
  assert.equal(movedAutomations(all, "a", -1), undefined);
  const saved = orderSave(moved, all).config ?? [];
  assert.deepEqual(saved.map(({ id, item }) => [id, (item as Automation).priority]), [["b", 3], ["a", 1], ["c", 2]]);
  assert.deepEqual(saved[0].was, all[0].automation);
  assert.deepEqual(orderSave(moved, moved), { config: [] });
  assert.equal(nextPriority(all), 8);
});

test("a description outlives a reset of the code, and leaves a form a form", () => {
  const described = { ...withCode(family, `${MADE}\n`, MADE), description: " Kids " };
  assert.equal(opensIn(described), "code");
  assert.equal(countChanged(changedParts(described, family)), 2);
  const back = toSave(resetCode(described));
  assert.deepEqual(back, { ...family, description: "Kids" });
  assert.deepEqual(filledAutomation(back), back);
  assert.equal(opensIn(back), "form");
  assert.equal(codeState(back, "code"), "unedited");
});

test("an emptied description is not saved, and is no change where there was none", () => {
  const emptied = { ...family, description: "" };
  assert.equal(countChanged(changedParts(emptied, family)), 0);
  assert.equal(countChanged(changedParts(emptied, { ...family, description: "Kids" })), 1);
  assert.deepEqual(toSave(emptied), family);
});

test("a test's answers read as tags and marked lines", () => {
  assert.deepEqual(outcomeOf([{ action: "tag_add", tag: "a" }, { action: "tag_remove", tag: "b" }, { action: "tag_too_long", tag: "c" }]), { tag_add: ["a"], tag_remove: ["b"], too_long: ["c"], cleanup_mark: false, webhook: undefined });
  const error = { line: 3, column: 7, message: "no" };
  assert.deepEqual([...errorMarks([error, error, null, { message: "nowhere" }])], [[3, ["3:7 no"]]]);
});

test("an automation is named as one where its name is not known", () => {
  assert.notEqual(unnamedCaller("automation"), "automation");
  assert.equal(unnamedCaller("user_1"), "user_1");
});

test("a failed automation's warning gives its error without its name, whatever the name holds", () => {
  const error = (kind: "automation_failed" | "webhook_failed", said: string) =>
    warningReason({ kind, reason: "kids", item: { kind: "automation", id: "kids", name: "Kids: films" }, message: `Kids: films: ${said}` });
  assert.equal(error("automation_failed", "line 3, column 7: no: such"), "3:7 no: such");
  assert.equal(error("automation_failed", "took too long"), "took too long");
  assert.equal(error("webhook_failed", "webhook: 500 from a.example"), "500 from a.example");
});
