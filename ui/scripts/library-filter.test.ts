// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressOf, askOf, filterOf } from "../src/library-filter.ts";

const filter = (address: string) => filterOf(new URL(address, "http://x").searchParams);

test("a reload keeps the view: the address it writes reads back the same", () => {
  for (const address of [
    "/",
    "/?name=alpha",
    "/?media_path=shows",
    "/?tag=horror&tag=comedy",
    "/?quality=below-1080p",
    "/?sort=year",
    "/?sort=added",
    "/?sort=size",
    "/?name=alpha&media_path=films&tag=horror&quality=2160p&sort=size",
  ]) {
    assert.equal(addressOf(filter(address)), address);
  }
});

test("an unknown quality or sort falls back to the default", () => {
  assert.equal(addressOf(filter("/?quality=8k&sort=rating")), "/");
});

test("each part of the view narrows or sorts title_list", () => {
  assert.deepEqual(askOf(filter("/?name=alpha&media_path=films&tag=horror&quality=1080p&sort=added")), {
    held: true,
    media_path_id: "films",
    name: "alpha",
    tags: ["horror"],
    min_resolution: "1080p",
    sort: "added",
  });
  assert.deepEqual(askOf(filter("/?quality=below-2160p")).below_resolution, "2160p");
  assert.equal(askOf(filter("/?quality=unknown")).resolution_unknown, true);
  assert.deepEqual(askOf(filter("/")), {
    held: true,
    media_path_id: undefined,
    name: undefined,
    tags: [],
    sort: "name",
  });
});
