// pnpm test
// #2012: a help tip keeps clear the row of what it explains, controls beside the mark included,
// and closes as the pointer leaves the mark.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ReactNode } from "react";
import { done, load, mount } from "./page.ts";

after(done);

type HelpModule = { Help: (props: { text?: ReactNode; about: string }) => ReactNode; rowOf: (mark: Element) => Element };
const { Help, rowOf } = await load<HelpModule>("help.tsx");
const { withCode } = await load<{ withCode: (text: string) => ReactNode }>("common.tsx");

const help = createElement(Help, { text: "What the state means", about: "Waiting" });

// happy-dom computes no display for a span from its default sheet, so the test gives it one.
test("beside a button on its line, the row is the line's box, not the mark's span", async () => {
  const page = await mount(() => createElement("div", { className: "line" }, createElement("span", { style: { display: "inline" } }, "Waiting", help), createElement("button", null, "Search")), "/", {});
  assert.equal(rowOf(page.find("About Waiting", "button")).className, "line");
});

test("in a field, the row is the field", async () => {
  const page = await mount(
    () => createElement("div", { className: "field" }, createElement("span", { className: "field-key" }, createElement("code", null, "a.key"), help)),
    "/",
    {},
  );
  assert.equal(rowOf(page.find("About Waiting", "button")).className, "field");
});

test("the tip opens on the mark and closes as the pointer leaves it", async () => {
  const page = await mount(() => createElement("p", null, "Waiting", help), "/", {});
  const mark = page.find("About Waiting", "button");
  const tip = document.getElementById(mark.getAttribute("aria-describedby") ?? "");
  await page.click(mark);
  assert.equal(tip?.hidden, false);
  await act(async () => mark.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body })));
  assert.equal(tip?.hidden, true);
});

// #2983, mutation: Help drawing its mark for any text but "" (a `withCode("")` is `[""]`): an empty tip opens.
test("a text that draws nothing gets no mark", async () => {
  for (const text of ["", withCode("")]) {
    const page = await mount(() => createElement("p", null, "Error", createElement(Help, { text, about: "Error" })), "/", {});
    assert.equal(page.findAll((element) => element.classList.contains("help-mark")).length, 0, JSON.stringify(text));
  }
});
