// node --test scripts/
import assert from "node:assert/strict";
import { test } from "node:test";
import type { LiveMessage } from "../src/live-hub.ts";
import { keepDownloads, liveDownload, liveSummary, rereadsDownloadList, rereadsLibrary } from "../src/live-downloads.ts";
import type { DownloadProgress, DownloadSummary } from "../src/types.ts";
import { downloadWords, reportAgeLabel } from "../src/words.ts";

const progress = (over: Partial<DownloadProgress> = {}): DownloadProgress => ({
  client_download_id: "abc",
  part_ids: ["part_1"],
  state: "downloading",
  progress: 0.25,
  message: null,
  reported_state: "downloading",
  bytes: 100_000_000,
  bytes_done: 25_000_000,
  bytes_per_second: 512_000,
  upload_bytes_per_second: 0,
  seconds_left: 150,
  seeders: 1,
  leechers: 0,
  bytes_downloaded: 25_000_000,
  bytes_uploaded: 0,
  ratio: 0,
  reported_at: "2026-12-13T10:00:00Z",
  ...over,
});

const batch = (downloads: DownloadProgress[]): LiveMessage => ({ kind: "nudge", nudge: { name: "downloads", downloads } });

test("the Downloads page re-reads the client on an Event or a Job moving, never on progress", () => {
  assert.equal(rereadsDownloadList(batch([progress()])), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "download", download: progress() } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "feed", indexer_id: "indexer_x" } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "job", job_id: "job_x" } }), true);
  // 30 batches, a minute of a page open: no `download_list` call.
  const calls = Array.from({ length: 30 }, () => batch([progress()])).filter(rereadsDownloadList).length;
  assert.equal(calls, 0);
});

test("the Library re-reads on a Download it does not show, never on a batch", () => {
  const shown = (id: string) => id === "abc";
  const other = progress({ client_download_id: "zzz" });
  const calls = Array.from({ length: 30 }, () => batch([other])).filter((c) => rereadsLibrary(c, shown));
  assert.equal(calls.length, 0);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "download", download: progress() } }, shown), false);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "download", download: other } }, shown), true);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "job", job_id: "job_x" } }, shown), true);
});

test("the newest copy in a batch is drawn over a page's own, until a reload", () => {
  const stored = progress({ progress: 0.1, reported_at: "2026-12-13T09:59:30Z" });
  keepDownloads(batch([progress({ progress: 0.2 }), progress({ client_download_id: "def" })]));
  keepDownloads(batch([progress({ progress: 0.3 })]));
  assert.equal(liveDownload(stored).progress, 0.3);
  const row = { client_download_id: "abc", name: "Heron", state: "queued", progress: 0, job_id: null } as unknown as DownloadSummary;
  const drawn = liveSummary(row);
  assert.equal(drawn.name, "Heron");
  assert.equal(drawn.state, "downloading");
  assert.equal(drawn.progress, 0.3);
  assert.equal(drawn.bytes_per_second, 512_000);
  assert.equal("part_ids" in drawn || "reported_at" in drawn, false);
  // The client finished after the stream's last copy: its own row wins.
  for (const state of ["completed", "failed"]) {
    const done = { ...row, state, progress: 1 } as DownloadSummary;
    assert.equal(liveSummary(done), done);
  }
  keepDownloads({ kind: "reload" });
  assert.equal(liveDownload(stored), stored);
});

test("a downloading bar names every figure the client gave", () => {
  assert.deepEqual(downloadWords(progress()), [
    "25%",
    "↓ 512.0 KB/s",
    "↑ 0 B/s",
    "3 min left",
    "1 seeder",
    "0 leechers",
    "25.0 MB of 100.0 MB",
    "downloading",
  ]);
  assert.deepEqual(downloadWords(progress(), true), ["25%", "↓ 512.0 KB/s", "↑ 0 B/s", "3 min left"]);
  assert.deepEqual(downloadWords(progress({ state: "queued" })), ["Queued"]);
  const bare = progress({ bytes_per_second: null, upload_bytes_per_second: null, seconds_left: null, seeders: null, leechers: null, bytes: null, reported_state: null });
  assert.deepEqual(downloadWords(bare), ["25%"]);
});

test("a report's age counts seconds for its first minute", () => {
  const at = Date.parse("2026-12-13T10:00:00Z");
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 3_400), "3 s ago");
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 125_000), "2 min ago");
});
