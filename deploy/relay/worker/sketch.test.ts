import assert from "node:assert/strict";
import { test } from "node:test";
import { Sketch } from "./sketch.ts";

/** Made-up ids shaped as Bowerbird's: 32 hex digits. */
const id = (n: number) => (BigInt(n) * 0x9e3779b97f4a7c15f39cc0605cedc835n % (1n << 128n)).toString(16).padStart(32, "0");

const of = (from: number, to: number) => {
  const sketch = new Sketch();
  for (let n = from; n < to; n++) sketch.add(id(n));
  return sketch;
};

for (const many of [10, 1_000, 15_000, 100_000]) {
  test(`${many} ids count within 4%`, () => {
    const counted = of(0, many).count();
    assert.ok(Math.abs(counted - many) <= many * 0.04, `${counted}`);
  });
}

test("an id given again changes nothing", () => {
  const sketch = new Sketch();
  assert.equal(sketch.add(id(1)), true);
  assert.equal(sketch.add(id(1)), false);
  assert.equal(sketch.count(), 1);
});

test("a union counts an id in both once, and a sketch reads back from its text", () => {
  const union = Sketch.union([of(0, 600), Sketch.fromText(of(400, 1_000).toText())]);
  assert.equal(union.count(), of(0, 1_000).count());
});
