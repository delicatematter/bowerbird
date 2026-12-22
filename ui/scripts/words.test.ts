// pnpm check
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { Comparison, DownloadProgress, Fact, Feed, LevelSummary, ListedTracker, Missed, Quality, Score, Title, TitleFile, Tracks, WantProgress, WantState } from "../src/types.ts";
import {
  audioFacts,
  daysAhead,
  sharedWords,
  shortQuality,
  sizeHeading,
  sizeSpan,
  subtitleFacts,
  videoFacts,
  levelName,
  feedError,
  shownError,
  holdWords,
  trackersOnWords,
  type TrackerState,
  differenceCell,
  reasonLine,
  comparisonWords,
  saveRefusalWords,
  stateNote,
  undated,
  factCell,
  scoreParts,
  sizeTextLabel,
  targetLabel,
  episodeName,
  spanMinutes,
  choiceWords,
  CLIENT_STATE_WORDS,
  configItemWords,
  configKindMany,
  countsWords,
  downloadWord,
  DECIDED_BY_WORDS,
  groupWords,
  headerLabels,
  trackLines,
  heldHdrLabel,
  inClientWords,
  isFrequency,
  trackerOn,
  trackerState,
  jobWord,
  ATTEMPT_OUTCOME_LABEL,
  TRACKER_STATE_WORDS,
  nameAndYear,
  newestFirst,
  notFoundLabel,
  partWord,
  percentValue,
  perHour,
  perHourWithin,
  rateBytes,
  revisionWord,
  releaseWords,
  scanNews,
  scanWords,
  scopeLabel,
  adapterSavedWords,
  seedingWords,
  sizeBytes,
  sizeLabel,
  sizeRange,
  spanSeconds,
  titleState,
  tone,
  momentLabel,
  wantLine,
  WANT_STATE_LABEL,
  WARNING_CLOSED_LABEL,
  WARNING_KIND_LABEL,
  warningWord,
  withoutYear,
  qualityLabel,
  qualityLead,
} from "../src/words.ts";
import { HINTS } from "../src/hints.ts";

test("a Span reads as the server reads it", () => {
  assert.equal(spanSeconds("1w2d"), 9 * 86_400);
  assert.equal(spanSeconds("2h15s"), 7_215);
  assert.equal(spanSeconds("1d"), spanSeconds("24h"));
  assert.equal(spanSeconds("0s"), 0);
  for (const wrong of ["", "7", "-1d", "1.5h", "1y", "1h1d", "1d1d", "1D", "4294967296s"]) assert.equal(spanSeconds(wrong), null, wrong);
});

test("a Frequency reads as the server reads it", () => {
  for (const text of ["4/h", "10/m", "1000/d", "1/2h", "0/h", "3/1h30m"]) assert.ok(isFrequency(text), text);
  for (const wrong of ["", "4", "4/", "/h", "4/0s", "-4/h", "4.5/h", "4/x", "4/H", "4/h1d", "4294967296/h"]) assert.ok(!isFrequency(wrong), wrong);
});

test("a Size, Rate and Percent read as the server reads them", () => {
  assert.equal(sizeBytes("700MB"), 7e8);
  assert.equal(sizeBytes("1.5TB"), 1.5e12);
  assert.equal(sizeBytes("2.222222222GB"), 2_222_222_222);
  assert.equal(sizeBytes("0GB"), 0);
  for (const wrong of ["", "40", "40 GB", "40gb", "40GiB", "-1GB", ".5GB", "5.GB", "0.5B", "1.0000000001GB", "99999999TB"]) {
    assert.equal(sizeBytes(wrong), null, wrong);
  }
  assert.equal(rateBytes("1.8GB/h"), 1.8e9);
  for (const wrong of ["1.8GB", "1.8GB/m", "1.8/h", "1.8"]) assert.equal(rateBytes(wrong), null, wrong);
  assert.equal(percentValue("12.5%"), 12.5);
  for (const wrong of ["10", "-1%", "1e2%", ".5%", "10 %"]) assert.equal(percentValue(wrong), null, wrong);
});

test("a closed Warning reads as its end, never as the failure it was", () => {
  for (const [kind, label] of Object.entries(WARNING_KIND_LABEL)) {
    const closed = WARNING_CLOSED_LABEL[kind as keyof typeof WARNING_CLOSED_LABEL];
    assert.notEqual(closed.toLowerCase(), label.toLowerCase(), kind);
  }
  for (const client of ["off", "down", "refused"] as const) {
    const closed = WARNING_CLOSED_LABEL.client_unavailable;
    assert.notEqual(closed.toLowerCase(), warningWord({ kind: "client_unavailable", client }).toLowerCase(), client);
  }
});

test("a relay that refuses this Bowerbird reads Too old, and its close reads closed", () => {
  assert.equal(WARNING_KIND_LABEL.relay_too_old, "Too old");
  assert.equal(WARNING_CLOSED_LABEL.relay_too_old, "closed");
});

test("a Media path overlapping the save path reads Overlap, and its close reads apart", () => {
  assert.equal(WARNING_KIND_LABEL.save_path_overlap, "Overlap");
  assert.equal(WARNING_CLOSED_LABEL.save_path_overlap, "apart");
});

test("the download client's Warning says its state: one not set up was never asked", () => {
  const kind = "client_unavailable";
  assert.equal(warningWord({ kind, client: "off" }), "Not set up");
  assert.equal(warningWord({ kind, client: "down" }), "Not answering");
  assert.equal(warningWord({ kind, client: "refused" }), "Refused");
});

test("a held file that will not open reads Cannot open, not Incomplete", () => {
  assert.equal(warningWord({ kind: "file_incomplete", reason: "cannot open" }), "Cannot open");
});

test("a held film shows Upgrading while a Job upgrades it, a Download's percent once it downloads", () => {
  const film = {
    title: { kind: "film" } as Title,
    parts_out: 1,
    parts_available: 1,
    parts_unreleased: 0,
   
    want_state: null,
    downloads: [],
    upgrading: false,
    unchecked: null,
  };
  assert.deepEqual(titleState(film), { word: "In Library", tone: undefined });
  assert.deepEqual(titleState({ ...film, upgrading: true }), { word: "Upgrading" });
  const download = { state: "downloading", progress: 0.4, bytes: null } as Parameters<typeof titleState>[0]["downloads"][number];
  assert.equal(titleState({ ...film, upgrading: true, downloads: [download] }).word, "Downloading 40%");
});

test("a Library card reads its Want's word, a film's too", () => {
  const card = {
    title: { kind: "film" } as Title,
    parts_out: 1,
    parts_available: 1,
    parts_unreleased: 0,
   
    downloads: [],
    upgrading: false,
    unchecked: null,
  };
  assert.equal(titleState({ ...card, want_state: "available" }).word, "In Library");
  assert.equal(titleState({ ...card, want_state: "off_target" }).word, "In Library");
  assert.equal(titleState({ ...card, want_state: "canceled" }).word, "Canceled");
  assert.equal(titleState({ ...card, title: { kind: "show" } as Title, want_state: "may_return" }).word, "May return");
});

