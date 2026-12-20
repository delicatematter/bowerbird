// pnpm test
// #1482: every column header is in the text font; code font is for the values under it.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const css = readFileSync(join(src, "style.css"), "utf8");
const pages = readdirSync(src, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith(".tsx"));

type Node = { type?: string; [key: string]: unknown };

function walk(node: unknown, visit: (node: Node) => void) {
  if (!node || typeof node !== "object") return;
  if (Array.isArray(node)) return node.forEach((item) => walk(item, visit));
  if (typeof (node as Node).type === "string") visit(node as Node);
  for (const value of Object.values(node)) walk(value, visit);
}

/** Every literal className the pages give a `<tag>`. */
function classesOf(tag: string): Set<string> {
  const found = new Set<string>([""]);
  for (const file of pages) {
    walk(parseSync(file, readFileSync(join(src, file), "utf8")).program, (node) => {
      if (node.type !== "JSXOpeningElement" || (node.name as Node).name !== tag) return;
      for (const a of node.attributes as Node[]) {
        const value = (a.value as Node | undefined)?.value;
        if (a.type === "JSXAttribute" && (a.name as Node).name === "className" && typeof value === "string") found.add(value);
      }
    });
  }
  return found;
}

GlobalRegistrator.register({ url: "http://127.0.0.1/", width: 1440, height: 900 });
document.head.innerHTML = `<style>${css}</style>`;

test("a column header is in the text font, whatever its column holds", () => {
  const faults: string[] = [];
  const headers = classesOf("th");
  for (const table of classesOf("table")) {
    for (const th of headers) {
      document.body.innerHTML = `<table class="${table}"><thead><tr><th>Name</th><th class="${th}">Size</th></tr></thead></table>`;
      const [plain, header] = [...document.querySelectorAll("th")].map((cell) => getComputedStyle(cell));
      if (header.fontFamily !== plain.fontFamily || header.fontSize !== plain.fontSize) {
        faults.push(`table.${table} th.${th}: ${header.fontSize} ${header.fontFamily}`);
      }
    }
  }
  assert.deepEqual(faults, []);
});
