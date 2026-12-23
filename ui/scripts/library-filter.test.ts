// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressOf, chipsOf, filterOf, libraryView } from "../src/library-filter.ts";
import type { ListedTitle } from "../src/types.ts";

const filter = (address: string) => filterOf(new URL(address, "http://x").searchParams);

test("a reload keeps the view: the address it writes reads back the same", () => {
  for (const address of [
    "/",
    "/?name=alpha",
    "/?media_path=shows",
    "/?tag=horror&tag=comedy",
    "/?quality=below-1080p",
    "/?sort=year",
    "/?sort=name",
    "/?sort=size",
    "/?name=alpha&media_path=films&tag=horror&quality=2160p&sort=size",
    "/?kind=show&state=incomplete&profile=hd&year=1990s&locked&warned",
    "/?state=wants-better&year=1994",
    // A reload keeps Organize on, and the filters open.
    "/?kind=film&sort=size&organize&filters",
  ]) {
    assert.equal(addressOf(filter(address)), address);
  }
});

test("an unknown quality, kind, state, year or sort falls back to the default", () => {
  assert.equal(addressOf(filter("/?quality=8k&kind=book&state=lost&year=199&sort=rating")), "/");
});

/** A held film; `over` sets any field, `title` any of its Title's. */
function row(id: string, over: Partial<ListedTitle> & { title?: Partial<ListedTitle["title"]> } = {}): ListedTitle {
  const { title, ...rest } = over;
  return {
    title: { id, kind: "film", name: id, year: 2000, ids: {}, locked: false, needs_pick: false, profile_id: "hd", removed: false, tags: [], ...title },
    added_at: "2026-01-01T00:00:00Z",
    bytes: 1,
    downloads: [],
    hdr: null,
    held: true,
    media_path_id: "films",
    not_found: 0,
    parts_available: 1,
    parts_missing: 0,
   
    parts_out: 1,
    parts_out_all: 1,
    parts_processing: 0,
    parts_unreleased: 0,
    per_hour: null,
    resolution: "1080p",
    target: null,
    target_bytes: null,
    unchecked: null,
    upgrading: false,
    want_state: null,
    wants_better: false,
    warned: false,
    watched: null,
    ...rest,
  } as ListedTitle;
}

const shown = (rows: ListedTitle[], address: string, watching = false) => libraryView(rows, filter(address), watching).shown.map((r) => r.title.id);

test("a Library with no sort in the address is sorted Recently added", () => {
  assert.equal(filter("/").sort, "added");
  const rows = [row("old", { added_at: "2025-01-01T00:00:00Z" }), row("never", { added_at: null }), row("new", { added_at: "2026-06-01T00:00:00Z" })];
  assert.deepEqual(shown(rows, "/"), ["new", "old", "never"]);
});

test("each sort orders the rows as title_list orders them", () => {
  const rows = [
    row("b", { title: { name: "The Zebra", year: 1990 }, bytes: 5 }),
    row("a", { title: { name: "Apple", year: null }, bytes: 9 }),
    row("c", { title: { name: "Mango", year: 2010 }, bytes: 1 }),
  ];
  assert.deepEqual(shown(rows, "/?sort=name"), ["a", "c", "b"]);
  assert.deepEqual(shown(rows, "/?sort=year"), ["c", "b", "a"]);
  assert.deepEqual(shown(rows, "/?sort=size"), ["a", "b", "c"]);
  const watched = [
    row("never"),
    row("undated", { watched: { at: null, parts: 1 } }),
    row("dated", { watched: { at: "2026-01-01T00:00:00Z", parts: 1 } }),
  ];
  assert.deepEqual(shown(watched, "/?sort=watched", true), ["dated", "undated", "never"]);
  assert.deepEqual(shown(watched, "/?sort=watched"), shown(watched, "/"), "no Watched sort while nothing syncs");
  assert.deepEqual(shown(watched, "/?unwatched", true), ["never"]);
  assert.deepEqual(shown(watched, "/?unwatched"), shown(watched, "/"), "no Never watched filter while nothing syncs");
});

test("each filter keeps the rows title_list's filter of that name keeps, all together", () => {
  const rows = [
    row("dune", { title: { name: "Dune: Part Two", kind: "film", year: 2024, tags: ["sci-fi"] }, resolution: "2160p" }),
    row("heat", { title: { name: "Heat", year: 1995, locked: true }, resolution: null, warned: true }),
    row("wire", { title: { name: "The Wire", kind: "show", year: 2002, profile_id: "4k" }, media_path_id: "shows", parts_available: 3, parts_out_all: 5, wants_better: true, resolution: "720p" }),
  ];
  assert.deepEqual(shown(rows, "/?name=DUNE part"), ["dune"], "case and punctuation aside");
  assert.deepEqual(shown(rows, "/?kind=show"), ["wire"]);
  assert.deepEqual(shown(rows, "/?tag=sci-fi"), ["dune"]);
  assert.deepEqual(shown(rows, "/?profile=4k"), ["wire"]);
  assert.deepEqual(shown(rows, "/?year=1990s"), ["heat"]);
  assert.deepEqual(shown(rows, "/?locked"), ["heat"]);
  assert.deepEqual(shown(rows, "/?warned"), ["heat"]);
  assert.deepEqual(shown(rows, "/?state=incomplete"), ["wire"]);
  assert.deepEqual(shown(rows, "/?state=complete&sort=name"), ["dune", "heat"]);
  assert.deepEqual(shown(rows, "/?state=wants-better"), ["wire"]);
  assert.deepEqual(shown(rows, "/?quality=1080p"), ["dune"], "a file with no resolution read is below every level");
  assert.deepEqual(shown(rows, "/?quality=below-1080p&sort=name"), ["heat", "wire"]);
  assert.deepEqual(shown(rows, "/?quality=unknown"), ["heat"]);
  assert.deepEqual(shown(rows, "/?media_path=shows"), ["wire"]);
  assert.deepEqual(shown(rows, "/?kind=film&locked&warned"), ["heat"]);
});

test("each Media path's tab counts the rows the other filters keep", () => {
  const rows = [row("a"), row("b", { media_path_id: "shows", title: { kind: "show" } }), row("c", { media_path_id: null })];
  const view = libraryView(rows, filter("/?kind=film&media_path=shows"));
  assert.deepEqual([view.all, view.tabs.get("films"), view.tabs.get("shows"), view.shown.length], [2, 1, undefined, 0]);
});

test("each active filter is one chip, and taking it off leaves the rest", () => {
  const view = filter("/?name=alpha&media_path=films&tag=horror&tag=comedy&kind=film&year=1990s&warned&sort=year");
  const chips = chipsOf(view);
  assert.equal(chips.length, 6, "name, kind, two Tags, year and Warning; no tab, no sort");
  const horror = chips.find((chip) => chip.label === "horror")!;
  assert.equal(
    addressOf({ ...view, ...horror.without }),
    "/?name=alpha&media_path=films&tag=comedy&kind=film&year=1990s&warned&sort=year",
  );
  assert.deepEqual(chipsOf(filter("/?media_path=films&sort=year")), [], "the tab and the sort are no chips");
});