test("a show with no Parts reads its Want's word, Not wanted without one (#1777)", () => {
  const show = { parts_out: 0, parts_available: 0, parts_unreleased: 0, title: { kind: "show" } as Title, downloads: [], upgrading: false, unchecked: null };
  assert.equal(titleState({ ...show, want_state: "unreleased" }).word, "Not out yet");
  assert.equal(titleState({ ...show, want_state: "not_matched" }).word, "Looking up");
  // A match kept apart from another Title waits on a person, not on a lookup.
  assert.deepEqual(titleState({ ...show, want_state: "not_merged" }), { word: "Not merged", tone: "trouble" });
  assert.equal(titleState({ ...show, want_state: "needs_pick" }).word, "Needs a match");
  assert.deepEqual(titleState({ ...show, want_state: null }), { word: "Not wanted", tone: "off" });
});

test("a held film whose file is not whole reads why, not In Library (#1865)", () => {
  const film = {
    title: { kind: "film" } as Title,
    parts_out: 1,
    parts_available: 1,
    parts_unreleased: 0,
   
    want_state: null,
    downloads: [],
    upgrading: false,
    unchecked: "unreadable" as const,
  };
  assert.deepEqual(titleState(film), { word: "Unreadable", tone: "trouble" });
  assert.equal(titleState({ ...film, unchecked: "cut_short" }).word, "Cut short");
  assert.equal(titleState({ ...film, want_state: "missing" }).word, "Missing", "a Want's word first");
  assert.equal(titleState({ ...film, title: { kind: "show" } as Title }).word, "In Library", "one episode is not the show");
});

test("every Want state has a short word and a line behind its question mark", () => {
  for (const [state, word] of Object.entries(WANT_STATE_LABEL)) {
    assert.ok(word.split(" ").length <= 3, state);
    assert.ok(HINTS[`want.${state as WantState}`], state);
  }
  assert.deepEqual(
    Object.keys(HINTS).flatMap((id) => (/^want\.[a-z_]+$/.test(id) ? [id.slice(5)] : [])).sort(),
    Object.keys(WANT_STATE_LABEL).sort(),
  );
  assert.equal(WANT_STATE_LABEL.available, "In Library");
  assert.equal(WANT_STATE_LABEL.off_target, "In Library");
});

// #2017.
test("a Want state's help is plain words a person can act on, no stage name", () => {
  for (const [state, help] of Object.entries(HINTS).filter(([id]) => id.startsWith("want."))) {
    assert.doesNotMatch(help, /\b(Processor|Placer|Guard)s?\b/, state);
  }
});

const progress = (more: Partial<WantProgress>): WantProgress => ({
  available: 0,
  choosing: 0,
  downloading: 0,
  missing: 0,
  parts: 0,
  processing: 0,
  queued: 0,
  searching: 0,
  unreleased: 0,
  wants_better: 0,
  ...more,
});
const line = (state: WantState, more: Partial<Parameters<typeof wantLine>[0]> = {}) =>
  wantLine({ state, matched: true, progress: progress({}), out_date: null, refusals: 0, title: { kind: "show" }, ...more });

test("a Want's second line: what is missing, to upgrade and next", () => {
  const p = progress({ parts: 20, available: 15, missing: 2, unreleased: 3, wants_better: 3 });
  assert.deepEqual(line("unreleased", { progress: p, out_date: "2027-01-14" }).words, [
    "2 missing",
    "3 to upgrade",
    "next 14 Jan 2027",
  ]);
  const all = progress({ parts: 24, available: 24, wants_better: 6 });
  assert.deepEqual(line("may_return", { progress: all }).words, ["6 to upgrade"]);
  assert.deepEqual(line("available", { progress: all }).words, [], "#2620: a done Want says no count, the card says 24 of 24, and it upgrades nothing");
  const off = progress({ parts: 24, available: 24, wants_better: 6, off_target: 2 });
  assert.deepEqual(line("off_target", { progress: off }).words, ["2 to upgrade"], "#2142: only the files off target");
  assert.deepEqual(line("canceled", { progress: all }).words, []);
  assert.deepEqual(line("not_matched", { matched: false }).words, []);
  assert.deepEqual(line("unreleased", { title: { kind: "film" }, out_date: "2027-03-02" }).words, ["out 2 Mar 2027"]);
});

// #2197: what the last search saw is the Last search row's (`AttemptFacts`), never the line's.
test("a missing Want's line counts what is missing and how many were refused", () => {
  const got = line("missing", { progress: progress({ parts: 10, available: 8, missing: 2 }), refusals: 3 });
  assert.deepEqual(got, { words: ["2 missing"], refused: 3 });
  assert.equal(line("downloading", { refusals: 3 }).refused, 0, "only while nothing runs for it");
});

test("a Scope's line names the seasonless Parts it takes", () => {
  const only = { selection: { seasons: [], seasonless: true }, future: false };
  assert.equal(scopeLabel(only, "show"), "Episodes with no season");
  const two = { selection: { seasons: [2], seasonless: true }, future: false };
  assert.equal(scopeLabel(two, "show"), "Season 2, Episodes with no season");
});

test("seasons newest first, an unnumbered group after them, Specials last", () => {
  const seasons = [0, 1, null, 3, 2].map((season) => ({ season }));
  assert.deepEqual(
    newestFirst(seasons).map((group) => group.season),
    [3, 2, 1, null, 0],
  );
});

test("the one Library is named once; other Config items by kind and id", () => {
  assert.equal(configItemWords("library", "library"), "Library");
  assert.equal(configItemWords("profile", "hd"), "Profile hd");
});

test("what a person sets up reads Tracker, never Indexer (#1225)", () => {
  assert.equal(WANT_STATE_LABEL.no_tracker, "No Tracker");
  assert.equal(HINTS["want.no_tracker"], "No Tracker is set up to search.");
  assert.equal(HINTS["want.searching"], "Bowerbird is asking the Trackers now.");
  assert.equal(configKindMany("tracker"), "Trackers");
  assert.equal(configKindMany("adapter"), "Adapters");
  assert.equal(configItemWords("tracker", "lantern"), "Tracker lantern");
  assert.equal(configItemWords("adapter", "lantern"), "Adapter lantern");
  assert.equal(DECIDED_BY_WORDS.indexer, "Tracker priority");
  assert.equal(WARNING_KIND_LABEL.indexer_failing, "Failing");
  assert.equal(WARNING_KIND_LABEL.tracker_unavailable, "Not answering");
});

