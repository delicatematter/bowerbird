// pnpm check
// BEHAVIORS.md 8.12: once the scans ended, setup's Scan step picks its cards once and shows them together.
import assert from "node:assert/strict";
import { test } from "node:test";
import { cardsOnce } from "../src/setup-cards.ts";

const card = (id: string, poster: string | null = null) => ({ title: { id, poster } });
const never = new Promise<never>(() => undefined);

test("the cards are picked once, keep their order however late each is ready, and are plain past the wait", async () => {
  let picks = 0;
  let end = () => undefined as void;
  const late = new Promise<void>((done) => (end = done));
  const arrive = new Map<string, () => void>();
  const asked: string[] = [];
  const cards = cardsOnce({
    // The newest once this is asked again: the Library went on.
    pick: async () => (picks++ === 0 ? [card("a"), card("b", "b.jpg"), card("c"), card("d"), card("e"), card("f", "f.jpg")] : [card("z")]),
    lookUp: async (one) => {
      const { id } = one.title;
      asked.push(id);
      if (id === "d") return never;
      if (id === "e") throw new Error("no match");
      await new Promise<void>((done) => arrive.set(id, done));
      // "c" turns out to be the Title "a" is.
      return card(id === "c" ? "a" : id, `${id}.jpg`);
    },
    drawn: async (one) => {
      if (one.title.id === "f") throw new Error("not an image");
    },
    late,
  });
  await new Promise((done) => setImmediate(done));
  arrive.get("c")!();
  arrive.get("a")!();
  await new Promise((done) => setImmediate(done));
  end();
  assert.deepEqual(await cards, [card("a", "a.jpg"), card("b", "b.jpg"), card("d"), card("e"), card("f")]);
  assert.equal(picks, 1);
  assert.deepEqual(asked, ["a", "c", "d", "e"]);
});
