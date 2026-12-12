#!/usr/bin/env node
// Fails on any string in ui/src over --max words (default 12) that copy-allow.json does not
// list with a reason (#369): on a page, a string that long is a sentence explaining something.
// `--max 5 --list` prints every string of six words or more: the copy inventory.
// A JSX run counts each `{…}` or child element as one word, so a sentence split by a <code>
// is still one sentence. A word is a token with a letter or digit.
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { parseSync } from "vite";

const { values: opts } = parseArgs({
  options: {
    max: { type: "string", default: "12" },
    list: { type: "boolean", default: false },
  },
});
const MAX = Number(opts.max);

const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(ui, "src");
// Generated from the operations' schemas: its strings are type names, not page text.
const SKIP = new Set(["types.ts"]);

const allowPath = join(ui, "scripts", "copy-allow.json");
const allowed = JSON.parse(readFileSync(allowPath, "utf8"));
for (const entry of allowed) {
  if (!entry.file || !entry.text || !entry.reason) throw new Error(`${allowPath}: each entry needs file, text and reason`);
}

const squash = (text) => text.replace(/\s+/g, " ").trim();
const count = (text) => text.split(/\s+/).filter((token) => /[\p{L}\p{N}]/u.test(token)).length;

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return files(path);
    return /\.(ts|tsx)$/.test(entry.name) && !SKIP.has(entry.name) ? [path] : [];
  });
}

/** Every string a person could read in `code`, with where it starts. */
function strings(file, code) {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found = [];
  const add = (text, start) => {
    const words = count(text);
    if (words > 0) found.push({ text: squash(text), words, start });
  };
  const walk = (node) => {
    if (!node || typeof node.type !== "string") return;
    switch (node.type) {
      case "ImportDeclaration":
      case "ExportAllDeclaration":
      case "TSLiteralType":
      case "TSTypeAliasDeclaration":
      case "TSInterfaceDeclaration":
      case "TSTypeAnnotation":
      case "TSTypeParameterInstantiation":
        return;
      case "Literal":
        if (typeof node.value === "string") add(node.value, node.start);
        return;
      case "TemplateLiteral":
        add(node.quasis.map((q) => q.value.cooked ?? q.value.raw).join(" x "), node.start);
        break;
      case "JSXElement":
      case "JSXFragment": {
        let run = [];
        let start = node.start;
        const flush = () => {
          // An element before or after the text, such as a button, is not part of the sentence.
          const text = run.join("").replace(/^[\s\u0001]+|[\s\u0001]+$/g, "");
          if (/[\p{L}\p{N}]/u.test(text.replace(/\u0001/g, ""))) add(text.replace(/\u0001/g, "x"), start);
          run = [];
        };
        for (const child of node.children) {
          if (child.type === "JSXText") {
            if (run.length === 0) start = child.start;
            run.push(child.value);
          } else if (child.type === "JSXExpressionContainer" && child.expression.type === "Literal") {
            run.push(String(child.expression.value));
          } else {
            run.push(" \u0001 ");
          }
        }
        flush();
        break;
      }
    }
    for (const [key, value] of Object.entries(node)) {
      if (key === "children" && (node.type === "JSXElement" || node.type === "JSXFragment")) {
        for (const child of value) if (child.type !== "JSXText") walk(child);
        continue;
      }
      if (Array.isArray(value)) for (const item of value) walk(item);
      else if (value && typeof value === "object") walk(value);
    }
  };
  walk(program);
  return found;
}

const lineOf = (code, at) => code.slice(0, at).split("\n").length;

let failed = 0;
const used = new Set();
for (const path of files(src).sort()) {
  const code = readFileSync(path, "utf8");
  const file = relative(ui, path);
  for (const { text, words, start } of strings(path, code)) {
    if (words <= MAX) continue;
    const where = `${file}:${lineOf(code, start)}`;
    if (opts.list) {
      console.log(`${where}\t${words}\t${text}`);
      continue;
    }
    const entry = allowed.find((a) => a.file === file && squash(a.text) === text);
    if (entry) {
      used.add(entry);
      continue;
    }
    failed++;
    console.error(`${where}: ${words} words: ${text}`);
  }
}
if (opts.list) process.exit(0);
for (const entry of allowed) {
  if (!used.has(entry)) {
    failed++;
    console.error(`${relative(ui, allowPath)}: no longer in ${entry.file}, remove it: ${entry.text}`);
  }
}
if (failed > 0) {
  console.error(
    `\n${failed} problem(s). Pages show names, states, numbers, times and actions; ` +
      "see docs/architecture/ui.md, 'Words on pages'. An error a person must act on may be listed in ui/scripts/copy-allow.json with a reason.",
  );
  process.exit(1);
}
console.log(`copy-check: no string over ${MAX} words outside copy-allow.json (${allowed.length} allowed)`);
