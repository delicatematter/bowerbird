// pnpm check
import assert from "node:assert/strict";
import { test } from "node:test";
import type { LiveMessage } from "../src/live-hub.ts";
import { keepDownloads, liveDownload, liveSummary, rereadsDownloadList, rereadsLibrary, rereadsTitle } from "../src/live-downloads.ts";
import type { DownloadProgress, DownloadSummary, Nudge, TitleReadOutput } from "../src/types.ts";
import { STATES } from "../src/states.ts";
import { downloadWords, reportAgeLabel } from "../src/words.ts";
import { numbersIn } from "./numbers-in.ts";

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

test("the Downloads page re-reads the client on an event, a job moving or a save, never on progress", () => {
  assert.equal(rereadsDownloadList(batch([progress()])), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "download", download: progress() } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "feed", tracker_id: "tracker_x" } }), false);
  assert.equal(rereadsDownloadList({ kind: "nudge", nudge: { name: "job", job_id: "job_x" } }), true);
  // A page's save, so a saved client address is tested at once.
  assert.equal(rereadsDownloadList({ kind: "reload" }), true);
  // 30 batches, a minute of a page open: no `download_list` call.
  const calls = Array.from({ length: 30 }, () => batch([progress()])).filter(rereadsDownloadList).length;
  assert.equal(calls, 0);
});

test("the library re-reads on a download it does not show, never on a batch", () => {
  const shown = (id: string) => id === "abc";
  const other = progress({ client_download_id: "zzz" });
  const calls = Array.from({ length: 30 }, () => batch([other])).filter((c) => rereadsLibrary(c, shown));
  assert.equal(calls.length, 0);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "download", download: progress() } }, shown), false);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "download", download: other } }, shown), true);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "job", job_id: "job_x" } }, shown), true);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "restarting", seconds: 3 } }, shown), false);
  assert.equal(rereadsLibrary({ kind: "nudge", nudge: { name: "cleanup" } }, shown), false);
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
  assert.equal(drawn.moving, false);
  keepDownloads(batch([progress({ state: "completed", progress: 1 })]));
  assert.equal(liveSummary(row).moving, true, "complete before the list is read again");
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

test("a stuck download leads with its word and how long, then its percent once it has one", () => {
  const lead = (over: Partial<DownloadProgress>) => downloadWords(progress(over), NOW).lead.map(numbersIn);
  assert.deepEqual(lead({ progress: 0, stuck: { kind: "not_started", since: "2026-12-13T05:00:00Z" } }), [["5"]]);
  assert.deepEqual(lead({ progress: 0.4, message: "stalled", stuck: { kind: "stalled", since: "2026-12-10T09:00:00Z" } }), [["3", "1"], ["40"]]);
});

test("a bar that is not downloading leads with its one state word, never the client's own", () => {
  const lead = (over: Partial<DownloadProgress>) => downloadWords(progress(over), NOW).lead;
  // As qBittorrent reports each (torrent.rs `download_state`).
  assert.deepEqual(lead({ state: "queued", progress: 0, reported_state: "queuedDL" }), [STATES.queued.word]);
  // The client's own word sits behind the bar's question mark, never in it.
  assert.deepEqual(lead({ state: "queued", reported_state: "checkingDL", message: "checking" }), [STATES.queued.word]);
  assert.deepEqual(lead({ state: "paused", reported_state: "stoppedDL" }), [STATES.paused.word]);
  assert.deepEqual(lead({ state: "error", reported_state: "missingFiles", message: "files missing" }), [STATES.error.word]);
  assert.deepEqual(lead({ reported_state: "stalledDL", bytes_per_second: 0, seconds_left: null, message: "stalled" }).map(numbersIn), [["25"], ["0"]]);
  const completed = progress({ state: "completed", progress: 1, bytes_done: 100_000_000, reported_state: "uploading" });
  assert.deepEqual(downloadWords(completed, NOW), { lead: [STATES.processing.word], rest: ["100 MB of 100 MB"] });
});

test("a title page re-reads its State and Episodes once a stored download of its part leaves the client's queue", () => {
  const page = {
    title: { id: "title_1" },
    seasons: [{ season: 29, parts: [{ id: "part_1" }] }],
    downloads: [progress({ state: "queued", progress: 0 })],
  } as unknown as TitleReadOutput;
  const stored = (download: DownloadProgress): Nudge => ({ name: "download", download });
  assert.equal(rereadsTitle(stored(progress({ state: "queued", progress: 0.01 })), page), false, "progress alone");
  assert.equal(rereadsTitle(stored(progress()), page), true, "queued to downloading");
  assert.equal(rereadsTitle(stored(progress({ part_ids: ["part_9"] })), page), false, "another title's");
  assert.equal(rereadsTitle(stored(progress({ client_download_id: "new" })), page), true, "not shown yet");
  assert.equal(rereadsTitle({ name: "downloads", downloads: [progress()] }, page), false, "a batch is not stored");
  assert.equal(rereadsTitle({ name: "job", job_id: "job_1" }, page), true);
  assert.equal(rereadsTitle({ name: "scan", media_path_id: "films", running: false }, page), true, "a scan ended");
  assert.equal(rereadsTitle({ name: "scan", media_path_id: "films", running: true }, page), false, "a scan started");
});

test("a title page re-reads once a stored download of its part turns stuck, so its State reads the same word", () => {
  const page = {
    title: { id: "title_1" },
    seasons: [{ season: 1, parts: [{ id: "part_1" }] }],
    downloads: [progress()],
  } as unknown as TitleReadOutput;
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
  assert.deepEqual(numbersIn(reportAgeLabel("2026-12-13T10:00:00Z", at + 6_000) ?? undefined), ["6"]);
  assert.deepEqual(numbersIn(reportAgeLabel("2026-12-13T10:00:00Z", at + 125_000) ?? undefined), ["2"]);
});
