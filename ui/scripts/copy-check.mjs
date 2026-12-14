#!/usr/bin/env node
// Fails on any string in ui/src over --max words (default 12) that copy-allow.json does not
// list with a reason (#369): on a page, a string that long is a sentence explaining something.
// A shorter one fails too when it reads as an explanation (#409, `explains` below), and any that names an
// operation or reads an error's `hint` (#806).
// `--max 5 --list` prints every string of six words or more: the copy inventory.
// A JSX run counts each `{…}` or child element as one word, so a sentence split by a <code>
// is still one sentence. A word is a token with a letter or digit.
// Page text and tooltips, those in tooltips.json too, also follow docs/conventions/writing.md (#974).
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { parseSync } from "vite";

const { values: opts } = parseArgs({
  options: {
    max: { type: "string", default: "12" },
    list: { type: "boolean", default: false },
    // Another checkout to read, for the tests.
    root: { type: "string" },
  },
});
const MAX = Number(opts.max);

const root = opts.root ?? join(dirname(fileURLToPath(import.meta.url)), "../..");
const ui = join(root, "ui");
const src = join(ui, "src");
// Generated from the operations' schemas: its strings are type names, not page text.
const SKIP = new Set(["types.ts"]);

const allowPath = join(ui, "scripts", "copy-allow.json");
const allowed = JSON.parse(readFileSync(allowPath, "utf8"));
for (const entry of allowed) {
  if (!entry.file || !entry.text || !entry.reason) throw new Error(`${allowPath}: each entry needs file, text and reason`);
}

// The writing guide's rules a script can see (docs/conventions/writing.md): no word from its
// swap table, read from the guide itself, and no tooltip over TOOLTIP_MAX characters.
const GUIDE = "docs/conventions/writing.md";
const TOOLTIP_MAX = 60;
const swapTable =
  readFileSync(join(root, GUIDE), "utf8")
    .split(/^## Use the simple word$/m)[1]
    ?.split(/^## /m)[0] ?? "";
const SWAPS = new Map(
  [...swapTable.matchAll(/^\| ([^|]+?) \| ([^|]+?) \|$/gm)]
    .filter(([, word]) => word !== "Instead of")
    .map(([, word, say]) => [word.toLowerCase(), say]),
);
if (SWAPS.size < 30) throw new Error(`copy-check: read ${SWAPS.size} swaps from ${GUIDE}`);
const escape = (word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/ /g, "\\s+");
const SWAP = new RegExp(
  `(?<![\\p{L}\\p{N}_])(${[...SWAPS.keys()].sort((a, b) => b.length - a.length).map(escape).join("|")})s?(?![\\p{L}\\p{N}_])`,
  "giu",
);

// Text that broke the guide before the check: debt that only shrinks (#975 empties it), unlike
// copy-allow.json, which is permanent with a reason; never merge the two. KNOWN pins its
// length, so adding an entry fails, and so does fixing one without lowering KNOWN.
const KNOWN = 75;
const offendersPath = join(ui, "scripts", "copy-offenders.json");
const offenders = JSON.parse(readFileSync(offendersPath, "utf8"));

// Tooltips written in Rust, by key; `cargo test` rewrites the file.
const tooltipsPath = join(ui, "scripts", "tooltips.json");
const tooltipsText = readFileSync(tooltipsPath, "utf8");

const squash = (text) => text.replace(/\s+/g, " ").trim();

/** What in `text` breaks the writing guide. A `code` span is shown as is and holds no words. */
function unplain(text, tooltip) {
  const words = text.replace(/`[^`]*`/g, " ");
  const problems = [...new Set([...words.matchAll(SWAP)].map(([, word]) => squash(word).toLowerCase()))].map(
    (word) => `"${word}", say "${SWAPS.get(word)}"`,
  );
  const shown = text.replace(/`/g, "").length;
  if (tooltip && shown > TOOLTIP_MAX) problems.push(`a tooltip of ${shown} characters, over ${TOOLTIP_MAX}`);
  return problems;
}

const count = (text) => text.split(/\s+/).filter((token) => /[\p{L}\p{N}]/u.test(token)).length;

// Signs of prose rather than a label, a value or an action. Labels never end in a full stop,
// never join clauses, and rarely carry a finite verb; each sign below is one an explanation
// removed from the pages had.
const CONNECTOR = /\b(because|so that|when|until|unless|either way|otherwise|instead)\b|: the\b|\w \bwhich\b/i;
const VERB = /\b(is|are|was|were|gives|goes|joins?|means|lets|said|says|will|would|should|could|cannot)\b/i;
const ASIDE = /\((?:\s*[\p{L}']+[\s,]+){2,}[\p{L}']+[^)]*\)/u;

/** Why `text` reads as an explanation, or null. Three words or more: "No tags." is a value. */
function explains(text) {
  if (count(text) < 3) return null;
  if (/[^.]\.$/.test(text)) return "a full stop";
  if (CONNECTOR.test(text)) return "a joining word";
  if (ASIDE.test(text)) return "an aside in brackets";
  if (VERB.test(text)) return "a verb";
  return null;
}

// The sentences #409 took off the pages fail; labels in the same style pass. Run each time,
// so a change to the rule that lets one back in fails here first.
const EXPLAINS = [
  "New episodes join when they are announced",
  "(a ticked season takes its new episodes either way)",
  "Want it again, or remove it.",
  "qBittorrent stopped it in state \"error\" and gives the cause only in its own log",
  "qBittorrent: stalled, no peers are sending",
  "0.7 GB, far below the 65.8 GB the Release said",
  "Goes to media (the default: the Placement script named no Media path)",
  "its files are already there",
  "Saving changes no episodes.",
];
const LABELS = [
  "New episodes",
  "23 of 27 episodes in library · 4 not out yet",
  "stalled · qBittorrent stalledDL",
  "0.7 GB of 65.8 GB",
  "media · /library/media · default, Placement script named none",
  "Show more (3 left)",
  "Which one?",
  "Cancel want, keep files",
  "largest of 4 releases",
];
for (const text of EXPLAINS) if (!explains(text)) throw new Error(`copy-check rule misses: ${text}`);
for (const text of LABELS) if (explains(text)) throw new Error(`copy-check rule flags a label (${explains(text)}): ${text}`);

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return files(path);
    return /\.(ts|tsx)$/.test(entry.name) && !SKIP.has(entry.name) ? [path] : [];
  });
}

