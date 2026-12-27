// design-check: the rules of docs/design-language.md that the source files prove.
import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { HINTS } from "../src/hints.ts";
import { ROW_STYLES } from "../src/row-styles.ts";
import { type Node, type Rule, type Source, classesIn, compounds, docTable, names, read, rulesOf, type Element, shownIn, sourceOf, spelled, splitTop, subject, tagOf } from "./design-rules.ts";

/** Rule 42: each top-level name homed on two pages, with the reason a person using them would give. */
const SPLITS: Record<string, string> = {};

function splitNames(homes: Record<string, { settings: string[] }>): Record<string, string[]> {
  const pages = new Map<string, Set<string>>();
  for (const [page, home] of Object.entries(homes)) {
    for (const prefix of home.settings) {
      const name = prefix.split(".")[0];
      pages.set(name, (pages.get(name) ?? new Set()).add(page));
    }
  }
  return Object.fromEntries([...pages].filter(([, on]) => on.size > 1).map(([name, on]) => [name, [...on].sort()]));
}

test("design-check: rule 42, the settings of one top-level name sit on one page unless SPLITS gives the reason", () => {
  assert.deepEqual(splitNames({ metadata: { settings: ["tmdb"] }, advanced: { settings: ["tmdb.rate_limit", "server"] } }), { tmdb: ["advanced", "metadata"] });
  const homes = JSON.parse(readFileSync(new URL("../src/settings-homes.json", import.meta.url), "utf8")) as Record<string, { settings: string[] }>;
  assert.deepEqual(Object.keys(splitNames(homes)).sort(), Object.keys(SPLITS).sort(), "docs/design-language.md rule 42");
});

/** Tokens: a new look is a new token in style.css's theme block, or it is an existing token. */
const TOKEN_EXCEPTIONS: { file: string; pattern: RegExp; reason: string }[] = [];

/** The theme block's text, and the lines of the rest with their numbers. */
function cssOutsideTheme(css: string): { theme: string; lines: [number, string][] } {
  const start = css.indexOf(":root {");
  const end = start < 0 ? 0 : css.indexOf("\n}\n", start) + 3;
  const theme = css.slice(Math.max(start, 0), end);
  const blank = css.slice(0, Math.max(start, 0)) + theme.replace(/[^\n]/g, " ") + css.slice(end);
  const stripped = blank.replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\n]/g, " "));
  return { theme, lines: stripped.split("\n").map((line, index): [number, string] => [index + 1, line]) };
}

