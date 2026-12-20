// pnpm check
// Every hint lives in src/hints.ts (#2964): a component passes Help an id (`tip`), never the words. An id no component
// reaches fails. A setting's or Config key's id is reached through the schema's keys, which `cargo test` writes to
// tooltips.json, under a HintScope the code names; `want.${state}` reaches every id under `want.`.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";
import { HINTS } from "../src/hints.ts";

const scripts = dirname(fileURLToPath(import.meta.url));
const src = join(scripts, "..", "src");
const OWN = "hints.ts";
/** The start of a template that is an id: `want.${state}`. */
const ID_START = /^[a-z_]+(\.[a-z_]+)*\.$/;

type Node = { type: string; start: number; [key: string]: unknown };
/** `kinds`: a HintScope of `${kind}.`, which reaches the Config kinds the code names in a string. */
type Uses = { literal: Set<string>; scopes: Set<string>; starts: Set<string>; kinds: boolean; strings: Set<string> };

const hasWords = (text: string) => /\p{L}{2,}/u.test(text);

/** What in `code` writes a hint's words outside hints.ts, as "line: what", and every id it names. */
function read(file: string, code: string, uses: Uses): string[] {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const found: string[] = [];
  const at = (node: Node, what: string) => found.push(`${code.slice(0, node.start).split("\n").length}: ${what}`);

  /** Words written in a `text` value itself, not read from a fact the page holds. */
  const written = (value: Node): string | null => {
    if (value.type === "Literal") return typeof value.value === "string" && hasWords(value.value) ? value.value : null;
    if (value.type !== "JSXExpressionContainer") return null;
    const inner = value.expression as Node;
    if (inner.type === "Literal" && typeof inner.value === "string" && hasWords(inner.value)) return inner.value;
    if (inner.type === "TemplateLiteral") {
      const text = (inner.quasis as { value: { raw: string } }[]).map((q) => q.value.raw).join("…");
      return hasWords(text) ? text : null;
    }
    if (inner.type === "JSXElement" || inner.type === "JSXFragment") {
      const text = (inner.children as Node[]).flatMap((child) => (child.type === "JSXText" ? [child.value as string] : [])).join("");
      return hasWords(text) ? text.trim() : null;
    }
    return null;
  };

  const walk = (node: unknown) => {
    if (!node || typeof node !== "object") return;
    if (Array.isArray(node)) return node.forEach(walk);
    const n = node as Node;
    if (n.type === "VariableDeclarator") {
      const name = (n.id as { name?: string }).name ?? "";
      if (/(HELP|TIP)$/.test(name)) at(n, `${name}: a hint outside hints.ts`);
    }
    if (n.type === "TemplateLiteral") {
      const first = (n.quasis as { value: { raw: string } }[])[0]?.value.raw ?? "";
      if (ID_START.test(first)) uses.starts.add(first);
    }
    if (n.type === "JSXOpeningElement") {
      const name = (n.name as { name?: string }).name ?? "";
      for (const attribute of n.attributes as Node[]) {
        if (attribute.type !== "JSXAttribute") continue;
        const key = (attribute.name as { name: string }).name;
        const value = attribute.value as Node | null;
        if (!value) continue;
        const literal = value.type === "Literal" && typeof value.value === "string" ? value.value : undefined;
        if (name === "Help" && key === "text") {
          const words = written(value);
          if (words) at(attribute, `Help text written here: ${words}`);
        }
        if (name === "Help" && key === "tip" && literal !== undefined) {
          uses.literal.add(literal);
          if (!Object.hasOwn(HINTS, literal)) at(attribute, `tip "${literal}" is no id in hints.ts`);
        }
        if (name === "HintScope" && key === "value" && literal !== undefined) uses.scopes.add(literal);
        const inner = value.type === "JSXExpressionContainer" ? (value.expression as Node) : undefined;
        const quasis = inner?.type === "TemplateLiteral" ? (inner.quasis as { value: { raw: string } }[]).map((q) => q.value.raw) : [];
        if (name === "HintScope" && key === "value" && quasis.join("|") === "|.") uses.kinds = true;
      }
    }
    // A dotted string elsewhere may be an id handed on: `HINTS["organizer.delete"]`.
    if (n.type === "Literal" && typeof n.value === "string") {
      uses.strings.add(n.value);
      if (Object.hasOwn(HINTS, n.value)) uses.literal.add(n.value);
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
    return /\.tsx?$/.test(entry.name) && entry.name !== OWN && entry.name !== "types.ts" ? [path] : [];
  });
}

