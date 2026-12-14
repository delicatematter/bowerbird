// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import type { WantState } from "../src/types.ts";
import { addressOf, filterOf, statesOf } from "../src/wants-filter.ts";

const every: WantState[] = ["missing", "available", "cancelled"];
const states = (address: string) => {
  const { shown } = filterOf(new URL(address, "http://x").searchParams);
  return statesOf(shown, every);
};

test("the default list leaves want_list's default, which hides Done and Cancelled", () => {
  assert.equal(states("/wants"), undefined);
  assert.equal(states("/wants?state=nonsense"), undefined);
});

test("?state=done lists Done; Cancelled and All too", () => {
  assert.deepEqual(states("/wants?state=done"), ["available"]);
  assert.deepEqual(states("/wants?state=cancelled"), ["cancelled"]);
  assert.deepEqual(states("/wants?state=all"), every);
});

test("a reload keeps the filter: the address it writes reads back the same", () => {
  for (const address of ["/wants", "/wants?state=done", "/wants?name=harbour&state=cancelled&sort=out"]) {
    assert.equal(addressOf(filterOf(new URL(address, "http://x").searchParams)), address);
  }
});
