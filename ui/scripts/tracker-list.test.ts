// pnpm check
// #1229: Settings > Trackers is rows. A Tracker is added and edited on its own page, so the list draws no input. Its
// one tick is a Tracker's `on` (#1523).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
/** What edits a value: an element, or a component that draws one. */
const EDITS = new Set(["input", "select", "textarea", "FieldEditor", "Checkbox", "SavedCheckbox"]);

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

/** Every element `file` draws that edits a value. */
function editors(file: string, code: string): string[] {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found: string[] = [];
  walk(program, (node) => {
    if (node.type !== "JSXOpeningElement") return;
    const name = (node.name as Node).name;
    if (typeof name === "string" && EDITS.has(name)) found.push(name);
  });
  return found;
}

test("the Tracker list draws no input, select, textarea or field editor, and one tick", () => {
  assert.deepEqual(editors("Trackers.tsx", readFileSync(join(src, "pages", "Trackers.tsx"), "utf8")), ["SavedCheckbox"]);
});

test("the check finds an input drawn in a row", () => {
  assert.deepEqual(editors("row.tsx", `const Row = () => <tr><td><input /><FieldEditor /></td></tr>;`), ["input", "FieldEditor"]);
});