const fresh = (): Uses => ({ literal: new Set(), scopes: new Set(), starts: new Set(), kinds: false, strings: new Set() });

function readAll() {
  const uses = fresh();
  const stray = files(src).flatMap((path) => read(path, readFileSync(path, "utf8"), uses).map((line) => `${relative(src, path)}:${line}`));
  return { uses, stray };
}

/** Every Settings, Config and Schedule key the schema has, as "kind: key" (`settings: serve.mode`). */
const KEYS = new Set(Object.keys(JSON.parse(readFileSync(join(scripts, "tooltips.json"), "utf8")) as Record<string, string>));

/** Whether a component can reach hint `id`. */
function reached(id: string, uses: Uses): boolean {
  if (uses.literal.has(id) || KEYS.has(`settings: ${id}`)) return true;
  const [kind] = id.split(".");
  if (uses.kinds && uses.strings.has(kind) && kind !== "settings" && KEYS.has(`${kind}: ${id.slice(kind.length + 1)}`)) return true;
  for (const scope of uses.scopes) {
    if (!id.startsWith(scope)) continue;
    const [kind] = scope.split(".");
    if (KEYS.has(`${kind}: ${id.slice(kind.length + 1)}`)) return true;
  }
  return [...uses.starts].some((start) => id.startsWith(start) && !uses.scopes.has(start));
}

test("the rules catch a hint written outside hints.ts", () => {
  const caught = (jsx: string) => read("probe.tsx", `const x = ${jsx};`, fresh()).length > 0;
  assert.ok(caught(`<Help text="Finds files added outside" about="x" />`));
  assert.ok(caught(`<Help text={"Finds files added outside"} about="x" />`));
  assert.ok(caught(`<Help text={\`Where a \${kind} goes\`} about="x" />`));
  assert.ok(caught(`<Help text={<>Events older than <code>a</code> go</>} about="x" />`));
  assert.ok(caught(`<Help tip="no.such.hint" about="x" />`));
  assert.ok(read("probe.ts", `export const LOCKED_HELP = "Kept";`, fresh()).length > 0);
  assert.ok(!caught(`<Help text={error.message} about="x" />`));
  assert.ok(!caught(`<Help tip="schedule.library_scan" about="x" />`));
  assert.ok(!caught(`<Help tip={\`want.\${state}\`} about="x" />`));
});

test("no component writes a hint; each passes an id", () => {
  assert.deepEqual(readAll().stray, []);
});

test("a hint no component reaches is caught", () => {
  const uses = fresh();
  uses.scopes.add("tracker.");
  uses.starts.add("want.");
  assert.ok(reached("serve.mode", uses), "a setting");
  assert.ok(reached("tracker.site.proxy", uses), "a Tracker's key under its scope");
  assert.ok(reached("want.paused", uses), "under an id's start");
  assert.ok(!reached("tracker.no_such_key", uses), "no such Tracker key");
  assert.ok(!reached("adapter.url", uses), "no adapter scope");
  assert.ok(!reached("nobody.reads.this", uses));
});

test("every id in hints.ts is one a component reaches", () => {
  const { uses } = readAll();
  assert.deepEqual(
    Object.keys(HINTS).filter((id) => !reached(id, uses)),
    [],
  );
});
