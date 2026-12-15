// node --test scripts/
// #1424: the search field is in the header every signed-in page shares, and a label names
// the field it labels.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const pages = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".tsx"));

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node, inside: string[]) => void, inside: string[] = []) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit, inside));
  const element = node as Node;
  if (typeof element.type === "string") visit(element, inside);
  const name = element.type === "JSXElement" ? nameOf((element.openingElement as Node).name as Node) : undefined;
  for (const value of Object.values(element)) walk(value, visit, name ? [...inside, name] : inside);
}

const nameOf = (name: Node) => (typeof name.name === "string" ? name.name : "");

const attribute = (element: Node, name: string): unknown => {
  const found = (element.attributes as Node[]).find((a) => a.type === "JSXAttribute" && nameOf(a.name as Node) === name);
  return (found?.value as Node | undefined)?.value;
};

const program = (file: string, code = readFileSync(join(src, file), "utf8")) => parseSync(file, code).program;

/** Each `<label htmlFor>` in `code` that names no `id` there. */
function unlabeled(file: string, code: string): string[] {
  const ids = new Set<unknown>();
  const labels: string[] = [];
  walk(program(file, code), (node) => {
    if (node.type !== "JSXOpeningElement") return;
    ids.add(attribute(node, "id"));
    const target = attribute(node, "htmlFor");
    if (nameOf(node.name as Node) === "label" && typeof target === "string") labels.push(target);
  });
  return labels.filter((target) => !ids.has(target)).map((target) => `${file}: ${target}`);
}

test("the search field is drawn once, in the header beside the navigation", () => {
  const found: string[] = [];
  for (const file of pages) {
    walk(program(file), (node, inside) => {
      // `inside` ends with the element itself.
      if (node.type === "JSXOpeningElement" && nameOf(node.name as Node) === "SearchBar") found.push(`${file} in ${inside.slice(0, -1).join(" > ")}`);
    });
  }
  assert.deepEqual(found, ["App.tsx in header"]);
});

test("every label names a field's id in its own file", () => {
  assert.deepEqual(pages.flatMap((file) => unlabeled(file, readFileSync(join(src, file), "utf8"))), []);
});
