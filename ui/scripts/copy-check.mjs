#!/usr/bin/env node
// Fails on any string in ui/src over --max words (default 12) that copy-allow.json does not
// list with a reason (#369): on a page, a string that long is a sentence explaining something.
// A shorter one fails too when it reads as an explanation (#409, `explains` below), and any that names an
// operation or reads an error's `hint` (#806), and JSX text holding a key outside a <code> (#1655).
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

// Not a writing.md swap: that table also governs docs, which still name the Indexer service.
const INDEXER = /(?<![\p{L}\p{N}_])indexers?(?![\p{L}\p{N}_])/iu;

// The product's nouns keep their capital on pages (docs/architecture/ui.md, "One case rule on pages").
const VOCABULARY = "docs/architecture/vocabulary.md";
const vocabulary = readFileSync(join(root, VOCABULARY), "utf8");
const caseRow = (name) => (vocabulary.match(new RegExp(`^\\| ${name} \\| (.+) \\|$`, "m"))?.[1] ?? "").split(", ").filter(Boolean);
const NOUNS = caseRow("Product noun");
// A plain phrase may hold a noun's word: "user name", "log level".
const PLAIN = caseRow("Plain word");
if (!NOUNS.includes("Title") || !PLAIN.includes("download")) throw new Error(`copy-check: no case rows read from ${VOCABULARY}`);
const wordsOf = (list) => new RegExp(`(?<![\\p{L}\\p{N}_-])(${[...list].sort((a, b) => b.length - a.length).map(escape).join("|")})(s?)(?![\\p{L}\\p{N}_-])`, "giu");
const NOUN = wordsOf(NOUNS);
const PLAIN_WORD = wordsOf(PLAIN);
// An address, a load key or a setting key ("/settings/trackers", "activity:jobs", "pruning.keep_activity") is not words.
const ADDRESS = /\S*(?:\/|[:.](?=\p{L}))\S*/gu;

/** Each product noun in `words` written in lower case. */
const lowerNouns = (words) =>
  [...words.replace(ADDRESS, " ").replace(PLAIN_WORD, " ").matchAll(NOUN)]
    .filter(([, noun]) => !/^\p{Lu}/u.test(noun))
    .map(([, noun, s]) => {
      const name = NOUNS.find((n) => n.toLowerCase() === squash(noun).toLowerCase());
      return `"${squash(noun)}${s}", say "${name}${s}"`;
    });

/**
 * Each plain word in `words` capitalized after a word or a comma. Another app's menu path,
 * "Settings > General", keeps its own case.
 */
const capitalPlain = (words) =>
  [...(/ > /.test(words) ? [] : words.matchAll(PLAIN_WORD))]
    .filter(([word]) => /^\p{Lu}/u.test(word))
    .filter(({ index }) => /[\p{L}\p{N},]\s+$/u.test(words.slice(0, index)))
    .map(([word]) => `"${squash(word)}", say "${squash(word).toLowerCase()}"`);

