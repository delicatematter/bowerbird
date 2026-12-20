// pnpm test
// #2889: a comparison's size row shows each side's own Level's target under its size.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Comparison, Facts } from "../src/types.ts";
import { done, load, mount, words } from "./page.ts";

after(done);

const { Comparisons } = await load<{ Comparisons: ComponentType<{ compared: Comparison[] }> }>("comparison.tsx");

const side = (level: number | null, resolution: "1080p" | "2160p", bytes: number, target: string | null): Facts => ({
  level,
  resolution,
  source: "web_dl",
  hdr: "sdr",
  bytes_per_hour: bytes,
  language: "original",
  beside_another: false,
  tracker: null,
  target: target === null ? null : { rate: target, tolerance: "20%" },
});

/** Each side's size cell and the line under it. */
async function sizeRow(held: Facts, release: Facts) {
  const compared: Comparison = { reason: "level_up", better: true, decided: "level", held, release, parts: null };
  await mount(() => createElement(Comparisons, { compared: [compared] }), "/compare", {});
  const row = [...document.querySelectorAll(".comparison-table tbody tr")].find((tr) => words(tr.querySelector("th")!) === "GB/h")!;
  return [...row.querySelectorAll("td")].map((cell) => words(cell.querySelector(".muted") ?? document.createElement("div")));
}

// Task S01E01. Mutation: both cells shown `held.target ?? release.target`: the Release cell reads 3GB/h.
test("each side's size reads against its own Level's target", async () => {
  const cells = await sizeRow(side(2, "1080p", 4_500_000_000, "3GB/h"), side(1, "2160p", 9_998_000_000, "10GB/h"));
  assert.deepEqual(cells, ["target 3GB/h ±20%", "target 10GB/h ±20%", ""]);
});

// A held file, incomplete. Same mutation: the held cell reads 3GB/h.
test("a held file with no Level shows no target and the Release keeps its own", async () => {
  const cells = await sizeRow(side(null, "1080p", 300_000_000, null), side(2, "1080p", 3_000_000_000, "3GB/h"));
  assert.deepEqual(cells, ["", "target 3GB/h ±20%", ""]);
});
