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
  descriptionRefusal,
  errorMarks,
  filledAutomation,
  headerRefusal,
  headerRows,
  importedFrom,
  inRunOrder,
  isWholeForm,
  makesCode,
  movedAutomations,
  needsUrl,
  nextPriority,
  opensIn,
  outcomeOf,
  refusedWords,
  resetCode,
  showsWebhook,
  toSave,
  withActions,
  withCode,
  withHeaders,
  withTrigger,
  type Automation,
} from "../src/automations.ts";
import { failedAutomation, unnamedCaller } from "../src/words.ts";

const MADE = "fn run(event) { [] }";
const family: Automation = { name: "Family", enabled: true, priority: 1, trigger: "title.changed", form: { conditions: [{ fact: "genre", test: "is", values: ["Family"] }], add: ["family"] } };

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
  const { form: _, ...rest } = family;
  const own = { ...rest, code: MADE };
  assert.equal(codeState(own, "code"), "own");
  assert.equal(opensIn(own), "code");
  assert.equal(withCode(own, MADE, MADE).code, MADE);
});

test("a When with other actions clears the actions it does not take, and only those", () => {
  const sending = withTrigger(family, "title.identified");
  assert.deepEqual(sending.form, { conditions: family.form?.conditions, webhook: true });
  assert.ok(isWholeForm(sending.form, "title.identified"));
  assert.deepEqual(withTrigger(sending, "title.matched").form, sending.form);
  const none: Automation = { ...sending, form: { conditions: [] } };
  assert.ok(makesCode(none.form) && !isWholeForm(none.form, "title.identified"));
  // Nor does a Tag make one whole where none can be changed.
  assert.ok(!isWholeForm({ conditions: [], add: ["a"] }, "title.identified"));
});

test("at an add, a condition on a fact not known then holds the save until it is set again", () => {
  const year = { fact: "year", test: "to", values: ["1980"] };
  const matched: Automation = { ...family, trigger: "title.identified", form: { conditions: [...(family.form?.conditions ?? []), year], webhook: true } };
  for (const from of [matched, { ...matched, trigger: "title.changed" as const }]) {
    const moved = withTrigger(from, "title.requested");
    assert.deepEqual(moved.form?.conditions, [{ fact: "", test: "is", values: [] }, year]);
    assert.ok(!isWholeForm(moved.form, "title.requested"));
  }
  assert.deepEqual(withTrigger(matched, "title.matched").form, matched.form);
});

test("beside code a changed When leaves the form, and Reset fits it", () => {
  const edited = withTrigger({ ...family, code: MADE }, "title.requested");
  assert.deepEqual(toSave(edited).form, family.form);
  assert.deepEqual(resetCode(edited).form, { conditions: [{ fact: "", test: "is", values: [] }], webhook: true });
  assert.deepEqual(resetCode(withTrigger(edited, family.trigger)), family);
});

test("an exported automation reads back as the same one, and another file as none", () => {
  const described = { ...family, enabled: false, description: "Kids" };
  const own: Automation = { name: "Own", enabled: true, priority: 7, trigger: "title.matched", code: MADE };
  for (const one of [family, described, withCode(described, `${MADE}\n`, MADE), own]) {
    const { priority: _, ...kept } = one;
    assert.deepEqual(importedFrom(automationFile(one)), kept);
  }
  const none = [
    { name: "x", rules: [{ name: "a", add: ["a"] }] },
    { name: "x" },
    { name: "x", trigger: "title.changed" },
    { name: "x", trigger: "title.lost", code: "" },
    { trigger: "title.changed", code: "" },
    { name: "x", trigger: "title.changed", code: 1 },
    { name: "x", trigger: "title.changed", form: { conditions: [1] } },
    { name: "x", trigger: "title.changed", form: { conditions: [], add: "kids" } },
  ];
  for (const text of ["", "{", "null", "[]", ...none.map((one) => JSON.stringify(one))]) assert.equal(importedFrom(text), undefined, text);
});

const SECRET = "automation.tell.webhook.headers.authorization";
const tell: Automation = { name: "Tell", enabled: true, priority: 0, trigger: "title.identified", form: { conditions: [], webhook: true }, webhook: { url: "https://receiver.example/", headers: { authorization: SECRET } } };

test("a webhook is an action at every trigger, and stays through another When", () => {
  for (const trigger of ["title.requested", "title.changed"] as const) {
    const moved = withTrigger(tell, trigger);
    assert.deepEqual(moved.form, tell.form);
    assert.ok(isWholeForm(moved.form, trigger));
  }
});

