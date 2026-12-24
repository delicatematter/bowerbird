// The parts design-check.test.ts reads the sources with: CSS rules, the classes a component gives, the doc's lists.
import { readFileSync } from "node:fs";
import { parseSync } from "vite";

export type Declaration = { property: string; value: string; line: number };
/** `selectors`: the comma list, split. `at`: the at-rules around it, outermost first. */
export type Rule = { selectors: string[]; declarations: Declaration[]; at: string[]; line: number };

const blankComments = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\n]/g, " "));

/** `text` cut at each `mark` outside brackets and quotes. */
export function splitTop(text: string, mark: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let quote = "";
  let part = "";
  for (const c of text) {
    if (quote) quote = c === quote ? "" : quote;
    else if (c === '"' || c === "'") quote = c;
    else if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    if (c === mark && depth === 0 && !quote) {
      parts.push(part.trim());
      part = "";
    } else part += c;
  }
  return [...parts, part.trim()].filter(Boolean);
}

export function rulesOf(source: string): Rule[] {
  const css = blankComments(source);
  const rules: Rule[] = [];
  const open: { head: string; declarations: Declaration[]; line: number }[] = [];
  let text = "";
  let line = 1;
  let start = 1;
  let quote = "";
  let depth = 0;
  for (const c of css) {
    if (c === "\n") line++;
    if (quote) {
      text += c;
      if (c === quote) quote = "";
      continue;
    }
    if (c === '"' || c === "'") quote = c;
    if (c === "(") depth++;
    if (c === ")") depth--;
    if (depth > 0 || !"{};".includes(c)) {
      if (!text.trim() && c.trim()) start = line;
      text += c;
      continue;
    }
    const said = text.trim().replace(/\s+/g, " ");
    text = "";
    if (c === "{") {
      open.push({ head: said, declarations: [], line: start });
      continue;
    }
    if (said && open.length > 0) {
      const colon = said.indexOf(":");
      open[open.length - 1].declarations.push({ property: said.slice(0, colon).trim(), value: said.slice(colon + 1).trim(), line: start });
    }
    if (c === "}") {
      const block = open.pop();
      if (block && block.declarations.length > 0) {
        rules.push({ selectors: splitTop(block.head, ","), declarations: block.declarations, line: block.line, at: open.map((outer) => outer.head).filter((head) => head.startsWith("@")) });
      }
    }
  }
  return rules;
}

/** `selector` without what `:not()` and `:has()` hold: those name other elements' states, or none. */
const own = (selector: string) => {
  let left = selector;
  for (;;) {
    const at = /:(?:not|has)\(/.exec(left);
    if (!at) return left;
    let depth = 0;
    let end = at.index + at[0].length - 1;
    do {
      if (left[end] === "(") depth++;
      if (left[end] === ")") depth--;
      end++;
    } while (depth > 0 && end < left.length);
    left = left.slice(0, at.index) + left.slice(end);
  }
};

/** `selector` with each `:is()` and `:where()` written out: `a:is(.b, .c)` is `a.b` and `a.c`. */
export function spelled(selector: string): string[] {
  const text = own(selector);
  const at = /:(?:is|where)\(/.exec(text);
  if (!at) return [text];
  const from = at.index + at[0].length;
  let depth = 1;
  let end = from;
  for (; depth > 0 && end < text.length; end++) {
    if (text[end] === "(") depth++;
    if (text[end] === ")") depth--;
  }
  return splitTop(text.slice(from, end - 1), ",").flatMap((one) => spelled(text.slice(0, at.index) + one + text.slice(end)));
}

/** The compounds of a spelled selector, `tr.off > td` as `tr.off` and `td`. */
export const compounds = (selector: string): string[] => splitTop(selector.replace(/\s*[>+~]\s*/g, " "), " ");

export const tagOf = (compound: string) => /^[a-z][a-z0-9]*/.exec(compound)?.[0];
export const classesIn = (compound: string) => [...compound.replace(/\[[^\]]*\]/g, "").matchAll(/\.([\w-]+)/g)].map((match) => match[1]);

const bare = (compound: string | undefined) => (compound ?? "").replace(/(?<!:):(?!checked)[\w-]+(?:\([^)]*\))?/g, "") || "*";

