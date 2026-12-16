// pnpm test
// #2192: a Switch just clicked reads its new value at once. It is busy while it saves, never disabled, and the
// pointer over it never draws an on track gray.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, type ComponentType } from "react";
import { parseSync } from "vite";
import { calls, done, load, mount, settle, type Page } from "./page.ts";

after(done);

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");

type Props = { on: boolean; label: string; onSet: (on: boolean) => Promise<unknown> };
const { SavedSwitch } = await load<{ SavedSwitch: ComponentType<Props> }>("saved-switch.tsx");

const neverUpgrade = (on: boolean, onSet: Props["onSet"]) =>
  mount(() => createElement(SavedSwitch, { on, label: "Never upgrade", onSet }), "/titles/made-up", {});

const drawn = (page: Page) => page.find<HTMLButtonElement>("Never upgrade", "button");

// Mutation: `SavedSwitch` passes `disabled={action.pending}`: the busy read fails.
// Mutation: it drops the flip: the Switch reads off while it saves.
test("Never upgrade clicked on reads on at once, busy, and then as a reload draws it", async () => {
  let answer = () => {};
  const saving = new Promise<void>((resolve) => (answer = resolve));
  const page = await neverUpgrade(false, () => saving);
  await page.click(drawn(page));
  const pending = drawn(page);
  assert.deepEqual(
    { on: pending.getAttribute("aria-checked"), busy: pending.getAttribute("aria-busy"), disabled: pending.disabled },
    { on: "true", busy: "true", disabled: false },
  );
  await page.click(pending);
  assert.equal(pending.getAttribute("aria-checked"), "true", "a click while it saves changes nothing");
  answer();
  await settle();
  const clicked = drawn(page).outerHTML;
  const reloaded = await neverUpgrade(true, async () => {});
  assert.equal(clicked, drawn(reloaded).outerHTML);
  assert.equal(calls.length, 0);
});

// Mutation: `button.switch[aria-checked="true"]:hover::before { background: var(--dim) }` back: this fails.
test("hover over a Switch never recolors its track or knob", () => {
  const css = readFileSync(join(src, "style.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const faults: string[] = [];
  for (const [, selectors, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const selector of selectors.split(",").map((s) => s.trim())) {
      if (selector.includes(".switch") && selector.includes(":hover") && /::(before|after)/.test(selector) && /background/.test(body)) faults.push(selector);
    }
  }
  assert.deepEqual(faults, []);
});

type Node = { type?: string; start?: number; end?: number; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

// Mutation: `disabled={action.pending}` on the Title page's Get new episodes Switch fails this.
test("no Switch is disabled while something saves: it is busy instead", () => {
  const faults: string[] = [];
  for (const file of readdirSync(src, { recursive: true, encoding: "utf8" }).filter((name) => name.endsWith(".tsx"))) {
    const text = readFileSync(join(src, file), "utf8");
    walk(parseSync(file, text).program, (node) => {
      if (node.type !== "JSXOpeningElement" || (node.name as Node).name !== "Switch") return;
      for (const attribute of node.attributes as Node[]) {
        const value = attribute.value as Node | undefined;
        if ((attribute.name as Node | undefined)?.name !== "disabled" || !value) continue;
        const said = text.slice(value.start, value.end);
        if (/pending|saving|busy/.test(said)) faults.push(`${file}: disabled=${said}`);
      }
    });
  }
  assert.deepEqual(faults, []);
});