test("a Tracker's state: not set up unlisted, then off, sign-in stopped, refused, paused, failing, down, working, not checked", () => {
  const listed = (more: Partial<ListedTracker> = {}) =>
    ({ id: "td", rate_limit: { calls: "10/m", at_once: 5 }, standing: "none", ...more }) as ListedTracker;
  const feed = (more: Partial<Feed>) => ({ polled_at: "2026-12-13T04:00:00Z", worked_at: "2026-12-13T04:00:00Z", error: null, failing: null, ...more }) as Feed;
  const paused = { refused_until: "2026-12-13T05:00:00Z" };
  assert.equal(trackerState(undefined, undefined, false), "unset");
  const hold = { since: "2026-12-13T03:00:00Z", why: "unanswered", message: "x" } as const;
  assert.equal(trackerState(listed({ standing: "sign_in_held", sign_in_hold: hold, ...paused }), feed({ failing: "x" }), false), "off");
  assert.equal(trackerState(listed({ standing: "sign_in_held", sign_in_hold: hold, ...paused }), feed({ failing: "x" }), true), "sign_in_held");
  assert.equal(trackerState(listed({ standing: "refused", ...paused }), feed({ failing: "x" }), true), "refused");
  assert.equal(trackerState(listed(paused), feed({ failing: "x" }), true), "paused");
  assert.equal(trackerState(listed(), feed({ failing: "x", error: "y" }), true), "failing");
  const unanswered = { unanswered_since: "2026-12-13T03:00:00Z" };
  assert.equal(trackerState(listed({ standing: "refused" }), feed(unanswered), true), "refused");
  assert.equal(trackerState(listed({ standing: "signed_in" }), feed(unanswered), true), "down");
  assert.equal(trackerState(listed(), feed({ has_feed: false, polled_at: null, ...unanswered }), true), "down");
  assert.equal(trackerState(listed({ standing: "working" }), feed({ error: "y" }), true), "working", "a search answered since the poll failed");
  assert.equal(trackerState(listed({ standing: "signed_in" }), feed({}), true), "working");
  assert.equal(trackerState(listed({ standing: "working" }), feed({}), true), "working");
  assert.equal(trackerState(listed(), feed({}), true), "working");
  // #2208.
  assert.equal(trackerState(listed(), undefined, true), "not_read", "never called");
  assert.equal(trackerState(listed(), feed({ polled_at: null, worked_at: null }), true), "not_read", "its Feed never polled");
  // #2237.
  assert.equal(trackerState(listed(), feed({ worked_at: null, error: "y" }), true), "not_read", "a poll that failed did not work");
  assert.equal(trackerState(listed(), feed({ has_feed: false, polled_at: null }), true), "working", "a search answered, no Feed, no Access");
  // A Tracker Config leaves out reads Invalid, not Not set up beside Invalid.
  assert.equal(trackerState(undefined, undefined, true, true), "ignored");
  assert.equal(trackerState(undefined, undefined, true), "unset");
  assert.equal(trackerOn("ignored"), false);
  assert.equal(TRACKER_STATE_WORDS.off, "Off");
  assert.equal(trackerOn("off"), false);
});

test("an episode row says its state once: the second column holds the client's percent, or nothing", () => {
  assert.equal(partWord({ state: "downloading", choosing: false, queued: false }, { state: "queued" }), "Queued");
  assert.equal(inClientWords({ progress: 0 }), null);
  assert.equal(partWord({ state: "downloading", choosing: false, queued: false }, { state: "downloading" }), "Downloading");
  assert.equal(inClientWords({ progress: 0.426 }), "42%");
  assert.equal(partWord({ state: "available", choosing: false, queued: false }), "In Library");
});

test("a Part reads as its Want counts it: Choosing while its Job collects, Queued until its Download starts (#827)", () => {
  assert.equal(partWord({ state: "searching", choosing: true, queued: false }), "Choosing");
  assert.equal(partWord({ state: "searching", choosing: false, queued: true }), "Queued");
  assert.equal(partWord({ state: "downloading", choosing: false, queued: true }, { state: "downloading" }), "Downloading");
  assert.equal(partWord({ state: "searching", choosing: false, queued: false }), "Searching");
});

const stuck = (kind: "not_started" | "stalled") => ({ kind, since: "2026-12-01T00:00:00Z" });

// #1878.
test("a running Download reads one word, from its state as served, in the Want's order", () => {
  const moving = { state: "downloading", stopping: false, stuck: null } as const;
  assert.equal(downloadWord(moving), "Downloading");
  assert.equal(downloadWord({ ...moving, stuck: stuck("not_started") }), "Not started");
  assert.equal(downloadWord({ ...moving, stuck: stuck("stalled") }), "Stalled");
  assert.equal(downloadWord({ ...moving, state: "queued", stuck: stuck("stalled") }), "Queued");
  assert.equal(downloadWord({ ...moving, stopping: true, stuck: stuck("stalled") }), "Stopping");
  for (const kind of ["not_started", "stalled"] as const) {
    assert.equal(downloadWord({ ...moving, stuck: stuck(kind) }), WANT_STATE_LABEL[kind], "the Want's word");
  }
});

// #1878.
test("a running Job in Fetch reads its Download's word", () => {
  const job = { state: "running", stage: "fetch", shadowed_at: null } as const;
  const download = { state: "downloading", stopping: false, stuck: stuck("not_started") } as const;
  assert.equal(jobWord(job, download).word, "Not started");
  assert.equal(jobWord(job, { ...download, stuck: stuck("stalled") }).word, "Stalled");
  assert.equal(jobWord(job, { ...download, state: "queued", stuck: null }).word, "Queued");
  assert.equal(jobWord(job, { ...download, stuck: null }).word, "Downloading");
  assert.equal(jobWord(job).word, "Downloading", "no Download read yet");
  assert.equal(jobWord({ ...job, stage: "process" }, download).word, "Processing", "a done Download stays in the client");
});

// #1878.
test("a Library card reads a stuck Download as the Want does, and Client down before it", () => {
  const download = (over: object) => ({ state: "downloading", stopping: false, stuck: null, progress: 0, bytes: null, ...over });
  const card = {
    title: { kind: "show" } as Title,
    parts_out: 2,
    parts_available: 0,
    parts_unreleased: 0,
   
    want_state: "not_started",
    downloads: [download({ stuck: stuck("not_started") }), download({ progress: 0.5 })],
    upgrading: false,
    unchecked: null,
  } as unknown as Parameters<typeof titleState>[0];
  assert.equal(titleState(card).word, "Not started");
  const both = { ...card, downloads: [...card.downloads, download({ stuck: stuck("stalled") })] } as typeof card;
  assert.equal(titleState(both).word, "Stalled", "the Want's order");
  assert.equal(titleState({ ...card, want_state: "client_down" }).word, "Client down");
});

// #1989.
test("a Library card reads a paused or failed Download as the Want does, in the Want's order", () => {
  const download = (over: object) => ({ state: "downloading", stopping: false, stuck: null, progress: 0.5, bytes: null, ...over });
  const card = {
    title: { kind: "show" } as Title,
    parts_out: 2,
    parts_available: 0,
    parts_unreleased: 0,
   
    want_state: "paused",
    downloads: [download({ state: "paused", progress: 0 }), download({})],
    upgrading: false,
    unchecked: null,
  } as unknown as Parameters<typeof titleState>[0];
  assert.deepEqual(titleState(card), { word: "Paused", tone: tone("paused") });
  const stalled = { ...card, downloads: [...card.downloads, download({ stuck: stuck("stalled") })] } as typeof card;
  assert.equal(titleState(stalled).word, "Stalled", "the Want's order");
  const failed = { ...stalled, downloads: [...stalled.downloads, download({ state: "error" })] } as typeof card;
  assert.deepEqual(titleState(failed), { word: "Error", tone: tone("error") });
  assert.equal(WANT_STATE_LABEL.paused, downloadWord(download({ state: "paused" })), "one word for one state");
  assert.equal(WANT_STATE_LABEL.error, downloadWord(download({ state: "error" })), "one word for one state");
});