const RAW_COLOR = /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(|(?<![\w-])(?:white|black|red|green|blue|gray|grey|silver|beige)(?![\w-])/;

/** Beige (`--selected`, `--beam`) fills a selected row, button or menu item; text over it may mix in `--selected-ink`. */
const BEIGE_TEXT = /^(color|-webkit-text-fill-color|caret-color|text-decoration|text-decoration-color|text-shadow)$/;

function cssViolations(css: string): string[] {
  const found: string[] = [];
  for (const [n, line] of cssOutsideTheme(css).lines) {
    const declaration = /^\s*([\w-]+)\s*:\s*(.*)$/.exec(line);
    if (RAW_COLOR.test(line) && !/^\s*@|url\(/.test(line)) found.push(`${n}: color: ${line.trim()}`);
    if (!declaration) continue;
    const [, property, value] = declaration;
    if ((property === "font-size" && /\d(px|rem|em)\b/.test(value) && !value.includes("var(")) || (property === "font" && /\b\d+(\.\d+)?(px|rem)\b(?!\))/.test(value.split("/")[0] ?? ""))) found.push(`${n}: font size: ${line.trim()}`);
    if (property === "border-radius" && !value.replace(/;\s*$/, "").trim().split(/\s+/).every((part) => part === "0" || /^var\(--radius[\w-]*\)$/.test(part))) found.push(`${n}: radius: ${line.trim()}`);
    if (BEIGE_TEXT.test(property) && /var\(--(selected|beam)\)/.test(value) && !value.includes("var(--selected-ink)")) found.push(`${n}: beige text: ${line.trim()}`);
    if (property === "z-index" && !/^(0|var\(--layer-[\w-]+\)|calc\(var\(--layer-[\w-]+\) [+-] \d\))\s*;?$/.test(value.trim())) found.push(`${n}: z-index: ${line.trim()}`);
  }
  return found;
}

/** A `style={{ … }}` that sets a color, or a literal size, in a component. */
function inlineViolations(source: string): string[] {
  const found: string[] = [];
  for (const match of source.matchAll(/style=\{\{([^}]*)\}\}/g)) {
    const body = match[1];
    const n = source.slice(0, match.index).split("\n").length;
    if (/\b(color|background\w*|border\w*|fill|stroke|font\w*|padding\w*|margin\w*|gap)\s*:/.test(body) || /:\s*("|')?-?\d+(\.\d+)?(px|rem|em)?\1\s*(,|$)/.test(body)) found.push(`${n}: ${match[0]}`);
  }
  return found;
}

/** Styles: text takes a type style and a tone (docs/design-language.md, Styles); only the Styles block sets face, size and tracking. */
const TONES = /^(var\(--(ink|dim|faint|error|pending|result|bad|attention|success|accent|selected-ink|recommended-ink)\)|inherit|transparent|currentColor|Canvas|CanvasText)( !important)?;$/;

function styleViolations(css: string): string[] {
  const found: string[] = [];
  const lines = cssOutsideTheme(css).lines;
  const raw = css.split("\n");
  const start = raw.findIndex((line) => line.startsWith("/* ---- Styles"));
  const end = raw.findIndex((line, index) => index > start && line.startsWith("/* ---- "));
  let depth = 0;
  let at = "";
  for (const [index, [n, line]] of lines.entries()) {
    if (depth === 0) at = /^@(media|container)/.test(line) ? "query" : /^@font-face/.test(line) ? "face" : "";
    depth += (line.match(/\{/g) ?? []).length - (line.match(/\}/g) ?? []).length;
    const declaration = /^\s*([\w-]+)\s*:\s*(.*)$/.exec(line);
    if (!declaration || at === "face" || (index > start && index < end)) continue;
    const [, property, value] = declaration;
    const v = value.trim();
    if (/^(font|font-family|letter-spacing)$/.test(property) && v !== "inherit;") found.push(`${n}: type: ${line.trim()}`);
    if (property === "font-size" && !/^(inherit|0);$/.test(v) && !(at === "query" && /^var\(--type-[\w-]+\);$/.test(v))) found.push(`${n}: type: ${line.trim()}`);
    if (property === "font-weight" && !/^(400|500|600|inherit);$/.test(v)) found.push(`${n}: weight: ${line.trim()}`);
    if (property === "color" && !TONES.test(v)) found.push(`${n}: tone: ${line.trim()}`);
  }
  return found;
}

const allowed = (file: string, line: string) => TOKEN_EXCEPTIONS.some((entry) => entry.file === file && entry.pattern.test(line));

test("design-check: tokens, the lint finds a raw color, size, radius, layer or beige text", () => {
  const css = ":root {\n  --a: #fff;\n}\n.x {\n  color: #fff;\n  background: rgb(0 0 0 / 0.5);\n  font-size: 13px;\n  border-radius: 3px;\n  z-index: 4;\n  color: var(--beam);\n}\n.y {\n  color: var(--a);\n  border-radius: var(--radius-s);\n  z-index: calc(var(--layer-raised) + 2);\n  background: var(--selected);\n  color: color-mix(in srgb, var(--selected-ink) 70%, var(--selected));\n}\n";
  assert.equal(cssViolations(css).length, 6);
  assert.deepEqual(inlineViolations(`<i style={{ left: pct(x) }} /><b style={{ color: "red" }} /><u style={{ width: 12 }} />`).length, 2);
});

test("design-check: tokens, style.css and every component use only theme tokens", () => {
  const found = ["style.css", "library/library.css"].flatMap((file) => cssViolations(read(`src/${file}`)).filter((line) => !allowed(file, line)).map((line) => `${file}:${line}`));
  for (const file of globSync("src/**/*.tsx", { cwd: new URL("..", import.meta.url) })) {
    const source = readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
    found.push(...inlineViolations(source).filter((line) => !allowed(file, line)).map((line) => `${file}:${line}`));
  }
  assert.deepEqual(found, [], "docs/design-language.md, Tokens");
});

test("design-check: styles, the lint finds a face, size, tracking, weight or tone of a rule's own", () => {
  const css = ":root {\n  --a: #fff;\n}\n/* ---- Styles */\n.type-x,\n.a {\n  font-family: var(--text);\n  font-size: var(--type-s);\n}\n/* ---- Controls */\n.b {\n  font-size: var(--type-s);\n  font: 500 var(--type-m) var(--text);\n  letter-spacing: 0.02em;\n  font-weight: 700;\n  color: var(--black);\n}\n.c {\n  font: inherit;\n  font-size: 0;\n  font-weight: 600;\n  color: var(--dim);\n}\n@media (max-width: 40rem) {\n  .d {\n    font-size: var(--type-s);\n  }\n}\n";
  assert.equal(styleViolations(css).length, 5);
});

test("design-check: styles, style.css takes every text look from the Styles block", () => {
  assert.deepEqual(styleViolations(read("src/style.css")), [], "docs/design-language.md, Styles");
});

test("design-check: tokens, the Organizer's ROW is --row-height-dense", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const organizer = readFileSync(new URL("../src/pages/Organizer.tsx", import.meta.url), "utf8");
  assert.equal(`${/^const ROW = (\d+);/m.exec(organizer)?.[1]}px`, /--row-height-dense: (\d+px);/.exec(css)?.[1]);
});

test("design-check: tokens, every theme sets the same colors, and the theme block none of them", () => {
  const themes = JSON.parse(readFileSync(new URL("../src/themes.json", import.meta.url), "utf8")) as { name: string; tokens: Record<string, string> }[];
  const keys = Object.keys(themes[0].tokens).sort();
  for (const theme of themes) assert.deepEqual(Object.keys(theme.tokens).sort(), keys, theme.name);
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const theme = new Set([...cssOutsideTheme(css).theme.matchAll(/--([\w-]+):/g)].map((match) => match[1]));
  assert.deepEqual(keys.filter((key) => theme.has(key)), []);
});

/** The whole UI, read once. */
const FILES = globSync("src/**/*.tsx", { cwd: new URL("..", import.meta.url) }).sort();
const SOURCES = FILES.map((file) => sourceOf(file, read(file)));
const STYLES = ["src/style.css", "src/library/library.css"].map((file) => ({ file, rules: rulesOf(read(file)) }));
const DOC = readFileSync(new URL("../../docs/design-language.md", import.meta.url), "utf8");

/** `where` is what an exception names; `left` adds how many it covers, `src/a.tsx (2)`, so an exception never lets one more in. */
type Found = { check: string; where: string; at: string; say: string };

/** What `found` leaves once the doc's Exceptions are taken out, and each exception no longer needed. */
function left(checks: string[], every: Found[], exceptions: string[][]): string[] {
  const counts = new Map<string, number>();
  for (const { check, where } of every) counts.set(`${check} ${where}`, (counts.get(`${check} ${where}`) ?? 0) + 1);
  const found = every.map((one) => {
    const count = counts.get(`${one.check} ${one.where}`) ?? 1;
    return count === 1 ? one : { ...one, where: `${one.where} (${count})` };
  });
  const listed = exceptions.map(([check, where, why]) => ({ check: names(check)[0], where: names(where), why }));
  const used = new Set<string>();
  const kept = found.filter(({ check, where }) => {
    const entry = listed.find((one) => one.check === check && one.why && one.where.includes(where));
    if (entry) used.add(`${check} ${where}`);
    return !entry;
  });
  const stale = listed.filter((entry) => checks.includes(entry.check)).flatMap(({ check, where }) => where.filter((one) => !used.has(`${check} ${one}`)).map((one) => `docs/design-language.md, Exceptions: \`${check}\` \`${one}\` is needed no more, remove it`));
  return [...kept.map(({ at, where, say }) => `${at}: ${where}: ${say}`), ...stale];
}

function holds(checks: string[], found: Found[]) {
  const problems = left(checks, found, docTable(DOC, "Exceptions"));
  assert.equal(problems.length, 0, `\n${problems.join("\n")}\ndocs/design-language.md, "Adding a look", says how a new one gets in.\n`);
}

const forced = (rule: Rule) => rule.at.some((at) => at.includes("forced-colors"));
const outside = (rules: Rule[]) => rules.filter((rule) => rule.selectors[0] !== ":root" && !rule.selectors[0].startsWith("@") && !forced(rule));

// ---- Rows

const ROW_LIST = Object.keys(ROW_STYLES).map((name) => `\`${name}\``).join(" ");

/** `<tr>` outside table-row.tsx, a grid row drawn by hand, and a row style that dodges its type. */
function rowFaults({ file, elements, classes }: Source): Found[] {
  if (file === "src/table-row.tsx") return [];
  return elements.flatMap(({ name, line, attributes }) => {
    const fault = (where: string, say: string) => [{ check: "row", where, at: `${file}:${line}`, say }];
    if (name === "tr") return fault("<tr>", `rule 63: draw it with TableRow (table-row.tsx) and one rowStyle: ${ROW_LIST}`);
    const given = classes(attributes.get("className")).names;
    for (const grid of ["organizer-row", "compare-row"]) if (given.has(grid)) return fault(`.${grid}`, "rule 63: draw it with GridRow (table-row.tsx) and one rowStyle");
    if (name !== "TableRow" && name !== "GridRow") return [];
    const { whole, prefixes } = classes(attributes.get("rowStyle"));
    const wrong = [...whole, ...prefixes].filter((one) => !Object.hasOwn(ROW_STYLES, one));
    if (wrong.length > 0) return fault(wrong.join(" "), `rule 63: not a row style; use one of ${ROW_LIST}`);
    if (JSON.stringify(attributes.get("rowStyle") ?? null).includes('"TSAsExpression"')) return fault("rowStyle", "rule 63: no cast; its type is the list of row styles");
    return [];
  });
}

/** A look given to `tr` that is no row style: `tr.owned`, `tr[data-owned]`. */
function rowLookFaults(file: string, rules: Rule[]): Found[] {
  return outside(rules).flatMap((rule) =>
    rule.selectors.flatMap(spelled).flatMap((selector) =>
      compounds(selector)
        .filter((compound) => tagOf(compound) === "tr" || /\.(organizer|compare)-row(?![\w-])/.test(compound))
        .flatMap((compound) => {
          const states = [...classesIn(compound).filter((one) => !/^(organizer|compare)-row$/.test(one) && !Object.hasOwn(ROW_STYLES, one)).map((one) => `.${one}`), ...(compound.match(/\[[^\]]*\]/g) ?? [])];
          return states.length === 0 || !paints(rule) ? [] : [{ check: "row", where: `${compound.replace(/:[\w-]+(\([^)]*\))?/g, "")}`, at: `${file}:${rule.line}`, say: `rule 63: a row's look is one of ${ROW_LIST}` }];
        }),
    ),
  );
}

