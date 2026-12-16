// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import type { WantState } from "../src/types.ts";
import { SORTS, addressOf, filterOf, statesOf } from "../src/wants-filter.ts";

const every: WantState[] = ["missing", "available", "canceled"];
const read = (address: string) => filterOf(new URL(address, "http://x").searchParams, every);
const states = (address: string) => statesOf(read(address).shown, every);

test("the default list leaves want_list's default, which hides Done and Canceled", () => {
  assert.equal(states("/wants"), undefined);
  assert.equal(states("/wants?state=nonsense"), undefined);
});

test("?state= one state lists that state; All lists every one", () => {
  assert.deepEqual(states("/wants?state=available"), ["available"]);
  assert.deepEqual(states("/wants?state=canceled"), ["canceled"]);
  assert.deepEqual(states("/wants?state=missing"), ["missing"]);
  assert.deepEqual(states("/wants?state=all"), every);
});

test("a reload keeps the filter and every order: the address it writes reads back the same", () => {
  const addresses = ["/wants", "/wants?state=available", "/wants?name=harbour&state=canceled&sort=name"];
  for (const { value } of SORTS) addresses.push(value === "state" ? "/wants" : `/wants?state=missing&sort=${value}`);
  for (const address of addresses) {
    assert.equal(addressOf(read(address)), address);
  }
});
