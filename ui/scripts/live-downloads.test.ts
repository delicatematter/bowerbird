// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import type { LiveMessage } from "../src/live-hub.ts";
import { keepDownloads, liveDownload, liveSummary, rereadsDownloadList, rereadsLibrary, rereadsTitle } from "../src/live-downloads.ts";
import type { DownloadProgress, DownloadSummary, Nudge, TitleGetOutput } from "../src/types.ts";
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
  stuck: null,
  ...over,
});

const NOW = Date.parse("2026-12-13T10:00:00Z");

const batch = (downloads: DownloadProgress[]): LiveMessage => ({ kind: "nudge", nudge: { name: "downloads", downloads } });

test("the Downloads page re-reads the client on an Event, a Job moving or a save, never on progress", () => {
  assert.equal(rereadsDownloadList(batch([progress()])), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "download", download: progress() } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "feed", indexer_id: "indexer_x" } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "job", job_id: "job_x" } }), true);
  // #2497: a page's save, so a saved client address is tested at once.
  assert.equal(rereadsDownloadList({ kind: "reload" }), true);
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
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "restarting", seconds: 3 } }, shown), false);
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
  const done = { ...row, state: "completed", progress: 1 } as DownloadSummary;
  assert.equal(liveSummary(done), done);
  keepDownloads({ kind: "reload" });
  assert.equal(liveDownload(stored), stored);
});

test("a downloading bar leads with percent, speed and time left; never 'downloading' beside Downloading", () => {
  assert.deepEqual(downloadWords(progress(), NOW), {
    lead: ["25%", "↓ 512 KB/s", "3 mins left"],
    rest: ["↑ 0 B/s", "1 seeder", "0 leechers", "25 MB of 100 MB"],
  });
  const bare = progress({ bytes_per_second: null, upload_bytes_per_second: null, seconds_left: null, seeders: null, leechers: null, bytes: null, reported_state: null });
  assert.deepEqual(downloadWords(bare, NOW), { lead: ["25%"], rest: [] });
});

test("a stuck Download leads with Not started or Stalled and how long, not the client's word", () => {
  const unstarted = progress({ progress: 0, stuck: { kind: "not_started", since: "2026-12-13T05:00:00Z" } });
  assert.deepEqual(downloadWords(unstarted, NOW).lead, ["Not started for 5 hrs"]);
  const since = "2026-12-10T09:00:00Z";
  const stalled = progress({ progress: 0.4, message: "stalled", stuck: { kind: "stalled", since } });
  assert.deepEqual(downloadWords(stalled, NOW).lead, ["Stalled for 3 days 1 hr", "40%"]);
  const brief = progress({ stuck: { kind: "stalled", since: "2026-12-13T09:48:00Z" } });
  assert.deepEqual(downloadWords(brief, NOW).lead, ["Stalled for 12 mins", "25%"]);
});

test("each state's bar has one state word", () => {
  // As qBittorrent reports each (torrent.rs `download_state`).
  const queued = progress({ state: "queued", progress: 0, reported_state: "queuedDL" });
  assert.deepEqual(downloadWords(queued, NOW).lead, ["Queued"]);
  const checking = progress({ state: "queued", reported_state: "checkingDL", message: "checking" });
  // #1878: the client's own word sits behind the bar's question mark, never in it.
  assert.deepEqual(downloadWords(checking, NOW).lead, ["Queued"]);
  const stalled = progress({ reported_state: "stalledDL", bytes_per_second: 0, seconds_left: null, message: "stalled" });
  assert.deepEqual(downloadWords(stalled, NOW).lead, ["25%", "↓ 0 B/s"]);
  const completed = progress({ state: "completed", progress: 1, bytes_done: 100_000_000, reported_state: "uploading" });
  assert.deepEqual(downloadWords(completed, NOW), { lead: ["Downloaded"], rest: ["100 MB of 100 MB"] });
  const paused = progress({ state: "paused", reported_state: "stoppedDL" });
  assert.deepEqual(downloadWords(paused, NOW).lead, ["Paused"]);
  const stopped = progress({ state: "error", reported_state: "error" });
  assert.deepEqual(downloadWords(stopped, NOW).lead, ["Error"]);
  const missing = progress({ state: "error", reported_state: "missingFiles", message: "files missing" });
  assert.deepEqual(downloadWords(missing, NOW).lead, ["Error"]);
});

test("a Title page re-reads its State and Episodes once a stored Download of its Part leaves the client's queue (#823)", () => {
  const page = {
    title: { id: "title_1" },
    seasons: [{ season: 29, parts: [{ id: "part_1" }] }],
    downloads: [progress({ state: "queued", progress: 0 })],
  } as unknown as TitleGetOutput;
  const stored = (download: DownloadProgress): Nudge => ({ name: "download", download });
  assert.equal(rereadsTitle(stored(progress({ state: "queued", progress: 0.01 })), page), false, "progress alone");
  assert.equal(rereadsTitle(stored(progress()), page), true, "queued to downloading");
  assert.equal(rereadsTitle(stored(progress({ part_ids: ["part_9"] })), page), false, "another Title's");
  assert.equal(rereadsTitle(stored(progress({ client_download_id: "new" })), page), true, "not shown yet");
  assert.equal(rereadsTitle({ name: "downloads", downloads: [progress()] }, page), false, "a batch is not stored");
  assert.equal(rereadsTitle({ name: "job", job_id: "job_1" }, page), true);
  assert.equal(rereadsTitle({ name: "scan", media_path_id: "films", running: false }, page), true, "a scan ended");
  assert.equal(rereadsTitle({ name: "scan", media_path_id: "films", running: true }, page), false, "a scan started");
});

// #1878, mutation: `wordChanged` compares `state` alone: a Download turning stuck leaves the Want's State stale.
test("a Title page re-reads once a stored Download of its Part turns stuck, so its State reads the same word", () => {
  const page = {
    title: { id: "title_1" },
    seasons: [{ season: 1, parts: [{ id: "part_1" }] }],
    downloads: [progress()],
  } as unknown as TitleGetOutput;
  const stored = (download: DownloadProgress): Nudge => ({ name: "download", download });
  const since = "2026-12-13T09:00:00Z";
  assert.equal(rereadsTitle(stored(progress({ progress: 0.3 })), page), false, "progress alone");
  assert.equal(rereadsTitle(stored(progress({ stuck: { kind: "not_started", since } })), page), true);
  assert.equal(rereadsTitle(stored(progress({ stuck: { kind: "stalled", since } })), page), true);
});

test("a report's age shows only once stale, to the second for its first minute", () => {
  const at = Date.parse("2026-12-13T10:00:00Z");
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 1_000), null);
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 5_900), null);
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 6_000), "reported 6 secs ago");
  assert.equal(reportAgeLabel("2026-12-13T10:00:00Z", at + 125_000), "reported 2 mins ago");
});
