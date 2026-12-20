// pnpm test
// #2985, design language rule 7: every mark of a pending change, on a Settings row, a Tuner row, a count and an
// Organizer cell, is drawn in the one `--edited` red.
import assert from "node:assert/strict";
import { test } from "node:test";
import { measureAll, noChrome } from "./chrome-frame.ts";

const MARKS = `
  <div class="settings-form"><div class="field changed" id="field"><span class="field-key"><code>library.auto_adopt</code></span><div class="field-value"></div></div></div>
  <table class="data"><tbody><tr class="changed" id="row"><td>Made Up</td></tr></tbody></table>
  <div class="panel config-item changed" id="item"></div>
  <div class="source-editor changed" id="source"></div>
  <span class="changed-count" id="count">1 changed</span>
  <div class="organizer-row"><span class="organizer-planned" id="planned">Move</span><span class="dot dot-to" id="dot"></span></div>`;

/** Each mark's drawn color. */
const READ = `(() => {
  const at = (id) => document.getElementById(id);
  const shadow = (id) => getComputedStyle(at(id)).boxShadow.match(/rgb\\([^)]*\\)/)?.[0];
  return {
    field: getComputedStyle(at("field"), "::before").backgroundColor,
    row: shadow("row"),
    item: shadow("item"),
    source: shadow("source"),
    count: getComputedStyle(at("count")).color,
    planned: getComputedStyle(at("planned")).color,
    dot: getComputedStyle(at("dot"), "::after").backgroundColor,
  };
})()`;

// Mutation: any one mark drawn in its own color (ink, or `--redhi` directly): its key reads apart.
test("every pending-change mark reads its color from --edited, the theme's red", { skip: noChrome }, async () => {
  const [theme, moved] = await measureAll<[Record<string, string>, Record<string, string>]>([
    { body: MARKS, width: 900, expression: READ },
    { body: `<style>:root { --edited: rgb(1, 2, 3); }</style>${MARKS}`, width: 900, expression: READ },
  ]);
  const all = (color: string) => Object.fromEntries(Object.keys(theme).map((key) => [key, color]));
  assert.deepEqual(theme, all("rgb(255, 70, 85)"));
  assert.deepEqual(moved, all("rgb(1, 2, 3)"));
});