/** What a rule draws, without its passing states: `.toolbar button.on:hover::before` as `button.on::before`, `tr.off > :first-child` as `tr.off *`. */
export function subject(selector: string): string {
  const [last, before] = compounds(selector).reverse();
  return bare(last) === "*" && before ? `${bare(before)} *` : bare(last);
}

export type Node = { type: string; start: number; [key: string]: unknown };
export type Element = { name: string; node: Node; attributes: Map<string, Node | null>; spread: boolean; children: Node[]; inside: string[]; line: number; /** Drawn in a table row, not in what a row opens to nor in a dialog. */ inRow: boolean; /** The component that draws it. */ by: string };
/** `prefixes`: the start of a class whose end is known only on the page, `task-${state}`. */
export type Classes = { names: Set<string>; prefixes: Set<string>; /** Each string as written, `a b` as one. */ whole: Set<string> };
export type Source = { file: string; elements: Element[]; classes: (value: Node | null | undefined) => Classes; strings: { text: string; line: number }[]; /** What each number in a sentence counts: `files`, `episodes`, or `parts of a Title` for one with no unit. */ counted: { what: string; line: number }[]; imports: string[]; /** The components and functions it declares. */ declares: Set<string>; /** Each `<>`. */ fragments: { children: Node[]; line: number }[]; /** What each name declared in it is given. */ constants: Map<string, Node[]> };

