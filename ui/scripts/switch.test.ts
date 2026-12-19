// pnpm test
// #959: every on/off value is the one Switch, and a round glyph is drawn only on something you click.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { parseSync, transformWithOxc } from "vite";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const pages = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".tsx"));

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

const attribute = (element: Node, name: string): unknown => {
  const found = (element.attributes as Node[]).find((a) => a.type === "JSXAttribute" && (a.name as Node).name === name);
  return (found?.value as Node | undefined)?.value;
};

test("an on/off value is drawn only as the Switch, a list filter only as the Check, and no page draws a round glyph as text", () => {
  const faults: string[] = [];
  for (const file of pages) {
    const { program } = parseSync(file, readFileSync(join(src, file), "utf8"));
    walk(program, (node) => {
      if (node.type === "JSXOpeningElement") {
        const name = (node.name as Node).name;
        const type = attribute(node, "type");
        if (name === "input" && (type === "radio" || (type === "checkbox" && file !== "check.tsx"))) faults.push(`${file}: <input type="${type}">`);
        if (attribute(node, "role") === "switch" && file !== "switch.tsx") faults.push(`${file}: role="switch" outside Switch`);
      }
      const text = node.type === "JSXText" || node.type === "Literal" ? node.value : undefined;
      if (typeof text === "string" && /[○●◯◉⚫⚪]/u.test(text)) faults.push(`${file}: round glyph ${JSON.stringify(text.trim())}`);
    });
  }
  assert.deepEqual(faults, []);
});

test("a round shape is drawn only on a button or the logo, never beside a state", () => {
  const css = readFileSync(join(src, "style.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const faults: string[] = [];
  for (const [, selectors, body] of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (!/border-radius:\s*50%/.test(body)) continue;
    for (const selector of selectors.split(",").map((s) => s.trim())) {
      if (!selector.startsWith("button") && selector !== ".port::after") faults.push(selector);
    }
  }
  assert.deepEqual(faults, []);
});

// The component as React elements, without a bundler: `h` is React's createElement.
const { Switch } = await (async () => {
  const code = (await transformWithOxc(readFileSync(join(src, "switch.tsx"), "utf8"), "switch.tsx", { jsx: { runtime: "classic", pragma: "h" } })).code;
  (globalThis as { h?: unknown }).h = createElement;
  return import(`data:text/javascript,${encodeURIComponent(code)}`) as Promise<{ Switch: (props: object) => ReactElement<Record<string, unknown>> }>;
})();

test("a click flips the Switch, and it is a type=button", () => {
  const seen: boolean[] = [];
  const off = Switch({ on: false, label: "Library scan on", onChange: (on: boolean) => seen.push(on) });
  assert.equal(off.type, "button");
  assert.equal(off.props.type, "button");
  (off.props.onClick as () => void)();
  const on = Switch({ on: true, label: "Library scan on", onChange: (on: boolean) => seen.push(on) });
  (on.props.onClick as () => void)();
  assert.deepEqual(seen, [true, false]);
});

test("a screen reader hears a named switch, on or off", () => {
  const markup = (on: boolean) => renderToStaticMarkup(createElement(Switch, { on, label: "Library scan on", onChange: () => {} }));
  assert.match(markup(true), /role="switch"/);
  assert.match(markup(true), /aria-checked="true"/);
  assert.match(markup(false), /aria-checked="false"/);
  assert.match(markup(false), /aria-label="Library scan on"/);
});

test("a locked Switch shows its true position and does not flip", () => {
  const seen: boolean[] = [];
  const locked = Switch({ on: true, label: "place_unchecked", disabled: true, onChange: (on: boolean) => seen.push(on) });
  assert.equal(locked.props.disabled, true);
  assert.equal(locked.props["aria-checked"], true);
  assert.deepEqual(seen, []);
});