test("a webhook filled in stays in the save beside code, and goes with its action in a form", () => {
  const { webhook: _, ...untold } = tell;
  const tagging: Automation = { ...tell, trigger: "title.changed", form: { conditions: [], add: ["a"] } };
  for (const one of [tell, tagging, { ...tell, code: MADE }, { ...tell, form: undefined, code: MADE }]) {
    assert.deepEqual(withHeaders(toSave(one), headerRows(one.webhook), "tell").automation.webhook, tell.webhook);
    for (const state of ["unedited", "edited", "own"] as const) assert.ok(showsWebhook(one, state));
  }
  assert.ok(showsWebhook(tell, "form"));
  assert.ok(!showsWebhook(tagging, "form"));
  assert.deepEqual(withActions(tell, { add: ["a"] }).webhook, tell.webhook);
  const swapped = withActions(tell, { webhook: undefined, add: ["a"] });
  assert.equal(swapped.webhook, undefined);
  assert.deepEqual(toSave(swapped).form, { add: ["a"] });
  const plain: Automation = { ...untold, trigger: tagging.trigger, form: tagging.form };
  assert.ok(!showsWebhook(plain, "form"));
  for (const code of [MADE, "fn run(event) { [webhook_send()] }"]) assert.ok(showsWebhook({ ...plain, code }, "edited"));
  // Only a person who empties it drops it.
  const emptied: Automation = { ...tagging, webhook: { ...tell.webhook, url: " " } };
  assert.equal(withHeaders(toSave(emptied), [], "tell").automation.webhook, undefined);
  assert.deepEqual(withHeaders(toSave(emptied), headerRows(tell.webhook), "tell").automation.webhook, { ...tell.webhook, url: "" });
});

test("a URL is asked for by the form's action and by a header, not by code", () => {
  assert.ok(needsUrl(tell, []));
  const own: Automation = { ...tell, form: undefined, code: "fn run(event) { [webhook_send()] }" };
  assert.ok(!needsUrl(own, []));
  assert.ok(needsUrl(own, headerRows(tell.webhook)));
  assert.ok(!needsUrl({ ...own, form: tell.form }, []));
});

test("a header's value goes to its Secret beside the item, never into it", () => {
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
  for (const name of ["", "x team", "host", "x-bb-sig", "X-BB-Sig", "é"]) assert.ok(headerRefusal([{ name, typed: "a" }], 0), name);
  assert.ok(headerRefusal([{ name: "x-a", typed: "a" }, { name: "x-a", typed: "b" }], 1));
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
  assert.ok(!makesCode(blank.form) && !isWholeForm(blank.form, blank.trigger));
  assert.ok(isWholeForm({ conditions: [], add_facts: ["decade"] }, "title.changed"));
  assert.ok(!isWholeForm({ conditions: [], add: ["a"], remove: ["a"] }, "title.changed"));
});

test("a file with a value the server left out still reads", () => {
  assert.deepEqual(filledAutomation({ name: "a", trigger: "title.identified", form: null, code: MADE, priority: 2 }), { name: "a", trigger: "title.identified", code: MADE, priority: 2 });
  assert.deepEqual(filledAutomation({ form: { conditions: [null], webhook: true } }).form, { conditions: [{ fact: "", test: "is", values: [] }], webhook: true });
});

test("a move swaps two in the order they run and renumbers the rest", () => {
  const all = [{ id: "b", automation: { ...family, priority: 0 } }, { id: "a", automation: { ...family, priority: 0 } }, { id: "c", automation: { ...family, priority: 7 } }];
  const moved = movedAutomations(all, "c", -1);
  assert.deepEqual(inRunOrder(all.map((one) => moved.find(({ id }) => id === one.id) ?? one)).map((one) => one.id), ["a", "c", "b"]);
  assert.deepEqual(movedAutomations(all, "a", -1), []);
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

test("a description is refused past the length the server takes", () => {
  assert.equal(descriptionRefusal(` ${"👻".repeat(200)} `), undefined);
  assert.ok(descriptionRefusal("a".repeat(201)));
});

test("a test's answers read as Tags and marked lines", () => {
  assert.deepEqual(outcomeOf([{ action: "tag_add", tag: "a" }, { action: "tag_remove", tag: "b" }]), { add: ["a"], remove: ["b"], webhook: undefined });
  const error = { line: 3, column: 7, message: "no" };
  assert.deepEqual([...errorMarks([error, error, null, { message: "nowhere" }])], [[3, ["3:7 no"]]]);
});

test("an Automation is named as one where its name is not known", () => {
  assert.notEqual(unnamedCaller("automation"), "automation");
  assert.equal(unnamedCaller("user_1"), "user_1");
});

test("a failed Automation's Warning splits into its name and its error", () => {
  assert.deepEqual(failedAutomation("Kids: films: line 3, column 7: no: such"), { name: "Kids: films", error: "3:7 no: such" });
  assert.deepEqual(failedAutomation("Kids: took too long"), { name: "Kids", error: "took too long" });
  assert.equal(failedAutomation("Kids: films: webhook: 500 from a.example").name, "Kids: films");
});

test("a refused save names each part of the page once, in its order", () => {
  assert.equal(refusedWords(["webhook.headers.x-a", "form.conditions.0.fact", "webhook.url", "form.conditions.1.values"]), "Not saved: check If, URL, and Headers");
  assert.equal(refusedWords(["form.add"]), "Not saved: check Then");
  assert.equal(refusedWords(["priority"]), "Not saved");
});