export function sourceOf(file: string, code: string): Source {
  const { program, errors } = parseSync(file, code);
  if (errors.length > 0) throw new Error(`${file}: ${errors[0].message}`);
  const elements: Element[] = [];
  const fragments: Source["fragments"] = [];
  const strings: Source["strings"] = [];
  const counted: Source["counted"] = [];
  const count = (what: unknown, at: number) => {
    const unit = typeof what === "string" ? /^(?:[a-z]+ )?(file|episode)s?\b/i.exec(what.trim())?.[1] : undefined;
    if (unit) counted.push({ what: `${unit.toLowerCase()}s`, line: lineOf(at) });
  };
  // "7 of 120" and "4 not out yet" name no unit, so they count parts of one Title. `countOf`, a `…Label` or a word
  // after the second number gives the unit.
  const bare = (before: Node, after: unknown, next: Node | undefined, then: unknown, at: number) => {
    const value = (node: Node | undefined) => (node?.type === "JSXExpressionContainer" ? (node.expression as Node) : node);
    const worded = (node: Node | undefined) => node?.type === "CallExpression" && /(countOf|CountOf|Label)$/.test((node.callee as { name?: string }).name ?? "");
    const plain = (node: Node | undefined) => !!node && !/^(Literal|JSXElement)$/.test(node.type) && !worded(node);
    if (typeof after !== "string") return;
    const ofNumber = /^\s+of\s*$/.test(after) && plain(value(next)) && !(typeof then === "string" && /^\s+[a-z]/i.test(then));
    const inState = /^\s+(missing|not out yet|not found|to upgrade)\b(?! (file|episode))/.test(after) && !worded(value(before));
    if (ofNumber || inState) counted.push({ what: "parts of a Title", line: lineOf(at) });
  };
  const imports: string[] = [];
  const declares = new Set<string>();
  const constants = new Map<string, Node[]>();
  const starts = [...code.matchAll(/\n/g)].map((match) => match.index);
  const lineOf = (at: number) => {
    let low = 0;
    let high = starts.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (starts[middle] < at) low = middle + 1;
      else high = middle;
    }
    return low + 1;
  };

  const walk = (node: unknown, inside: string[], inRow: boolean, by: string) => {
    if (!node || typeof node !== "object") return;
    if (Array.isArray(node)) {
      for (const one of node) walk(one, inside, inRow, by);
      return;
    }
    const n = node as Node;
    if (n.type === "ImportDeclaration") {
      imports.push((n.source as unknown as { value: string }).value);
      return;
    }
    if (n.type === "VariableDeclarator" && n.init) {
      const name = (n.id as { name?: string }).name;
      if (name) constants.set(name, [...(constants.get(name) ?? []), n.init as Node]);
    }
    if (n.type === "Literal" && typeof n.value === "string") strings.push({ text: n.value, line: lineOf(n.start) });
    if (n.type === "CallExpression" && /^(wholeC|c)ountOf$/.test((n.callee as { name?: string }).name ?? "")) count((n.arguments as Node[])[1]?.value, n.start);
    // A word right after a value: `${n} files`, {n} episodes.
    if (n.type === "TemplateLiteral") for (const quasi of (n.quasis as Node[]).slice(1)) count(/^ /.test((quasi.value as { raw: string }).raw) && (quasi.value as { raw: string }).raw, quasi.start);
    if (n.type === "TemplateLiteral") (n.quasis as Node[]).forEach((quasi, at) => at > 0 && bare((n.expressions as Node[])[at - 1], (quasi.value as { raw: string }).raw, (n.expressions as Node[])[at], ((n.quasis as Node[])[at + 1]?.value as { raw: string } | undefined)?.raw, quasi.start));
    if (n.type === "JSXElement" || n.type === "JSXFragment") {
      const children = n.children as Node[];
      children.forEach((child, at) => at > 0 && child.type === "JSXText" && children[at - 1].type === "JSXExpressionContainer" && /^\s/.test(child.value as string) && count(child.value, child.start));
      children.forEach((child, at) => at > 0 && child.type === "JSXText" && children[at - 1].type !== "JSXText" && bare(children[at - 1], child.value, children[at + 1], children[at + 2]?.type === "JSXText" ? children[at + 2].value : undefined, child.start));
    }
    if (n.type === "TemplateElement") strings.push({ text: (n.value as { raw: string }).raw, line: lineOf(n.start) });
    let within = inside;
    let row = inRow;
    let owner = by;
    if (n.type === "FunctionDeclaration") {
      owner = (n.id as { name: string } | null)?.name ?? by;
      declares.add(owner);
    }
    if (n.type === "JSXFragment") fragments.push({ children: n.children as Node[], line: lineOf(n.start) });
    if (n.type === "JSXElement") {
      const opening = n.openingElement as Node;
      const name = (opening.name as { name?: string }).name ?? "";
      const attributes = new Map<string, Node | null>();
      let spread = false;
      for (const one of opening.attributes as Node[]) {
        if (one.type === "JSXAttribute") attributes.set((one.name as { name: string }).name, one.value as Node | null);
        else spread = true;
      }
      elements.push({ name, node: n, attributes, spread, children: n.children as Node[], inside, line: lineOf(opening.start), inRow, by });
      if (/^(TableRow|GridRow)$/.test(name)) row = (attributes.get("rowStyle") as Node | null | undefined)?.value !== "more";
      if (name === "Modal") row = false;
      within = [...inside, name];
    }
    for (const [key, child] of Object.entries(n)) if (key !== "type" && key !== "start" && key !== "end") walk(child, within, row, owner);
  };
  walk(program, [], false, "");

  const classes = (value: Node | null | undefined): Classes => {
    const names = new Set<string>();
    const prefixes = new Set<string>();
    const whole = new Set<string>();
    const seen = new Set<Node>();
    // `lead`: the text a class starts with, before the expression read.
    const read = (node: Node | null | undefined, lead: string) => {
      if (!node || (seen.has(node) && node.type !== "Literal")) return;
      seen.add(node);
      switch (node.type) {
        case "JSXExpressionContainer":
        case "ParenthesizedExpression":
        case "TSAsExpression":
          return read(node.expression as Node, lead);
        case "Literal":
          if (typeof node.value !== "string") return;
          whole.add(lead + node.value);
          for (const [index, one] of node.value.split(/\s+/).entries()) if (one) names.add(index === 0 ? lead + one : one);
          return;
        case "TemplateLiteral": {
          const quasis = (node.quasis as { value: { raw: string } }[]).map((quasi) => quasi.value.raw);
          for (const [index, raw] of quasis.entries()) {
            const words = raw.split(/\s+/);
            const last = index === quasis.length - 1 ? "" : (words.pop() ?? "");
            for (const word of words) if (word) names.add(word);
            if (index === quasis.length - 1) continue;
            const inner = (node.expressions as Node[])[index];
            const before = names.size;
            read(inner, last);
            if (last && names.size === before) prefixes.add(last);
          }
          return;
        }
        case "ConditionalExpression":
          read(node.consequent as Node, lead);
          return read(node.alternate as Node, lead);
        case "LogicalExpression":
          if (node.operator !== "&&") read(node.left as Node, lead);
          return read(node.right as Node, lead);
        case "ArrayExpression":
          for (const one of node.elements as (Node | null)[]) read(one, lead);
          return;
        case "CallExpression":
          return read(((node.callee as Node).object as Node | undefined) ?? null, lead);
        case "Identifier":
          for (const one of constants.get(node.name as string) ?? []) read(one, lead);
      }
    };
    read(value, "");
    return { names, prefixes, whole };
  };
  return { file, elements, classes, strings, counted, imports, declares, fragments, constants };
}