test("design-check: rule 63, every table row has one style from the list", () => {
  const caught = (jsx: string) => rowFaults(sourceOf("src/x.tsx", `const look = a ? "current" : "owned"; const x = ${jsx};`)).length;
  for (const bad of ["<tr />", `<tr className="plain" />`, `<TableRow rowStyle="owned" />`, `<TableRow rowStyle={a ? "plain" : "current plain"} />`, "<TableRow rowStyle={look} />", "<TableRow rowStyle={given as RowStyle} />", "<TableRow rowStyle={`row-${a}`} />", `<div className="organizer-row current" />`]) assert.equal(caught(bad), 1, bad);
  for (const good of [`<TableRow rowStyle="plain" />`, `<TableRow rowStyle={a ? "current" : "off"} key={b} />`]) assert.equal(caught(good), 0, good);
  assert.equal(rowLookFaults("x.css", rulesOf("table > tbody > tr:is(.current, .owned) { color: var(--ink); }")).length, 1);
  assert.equal(rowLookFaults("x.css", rulesOf("tr:not(.owned):hover > td, tr.current .tag { color: var(--ink); }")).length, 0);
  holds(["row"], [...SOURCES.flatMap(rowFaults), ...STYLES.flatMap(({ file, rules }) => rowLookFaults(file, rules))]);
});

test("design-check: rule 63, the doc's Row styles are row-styles.ts's", () => {
  const listed = docTable(DOC, "Row styles").map(([name, use]) => [names(name)[0], use]);
  const want = Object.entries(ROW_STYLES);
  assert.deepEqual(listed, want, `docs/design-language.md, Row styles, should read:\n${want.map(([name, use]) => `| \`${name}\` | ${use} |`).join("\n")}\n`);
});

// ---- Looks: a state's class, a loud fill, a table's own look, a mixed color, a property outside the theme

const PAINT = /^(color|background(-color|-image)?|border((-(top|right|bottom|left|block|inline)(-(start|end))?)?(-color)?)?|box-shadow|outline(-color)?|fill|stroke|text-decoration(-color)?|opacity|filter|--(row-paint|org-over|org-tint|kind))$/;
const paints = (rule: Rule) => rule.declarations.some(({ property, value }) => PAINT.test(property) && !/^(0|none|inherit)$/.test(value));

/** Each state that changes a look, by the thing it is on: `button` and `primary`, `.tag` and `edited`. */
function statesOf(rules: Rule[]): Map<string, { host: string; state: string; line: number }> {
  const found = new Map<string, { host: string; state: string; line: number }>();
  for (const rule of outside(rules).filter(paints)) {
    for (const compound of rule.selectors.flatMap(spelled).flatMap(compounds)) {
      const tag = tagOf(compound);
      const [first, ...rest] = classesIn(compound);
      if (first === undefined || tag === "tr" || first === "organizer-row" || first === "compare-row") continue;
      const host = tag ?? `.${first}`;
      for (const state of tag ? [first, ...rest] : rest) found.set(`${host} ${state}`, { host, state, line: rule.line });
    }
  }
  return found;
}

test("design-check: rule 64, a state's class is in the doc's States", () => {
  assert.deepEqual([...statesOf(rulesOf(".tag:is(.held, .new):hover > b, button.big { color: red; } .a.wide { width: 0; }")).keys()], [".tag held", ".tag new", "button big"]);
  const listed = new Set(docTable(DOC, "States").flatMap(([on, states]) => names(on).flatMap((host) => names(states).map((state) => `${host} ${state}`))));
  const used = statesOf(STYLES[0].rules);
  const problems = [
    ...[...used].filter(([key]) => !listed.has(key)).map(([, { host, state, line }]) => `src/style.css:${line}: rule 64: \`${state}\` is a new look on \`${host}\`. Use a state the doc lists for it, or a tone (.tone-*)`),
    ...[...listed].filter((key) => !used.has(key)).map((key) => `docs/design-language.md, States: \`${key}\` is in no style, remove it`),
  ];
  assert.equal(problems.length, 0, `\n${problems.join("\n")}\ndocs/design-language.md, "Adding a look", says how a new one gets in.\n`);
});