test("a Shadow choice's Job reads Shadowed, never Downloading (#1236); its Part reads the server's state (#3079)", () => {
  assert.equal(partWord({ state: "missing", choosing: false, queued: false }), "Missing");
  assert.equal(countsWords({ parts: 2, available: 1, missing: 1 }, "episode"), "1 of 2 episodes in Library · 1 missing");
  const job = { state: "running", stage: "fetch", shadowed_at: "2026-12-14T10:00:00Z" } as const;
  assert.equal(jobWord(job, false).word, "Shadowed");
  assert.equal(jobWord({ ...job, shadowed_at: null }, false).word, "Downloading");
});

test("a stuck Download's Part reads Not started or Stalled (#1055)", () => {
  const part = { state: "downloading", choosing: false, queued: false } as const;
  const since = "2026-12-13T05:00:00Z";
  assert.equal(partWord(part, { state: "downloading", stuck: { kind: "not_started", since } }), "Not started");
  assert.equal(partWord(part, { state: "downloading", stuck: { kind: "stalled", since } }), "Stalled");
});

test("a show's Episodes line leaves out the word its State says (#824)", () => {
  const show = { parts: 337, available: 0, downloading: 1 };
  assert.equal(countsWords(show, "episode", "Downloading"), "0 of 337 episodes in Library");
  assert.equal(countsWords({ ...show, missing: 2 }, "episode", "Downloading"), "0 of 337 episodes in Library · 2 missing");
  assert.equal(countsWords({ parts: 337, available: 1 }, "episode", "In Library"), "1 of 337 episodes");
  assert.equal(countsWords({ parts: 337, available: 0, queued: 1 }, "episode", "Queued"), "0 of 337 episodes in Library");
  assert.equal(countsWords({ parts: 12, available: 3, missing: 9 }), "3 of 12 wanted episodes in Library · 9 missing");
});

test("a Title's Release line says what is looked for, or that nothing is", () => {
  const now = Date.parse("2026-12-22T12:00:00Z");
  const film = (more: object) => ({ title: { kind: "film", locked: false, profile_id: "2160p" }, want: { state: "missing" }, want_state: "missing", media_files: [], ...more }) as unknown as Parameters<typeof releaseWords>[0];
  const part = (more: object) => ({ id: "part_1", state: "missing", release_dates: {}, ...more }) as unknown as Parameters<typeof releaseWords>[1][number];
  const say = (got: object, parts = [part({})], smaller = false) => releaseWords(film(got), parts, smaller, now);
  const held = { part_id: "part_1", level: 1, wants_better: true };
  assert.equal(say({}), "Nothing found yet");
  assert.equal(say({ want: null, want_state: null }), "Not looking");
  assert.equal(say({ want_state: "searching" }), "Searching your Trackers");
  assert.equal(say({ want_state: "unreleased" }, [part({ release_dates: { digital: "2026-12-29" } })]), "Digital release in 7 days");
  assert.equal(say({ want_state: "missing" }, [part({ release_dates: { digital: "2026-12-29" } })]), "Digital release in 7 days", "out in cinemas, its digital date ahead");
  assert.equal(say({ media_files: [held] }), "Looking for a better file");
  assert.equal(say({ media_files: [held] }, [part({})], true), "Looking for a smaller file");
  assert.equal(say({ media_files: [{ ...held, wants_better: false }] }), "On target, not looking");
  const locked = { title: { kind: "film", locked: true, profile_id: "2160p" }, media_files: [held] };
  assert.equal(say(locked), "Locked, not looking");
  const show = { title: { kind: "show", locked: false, profile_id: "1080p" }, media_files: [held] };
  assert.equal(say(show, [part({ id: "part_2" }), part({ id: "part_3" })]), "Looking for 2 missing episodes, and better files for 1");
  assert.equal(say(show, []), "Looking for better files for 1 episode");
});

const running = (more: object) => ({ part_ids: ["part_1"], state: "downloading", progress: 0.61, seconds_left: 240, stuck: null, stopping: false, ...more }) as unknown as DownloadProgress;

test("under a Title's state: how far its Download is, or when it comes out", () => {
  const now = Date.parse("2026-12-22T12:00:00Z");
  const note = (got: object, parts: object[] = []) => stateNote({ title: { kind: "film" }, media_files: [], downloads: [], ...got } as unknown as Parameters<typeof stateNote>[0], parts as Parameters<typeof stateNote>[1], now);
  assert.equal(note({ downloads: [running({})] }), "61%, 4 mins left");
  assert.equal(note({ downloads: [running({ stuck: { kind: "stalled", reason: null, since: "2026-12-22T09:00:00Z" } })] }), "No data for 3 hrs");
  assert.equal(note({ media_files: [{ part_id: "part_1" }], downloads: [running({})] }), "A better file is downloading");
  assert.equal(note({}, [{ release_dates: { digital: "2026-12-29" } }]), "Digital release 29 Dec 2026, in 7 days");
  assert.equal(note({ title: { kind: "show" }, downloads: [running({})] }, [{ id: "part_1", state: "downloading" }, { id: "part_2", state: "missing" }]), "1 episode, 1 missing");
});

test("a refusal says the values behind it, or what its constant means", () => {
  assert.deepEqual(saveRefusalWords({ cause: "shadow", reason: "shadow" }), { word: "Shadow", says: "Bowerbird moves and deletes no files in Shadow" });
  assert.deepEqual(saveRefusalWords({ cause: "taken", reason: "films/Paper Harbor (2018)" }), { word: "Taken", says: "films/Paper Harbor (2018)" });
  assert.deepEqual(saveRefusalWords({ cause: "loose", reason: "loose" }), { word: "Loose", says: undefined });
});

test("a file's header facts: runtime, picture and overall bitrate, each absent until read", () => {
  const file = (more: Partial<TitleFile>) => ({ bytes: 2_700_000_000, ...more }) as TitleFile;
  assert.deepEqual(headerLabels(file({ running_seconds: 7860, width: 3840, height: 1608 })), {
    runtime: "2 hrs 11 mins",
    picture: "3840\u00d71608",
    bitrate: "2.75 Mb/s",
  });
  assert.deepEqual(headerLabels(file({})), { runtime: undefined, picture: undefined, bitrate: undefined });
});

test("#2391: a held file's HDR has three readings, and not known is never SDR", () => {
  const file = (hdr: string | null, hdr_unread: boolean) => ({ quality: { hdr }, hdr_unread }) as TitleFile;
  assert.equal(heldHdrLabel(file("dolby_vision_hdr10", false)), "Dolby Vision + HDR10");
  assert.equal(heldHdrLabel(file(null, false)), "SDR");
  assert.equal(heldHdrLabel(file(null, true)), undefined);
});

