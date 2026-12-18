// pnpm test
// #2617: a Settings page's key column is its widest key; a `/` typed before the search bar is drawn reaches it.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type RefObject } from "react";
import { done, load, mount, type Page } from "./page.ts";

after(done);

const { SearchBar } = await load<{ SearchBar: ComponentType }>("search.tsx");

// Mutation: `Math.max` taken as a minimum: the column is the shortest key.
test("the key column is as wide as the widest key under the page", async () => {
  const { useKeyColumn } = await load<{ useKeyColumn: (root: RefObject<HTMLElement | null>) => void }>("key-column.ts");
  const { useRef } = await import("react");
  const widths: Record<string, number> = { short: 90, "downloads.replace_not_started_after": 262.4 };
  const prototype = Element.prototype;
  const measure = prototype.getBoundingClientRect;
  prototype.getBoundingClientRect = function (this: Element) {
    return { width: widths[this.textContent ?? ""] ?? 0 } as DOMRect;
  };
  try {
    const Box: ComponentType = () => {
      const box = useRef<HTMLDivElement>(null);
      useKeyColumn(box);
      return createElement(
        "div",
        { ref: box, id: "box" },
        Object.keys(widths).map((key) => createElement("span", { key, className: "field-key" }, key)),
      );
    };
    const page = await mount(Box, "/", {});
    assert.equal(page.find("short").parentElement?.style.getPropertyValue("--key-col"), "263px");
  } finally {
    prototype.getBoundingClientRect = measure;
  }
});

const keydown = (key: string, timeStamp?: number) => {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
  if (timeStamp !== undefined) Object.defineProperty(event, "timeStamp", { value: timeStamp });
  document.body.dispatchEvent(event);
  return event;
};
const searchBox = (page: Page) => page.find<HTMLInputElement>("Search films and shows", "input");
const answers = { title_search: { titles: [] } };

// Mutation: `searchDrawn` returning nothing: the box is empty.
test("a / and the letters after it, typed before the search bar is drawn, are in its box once it is", async () => {
  for (const key of ["/", "q", "u", "i", "x", "Backspace", "l", "l"]) assert.equal(keydown(key).defaultPrevented, true, key);
  const page = await mount(SearchBar, "/", answers);
  assert.equal(searchBox(page).value, "quill");
  assert.equal(document.activeElement, searchBox(page));
});

// Mutation: no window on the keys: an old `/` takes a letter typed minutes later.
test("a letter with no / before it, or long after one, is left to the page", async () => {
  await mount(() => null, "/", {});
  assert.equal(keydown("q", 1_000_000).defaultPrevented, false);
  keydown("/", 1_000_000);
  assert.equal(keydown("q", 1_010_000).defaultPrevented, false, "ten seconds after a /");
  const page = await mount(SearchBar, "/", answers);
  assert.equal(searchBox(page).value, "");
});