/** The fills that say something; a surface (`--panel`, `--raised`) says nothing. */
const LOUD = /var\(--(selected|recommended|red|error|ink|white|beam|attention|success|pending|finding|accent|bad|result)\)|gradient\(/;

function fillsOf(rules: Rule[]): { fill: string; on: string; ink?: string; line: number }[] {
  return outside(rules).flatMap((rule) => {
    const ink = rule.declarations.find(({ property }) => property === "color")?.value;
    return rule.declarations.flatMap(({ property, value, line }) => {
      const loud = /^(background(-color|-image)?|--(row-paint|org-over|org-tint))$/.test(property) ? LOUD.exec(value) : null;
      if (!loud) return [];
      return [...new Set(rule.selectors.flatMap(spelled).map(subject))].map((on) => ({ fill: loud[1] ? `--${loud[1]}` : "gradient", on, ink, line }));
    });
  });
}

test("design-check: rule 65, a loud fill is in the doc's Fills, with its text color", () => {
  const listed = docTable(DOC, "Fills").map(([fill, ink, on]) => ({ fill: names(fill)[0], ink: names(ink), on: names(on) }));
  const seen = new Set<string>();
  const problems = fillsOf(STYLES[0].rules).flatMap(({ fill, on, ink, line }) => {
    const entry = listed.find((one) => one.fill === fill);
    seen.add(`${fill} ${on}`);
    if (!entry?.on.includes(on)) return [`src/style.css:${line}: rule 65: \`${on}\` is filled \`${fill}\`. A held or picked thing is a \`current\` row or a \`.on\` button, a recommended one a \`recommended\` row; the doc's Fills lists the rest`];
    const token = /^var\((--[\w-]+)\)$/.exec(ink ?? "")?.[1];
    return ink && ink !== "inherit" && !(token && entry.ink.includes(token)) ? [`src/style.css:${line}: rule 65: \`${on}\` writes \`${ink}\` on \`${fill}\`; its text is ${entry.ink.map((one) => `\`${one}\``).join(" or ") || "none"}`] : [];
  });
  for (const { fill, on } of listed) for (const one of on) if (!seen.has(`${fill} ${one}`)) problems.push(`docs/design-language.md, Fills: \`${one}\` is not filled \`${fill}\`, remove it`);
  assert.equal(problems.length, 0, `\n${problems.join("\n")}\n`);
});

/** The names CSS gives a color, but those that are also a word a value holds. */
const NAMED = /(?<![\w-])(aqua|aquamarine|azure|beige|bisque|black|blue|brown|chocolate|coral|crimson|cyan|fuchsia|gold|goldenrod|gray|grey|green|indigo|ivory|khaki|lavender|lime|linen|magenta|maroon|navy|olive|orange|orchid|pink|plum|purple|red|salmon|sienna|silver|snow|tan|teal|thistle|tomato|turquoise|violet|wheat|white|yellow|(?:light|dark|medium|deep|dim|pale|hot|midnight|slate|steel|royal|sky|rosy|saddle|sandy|sea|spring|forest|lawn|dodger|corn|cadet|alice|antique|blanched|burly|fire|floral|ghost|honey|indian|lemon|misty|moccasin|navajo|old|papaya|peach|peru|powder|rebecca|white|yellow)[a-z]*(?:blue|green|red|gray|grey|white|yellow|pink|orange|purple|violet|cyan|salmon|coral|brown|wood|silk|rose|dew|lace|smoke|puff|whip|chiffon|almond|cream|brick|orchid|turquoise|khaki|goldenrod|magenta|seagreen))(?![\w-]|\()/i;

/** The table a selector is about: `.seasons`, `.tuner-levels`. */
const tableOf = (selector: string) => `.${compounds(selector).flatMap(classesIn).find((one) => !Object.hasOwn(ROW_STYLES, one)) ?? "table"}`;

/** The Tables block: the one place a table's frame, head and rows are painted. */
const TABLES = /\/\* ---- Tables[\s\S]*?(?=\n\/\* ---- )/;

function lookFaults(file: string, css: string, tableClasses: Set<string>): Found[] {
  const rules = rulesOf(css);
  const block = TABLES.exec(css);
  const from = block ? css.slice(0, block.index).split("\n").length : 0;
  const to = block ? from + block[0].split("\n").length : 0;
  const locals = new Set(docTable(DOC, "Local properties").flatMap(([name]) => names(name)));
  return outside(rules).flatMap((rule) =>
    rule.declarations.flatMap(({ property, value, line }) => {
      const selectors = rule.selectors.flatMap(spelled);
      const on = [...new Set(selectors.map(subject))].join(", ");
      const fault = (check: string, say: string, where = on) => [{ check, where, at: `${file}:${line}`, say }];
      if (NAMED.test(value.replace(/url\([^)]*\)|"[^"]*"|var\([^)]*\)/g, "")) && !/^(grid|animation|transition|content|font|counter|will)/.test(property)) return fault("color", `rule 53: \`${value}\`; use a color token`);
      if (/%23[0-9a-f]{3,8}\b/i.test(value)) return fault("color", "rule 53: a color inside a picture; make it an icon token beside --chevron");
      if (/color-mix\(/.test(value)) return fault("color", "rule 53: a mix is a new color; name it in the theme block and in Tokens");
      if (/^(filter|backdrop-filter|mix-blend-mode)$/.test(property) && value !== "none") return fault("effect", `rule 53: \`${property}\` makes colors no token names`);
      // A ring or an edge has no blur; whatever has one is a shadow token.
      if (/^(box|text)-shadow$/.test(property) && !splitTop(value, ",").every((one) => /^(none|inherit|var\(--shadow-[\w-]+\))( !important)?$/.test(one) || /^(inset )?-?\d+(px)? -?\d+(px)? 0( \d+px)? var\(--[\w-]+\)$/.test(one))) return fault("shadow", "rule 53: use --shadow-float, --shadow-dialog or --shadow-pressed; a ring or an edge has no blur");
      if (property.startsWith("--") && !locals.has(property)) return fault("property", `rule 53: \`${property}\` is new; put a value every page reads in the theme block, or list it under Local properties`, property);
      if (/^(border(-(top|right|bottom|left))?(-(color|width|style|radius))?|border-(top|bottom)-(left|right)-radius|background(-color|-image)?|box-shadow|--row-paint)$/.test(property) && !(line >= from && line < to)) {
        const own = selectors.filter((selector) => {
          const last = subject(selector);
          if (last.includes("::")) return false;
          return /^(table|thead|tbody|tr|td|th)$/.test(tagOf(last) ?? "") || (tagOf(last) === undefined && tableClasses.has(classesIn(last)[0]));
        });
        if (own.length > 0) return fault("table", `rule 51: a table has one look, set in the Tables block; take a row style, or drop \`${property}\``, tableOf(own[0]));
      }
      return [];
    }),
  );
}

const tableClasses = () => new Set(SOURCES.flatMap(({ elements, classes }) => elements.filter(({ name }) => /^(table|ColumnTable|td|th|Th)$/.test(name)).flatMap(({ attributes }) => [...classes(attributes.get("className")).names])));

test("design-check: rules 51 and 53, a color, a mix, a shadow, a property or a table look of a page's own fails", () => {
  const of = (css: string, classes: string[] = []) => lookFaults("x.css", css, new Set(classes)).map(({ check }) => check);
  assert.deepEqual(of(".a { border-color: tomato; background: color-mix(in srgb, var(--ink) 4%, transparent); }"), ["color", "color"]);
  assert.deepEqual(of(".a { box-shadow: 0 2px 8px var(--black); --mine: 4px; filter: invert(1); }"), ["shadow", "property", "effect"]);
  assert.deepEqual(of(".picks { border: 0; } .x td { background: var(--raised); }", ["picks"]), ["table", "table"]);
  assert.deepEqual(of('.a { box-shadow: inset 2px 0 0 var(--red), 0 0 0 1px var(--line); white-space: nowrap; font-family: "Tan"; background: var(--red); }'), []);
  holds(["color", "effect", "shadow", "property", "table"], STYLES.flatMap(({ file }) => lookFaults(file, read(file), tableClasses())));
});

test("design-check: rule 53, every token is in the doc's Tokens, and every token there exists", () => {
  const css = read("src/style.css");
  const theme = rulesOf(css).find((rule) => rule.selectors[0] === ":root");
  const colors = Object.keys((JSON.parse(read("src/themes.json")) as { tokens: Record<string, string> }[])[0].tokens).map((name) => `--${name}`);
  const have = new Set([...colors, ...(theme?.declarations ?? []).map(({ property }) => property).filter((property) => property.startsWith("--"))]);
  const listed = new Set(docTable(DOC, "Tokens").flatMap((cells) => cells.flatMap(names)).flatMap((name) => (name.startsWith("--") ? [name] : [])));
  for (const step of [...have]) if (/^--space-\d+$/.test(step) && listed.has("--space-1")) listed.add(step);
  assert.deepEqual({ "in the theme, not in the doc's Tokens": [...have].filter((name) => !listed.has(name)), "in the doc's Tokens, not in the theme": [...listed].filter((name) => !have.has(name)) }, { "in the theme, not in the doc's Tokens": [], "in the doc's Tokens, not in the theme": [] });
});

test("design-check: rule 53, a stylesheet of its own is none of ours", () => {
  assert.deepEqual(globSync("src/**/*.css", { cwd: new URL("..", import.meta.url) }).sort(), ["src/drawings.css", "src/library/library.css", "src/style.css"], "styles go in style.css");
});

test("design-check: every class a component gives is in a stylesheet", () => {
  const defined = new Set([...STYLES.flatMap(({ rules }) => rules), ...rulesOf(read("src/drawings.css"))].flatMap((rule) => rule.selectors.flatMap((selector) => classesIn(selector))));
  const missing = ({ file, elements, classes }: Source) =>
    elements.flatMap(({ attributes, line }) => {
      const given = classes(attributes.get("className"));
      const absent = [...[...given.names].filter((name) => !defined.has(name)), ...[...given.prefixes].filter((start) => ![...defined].some((name) => name.startsWith(start)))];
      return absent.map((name) => `${file}:${line}: \`${name}\` has no style. Use a class of docs/components.md, or drop it`);
    });
  assert.equal(missing(sourceOf("x.tsx", 'const x = <i className={`no-such ${a === "b" ? "muted" : "nor-this"}`} />;')).length, 2);
  const problems = SOURCES.flatMap(missing);
  assert.equal(problems.length, 0, `\n${problems.join("\n")}\n`);
});

// ---- Rules a component's source shows

/** The Settings pages, which never lead to a one-time setup (rule 4). */
const SETTINGS = /^src\/pages\/(Account|Adapter\w*|Compare\w*|Schedules|Secrets|Settings\w*|Tracker\w*|Tuner)\.tsx$/;

/** A class one component draws, and the file that may. */
const DRAWN: Record<string, { by: string; use: string }> = {
  "bin-button": { by: "src/bin.tsx", use: "rule 10: BinButton (bin.tsx)" },
  "help-mark": { by: "src/help.tsx", use: "rule 8: Help (help.tsx)" },
  tooltip: { by: "src/help.tsx", use: "rule 8: Help (help.tsx)" },
  switch: { by: "src/checkbox.tsx", use: "rule 6: Checkbox (checkbox.tsx)" },
  tick: { by: "src/checkbox.tsx", use: "rule 6: Checkbox (checkbox.tsx)" },
  "reset-button": { by: "src/icons.tsx", use: "rule 46: ResetIconButton (icons.tsx)" },
  dialog: { by: "src/modal.tsx", use: "Modal (modal.tsx)" },
  "save-bar": { by: "src/fields.tsx", use: "rule 57: SaveBar (fields.tsx)" },
  "field-error": { by: "src/fields.tsx", use: "rule 60: FieldError (fields.tsx)" },
};

/** The shared components that draw what every other file takes from them. */
const OWN = {
  button: ["src/button.tsx", "src/form-hold.tsx", "src/save-cancel.tsx"],
  h1: ["src/page-head.tsx"],
  password: ["src/secret-box.tsx"],
};

/** The words an element's own text says, tags and values left out. */
const saidIn = (children: Node[]) => children.flatMap((child) => (child.type === "JSXText" ? [child.value as string] : child.type === "JSXExpressionContainer" && (child.expression as Node).type === "Literal" ? [String((child.expression as Node).value)] : [])).join(" ").replace(/\s+/g, " ").trim();

const literal = (value: Node | null | undefined) => (value?.type === "Literal" && typeof value.value === "string" ? value.value : undefined);

function sourceFaults(source: Source): Found[] {
  const { file, elements, classes, strings, imports } = source;
  const found: Found[] = [];
  const add = (check: string, line: number, say: string, where = file) => found.push({ check, where, at: `${file}:${line}`, say });
  if (SETTINGS.test(file) && imports.some((from) => /(^|\/)onboarding$/i.test(from))) add("setup", 1, "rule 4: Settings never leads to a one-time setup");
  for (const { text, line } of strings) if (/^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$|^(?:rgb|hsl|oklch|oklab)a?\(/i.test(text.trim()) || /\bcolor-mix\(/.test(text)) add("color", line, `rule 53: \`${text.trim()}\` in a component; use a class with a color token`);
  for (const { name, attributes, children, line } of elements) {
    if ((attributes.has("popover") && literal(attributes.get("role")) !== "listbox") || /"value":"fixed"/.test(JSON.stringify(attributes.get("style") ?? null))) add("popover", line, POPUP);
    const given = classes(attributes.get("className")).names;
    for (const paint of ["fill", "stroke", "color", "stopColor", "bgcolor"]) {
      const value = /^[a-z]/.test(name) ? literal(attributes.get(paint)) : undefined;
      if (value !== undefined && !/^(none|currentColor|var\(--[\w-]+\))$/.test(value)) add("color", line, `rule 53: ${paint}="${value}"; use currentColor or a token`);
    }
    for (const [drawn, { by, use }] of Object.entries(DRAWN)) if (given.has(drawn) && file !== by) add("drawn", line, `\`${drawn}\` is drawn by one component, ${use}`);
    if (name === "button") {
      if ((given.has("primary") || given.has("danger")) && !OWN.button.includes(file)) add("button", line, "use ButtonPrimary (button.tsx), SubmitButton (form-hold.tsx), SaveButton (save-cancel.tsx) or ConfirmDialog (confirm.tsx)");
    }
    if (/^(button|ButtonLink)$/.test(name)) {
      const said = saidIn(children);
      const known = children.every((child) => child.type === "JSXText" || (child.type === "JSXExpressionContainer" && (child.expression as Node).type === "Literal"));
      if (known && said && !/\p{L}/u.test(said)) add("word", line, `rule 36: a button is a word, not \`${said}\``);
      if (said === "Reset") add("word", line, "rule 46: a Reset is ResetIconButton (icons.tsx)");
    }
    if (name === "ButtonDanger" && file !== "src/confirm.tsx") add("confirm", line, "rule 59: a red button stands only in ConfirmDialog; give the button that opens it a `confirm` (button.tsx)");
    if (/^(button|ButtonPrimary|ButtonSecondary)$/.test(name) && /^(Save|Apply)$/.test(saidIn(children))) add("save", line, "rule 57: use SaveButton (save-cancel.tsx), which says how the request goes");
    if (name === "details") add("fold", line, "rule 3: no section collapses");
    if (name === "h1" && !OWN.h1.includes(file)) add("heading", line, "rule 1: a page's name is PageHead's (page-head.tsx)");
    if (name === "form" && !/enterStays|formKeys/.test(JSON.stringify(attributes.get("onKeyDown") ?? null))) add("enter", line, "rule 62: Enter never saves a form; give it onKeyDown={enterStays} (modal.tsx)");
    if (file !== "src/checkbox.tsx" && /^(switch|checkbox)$/.test(literal(attributes.get("role")) ?? "")) add("input", line, "rule 6: on or off is a Checkbox (checkbox.tsx)");
    if (name === "input") {
      const type = literal(attributes.get("type"));
      const instead = { checkbox: "rule 6: on or off is a Checkbox (checkbox.tsx)", radio: "rule 6: a choice is Segmented (segmented.tsx) or a select", number: "rule 43: a number is UnitInput (fields.tsx)", range: "rule 6: a number is an input with its unit after it", color: "rule 53: colors come from the theme", password: "rule 19: a Secret is SecretBox (secret-box.tsx)" }[type ?? ""];
      if (instead && !(type === "password" && OWN.password.includes(file))) add("input", line, instead);
      const placeholder = literal(attributes.get("placeholder")) ?? "";
      if (/\d\s*(%|[TGMK]i?B(\/[hs])?|d|h|m|s|days?|hrs?|mins?|secs?)\b/.test(placeholder)) add("unit", line, `rule 43: "${placeholder}"; the unit stands after the field`);
    }
    for (const [at, child] of children.entries()) {
      if (at > 0 && children[at - 1].type === "JSXExpressionContainer" && child.type === "JSXText" && /^(d|h|m|s|w|hr|min|sec)\b/.test(child.value as string)) add("unit", line, `rule 45: "${(child.value as string).trim()}"; write it with timeAmount (units.ts)`);
    }
  }
  return found;
}

/**
 * Rule 6: a `Checkbox` is a tick in a table row and a switch everywhere else. A component drawn in a row counts as the
 * row's (`Cell`, `OnTick`). One drawn in both takes `inRow`, given in a row and nowhere else.
 */
function checkboxFaults(sources: Source[]): string[] {
  const drawn = new Map<string, { source: Source; element: Element }[]>();
  for (const source of sources) for (const element of source.elements) drawn.set(element.name, [...(drawn.get(element.name) ?? []), { source, element }]);
  // A name two files declare is each file's own.
  const usesOf = (by: string, home: Source) => (drawn.get(by) ?? []).filter(({ source }) => source === home || !source.declares.has(by));
  const places = (element: Element, home: Source, seen: string[] = []): boolean[] => {
    if (element.inRow) return [true];
    // A dialog leaves the row it was opened from, and a setting is a row of its own.
    if (element.by === "" || element.by === "FieldEditor" || element.inside.includes("Modal")) return [false];
    const name = `${home.file} ${element.by}`;
    if (seen.includes(name)) return [];
    const uses = usesOf(element.by, home);
    return uses.length === 0 ? [false] : uses.flatMap((use) => places(use.element, use.source, [...seen, name]));
  };
  return (drawn.get("Checkbox") ?? []).flatMap(({ source, element }) => {
    const at = `${source.file}:${element.line}`;
    const type = element.attributes.get("type");
    const said = literal(type);
    if (said !== undefined) {
      const wrong = places(element, source).some((inRow) => inRow !== (said === "inside-table-row"));
      return wrong ? [`${at}: rule 6: in a table row a Checkbox is type="inside-table-row", everywhere else type="switch"`] : [];
    }
    if (!/"name":"inRow"/.test(JSON.stringify(type))) return [`${at}: rule 6: a Checkbox's type is written out, or read from \`inRow\``];
    return usesOf(element.by, source)
      .filter((use) => use.element.attributes.has("inRow") !== use.element.inRow)
      .map((use) => `${use.source.file}:${use.element.line}: rule 6: give ${element.by} \`inRow\` in a table row and nowhere else`);
  });
}

test("design-check: rule 6, on or off is a tick in a table row and a switch everywhere else", () => {
  const of = (code: string) => checkboxFaults([sourceOf("x.tsx", code)]).length;
  const tick = '<Checkbox type="inside-table-row" />';
  const flip = '<Checkbox type="switch" />';
  assert.equal(of(`const x = <><TableRow><td>${tick}</td></TableRow>${flip}</>;`), 0);
  assert.equal(of(`const x = <><TableRow><td>${flip}</td></TableRow>${tick}</>;`), 2);
  assert.equal(of(`const x = <TableRow rowStyle="more"><td>${flip}</td></TableRow>;`), 0, "what a row opens to is no row");
  assert.equal(of(`function Cell() { return ${flip}; } const x = <GridRow><Cell /></GridRow>;`), 1, "through the component that draws it");
  const both = 'function Input({ inRow }) { return <Checkbox type={inRow ? "inside-table-row" : "switch"} />; }';
  assert.equal(of(`${both} const x = <><TableRow><td><Input inRow /></td></TableRow><Input /></>;`), 0);
  assert.equal(of(`${both} const x = <TableRow><td><Input /></td></TableRow>;`), 1);
  const found = checkboxFaults(SOURCES);
  assert.equal(found.length, 0, `\n${found.join("\n")}\n`);
});

/**
 * Rule 21: in a `SettingsGroup`, what turns something on or off is in the first row. A `FeatureSwitch` stands nowhere
 * else, and neither do a row with a `check` nor a bare `Checkbox`. A switch setting that is not first is
 * `form_order.rs`'s, which reads the real settings.
 */
function featureFaults({ file, elements }: Source): string[] {
  const within = (outer: Node, node: Node) => outer.start <= node.start && (node.end as number) <= (outer.end as number);
  const turns = elements.filter(({ name, attributes }) => name === "FeatureSwitch" || name === "Checkbox" || (name === "FieldEditor" && attributes.has("check")));
  const groups = elements
    .filter(({ name }) => name === "SettingsGroup")
    .map(({ children }) => children.filter((child) => !(child.type === "JSXText" && (child.value as string).trim() === "")));
  return turns.flatMap(({ name, node, line }) => {
    const rows = groups.find((children) => children.some((child) => within(child, node)));
    return (rows ? within(rows[0], node) : name !== "FeatureSwitch") ? [] : [`${file}:${line}: rule 21: a feature's switch is the first row of its own SettingsGroup`];
  });
}

test("design-check: rule 21, a feature's switch is the first row of its section", () => {
  const of = (rows: string) => featureFaults(sourceOf("x.tsx", `const x = <SettingsGroup title="A">${rows}</SettingsGroup>;`)).length;
  assert.equal(of("<FeatureSwitch /> {on && <FieldEditor />}"), 0);
  assert.equal(of("{account}<FeatureSwitch />"), 1);
  assert.equal(of("<FieldEditor /><FieldEditor check={{ on }} />"), 1);
  assert.equal(of('<PlainRow /><div><Checkbox type="switch" /></div>'), 1);
  assert.equal(featureFaults(sourceOf("x.tsx", "const x = <div><FeatureSwitch /></div>;")).length, 1, "outside a section");
  const found = SOURCES.filter(({ file }) => !file.startsWith("src/library/")).flatMap(featureFaults);
  assert.equal(found.length, 0, `\n${found.join("\n")}\n`);
});

/** Pages and the words they take from a `.ts` file: a count of files, episodes or parts of a Title that Exceptions does not list. */
const countFaults = ({ file, counted }: Source): Found[] =>
  counted.map(({ what, line }) => ({ check: "count", where: file, at: `${file}:${line}`, say: `rule 74: a count of ${what}; films and shows are counted in Titles` }));

test("design-check: rule 74, a count of files, episodes or parts of a Title is listed with its reason", () => {
  const of = (jsx: string) => countFaults(sourceOf("src/x.tsx", `const x = ${jsx};`)).length;
  for (const bad of [`countOf(n, "file")`, `wholeCountOf(n, "missing file")`, "`${n} of ${m} episodes`", "<p>{n} of {m} episodes</p>", "<p>{n} missing files</p>", "`${held} of ${outOf(progress)}`", "<p><b>{held}</b> of {out}</p>", "<p>{n} not out yet</p>", "`${n} not found`"]) assert.equal(of(bad), 1, bad);
  for (const good of [`countOf(n, "Title")`, "`${n} Titles`", "<p>{name}, files kept</p>", "`${n} of ${countOf(m, \"Title\")}`", "<p>{n} of {m} Titles</p>", "<p>{countOf(n, \"Title\")} not found</p>", "<p>{verb} of <Name /></p>", `<Help about="files" />`]) assert.equal(of(good), 0, good);
  const words = globSync("src/**/*.ts", { cwd: new URL("..", import.meta.url) }).filter((file) => file !== "src/types.ts" && !file.startsWith("src/library/"));
  holds(["count"], [...SOURCES, ...words.map((file) => sourceOf(file, read(file)))].filter(({ file }) => !file.startsWith("src/library/")).flatMap(countFaults));
});

/** What a check of a field came to, in words. */
const STATE_WORD = /^(checking|checked|found|not found|no folder|missing|not picked|picked|not (yet )?set ?up( yet)?|not yet set ?up|valid|invalid|ok|passed|failed|check failed|read-only|overlaps|reachable|not reachable|unreachable|connected|not connected|working|not working)[.…]?$/i;

/** A file that checks a field: it draws a mark, a Browse or a Connect, or asks about a folder. */
const checksField = ({ elements, imports, strings }: Source) =>
  elements.some(({ name }) => /^(CheckedMark|AskedMark|FolderMark|BrowseFolder|ConnectButton)$/.test(name)) || imports.some((from) => /(^|\/)folder-check$/.test(from)) || strings.some(({ text }) => /^(media_path|import_folder)_check$/.test(text));

const stateFaults = (source: Source, words?: Source): Found[] =>
  checksField(source)
    ? shownIn(source, words)
        .filter(({ text }) => STATE_WORD.test(text))
        .map(({ text, line }) => ({ check: "state", where: source.file, at: `${source.file}:${line}`, say: `rule 76: \`${text}\`; a checked field has a mark beside it (CheckedMark, button.tsx), its reason in the cross's tip` }))
    : [];

test("design-check: rule 76, a checked field's result is a mark, never a word", () => {
  const words = sourceOf("src/words.ts", 'export const FOLDER = { found: "Found", why: "The cause" } as const; export const CHECKING = "Checking…";');
  const of = (jsx: string) => stateFaults(sourceOf("src/x.tsx", `const x = <p><BrowseFolder />${jsx}</p>;`), words).length;
  for (const bad of ["<b>Found</b>", `{ok ? "Found" : "Not found"}`, "{FOLDER.found}", "{busy && <>{CHECKING}</>}", "<i>{FOLDER[state]}</i>", "<Worded word={FOLDER.found} />", "Not yet set up"]) assert.ok(of(bad) > 0, bad);
  for (const good of ["<CheckedMark asked={asked} />", "{FOLDER.why}", `<Spinner label="Checking" />`, "<b>3 of 7</b>"]) assert.equal(of(good), 0, good);
  assert.equal(stateFaults(sourceOf("src/x.tsx", "const x = <b>Found</b>;"), words).length, 0, "no field is checked there");
  holds(["state"], SOURCES.filter(({ file }) => !file.startsWith("src/library/")).flatMap((source) => stateFaults(source, sourceOf("src/words.ts", read("src/words.ts")))));
});

/** An add control that names nothing: a button, a form's own button or a box that reads only Add. */
const addFaults = (source: Source, words?: Source): Found[] => {
  type Child = Source["elements"][number]["children"][number];
  const isButton = (name: string) => /^button$|Button/.test(name);
  const blank = (child?: Child) => !child || (child.type === "JSXText" && !String(child.value).trim());
  const elements = source.elements.map((one) => ({
    ...one,
    name: "Control",
    // `Add {kind}` is named by what follows it.
    children: isButton(one.name) || one.inside.some(isButton) ? one.children.filter((_, at) => blank(one.children[at + 1])) : [],
    attributes: new Map([...one.attributes].filter(([name]) => name === "submit" || name === "placeholder")),
  }));
  return shownIn({ ...source, elements, fragments: [] }, words)
    .filter(({ text }) => text === "Add")
    .map(({ line }) => ({ check: "add", where: source.file, at: `${source.file}:${line}`, say: "rule 10: an add control names what it adds, `Add Tracker`; a bare `Add` is an exception, only where the name does not fit" }));
};

test("design-check: rule 10, an add control names what it adds", () => {
  const of = (jsx: string) => addFaults(sourceOf("src/x.tsx", `const LABEL = "Add"; const x = <p>${jsx}</p>;`)).length;
  for (const bad of ["<button>Add</button>", "<ButtonPrimary>Add</ButtonPrimary>", "<button><span>Add</span></button>", "<SubmitButton>{LABEL}</SubmitButton>", `<Dialog submit={adding ? "Add" : "Save"} />`, `<input placeholder="Add" />`]) assert.equal(of(bad), 1, bad);
  for (const good of ["<button>Add Tracker</button>", "<button>{`Add ${one}`}</button>", "<button>Add {kind}</button>", `<Dialog submit="Add Tracker" />`, "<b>Add</b>"]) assert.equal(of(good), 0, good);
  const words = sourceOf("src/words.ts", read("src/words.ts"));
  holds(["add"], SOURCES.flatMap((source) => addFaults(source, words)));
});

const SOURCE_CHECKS = ["setup", "color", "drawn", "button", "word", "confirm", "save", "fold", "heading", "enter", "input", "unit", "popover"];

test("design-check: rules 1 to 75 a component's source shows", () => {
  const of = (jsx: string, file = "src/x.tsx") => sourceFaults(sourceOf(file, `const x = ${jsx};`)).map(({ check }) => check);
  assert.deepEqual(of(`<svg><path fill="tomato" /><path stroke="currentColor" /></svg>`), ["color"]);
  assert.deepEqual(of(`<button className="primary">Go</button>`), ["button"]);
  assert.deepEqual(of("<p><button>+</button><button>Reset</button></p>"), ["word", "word"]);
  assert.deepEqual(of("<ButtonDanger>Delete</ButtonDanger>"), ["confirm"]);
  assert.deepEqual(of("<ButtonDanger>Delete</ButtonDanger>", "src/confirm.tsx"), []);
  assert.deepEqual(of("<form onSubmit={save} />"), ["enter"]);
  assert.deepEqual(of("<form onSubmit={save} onKeyDown={enterStays} />"), []);
  assert.deepEqual(of(`<input type="checkbox" />`), ["input"]);
  assert.deepEqual(of("<p>{n}d <b>{m} days</b></p>"), ["unit"]);
  assert.deepEqual(of(`<input placeholder="120 GB" />`), ["unit"]);
  assert.deepEqual(of(`<p className={open ? "tooltip" : ""} />`), ["drawn"]);
  assert.deepEqual(of(`<p><b popover="manual">Saved</b><b style={{ position: "fixed" }}>Saved</b></p>`), ["popover", "popover"]);
  assert.deepEqual(of(`<div popover="manual" role="listbox" />`), []);
  holds(SOURCE_CHECKS, SOURCES.filter(({ file }) => !file.startsWith("src/library/")).flatMap(sourceFaults));
});

// ---- Rules the stylesheet shows

const POPUP = "rule 75: no message pops up over a page; the page shows the result, and a failure stands where the action was taken";

function layoutFaults(file: string, rules: Rule[]): Found[] {
  return outside(rules).flatMap((rule) =>
    rule.declarations.flatMap(({ property, value, line }) =>
      rule.selectors.flatMap((given) => {
        const [first] = spelled(given);
        const on = subject(first);
        const fault = (check: string, say: string) => [{ check, where: given.replace(/\s+/g, " "), at: `${file}:${line}`, say }];
        if (/^overflow(-x)?$/.test(property) && /^(auto|scroll)/.test(value)) return fault("scroll", "rule 31: no page scrolls sideways; use overflow-y, or list it");
        // One with a height is a checkbox.
        if (/^((min-|max-)?width|flex|flex-basis|inline-size)$/.test(property) && !rule.declarations.some((one) => one.property === "height") && /^(input|select)/.test(on) && !on.includes("::") && !/^((\d \d )?var\(--(number|text|long|search|filter)-box\)|none|0|1 1 0|0 1 auto)$/.test(value) && !(property === "max-width" && value === "100%")) return fault("width", "rule 44: an input is as wide as its kind: --number-box, --text-box, --long-box, --search-box or --filter-box");
        if (/^(max-|min-)?width$/.test(property) && compounds(first).length === 1 && tagOf(first) === "main" && !/^(100%|var\(--max\))$/.test(value)) return fault("page", "rule 55: every page is --max wide");
        if (property === "position" && value === "fixed") return fault("popup", POPUP);
        if (/^(border|background)/.test(property) && /^\.(pill|kind)(?![\w-])/.test(on) && !/^(0|none)$/.test(value)) return fault("plain", "rule 12: only a thing that can be clicked has a border or a fill");
        return [];
      }),
    ),
  );
}

test("design-check: rules 12, 17, 31, 44, 55 and 75, the stylesheet's layout", () => {
  const of = (css: string) => layoutFaults("x.css", rulesOf(css)).map(({ check }) => check);
  assert.deepEqual(of(".a { overflow: auto; } .b { overflow-y: auto; } .x select { width: 90px; } .y input { min-width: 100%; } .x input { width: var(--number-box); max-width: 100%; } main { max-width: 60rem; } .pill { border: 1px solid var(--line); } .toast { position: fixed; }"), ["scroll", "width", "width", "page", "plain", "popup"]);
  holds(["scroll", "width", "page", "plain", "popup"], STYLES.flatMap(({ file, rules }) => layoutFaults(file, rules)));
  assert.ok(!/prefers-color-scheme/.test(read("src/style.css")), "rule 17: the dark theme only");
});

test("design-check: rule 8, no hint mentions a default or that nothing is saved", () => {
  assert.deepEqual(Object.entries(HINTS).filter(([, text]) => /\bdefaults?\b|\b(nothing|not) (is |yet )?saved\b/i.test(text)), [], "docs/design-language.md rule 8");
});