// Every operation, from its generated `…Output` type. Hints name them, so a page shows an error's message only.
const OPERATIONS = [...readFileSync(join(src, "types.ts"), "utf8").matchAll(/^export type (\w+)Output\b/gm)].map(([, name]) =>
  name.replace(/(?<!^)[A-Z]/g, (c) => `_${c}`).toLowerCase(),
);
if (!OPERATIONS.includes("title_list")) throw new Error("copy-check: no operation names read from types.ts");
const OPERATION = new RegExp(`\\b(${OPERATIONS.join("|")})\\b`);

/** Every string a person could read in `code`, with where it starts; `code` marks one a call or comparison reads. */
function strings(file, code) {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found = [];
  let inCode = 0;
  let inTooltip = 0;
  const add = (text, start) => {
    const words = count(text);
    if (words > 0) found.push({ text: squash(text), words, start, code: inCode > 0, tooltip: inTooltip > 0 });
  };
  // An operation's name as a call's argument, a load key or a value compared is code, not page text.
  const asCode = (node) => {
    inCode++;
    walk(node);
    inCode--;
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
      case "JSXAttribute":
        // A class list or style is never read.
        if (node.name?.name === "className" || node.name?.name === "style") return;
        break;
      case "JSXOpeningElement":
        if (node.name?.name !== "Help") break;
        for (const attribute of node.attributes) {
          const text = attribute.name?.name === "text";
          if (text) inTooltip++;
          walk(attribute);
          if (text) inTooltip--;
        }
        return;
      case "CallExpression":
        walk(node.callee);
        for (const argument of node.arguments) asCode(argument);
        return;
      case "BinaryExpression":
        asCode(node.left);
        asCode(node.right);
        return;
      case "SwitchCase":
        asCode(node.test);
        for (const statement of node.consequent) walk(statement);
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
const known = new Set();
const listed = (list, file, text) => list.find((entry) => entry.file === file && squash(entry.text) === text);

/** Fails on `problems`, and on `plain` (the writing guide's) unless the text is a known offender. */
function judge(file, where, text, problems, plain) {
  if (problems.length === 0 && plain.length === 0) return;
  const allow = listed(allowed, file, text);
  if (allow) {
    used.add(allow);
    return;
  }
  const offender = plain.length > 0 ? listed(offenders, file, text) : undefined;
  if (offender) known.add(offender);
  const left = offender ? problems : [...problems, ...plain];
  if (left.length === 0) return;
  failed++;
  console.error(`${where}: ${left.join("; ")}: ${text}`);
}

for (const path of files(src).sort()) {
  const code = readFileSync(path, "utf8");
  const file = relative(ui, path);
  for (const match of code.matchAll(/\.hint\b/g)) {
    failed++;
    console.error(`${file}:${lineOf(code, match.index)}: reads a hint, which is written for agents`);
  }
  for (const { text, words, start, code: read, tooltip } of strings(path, code)) {
    // A load key, `title_list:…`, is code wherever it is built.
    const key = /^\w+(:|$)/.test(text) && OPERATIONS.includes(text.split(":")[0]);
    const operation = read || key ? null : text.match(OPERATION);
    if (operation && !opts.list) {
      failed++;
      console.error(`${file}:${lineOf(code, start)}: names the operation ${operation[1]}: ${text}`);
      continue;
    }
    const where = `${file}:${lineOf(code, start)}`;
    if (opts.list) {
      if (words > MAX) console.log(`${where}\t${words}\t${text}`);
      continue;
    }
    const why = words > MAX ? `${words} words` : explains(text);
    // A name in code, not page text: one lowercase word ("display-name"), or text without a
    // capital that code reads (a selector, "button, select, textarea").
    const name = /^[a-z_-]+$/.test(text) || (read && !/\p{Lu}/u.test(text));
    const plain = name ? [] : unplain(text, tooltip);
    judge(file, where, text, why ? [why] : [], plain);
  }
}
if (opts.list) process.exit(0);

const tooltipsFile = relative(ui, tooltipsPath);
const tooltipLines = tooltipsText.split("\n");
for (const [key, description] of Object.entries(JSON.parse(tooltipsText))) {
  const line = tooltipLines.findIndex((l) => l.startsWith(`  ${JSON.stringify(key)}:`)) + 1;
  judge(tooltipsFile, `${tooltipsFile}:${line} (${key})`, squash(description), [], unplain(description, true));
}

for (const entry of allowed) {
  if (!used.has(entry)) {
    failed++;
    console.error(`${relative(ui, allowPath)}: no longer in ${entry.file}, remove it: ${entry.text}`);
  }
}
const offendersFile = relative(ui, offendersPath);
for (const entry of offenders) {
  if (!known.has(entry)) {
    failed++;
    console.error(`${offendersFile}: no longer an offender in ${entry.file}, remove it: ${entry.text}`);
  }
}
if (offenders.length > KNOWN) {
  failed++;
  console.error(`${offendersFile}: ${offenders.length} entries, over ${KNOWN}: the list only shrinks; fix the text instead`);
} else if (offenders.length < KNOWN) {
  failed++;
  console.error(`${offendersFile}: ${offenders.length} entries: set KNOWN in copy-check.mjs to ${offenders.length}`);
}
if (failed > 0) {
  console.error(
    `\n${failed} problem(s). Pages show names, states, numbers, times and actions; ` +
      "see docs/architecture/ui.md, 'Words on pages'. Write them as docs/conventions/writing.md says. " +
      "An error a person must act on may be listed in ui/scripts/copy-allow.json with a reason.",
  );
  process.exit(1);
}
console.log(
  `copy-check: page text and tooltips pass (${allowed.length} allowed, ${offenders.length} known offenders)`,
);