test("Proper and Repack only for a redone release", () => {
  assert.equal(revisionWord({ version: 1, repack: false }), undefined);
  assert.equal(revisionWord({ version: 2, repack: false }), "Proper");
  assert.equal(revisionWord({ version: 2, repack: true }), "Repack");
});

test("a measured Rate rounds away from the end it misses (#1009)", () => {
  const level = {
    resolution: "1080p",
    two_hours: { min: "1.8GB", max: "20GB", target: null },
  } as unknown as LevelSummary;
  assert.equal(perHourWithin(10.04e9, level), "10.1 GB/h");
});

test("a far moment reads today and its clock, its day this year, its year when far off (#770)", () => {
  const now = new Date(2026, 11, 13, 9, 0).getTime();
  const at = (year: number, month: number, day: number, hours: number, minutes: number) =>
    new Date(year, month, day, hours, minutes).toISOString();
  assert.equal(momentLabel(at(2026, 11, 13, 17, 33), now), "today 17:33");
  assert.equal(momentLabel(at(2026, 3, 10, 0, 1), now), "10 Apr 00:01");
  assert.equal(momentLabel(at(2038, 3, 10, 0, 1), now), "10 Apr 2038, 00:01");
});

test("a range of Rates reads as saved, never rounded (#828)", () => {
  assert.equal(sizeRange(perHour("4.44GB"), perHour("4.62GB"), "/h"), "2.22 GB/h to 2.31 GB/h");
  assert.equal(sizeRange(null, perHour("4.246913578GB"), "/h"), "up to 2.123456789 GB/h", "to the byte (#1441)");
  assert.equal(sizeRange(perHour("0B"), perHour("400GB"), "/h"), "up to 200 GB/h");
});

test("a Release's Rate reads on the side of its Level's range it is on (#844)", () => {
  const level = {
    resolution: "1080p",
    two_hours: { min: "3GB", max: "4.46GB", target: null },
  } as unknown as LevelSummary;
  assert.equal(perHourWithin(2.234e9, level), "2.24 GB/h");
  assert.equal(perHourWithin(2.24e9, level), "2.24 GB/h");
  assert.equal(perHourWithin(2.226e9, level), "2.23 GB/h");
  assert.equal(perHourWithin(1.499e9, level), "1.49 GB/h");
  assert.equal(perHourWithin(2.230000001e9, level), "2.23 GB/h");
  assert.equal(perHourWithin(525.04e6), "525 MB/h");
  assert.equal(perHourWithin(2.234e9), "2.23 GB/h");
});

test("a measured size reads as `Size::measured` writes it, to three significant digits", () => {
  // The same values as size.rs's a_measured_size_reads_to_three_significant_digits.
  assert.equal(sizeLabel(1_374_191_851), "1.37 GB");
  assert.equal(sizeLabel(65_820_373_811), "65.8 GB");
  assert.equal(sizeLabel(658_249_999), "658 MB");
  assert.equal(sizeLabel(999_500_000), "1 GB");
  assert.equal(sizeLabel(1_234_567_890_123), "1.23 TB");
  assert.equal(sizeLabel(12_000_000_000), "12 GB");
  assert.equal(sizeLabel(512), "512 B");
  assert.equal(sizeLabel(0), "0 B");
});

test("a scan's news names only what is not zero", () => {
  assert.equal(scanNews({ adopted: 0, unmatched: 0, gone: 0 }), "");
  assert.equal(scanNews({ adopted: 2, unmatched: 0, gone: 1 }), "2 new, 1 gone from disk");
});

test("a settings group reads as page words, never a key (#842)", () => {
  assert.equal(groupWords("tmdb.rate_limit"), "Rate limit");
  assert.equal(groupWords("qbittorrent"), "qBittorrent");
  assert.equal(groupWords("tmdb"), "TMDB");
});

test("a choice reads as words, never its stored value (#872)", () => {
  assert.equal(choiceWords("tvdb"), "TheTVDB");
  assert.equal(choiceWords("keep"), "Keep");
  assert.equal(choiceWords("sd"), "SD");
  assert.equal(choiceWords("show"), "Show");
});

test("a Tracker not set up or not answering reads as the download client does (#887)", () => {
  assert.equal(TRACKER_STATE_WORDS.unset, CLIENT_STATE_WORDS.off);
  assert.equal(TRACKER_STATE_WORDS.down, CLIENT_STATE_WORDS.down);
  assert.equal(TRACKER_STATE_WORDS.working, CLIENT_STATE_WORDS.ready);
});

test("an added Adapter says who saved it and when; a built-in one does not (#923)", () => {
  const now = new Date(2026, 11, 13, 9, 0).getTime();
  const savedAt = new Date(2026, 11, 13, 8, 15).toISOString();
  assert.equal(adapterSavedWords({ by: { name: "Ada", removed: false }, saved_at: savedAt }, now), "Ada · 45 mins ago");
  assert.equal(adapterSavedWords({}, now), null);
});

test("a Tracker's seeding rule reads as #1217's decision table names it", () => {
  assert.equal(seedingWords({ managed: false }), "Unmanaged");
  // Conditions saved under Unmanaged are not followed.
  assert.equal(seedingWords({ managed: false, ratio: 2, seed_time: "5d" }), "Unmanaged");
  assert.equal(seedingWords({ managed: true, ratio: 2, seed_time: "5d", remove_when: "any" }), "ratio 2 · 5 days");
  assert.equal(seedingWords({ managed: true, ratio: 2, seed_time: "5d", remove_when: "all" }), "ratio 2 + 5 days");
  for (const when of ["any", "all"] as const) {
    assert.equal(seedingWords({ managed: true, ratio: 1.5, remove_when: when }), "ratio 1.5", when);
    assert.equal(seedingWords({ managed: true, seed_time: "1d12h", remove_when: when }), "1 day 12 hrs", when);
  }
  // `0s` is how a person asks for at once (#1217).
  assert.equal(seedingWords({ managed: true, seed_time: "0s" }), "At once");
  assert.equal(seedingWords({ managed: true, ratio: 2, seed_time: "0s", remove_when: "any" }), "At once");
  assert.equal(seedingWords({ managed: true, ratio: 2, seed_time: "0s", remove_when: "all" }), "ratio 2");
});

test("an ended Job reads what became of its files (#906)", () => {
  const ended = (placed: "held" | "replaced" | "gone" | null) =>
    jobWord({ state: "succeeded", stage: "place", placed }, false).word;
  assert.deepEqual(
    [ended("held"), ended("replaced"), ended("gone"), ended(null)],
    ["In Library", "Replaced", "Gone", "In Library"],
  );
  assert.equal(jobWord({ state: "failed", stage: "place", placed: "replaced" }, false).word, "Failed");
});

// #2147.
test("a canceled download's Job and the Want's last search read one word", () => {
  const job = jobWord({ state: "failed", stage: "fetch", outcome: "canceled" });
  assert.deepEqual([job.word, ATTEMPT_OUTCOME_LABEL.canceled], ["Canceled", "Canceled"]);
});

