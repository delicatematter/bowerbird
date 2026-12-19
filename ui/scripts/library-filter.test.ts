// pnpm test
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressOf, askOf, chipsOf, filterOf } from "../src/library-filter.ts";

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
    "/?kind=show&state=incomplete&profile=hd&year=1990s&locked&warned",
    "/?state=wants-better&year=1994",
    // #2758: a reload keeps Organize on.
    "/?kind=film&sort=size&organize",
  ]) {
    assert.equal(addressOf(filter(address)), address);
  }
});

test("an unknown quality, kind, state, year or sort falls back to the default", () => {
  assert.equal(addressOf(filter("/?quality=8k&kind=book&state=lost&year=199&sort=rating")), "/");
});

test("each part of the view narrows or sorts title_list", () => {
  assert.deepEqual(askOf(filter("/?name=alpha&media_path=films&tag=horror&quality=1080p&sort=added")), {
    held: true,
    media_path_id: "films",
    name: "alpha",
    tags: ["horror"],
    kinds: [],
    profile_id: undefined,
    locked: undefined,
    warned: undefined,
    unwatched: undefined,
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
    kinds: [],
    profile_id: undefined,
    locked: undefined,
    warned: undefined,
    unwatched: undefined,
    sort: "name",
  });
  const every = askOf(filter("/?kind=film&state=incomplete&profile=hd&year=1990s&locked&warned"));
  assert.deepEqual(
    [every.kinds, every.complete, every.profile_id, every.min_year, every.max_year, every.locked, every.warned],
    [["film"], false, "hd", 1990, 1999, true, true],
  );
  assert.equal(askOf(filter("/?state=wants-better")).wants_better, true);
  assert.deepEqual([askOf(filter("/?year=1994")).min_year, askOf(filter("/?year=1994")).max_year], [1994, 1994]);
});

test("each active filter is one chip, and taking it off leaves the rest", () => {
  const view = filter("/?name=alpha&media_path=films&tag=horror&tag=comedy&kind=film&year=1990s&warned&sort=year");
  const chips = chipsOf(view);
  assert.deepEqual(
    chips.map((chip) => chip.label),
    ["“alpha”", "Films", "horror", "comedy", "1990s", "Warning"],
  );
  const horror = chips.find((chip) => chip.label === "horror")!;
  assert.equal(
    addressOf({ ...view, ...horror.without }),
    "/?name=alpha&media_path=films&tag=comedy&kind=film&year=1990s&warned&sort=year",
  );
  assert.deepEqual(chipsOf(filter("/?media_path=films&sort=year")), [], "the tab and the sort are no chips");
});