/** Attributes a page never draws as text beside the thing. */
const UNSEEN = /^(aria-.*|data-.*|label|about|done|name|key)$/;

/** Each text the elements of `source` show: between their tags, and given to a component. A constant is read in `source`, then in `words`. */
export function shownIn({ elements, fragments, constants }: Source, words?: Source): { text: string; line: number }[] {
  const texts: { text: string; line: number }[] = [];
  const given = (name: string) => constants.get(name) ?? words?.constants.get(name) ?? [];
  const read = (node: Node | null | undefined, line: number, seen: Node[] = []) => {
    if (!node || seen.includes(node)) return;
    const on = (next: unknown) => read(next as Node | null, line, [...seen, node]);
    switch (node.type) {
      case "JSXText":
      case "Literal":
        if (typeof node.value === "string") texts.push({ text: node.value.replace(/\s+/g, " ").trim(), line });
        return;
      case "JSXExpressionContainer":
      case "ParenthesizedExpression":
      case "TSAsExpression":
        return on(node.expression);
      case "ConditionalExpression":
        on(node.consequent);
        return on(node.alternate);
      case "LogicalExpression":
        if (node.operator !== "&&") on(node.left);
        return on(node.right);
      case "ObjectExpression":
        return (node.properties as Node[]).forEach((one) => on(one.value));
      case "Identifier":
        return given(node.name as string).forEach(on);
      case "MemberExpression": {
        const key = (node.property as { name?: string }).name;
        for (const one of given((node.object as { name?: string }).name ?? "")) {
          const held = one.type === "TSAsExpression" || one.type === "TSSatisfiesExpression" ? (one.expression as Node) : one;
          const property = !node.computed && held.type === "ObjectExpression" ? (held.properties as Node[]).find((each) => (each.key as { name?: string } | undefined)?.name === key) : undefined;
          on(property ? property.value : node.computed ? held : undefined);
        }
      }
    }
  };
  for (const { children, line } of [...elements, ...fragments]) for (const child of children) read(child, line);
  for (const { name, attributes, line } of elements) if (/^[A-Z]/.test(name)) for (const [attribute, value] of attributes) if (!UNSEEN.test(attribute)) read(value, line);
  return texts;
}

/** The rows of the table under `heading`, each cell as written; a cell's backticked names: `names`. */
export function docTable(doc: string, heading: string): string[][] {
  const section = doc.split(new RegExp(`^#{2,3} ${heading}$`, "m"))[1]?.split(/^#{2,3} /m)[0];
  if (section === undefined) throw new Error(`docs/design-language.md has no "${heading}"`);
  return [...section.matchAll(/^\|(.+)\|$/gm)].map(([, row]) => row.split("|").map((cell) => cell.trim())).slice(2);
}

export const names = (cell: string) => [...cell.matchAll(/`([^`]+)`/g)].map((match) => match[1]);

export const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