test("a film's one missing file reads Not found, a show's are counted, none reads nothing", () => {
  assert.equal(notFoundLabel("film", 1), "Not found");
  assert.equal(notFoundLabel("film", 2), "2 not found");
  assert.equal(notFoundLabel("show", 1), "1 not found");
  assert.equal(notFoundLabel("show", 3), "3 not found");
  assert.equal(notFoundLabel("show", 0), undefined);
});

// #572: a source may name a show "The Quiet Harbor (2018)" to tell it from an older namesake.
test("a name that carries its year shows the year once", () => {
  assert.equal(nameAndYear("The Quiet Harbor (2018)", 2018), "The Quiet Harbor (2018)");
  assert.equal(nameAndYear("The Quiet Harbor", 2018), "The Quiet Harbor (2018)");
  assert.equal(nameAndYear("The Quiet Harbor (2015)", 2018), "The Quiet Harbor (2015) (2018)");
  assert.equal(nameAndYear("The Quiet Harbor (2018)", null), "The Quiet Harbor (2018)");
  assert.equal(withoutYear("The Quiet Harbor (2018)", 2018), "The Quiet Harbor");
  assert.equal(withoutYear("The Quiet Harbor (UK)", 2018), "The Quiet Harbor (UK)");
});

// #1486: a served measured value carries its unit in the value, not the key.
test("a served Size and Span read as a page writes them", () => {
  assert.equal(sizeTextLabel("450.412345678GB"), "450 GB");
  assert.equal(sizeTextLabel(null), "");
  // Design rule 43.
  assert.equal(targetLabel({ rate: "9GB/h", tolerance: "20%" }), "target 9 GB/h ±20%");
  assert.equal(spanMinutes("2h11m"), 131);
  assert.equal(spanMinutes("1h30s"), 61);
  assert.equal(spanMinutes(undefined), undefined);
});

// #1887.
test("a moment reads ago for a day back, in minutes for an hour ahead, else its clock and day", () => {
  const now = Date.parse("2026-12-14T12:00:00");
  const ahead = (seconds: number) => new Date(now + seconds * 1000).toISOString();
  assert.equal(momentLabel(ahead(-30), now, true), "now", "a due moment passed reads now");
  assert.equal(momentLabel(ahead(-5), now), "just now");
  assert.equal(momentLabel(ahead(-30), now), "30 secs ago");
  assert.equal(momentLabel(ahead(-5 * 60), now), "5 mins ago");
  assert.equal(momentLabel(ahead(-3 * 3600), now), "3 hrs ago");
  assert.equal(momentLabel(ahead(-2 * 86400), now), "12 Dec 12:00");
  assert.equal(momentLabel(ahead(45), now), "in 45 secs");
  assert.equal(momentLabel(ahead(5 * 60), now), "in 5 mins");
  assert.equal(momentLabel(ahead(3 * 3600 + 60), now), "today 15:01", "later today: today and its clock");
  assert.equal(momentLabel(ahead(23 * 3600), now), "15 Dec 11:00", "not today: its day");
  assert.equal(momentLabel(ahead(2 * 86400), now), "16 Dec 12:00");
});


// #2006.
test("an episode name all in capitals reads word by word; a mixed or one-word name is kept", () => {
  assert.equal(episodeName("THE LONG WALK HOME (PART ONE)"), "The Long Walk Home (Part One)");
  assert.equal(episodeName("DON'T LOOK BACK"), "Don't Look Back");
  assert.equal(episodeName("THE RECKONING, PART II"), "The Reckoning, Part II");
  assert.equal(episodeName("The FBI Files"), "The FBI Files");
  assert.equal(episodeName("UFO"), "UFO");
  assert.equal(episodeName("UFO 2"), "UFO 2");
  assert.equal(undated("November 16, 2025: Public Media"), "Public Media");
  assert.equal(undated("June 5, 2025"), "June 5, 2025");
});

// #1884, #1882, #1892 (vocabulary.md, "Miss reasons").
test("search and match outcomes, a stuck Download, a miss and a source each read one plain name", async () => {
  const w = await import("../src/words.ts");
  assert.deepEqual([w.ATTEMPT_OUTCOME_LABEL.none_fit, w.ATTEMPT_OUTCOME_LABEL.not_found], [w.NONE_FITS_LABEL, "No match"]);
  assert.notEqual(w.NO_MATCH_LABEL, w.NOT_FOUND, "a missing match is not a missing file");
  assert.equal(HINTS["want.not_matched"].includes(w.NOT_FOUND), false);
  // Not matched and No match read as one word.
  assert.equal(w.WANT_STATE_LABEL.not_matched, "Looking up");
  assert.deepEqual([w.filesNotFoundLabel(0), w.filesNotFoundLabel(1), w.filesNotFoundLabel(3)], [undefined, "File not found", "3 files not found"]);
  assert.equal(w.stuckWords({ kind: "stalled", since: "2026-12-11T10:00:00Z" }, Date.parse("2026-12-14T10:00:00Z")), "Stalled for 3 days");
  assert.equal(w.reportAgeLabel("2026-12-14T10:00:00Z", Date.parse("2026-12-14T10:00:09Z")), "reported 9 secs ago");
  const best = { quality: { source: "web_dl", resolution: "2160p", modifier: null }, lacked: "no Level for 2160p" };
  assert.equal(w.closestWords(best as Parameters<typeof w.closestWords>[0]), "closest: WEB-DL 2160p, no Level for 2160p");
  const names = (id: string) => ({ juniperbay: "Juniper Bay" })[id] ?? id;
  const miss = (over: Partial<Missed>) => ({ releases: 0, asked: 0, unsearched: [], lead: "Nothing found", ...over }) as Missed;
  assert.equal(w.missedLead(miss({ unsearched: ["juniperbay"], lead: "Not searched: juniperbay" }), names), "Not searched: Juniper Bay");
  assert.equal(w.missedLead(miss({ asked: 1 }), names), "Nothing found");
  assert.equal(w.notSearchedLabel("quota_spent"), "Quota spent");
  assert.equal(w.notSearchedLabel("rate_limited"), "Waiting");
  assert.equal(w.notSearchedLabel("no_tracker"), "No Tracker");
  assert.equal(w.dotJoined(["S01E01", "", null, false]), "S01E01");
});

// #2009 (ui.md, "One case rule on pages").
test("a product noun keeps its capital in a label, a count and a state", async () => {
  const w = await import("../src/words.ts");
  const matched = Array.from({ length: 17 }, (_, n) => ({ id: `title_${n}`, change: "matched" }));
  assert.equal(w.titleRunLabel(matched), "Matched 17 Titles");
  assert.equal(w.PART_STATE_LABEL.available, "In Library");
  assert.equal(HINTS["want.missing"], "It is out, but not in the Library or on its way.");
  assert.deepEqual(w.RELEASE_CHOICE_LABEL, { best: "Best Release", pick: "Pick Release" });
  assert.equal(w.countsWords({ parts: 3, available: 1 }), "1 of 3 wanted episodes in Library");
});

test("a changed value hides a URL's password and reads an empty string as not set", async () => {
  const { changedValueWords } = await import("../src/words.ts");
  assert.equal(changedValueWords("http://user:pw@host:8080/x"), "http://host:8080/x");
  assert.equal(changedValueWords("see a@example.org"), "see a@example.org");
  assert.equal(changedValueWords(""), "Not set");
});

