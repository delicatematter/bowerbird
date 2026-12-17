// pnpm test
// #1889: Add tag shows the Tag as tag_add keeps it before it is sent, holds a Tag to the
// server's length, and offers the Tags other Titles have.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, test } from "node:test";
import { createElement, type ComponentType, useState } from "react";
import { measureAll, noChrome } from "./chrome-frame.ts";
import { calls, done, load, mount, words } from "./page.ts";

after(done);

type Title = { id: string; kind: string; tags: string[] };
const { TagEditor } = await load<{ TagEditor: ComponentType<{ title: Title }> }>("title-head.tsx");
const { TAG_MAX_CHARS, tagOf } = await load<{ TAG_MAX_CHARS: number; tagOf: (raw: string) => string }>("placement-rules.ts");

// The cases Rust `Tag::new` and `Tag::MAX_CHARS` are held to (`tags_are_plain_lowercase_words`).
const shared = JSON.parse(
  readFileSync(new URL("../../crates/bowerbird-core/src/tag_forms.json", import.meta.url), "utf8"),
) as { max_chars: number; forms: [string, string | null][] };

test("the page's Tag form and length are the server's", () => {
  assert.equal(TAG_MAX_CHARS, shared.max_chars);
  for (const [raw, tag] of shared.forms) assert.equal(tagOf(raw) || null, tag, raw);
});

const TITLE = { id: "title_quillmere00000000", kind: "film", name: "Quillmere", tags: ["film", "2010s"] };
const answers = {
  tag_list: { tags: [{ tag: "film", origin: "classifier" }, { tag: "2010s", origin: "classifier" }] },
  media_path_list: { held: { bytes: 0, files: 0, titles: 2 }, media_paths: [], tags: ["film", "2010s", "favorite-shows", "fantasy"] },
  tag_add: (args: Record<string, unknown>) => ({ ...TITLE, tags: [...TITLE.tags, args.tag], change: `tag ${args.tag} added` }),
};
const open = () => mount(() => createElement(TagEditor, { title: TITLE }), `/titles/${TITLE.id}`, answers);
const added = () => calls.filter((call) => call.name === "tag_add").map((call) => call.args.tag);

// Mutation: the preview chip left out: "favorite-films" is not on the page before saving.
test("typing Favorite Films!! reads favorite-films before it is added, and adds that", async () => {
  const page = await open();
  const input = page.find<HTMLInputElement>("Add Tag", "input");
  await page.type(input, "Favorite Films!!");
  assert.equal(words(page.find("Saved as favorite-films")), "favorite-films");
  assert.deepEqual(added(), [], "nothing is sent while typing");
  await page.click(page.find("Add", "button"));
  assert.deepEqual(added(), ["favorite-films"]);
  assert.equal(input.value, "", "the box empties once added");
});

// Mutation: `tagTooLong` always false: Add stays enabled and the Tag is sent.
test("a Tag over the limit is marked and cannot be added", async () => {
  const page = await open();
  const input = page.find<HTMLInputElement>("Add Tag", "input");
  await page.type(input, "x".repeat(TAG_MAX_CHARS + 1));
  assert.equal(input.getAttribute("aria-invalid"), "true");
  assert.match(page.text(), /At most 40 characters/);
  assert.equal(page.find<HTMLButtonElement>("Add", "button").disabled, true);
  await page.type(input, "x".repeat(TAG_MAX_CHARS));
  assert.equal(page.find<HTMLButtonElement>("Add", "button").disabled, false, "the longest allowed Tag is taken");
});

// #2461: the refusal moves no chip and not the box.
// Mutation: the refusal `position: static`: at 1440 the chips drop 12 px.
test("the refusal of a Tag over the limit moves nothing", { skip: noChrome }, async () => {
  const page = await open();
  const input = page.find<HTMLInputElement>("Add Tag", "input");
  const empty = document.body.innerHTML;
  await page.type(input, "x".repeat(TAG_MAX_CHARS + 1));
  const refused = document.body.innerHTML;
  const PLACES = `(() => [...document.querySelectorAll(".tag-editor li, .tag-editor input, .tag-editor button[type=submit]")]
    .map((one) => Math.round(one.getBoundingClientRect().left) + "," + Math.round(one.getBoundingClientRect().top)))()`;
  const widths = [1440, 390];
  const seen = await measureAll<string[][]>(widths.flatMap((width) => [empty, refused].map((body) => ({ body, width, expression: PLACES }))));
  widths.forEach((width, at) => assert.deepEqual(seen[2 * at + 1], seen[2 * at], `${width} px: chips, box and Add keep their places`));
});

// Mutation: suggestions from `title.tags` in place of the known Tags: fantasy is not offered.
test("Add tag offers the Tags other Titles have, not the Title's own", async () => {
  const page = await open();
  await page.type(page.find<HTMLInputElement>("Add Tag", "input"), "Fa");
  const offered = page.findAll((element) => element.tagName === "OPTION").map((option) => option.getAttribute("value"));
  assert.deepEqual(offered, ["favorite-shows", "fantasy"]);
});

// #2202: one Tag row; an added Tag follows the Classifier's, also while the Tag origins reload.
// Mutation: `derived` read from the reload's own status: "added" lands between 2010s and film.
test("adding a Tag leaves the Classifier's Tags in place", async () => {
  const before = { ...TITLE, tags: ["2010s", "film"] };
  let show: (title: Title) => void = () => {};
  function Shown() {
    const [title, setTitle] = useState<Title>(before);
    show = setTitle;
    return createElement(TagEditor, { title });
  }
  let lists = 0;
  const page = await mount(Shown, `/titles/${TITLE.id}`, {
    ...answers,
    // The reload after the add never answers.
    tag_list: () => (lists++ === 0 ? answers.tag_list : new Promise(() => {})),
    tag_add: (args: Record<string, unknown>) => {
      const after = { ...before, tags: [...before.tags, String(args.tag)].sort() };
      show(after);
      return after;
    },
  });
  const chips = () => page.findAll((element) => element.tagName === "LI").map((chip) => chip.firstChild?.textContent);
  assert.deepEqual(chips(), ["2010s", "film"]);
  await page.type(page.find<HTMLInputElement>("Add Tag", "input"), "added");
  await page.click(page.find("Add", "button"));
  assert.deepEqual(chips(), ["2010s", "film", "added"]);
  assert.doesNotMatch(page.text(), /Added/);
});
