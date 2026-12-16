// node --test scripts/
// #1476: a downloading Want's card fits a 390 px window. happy-dom draws the page; headless Chrome
// lays it out with style.css and measures it as narrow.mjs does. Skipped where Chrome is missing:
// the self-hosted runner has none.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { CHROME as MAC_CHROME, OVERFLOW } from "./overflow.mjs";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const CHROME = process.env.CHROME ?? MAC_CHROME;
const NARROW = 390;

const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");

const ago = (seconds: number) => new Date(Date.now() - seconds * 1000).toISOString();

const title = {
  id: "title_harbourlights0000",
  ids: {},
  kind: "show",
  name: "Harbour Lights",
  needs_pick: false,
  never_upgrade: false,
  profile_id: "any",
  removed: false,
  tags: [],
  year: 2021,
  genre: "Science Fiction",
  rating: 7.4,
};

const want = {
  added_at: ago(600),
  best_seen: [],
  choosing: [],
  last_attempt: null,
  id: "want_harbourlights000",
  matched: true,
  missed: [],
  not_searched: null,
  picked: [],
  progress: { available: 0, choosing: 0, downloading: 8, missing: 0, needs_help: 0, parts: 8, processing: 0, queued: 0 },
  refusals: 0,
  scope: { kind: "all" },
  state: "downloading",
  title,
};

// The figures #1476 saw: "3% · ↓ 468KB/s · 9 min left · 1 min ago".
const download = {
  bytes: 3_000_000_000,
  bytes_done: 90_000_000,
  bytes_downloaded: 90_000_000,
  bytes_per_second: 468_000,
  bytes_uploaded: 0,
  client_download_id: "harbour",
  leechers: 3,
  message: null,
  part_ids: ["part_1"],
  progress: 0.03,
  ratio: 0,
  reported_at: ago(70),
  reported_state: "downloading",
  seconds_left: 540,
  seeders: 12,
  state: "downloading",
  stuck: null,
  upload_bytes_per_second: 0,
};

const summary = {
  bytes: 0,
  downloads: [{ ...download, part_ids: Array.from({ length: 8 }, (_, n) => `part_${n + 1}`) }],
  held: false,
  not_found: 0,
  parts_available: 0,
  parts_missing: 0,
  parts_needs_help: 0,
  parts_out: 8,
  parts_out_all: 8,
  parts_processing: 0,
  parts_unreleased: 0,
  resolution: null,
  title,
  unchecked: null,
  upgrading: false,
  want_state: "downloading",
};

const answers: Answers = {
  want_list: { items: [{ ...want, summary }], total: 1, next_offset: null, by_state: [{ state: "downloading", wants: 1 }] },
};

/** `body` laid out `width` px wide in headless Chrome: the page's width and what sticks out. */
function measure(body: string, width: number): { width: number; culprits: string[] } {
  const dir = mkdtempSync(join(tmpdir(), "bowerbird-1476-"));
  try {
    const style = new URL("../src/style.css", import.meta.url).href;
    writeFileSync(
      join(dir, "frame.html"),
      `<!doctype html><html><head><link rel="stylesheet" href="${style}"></head><body><main>${body}</main></body></html>`,
    );
    // A frame, since Chrome's window is never narrower than 500 px. The answer rides in the title.
    const measuring = JSON.stringify(OVERFLOW(width)).replaceAll('"', "&quot;");
    writeFileSync(
      join(dir, "page.html"),
      `<!doctype html><html><head><title></title></head><body><iframe src="frame.html" style="width:${width}px;height:900px;border:0"
onload="document.title = encodeURIComponent(JSON.stringify(this.contentWindow.eval(${measuring})))"></iframe></body></html>`,
    );
    const chrome = spawnSync(
      CHROME,
      [
        "--headless=new",
        "--hide-scrollbars",
        "--no-first-run",
        "--allow-file-access-from-files",
        `--user-data-dir=${join(dir, "profile")}`,
        "--dump-dom",
        pathToFileURL(join(dir, "page.html")).href,
      ],
      { encoding: "utf8", timeout: 30_000 },
    );
    const said = /<title>([^<]*)<\/title>/.exec(chrome.stdout)?.[1];
    if (!said) throw new Error(`Chrome measured nothing: ${chrome.stderr}`);
    return JSON.parse(decodeURIComponent(said));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// Mutation: `.card-meta .genre` without `overflow: hidden`: the genre spills out of its line.
test("a downloading Want's card fits 390 px", { skip: !existsSync(CHROME) && `no Chrome at ${CHROME}` }, async () => {
  const page = await mount(Wants, "/wants", answers);
  assert.match(page.text(), /Downloading 3%/);
  const section = page.findAll((element) => element.tagName === "SECTION")[0];
  const seen = measure(section.outerHTML, NARROW);
  assert.ok(seen.width <= NARROW, `${seen.width} px wide: ${seen.culprits.join("; ")}`);
  assert.deepEqual(seen.culprits, []);
});