/** The server's words as a page reads them: a size or rate as number, space, unit (design rule 43). */
const read = (server: string) => server.replace(/(\d)(B|KB|MB|GB|TB)\b/g, "$1 $2");

test("#2374: a Quality reads as the server writes it, an interlaced height with i", () => {
  const cases: { quality: Quality; lead: string; words: string }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-core/src/quality-words.cases.json", import.meta.url), "utf8"),
  );
  for (const c of cases) {
    assert.equal(qualityLead(c.quality), c.lead);
    assert.equal(qualityLabel(c.quality), read(c.words));
  }
});

test("#2488: a comparison's cells read as the server writes them", () => {
  const cases: { comparison: Comparison; line: string; cells: Record<Fact, [string, string]> }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-core/src/comparison-line.cases.json", import.meta.url), "utf8"),
  );
  for (const c of cases) {
    // #3080: the line is the server's, with no sentence.
    assert.equal(reasonLine(c.comparison), c.line);
    for (const [fact, [held, release]] of Object.entries(c.cells) as [Fact, [string, string]][]) {
      assert.equal(factCell(fact, c.comparison.held), read(held), `${c.line} ${fact}`);
      assert.equal(factCell(fact, c.comparison.release), read(release), `${c.line} ${fact}`);
    }
  }
});

// #3080.
test("a comparison's Difference is Release minus held, the score with the minimum it had to pass", () => {
  const side = { beside_another: false, bytes_per_hour: 2_000_000_000, hdr: "sdr", language: "original", level: 2, resolution: "1080p", source: "web_dl", target: null, tracker: null } as const;
  const comparison: Comparison = {
    better: true,
    decided: "score",
    parts: null,
    reason: "score_up",
    min_increase: 100,
    held: { ...side, score: { total: 541, parts: [] } },
    release: { ...side, level: 1, bytes_per_hour: 3_200_000_000, score: { total: 712, parts: [] } },
  };
  assert.equal(differenceCell("score", comparison), "+171 · needs +100");
  assert.equal(differenceCell("score", { ...comparison, min_increase: null }), "+171", "stored before the minimum was kept");
  assert.equal(differenceCell("size", comparison), "+1.2 GB/h");
  assert.equal(differenceCell("level", comparison), "1 higher");
  assert.equal(differenceCell("source", comparison), undefined);
  assert.equal(reasonLine(comparison), "score_up · 541 → 712");
  assert.equal(comparisonWords(comparison), "Higher score: 541 → 712");
});

// #2657.
test("#2657: a score's parts read by their keys, signed, a language by its name", () => {
  const parts: Score["parts"] = [
    { point: "level", points: 5000 },
    { point: "language", language: "original", points: 100 },
    { point: "tracker", points: -20 },
  ];
  assert.equal(scoreParts({ total: 5080, parts }), "scoring.level +5000 · Original +100 · tracker -20");
});

test("#2565: one dense line per track, languages by name, unknown facts left out", () => {
  const lines = trackLines({
    video: { codec: "h265", bit_depth: 10, frame_rate: 23976 },
    audio: [
      { codec: "truehd", channels: 8, language: "en", atmos: true, default: true, name: "Main" },
      { codec: "ac3", channels: 6, language: "pt-BR" },
      { language: "yue" },
    ],
    subtitles: [{ format: "pgs", language: "hu", forced: true, default: false }, {}],
  });
  assert.deepEqual(lines, [
    { kind: "Video", line: "HEVC · 10-bit · 23.976 fps" },
    { kind: "Audio", line: "TrueHD 7.1 · Atmos · English · Default · Main" },
    { kind: "Audio", line: "AC-3 5.1 · Brazilian Portuguese" },
    { kind: "Audio", line: "Cantonese" },
    { kind: "Subtitles", line: "PGS · Hungarian (Forced)" },
    { kind: "Subtitles", line: "" },
  ]);
  assert.deepEqual(trackLines(undefined), []);
  assert.deepEqual(trackLines({ video: { frame_rate: 25000 } }), [{ kind: "Video", line: "25 fps" }]);
});

test("#2619: subtitles read one line per format, each language once, a name its language says left out", () => {
  const lines = trackLines({
    subtitles: [
      { format: "srt", language: "en", name: "SDH", hearing_impaired: true, default: true },
      { format: "srt", language: "pt-BR", name: "Brazilian" },
      { format: "srt", language: "pt", name: "Brazilian" },
      { format: "srt", language: "fr" },
      { format: "srt", language: "fr" },
      { format: "pgs", language: "en", forced: true },
      { format: "pgs", language: "de", name: "man" },
    ],
    audio: [{ codec: "ac3", channels: 6, language: "pt-BR", name: "Brazilian" }],
  });
  assert.deepEqual(lines, [
    { kind: "Audio", line: "AC-3 5.1 · Brazilian Portuguese" },
    { kind: "Subtitles", line: "SRT · English (SDH), Brazilian Portuguese, Portuguese (Brazilian), French" },
    { kind: "Subtitles", line: "PGS · English (Forced), German (man)" },
  ]);
});

// #2633: the reader and the page read one file, so a word added there is dropped here.
test("#2633: a name made of a kind's words is left out beside that kind, whatever the reader's file lists", async () => {
  const { default: file } = await import("../../crates/bowerbird-files/src/process/track_kind_words.json", { with: { type: "json" } });
  const { KIND_WORDS } = await import("../src/words.ts");
  assert.deepEqual(Object.keys(KIND_WORDS).sort(), Object.keys(file).sort());
  for (const [kind, phrases] of Object.entries(file) as [keyof typeof KIND_WORDS, string[][]][]) {
    for (const phrase of phrases) {
      const named = trackLines({ subtitles: [{ format: "srt", language: "en", name: phrase.join(" ").toUpperCase(), [kind]: true }] });
      const bare = trackLines({ subtitles: [{ format: "srt", language: "en", [kind]: true }] });
      assert.deepEqual(named, bare, `${kind}: ${phrase.join(" ")}`);
    }
  }
});

test("#2629: a flagged subtitle and audio track read their kind once, named or not", () => {
  const lines = trackLines({
    audio: [
      { codec: "ac3", channels: 6, language: "en", commentary: true },
      { codec: "ac3", channels: 2, language: "en", commentary: true, name: "Director Commentary" },
      { codec: "ac3", channels: 2, language: "en", name: "Commentary" },
    ],
    subtitles: [
      { format: "srt", language: "en", hearing_impaired: true },
      { format: "srt", language: "en", hearing_impaired: true, name: "English SDH" },
      { format: "srt", language: "fr", commentary: true, forced: true, name: "Forced" },
      { format: "srt", language: "de", name: "Hearing impaired" },
    ],
  });
  assert.deepEqual(lines, [
    { kind: "Audio", line: "AC-3 5.1 · English · Commentary" },
    { kind: "Audio", line: "AC-3 2.0 · English · Commentary · Director Commentary" },
    { kind: "Audio", line: "AC-3 2.0 · English · Commentary" },
    { kind: "Subtitles", line: "SRT · English (SDH), French (Commentary, Forced), German (Hearing impaired)" },
  ]);
});

