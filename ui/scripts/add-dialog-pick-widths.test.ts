// pnpm test
// #2447: in the add dialog, Pick Release's list gives a Release name the width: one or two lines at 1440, and no
// column past the dialog at any width.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { done, load, mount, settle, words } from "./page.ts";

after(done);

const { AddDialog } = await load<{ AddDialog: ComponentType<Record<string, unknown>> }>("search.tsx");

const ids = { tmdb_id: 7, tvdb_id: null, imdb_id: "tt0000001" };
const title_lookup = {
  known: null,
  media_path_choice: null,
  media_paths: [],
  out: [true],
  out_dates: ["2016-03-01"],
  suggested_tags: [],
  tags: [],
  title: { kind: "film", name: "Harbor Lights", year: 2016, ids, parts: [{ season: null, number: null, running_minutes: 146 }] },
};
const quality = (resolution: string, source: string, hdr: string | null, modifier: string | null = null) =>
  ({ audio: "truehd", codec: "h265", hdr, interlaced: false, modifier, resolution, size: null, source, three_d: false });
const row = (name: string, more: Record<string, unknown>) => ({
  best: false, held: false, indexer_id: "juniperbay", name, pickable: true, per_hour: "21.4GB/h", ruled_out: null, reason: null,
  seeders: 143, size: "52GB", ...more,
});
const REMUX = quality("2160p", "blu_ray", "dolby_vision_hdr10_plus", "remux");
const releases = [
  row("Harbor.Lights.2016.2160p.UHD.BluRay.REMUX.DV.HDR10Plus.HEVC.TrueHD.7.1.Atmos-Fernbrook.Kestrel.Edition", { best: true, quality: REMUX }),
  row("Harbor.Lights.2016.2160p.WEB-DL.DV.HDR10Plus.DDP5.1.Atmos.H.265-Juniper", { quality: quality("2160p", "web_dl", "dolby_vision_hdr10_plus") }),
  row("Harbor.Lights.2016.2160p.UHD.BluRay.REMUX.DV.HDR10Plus.HEVC.TrueHD.7.1.Atmos.HUNGARIAN-Thistledown", {
    quality: REMUX, ruled_out: "Too big", reason: "meets no Level of hd: 88.0GB/h, max 10GB/h", per_hour: "88.0GB/h", size: "90GB",
  }),
  row("Harbor.Lights.2016.FRENCH.1080p.WEB-DL.DDP5.1.H.264-Marrowgate", { quality: quality("1080p", "web_dl", null), ruled_out: "French" }),
];

const WIDTHS = [1440, 1024, 390];

type Seen = { width: number; lines: number[]; past: string[]; scrolls: boolean };

/** At each width: each Release name's lines, the columns whose cells reach past the dialog's scroll box or spill their text, and whether it scrolls sideways. */
const SEEN = `${JSON.stringify(WIDTHS)}.map((width) => {
  frameElement.style.width = width + "px";
  frameElement.getBoundingClientRect();
  const box = document.querySelector(".dialog-scroll");
  const edge = box.getBoundingClientRect();
  const lines = [...box.querySelectorAll(".pick-list code.release")].map((code) => {
    const range = document.createRange();
    range.selectNodeContents(code);
    return new Set([...range.getClientRects()].map((rect) => Math.round(rect.top))).size;
  });
  const past = [...new Set([...box.querySelectorAll(".pick-list td, .pick-list th")]
    .filter((cell) => cell.getBoundingClientRect().right > edge.right + 0.5 || cell.scrollWidth > cell.clientWidth + 1)
    .map((cell) => cell.dataset.label ?? cell.textContent))];
  return { width: innerWidth, lines, past, scrolls: box.scrollWidth > box.clientWidth };
})`;

// Mutations: `span.ruled-out` back to `.ruled-out`, which nowraps the group's tbody, or the dialog back at 64rem: names take three lines at 1440.
test("the add dialog's Pick Release list gives a Release name one or two lines at 1440 and cuts no column at any width", { skip: noChrome }, async () => {
  await mount(
    () =>
      createElement(AddDialog, {
        pick: { kind: "film", name: "Harbor Lights", year: 2016, ids },
        onAdd: () => Promise.resolve(false),
        onClose: () => {},
        adding: false,
      }),
    "/",
    {
      title_lookup,
      release_list: { out: true, releases, unsearched: [], terms: [], running_release: null },
      adapter_list: { adapters: [] },
      tracker_list: { trackers: [] },
      profile_list: { profiles: [], new_want_profile_id: "hd", titles: {} },
    },
  );
  const pick = [...document.querySelectorAll<HTMLButtonElement>("[role=dialog] button")].find((button) => words(button) === "Pick Release");
  assert.ok(pick);
  await act(async () => pick.click());
  await settle();
  assert.equal(document.querySelectorAll(".pick-list code.release").length, releases.length);
  const seen = await measure<Seen[]>(document.body.innerHTML, 1440, SEEN);
  const wide = seen[0];
  assert.ok(wide.lines.every((lines) => lines <= 2), `at 1440 each name takes one or two lines, not ${wide.lines}`);
  assert.deepEqual(
    seen.map(({ width, past, scrolls }) => ({ width, past, scrolls })),
    WIDTHS.map((width) => ({ width, past: [], scrolls: false })),
  );
});
