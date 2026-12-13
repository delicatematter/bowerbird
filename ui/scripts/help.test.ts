// node --test scripts/
// An explanation shows only from Help's question mark (#946). Hover text elsewhere is the browser's
// `title`, kept for the longer form of what is shown (a full time, path or hash) and an icon's name:
// a `title` that is a sentence or reads an explanation's field fails, as does a tooltip or hover
// handler outside help.tsx.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";

const src = join(dirname(fileURLToPath(import.meta.url)), "..", "src");
const HELP = "help.tsx";
/** A name, not a sentence: "Remove", "No level". */
const MAX_TITLE_WORDS = 2;
/** Fields that hold an explanation: a description, a reason, an error. */
const EXPLAINS = /^(description|reason|why|message|hint|error|detail|failing)$/;
const HOVER = /^on(Mouse|Pointer)(Enter|Over)$/;

type Node = { type: string; start: number; [key: string]: unknown };

const words = (text: string) => text.split(/\s+/).filter((token) => /[\p{L}\p{N}]/u.test(token)).length;

/** Every way `code` attaches an explanation other than Help, as "line: what". */
function strayExplanations(file: string, code: string): string[] {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found: string[] = [];
  const at = (node: Node, what: string) => found.push(`${code.slice(0, node.start).split("\n").length}: ${what}`);
  const isHelp = file.endsWith(HELP);

  /** Why a `title` value reads as an explanation, or null. */
  const explains = (value: Node): string | null => {
    let why: string | null = null;
    const look = (node: unknown) => {
      if (why || !node || typeof node !== "object") return;
      const n = node as Node;
      if (n.type === "Literal" && typeof n.value === "string" && words(n.value) > MAX_TITLE_WORDS) why = `a sentence: ${n.value}`;
      if (n.type === "TemplateLiteral") {
        const text = (n.quasis as { value: { raw: string } }[]).map((q) => q.value.raw).join(" ");
        if (words(text) > MAX_TITLE_WORDS) why = `a sentence: ${text}`;
      }
      if (n.type === "Identifier" && EXPLAINS.test(n.name as string)) why = `reads ${n.name}`;
      for (const [key, child] of Object.entries(n)) {
        if (key === "type" || key === "start" || key === "end") continue;
        if (Array.isArray(child)) child.forEach(look);
        else look(child);
      }
    };
    look(value);
    return why;
  };

  const walk = (node: unknown) => {
    if (!node || typeof node !== "object") return;
    if (Array.isArray(node)) return node.forEach(walk);
    const n = node as Node;
    if (n.type === "JSXOpeningElement") {
      const name = (n.name as { name?: string }).name ?? "";
      for (const attribute of n.attributes as Node[]) {
        if (attribute.type !== "JSXAttribute") continue;
        const key = (attribute.name as { name: string }).name;
        const value = attribute.value as Node | null;
        const literal = value?.type === "Literal" ? value.value : undefined;
        if (!isHelp && key === "role" && literal === "tooltip") at(attribute, "a tooltip outside Help");
        if (!isHelp && HOVER.test(key)) at(attribute, `${key}: hover-only text outside Help`);
        if (key === "title" && /^[a-z]/.test(name) && value) {
          const why = explains(value);
          if (why) at(attribute, `title is ${why}`);
        }
      }
    }
    for (const [key, child] of Object.entries(n)) if (key !== "type" && key !== "start" && key !== "end") walk(child);
  };
  walk(program);
  return found;
}

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return files(path);
    return entry.name.endsWith(".tsx") ? [path] : [];
  });
}

test("the rule catches each other way of attaching an explanation", () => {
  const caught = (jsx: string) => strayExplanations("probe.tsx", `const x = ${jsx};`).length > 0;
  assert.ok(caught(`<td title={schedule.description}>{name}</td>`));
  assert.ok(caught(`<span title={why}>locked</span>`));
  assert.ok(caught(`<span title={error.message}>Failed</span>`));
  assert.ok(caught(`<span title="Checks every feed for new releases">x</span>`));
  assert.ok(caught(`<span title={\`Runs every \${n} hours to check\`}>x</span>`));
  assert.ok(caught(`<span role="tooltip">x</span>`));
  assert.ok(caught(`<span onMouseEnter={show}>x</span>`));
  assert.ok(!caught(`<time dateTime={at} title={timeLabel(at)}>{ago}</time>`));
  assert.ok(!caught(`<button title="Remove" aria-label={name}>×</button>`));
  assert.ok(!caught(`<span title={origin}>{short}</span>`));
  assert.ok(!caught(`<Empty title="Nothing has happened yet" />`));
});

test("every explanation in ui/src is a Help question mark", () => {
  const stray = files(src).flatMap((path) => strayExplanations(path, readFileSync(path, "utf8")).map((line) => `${relative(src, path)}:${line}`));
  assert.deepEqual(stray, []);
});