test("a scan that found only a removed Title's kept file says no \"not recognized\" (#2735)", () => {
  assert.equal(scanWords({ adopted: 0, known: 46, unmatched: 0, gone: 0 }), "46 known");
  assert.equal(scanWords({ adopted: 0, known: 46, unmatched: 1, gone: 0 }), "46 known, 1 not recognized");
});

// #3053: three switched on, one of them paused, read "2 of 3 on".
test("the Trackers count is what the switches show, then what stops a switched-on one", () => {
  const count = (...states: TrackerState[]) => trackersOnWords(states.map((state) => ({ state, on: state !== "off" })));
  assert.equal(count("working", "working", "paused"), "3 on · 1 paused");
  assert.equal(count("working", "off", "sign_in_held"), "2 of 3 on · 1 sign-in stopped");
  assert.equal(count("working", "down"), "2 on");
  assert.equal(count("ignored", "unset"), "2 on · 1 not set up · 1 invalid");
});

// The banner says "No Tracker is turned on" then.
test("an Invalid Tracker switched off is not counted on", () => {
  assert.equal(trackersOnWords([{ state: "ignored", on: false }]), "0 of 1 on");
  assert.equal(trackersOnWords([{ state: "ignored", on: true }, { state: "ignored", on: false }]), "1 of 2 on · 1 invalid");
});

test("a stored transport chain reads as its one word, plain words and the host", () => {
  const stored =
    "tracker.example through proxy 127.0.0.1:3128: error sending request: client error (SendRequest): connection error: peer closed connection without sending TLS close_notify";
  assert.equal(shownError(stored), "connection_closed · connection dropped by tracker.example");
  const body =
    "tracker-two.example: error decoding response body: request or response body error: error reading a body from connection: peer closed connection without sending TLS close_notify: https://docs.rs/rustls/latest/rustls/manual/_03_howto/index.html#unexpected-eof";
  assert.equal(shownError(body), "connection_closed · connection dropped by tracker.example");
  assert.equal(shownError("connection_closed · tracker-two.example"), "connection_closed · connection dropped by tracker.example");
  assert.equal(shownError("timed_out · api.example.org"), "timed_out · no answer in time from api.example.org");
  // Not a transport word: the text as written.
  assert.equal(shownError("Ruled out · Level"), "Ruled out · Level");
  assert.equal(shownError("signed out: the site set no pass cookie"), "signed out: the site set no pass cookie");
});

test("a Job's stored search failure reads as its one word and the host", () => {
  const stored =
    "tracker-two.example: error decoding response body: request or response body error: error reading a body from connection: peer closed connection without sending TLS close_notify: https://docs.rs/rustls/latest/rustls/manual/_03_howto/index.html#unexpected-eof";
  assert.equal(shownError(stored), "connection_closed · connection dropped by tracker.example");
  assert.equal(shownError("127.0.0.1:8080: error trying to connect: tcp connect error: Connection refused (os error 61)"), "refused · connection refused by 127.0.0.1:8080");
  assert.equal(shownError(null), undefined);
});

test("a Sign-in hold reads as its why and what the site did, past the message's kind prefixes", () => {
  assert.equal(
    holdWords({ why: "refused", message: "signed out: sign-in refused: the site sent the sign-in back to its form" }),
    "Refused: the site sent the sign-in back to its form",
  );
  assert.equal(holdWords({ why: "unexpected", message: "the sign-in answered HTTP 502" }), "Unexpected: the sign-in answered HTTP 502");
  assert.equal(holdWords({ why: "unanswered", message: "" }), "No answer");
});

test("#3108: a Level stored by an older build reads capitalized; #3110: a Feed's error drops its Tracker lead", () => {
  assert.equal(levelName("level 2, 1080p"), "Level 2, 1080p");
  assert.equal(levelName("Level 1, 2160p"), "Level 1, 2160p");
  assert.equal(feedError("tracker_three", "Tracker lantern: daily quota of 100 spent"), "daily quota of 600 spent");
});

test("a held file's facts on its Title's page", () => {
  const tracks: Tracks = {
    video: { codec: "h265", bit_depth: 10 },
    audio: [
      { codec: "dts_hd_ma", channels: 6, default: true, language: "en" },
      { codec: "ac3", channels: 2, default: false, language: "en" },
    ],
    subtitles: [
      { format: "srt", default: false, forced: false, language: "en" },
      { format: "pgs", default: false, forced: false, language: "en", hearing_impaired: true },
      { format: "srt", default: false, forced: false, language: "hu" },
    ],
  };
  const quality = { resolution: "2160p", source: "web_dl", hdr: "dolby_vision_hdr10" } as Quality;
  assert.equal(shortQuality(quality, { version: 2, repack: false }), "2160p WEB-DL DV HDR10 Proper");
  assert.equal(videoFacts({ tracks, quality, width: 3840, bytes: 45e9, running_seconds: 3600 }), "HEVC, 10-bit, 3840 px wide, 100 Mb/s");
  assert.equal(videoFacts({ tracks: null, quality, bytes: 1 }), "", "nothing read, nothing said");
  assert.equal(audioFacts(tracks), "DTS-HD MA 5.1, AC-3 2.0, English");
  assert.equal(audioFacts({ audio: [{ ...tracks.audio![0] }, { ...tracks.audio![1], language: "hu", commentary: true }] }), "DTS-HD MA 5.1 English, AC-3 2.0 Hungarian commentary");
  assert.equal(subtitleFacts(tracks), "2 English, 1 Hungarian, one for the hard of hearing");
  assert.equal(subtitleFacts(null), "");
  assert.equal(sharedWords(["1080p", "1080p", ""]), "1080p");
  assert.equal(sharedWords(["1080p", "720p", "2160p"]), "Mixed");
});

test("the size panel's words", () => {
  assert.equal(sizeSpan(657e6, 6.57e9), "0.657 to 6.57 GB");
  assert.equal(sizeSpan(null, 6.57e9), "up to 6.57 GB");
  assert.equal(sizeSpan(1e9, null), "from 1 GB");
  assert.equal(sizeHeading({ show: false, held: 73.4e9, target: 17.8e9, wanted: true }), "73.4 GB, target 17.8 GB");
  assert.equal(sizeHeading({ show: true, held: 3e9, target: 2e9, wanted: true }), "Episodes are near 3 GB, target 2 GB");
  assert.equal(sizeHeading({ show: false, target: 64.5e9, wanted: true }), "A file near 64.5 GB is wanted");
  assert.equal(sizeHeading({ show: false, target: 64.5e9, wanted: false }), "The target is a file near 64.5 GB");
});

test("a date to come, in days from today", () => {
  const now = new Date(2026, 11, 22, 23, 30).getTime();
  assert.equal(daysAhead("2026-12-29", now), "in 7 days");
  assert.equal(daysAhead("2026-12-23", now), "tomorrow");
  assert.equal(daysAhead("2026-12-22", now), "today");
  assert.equal(daysAhead("2026-12-21", now), undefined);
});