// A key as YAML or an operation spells it. Page text says it in words; Settings shows one in a `<code>`.
const KEY = /(?<![\p{L}\p{N}_])[a-z]+(?:_[a-z]+)+(?![\p{L}\p{N}_])/u;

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
  // Indexer is the service inside Bowerbird; what a person sets up is a Tracker (#1217).
  if (INDEXER.test(words)) problems.push(`"indexer", say "Tracker"`);
  problems.push(...new Set([...lowerNouns(words), ...capitalPlain(words)]));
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
  "700MB, far below the 65.8GB the Release said",
  "Goes to media (the default: the Placement script named no Media path)",
  "its files are already there",
  "Saving changes no episodes.",
];
const LABELS = [
  "New episodes",
  "23 of 27 episodes in library · 4 not out yet",
  "stalled · qBittorrent stalledDL",
  "700MB of 65.8GB",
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

// The calls whose string arguments are a count's unit.
const COUNTS = new Set(["countOf", "countOfWhole"]);

/** Every string a person could read in `code`, with where it starts; `code` marks one a call or comparison reads. */
function strings(file, code) {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found = [];
  let inCode = 0;
  let inTooltip = 0;
  const add = (text, start, pageText = false) => {
    const words = count(text);
    if (words > 0) found.push({ text: squash(text), words, start, code: inCode > 0, tooltip: inTooltip > 0, pageText });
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
      // The hints in hints.ts, and a text kept in a constant or function named ...Help or ...Tip, are tooltips, as a Help text is.
      case "VariableDeclarator":
      case "FunctionDeclaration": {
        const hint = /(HELP|TIP|HINTS|Help|Tip)$/.test(node.id?.name ?? "");
        if (!hint) break;
        inTooltip++;
        for (const value of Object.values(node)) if (value && typeof value === "object") walk(value);
        inTooltip--;
        return;
      }
      case "Property":
        // A key, `"media path choice": …`, is matched against data, not read.
        if (!node.computed) asCode(node.key);
        else walk(node.key);
        walk(node.value);
        return;
      case "JSXAttribute":
        // A class list or style is never read.
        if (node.name?.name === "className" || node.name?.name === "style") return;
        // A stacked table cell's label, shown at a phone's width.
        if (node.name?.name === "data-label" && node.value?.type === "Literal") {
          found.push({ text: node.value.value, words: count(node.value.value), start: node.start, label: true });
          return;
        }
        break;
      case "JSXOpeningElement":
        // Its value is a Secret name prefix, or a hint id's.
        if (node.name?.name === "SecretNamesUnder" || node.name?.name === "HintScope") return;
        if (node.name?.name !== "Help") break;
        for (const attribute of node.attributes) {
          const text = attribute.name?.name === "text";
          // A hint's id in hints.ts.
          if (attribute.name?.name === "tip") {
            asCode(attribute);
            continue;
          }
          if (text) inTooltip++;
          walk(attribute);
          if (text) inTooltip--;
        }
        return;
      case "CallExpression":
        walk(node.callee);
        for (const argument of node.arguments) {
          // A count's unit is a word on the page: countOf(n, "Title").
          if (COUNTS.has(node.callee.name) && argument.type === "Literal" && typeof argument.value === "string") {
            found.push({ text: argument.value, words: 1, start: argument.start, unit: true });
          } else asCode(argument);
        }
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
        // A CSS value, `minmax(${a}px, …)`, is never read; nor is a hint's id, `want.${state}`.
        if (/^[a-z-]+\(/.test(node.quasis[0]?.value.raw ?? "")) break;
        if (/^[a-z_]+(\.[a-z_]+)*\.$/.test(node.quasis[0]?.value.raw ?? "")) break;
        add(node.quasis.map((q) => q.value.cooked ?? q.value.raw).join(" x "), node.start);
        break;
      case "JSXElement":
      case "JSXFragment": {
        let run = [];
        let start = node.start;
        const inCodeElement = node.openingElement?.name?.name === "code";
        const flush = () => {
          // An element before or after the text, such as a button, is not part of the sentence.
          const text = run.join("").replace(/^[\s\u0001]+|[\s\u0001]+$/g, "");
          if (/[\p{L}\p{N}]/u.test(text.replace(/\u0001/g, ""))) add(text.replace(/\u0001/g, "x"), start, !inCodeElement);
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
/** Fails on `problems` and on `plain` (the writing guide's) unless copy-allow.json lists the text. */
function judge(file, where, text, problems, plain) {
  const left = [...problems, ...plain];
  if (left.length === 0) return;
  const allow = allowed.find((entry) => entry.file === file && squash(entry.text) === text);
  if (allow) {
    used.add(allow);
    return;
  }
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
  for (const { text, words, start, code: read, tooltip, pageText, unit, label } of strings(path, code)) {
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
    // A hint behind a question mark may be a sentence; the page itself may not.
    const why = words > MAX ? `${words} words` : tooltip ? null : explains(text);
    // A name in code, not page text: one lowercase word ("display-name"), or text without a
    // capital that code reads (a selector, "button, select, textarea").
    const name = !unit && !label && !pageText && (/^[a-z_-]+$/.test(text) || (read && !/\p{Lu}/u.test(text)));
    const plain = name ? [] : unplain(text, tooltip);
    if (label && /^\p{Ll}/u.test(text)) plain.push("a label in lower case, start it with a capital");
    const raw = pageText ? text.match(KEY) : null;
    if (raw) plain.push(`the key ${raw[0]}, say it in words`);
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
if (failed > 0) {
  console.error(
    `\n${failed} problem(s). Pages show names, states, numbers, times and actions; ` +
      "see docs/architecture/ui.md, 'Words on pages'. Write them as docs/conventions/writing.md says. " +
      "An error a person must act on may be listed in ui/scripts/copy-allow.json with a reason.",
  );
  process.exit(1);
}
console.log(
  `copy-check: page text and tooltips pass (${allowed.length} allowed)`,
);
