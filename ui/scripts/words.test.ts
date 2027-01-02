// pnpm check
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { Comparison, DownloadProgress, Fact, Feed, Finding, LevelSummary, ListedTracker, Missed, Quality, Score, Stage, Title, TitleFile, Tracks, WantProgress, WantState } from "../src/types.ts";
import {
  ATTEMPT_OUTCOME_LABEL,
  adapterSavedWords,
  audioFacts,
  CLIENT_STATE_WORDS,
  comparisonWords,
  configItemWords,
  findingWords,
  columnWords,
  configKindOne,
  daysAhead,
  differenceCell,
  downloadWord,
  downloadsLabel,
  episodeName,
  factCell,
  failedRunWords,
  feedError,
  GONE_LABEL,
  HDR_WORDS,
  headerLabels,
  heldHdrLabel,
  HOLD_WHY_WORDS,
  UNAUTHORIZED,
  holdWords,
  inClientWords,
  isFrequency,
  itemTroubleWord,
  JOB_OUTCOME_LABEL,
  jobWord,
  priorityWords,
  lastSearchWord,
  missedLead,
  momentLabel,
  daysLabel,
  approvalWords,
  deletionWords,
  keepHint,
  notDeletedWords,
  filesNotDeleted,
  nameAndYear,
  newestFirst,
  NOT_FOUND,
  notFoundLabel,
  outWords,
  partState,
  percentValue,
  perHour,
  perHourWithin,
  qualityLabel,
  qualityLead,
  rateBytes,
  noneRecommendedWords,
  reasonWords,
  mediaPathWords,
  seasonRuns,
  wantedWords,
  barredBy,
  seeksOf,
  revisionWord,
  filesDeleted,
  filesLeftLines,
  saveRefusalWords,
  taskRefusalWords,
  MOVE_REFUSED_LABEL,
  scanNews,
  scanWords,
  scopeLabel,
  scoreParts,
  SDR_WORD,
  seedingWords,
  SHADOWED_LABEL,
  sharedWords,
  shortQuality,
  filesLeft,
  shownError,
  warningReason,
  sizeBytes,
  sizeLabel,
  sizeRange,
  sizeSpan,
  sizeTextLabel,
  spanMinutes,
  spanSeconds,
  stateNote,
  subtitleFacts,
  titleState,
  titleWantState,
  trackerOn,
  trackerState,
  trackerTroubleWord,
  typedName,
  type TrackerState,
  trackLines,
  UNCHECKED_LABEL,
  undated,
  UPGRADING,
  videoFacts,
  wantCardState,
  wantLine,
  WARNING_KIND_LABEL,
  warningWord,
  withoutYear,
  litFact,
} from "../src/words.ts";
import { HINTS } from "../src/hints.ts";
import { STATES } from "../src/states.ts";
import { numbersIn } from "./numbers-in.ts";

test("a span reads as the server reads it", () => {
  assert.equal(spanSeconds("1w2d"), 9 * 86_400);
  assert.equal(spanSeconds("2h15s"), 7_215);
  assert.equal(spanSeconds("1d"), spanSeconds("24h"));
  assert.equal(spanSeconds("0s"), 0);
  for (const wrong of ["", "7", "-1d", "1.5h", "1y", "1h1d", "1d1d", "1D", "4294967296s"]) assert.equal(spanSeconds(wrong), null, wrong);
});

test("a frequency reads as the server reads it", () => {
  for (const text of ["4/h", "10/m", "1000/d", "1/2h", "0/h", "3/1h30m"]) assert.ok(isFrequency(text), text);
  for (const wrong of ["", "4", "4/", "/h", "4/0s", "-4/h", "4.5/h", "4/x", "4/H", "4/h1d", "4294967296/h"]) assert.ok(!isFrequency(wrong), wrong);
});

test("a size, rate and percent read as the server reads them", () => {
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

test("a warning's word is its cause's where it has one", () => {
  for (const client of ["off", "down", "refused"] as const) {
    assert.equal(warningWord({ kind: "client_unavailable", client }), CLIENT_STATE_WORDS[client]);
  }
  assert.equal(warningWord({ kind: "file_incomplete", cause: "cannot_open" }), UNCHECKED_LABEL.cannot_open);
  assert.equal(warningWord({ kind: "file_incomplete" }), WARNING_KIND_LABEL.file_incomplete);
});

test("a held film shows Upgrading while a job upgrades it, a download's percent once it downloads", () => {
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
  assert.deepEqual(titleState(film), { word: STATES.available.word });
  assert.deepEqual(titleState({ ...film, upgrading: true }), { word: UPGRADING });
  const download = { state: "downloading", progress: 0.4, bytes: null } as Parameters<typeof titleState>[0]["downloads"][number];
  assert.equal(titleState({ ...film, upgrading: true, downloads: [download] }).word, `${STATES.downloading.word} 40%`);
});

test("a library card reads its want's word, a film's too", () => {
  const card = {
    title: { kind: "film" } as Title,
    parts_out: 1,
    parts_available: 1,
    parts_unreleased: 0,
    downloads: [],
    upgrading: false,
    unchecked: null,
  };
  assert.equal(titleState({ ...card, want_state: "available" }).word, STATES.available.word);
  assert.equal(titleState({ ...card, want_state: "off_target" }).word, STATES.off_target.word);
  assert.equal(titleState({ ...card, want_state: "canceled" }).word, STATES.canceled.word);
});

test("a card on Wants reads its want's own word, with the percent only while it downloads", () => {
  const download = { state: "downloading", progress: 0.4, bytes: null } as Parameters<typeof wantCardState>[1]["downloads"][number];
  const card = (downloads: (typeof download)[] = []) => ({ downloads, look_up: null });
  assert.equal(wantCardState("may_return", card()).word, STATES.may_return.word);
  assert.equal(wantCardState("downloading", card([download])).word, `${STATES.downloading.word} 40%`);
  assert.equal(wantCardState("downloading", card()).word, STATES.downloading.word, "the list is older than the download's end");
  assert.deepEqual(wantCardState("no_place", card([download])), STATES.no_place, "trouble comes before a download");
});

test("a show's last search says its word only when it took nothing", () => {
  for (const outcome of ["nothing_found_yet", "failed", "canceled"] as const) assert.equal(lastSearchWord(outcome), ATTEMPT_OUTCOME_LABEL[outcome], outcome);
  for (const outcome of ["taken", "shadowed", "searching", "choosing"] as const) assert.equal(lastSearchWord(outcome), undefined, outcome);
  assert.equal(lastSearchWord("none_fit"), undefined, "its misses say why");
  assert.equal(lastSearchWord(undefined), undefined, "never searched");
});

test("a show with everything out held reads In library", () => {
  const show = {
    title: { kind: "show" } as Title,
    parts_out: 9,
    parts_available: 9,
    parts_unreleased: 1,
    downloads: [],
    upgrading: false,
    unchecked: null,
  };
  for (const want_state of ["may_return", "unreleased"] as const) {
    assert.deepEqual(titleState({ ...show, want_state }), STATES.available);
    assert.equal(titleWantState(want_state, true), "available", "in a search result");
  }
  assert.equal(titleWantState("unreleased", false), "unreleased");
  assert.equal(titleWantState("may_return", false), "may_return");
  assert.equal(titleWantState("missing", true), "missing");
  assert.equal(titleState({ ...show, parts_out: 0, parts_available: 0, want_state: "unreleased" }).word, STATES.unreleased.word, "nothing held");
});

test("a show with no parts reads its want's word, Not wanted without one", () => {
  const show = { parts_out: 0, parts_available: 0, parts_unreleased: 0, title: { kind: "show" } as Title, downloads: [], upgrading: false, unchecked: null };
  assert.equal(titleState({ ...show, want_state: "unreleased" }).word, STATES.unreleased.word);
  // A match kept apart from another Title waits on a person, not on a lookup.
  assert.deepEqual(titleState({ ...show, want_state: "not_merged" }), { word: STATES.not_merged.word, tone: "trouble" });
  assert.equal(titleState({ ...show, want_state: null }).tone, "off");
});

test("a held film whose file is not whole reads why, not In library", () => {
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
  assert.deepEqual(titleState(film), { word: UNCHECKED_LABEL.unreadable, tone: "trouble" });
  assert.equal(titleState({ ...film, unchecked: "cut_short" }).word, UNCHECKED_LABEL.cut_short);
  assert.equal(titleState({ ...film, want_state: "missing" }).word, STATES.missing.word, "a want's word first");
  assert.equal(titleState({ ...film, title: { kind: "show" } as Title }).word, STATES.available.word, "one episode is not the show");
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

test("a want's second line: what is missing, to upgrade and next", () => {
  const counts = (state: WantState, more: Partial<Parameters<typeof wantLine>[0]>) => line(state, more).words.map(numbersIn);
  const p = progress({ parts: 20, available: 15, missing: 2, unreleased: 3, wants_better: 3 });
  assert.deepEqual(counts("unreleased", { progress: p, out_date: "2027-01-14" }), [["2"], ["3"], ["14", "2027"]]);
  const all = progress({ parts: 24, available: 24, wants_better: 6 });
  assert.deepEqual(counts("may_return", { progress: all }), [["6"]]);
  assert.deepEqual(counts("available", { progress: all }), [], "a done want says no count, the card says 24 of 24, and it upgrades nothing");
  const off = progress({ parts: 24, available: 24, wants_better: 6, off_target: 2 });
  assert.deepEqual(counts("off_target", { progress: off }), [["2"]], "only the files off target");
  assert.deepEqual(counts("canceled", { progress: all }), []);
  assert.deepEqual(counts("not_matched", { matched: false }), []);
  assert.deepEqual(counts("unreleased", { title: { kind: "film" }, out_date: "2027-03-02" }), [["2", "2027"]]);
});

test("a missing want's line counts what is missing and how many were refused", () => {
  const got = line("missing", { progress: progress({ parts: 10, available: 8, missing: 2 }), refusals: 3 });
  assert.deepEqual([got.words.map(numbersIn), got.refused], [[["2"]], 3]);
  assert.equal(line("downloading", { refusals: 3 }).refused, 0, "only while nothing runs for it");
});

test("a scope's line names the seasonless parts it takes", () => {
  const scope = (seasons: number[], seasonless: boolean) => scopeLabel({ selection: { seasons, seasonless }, future: false }, "show");
  assert.equal(scope([2], true), `${scope([2], false)}, ${scope([], true)}`);
});

test("seasons newest first, an unnumbered group after them, Specials last", () => {
  const seasons = [0, 1, null, 3, 2].map((season) => ({ season }));
  assert.deepEqual(
    newestFirst(seasons).map((group) => group.season),
    [3, 2, 1, null, 0],
  );
});

test("the one library is named once; other config items by kind and id", () => {
  assert.equal(configItemWords("library", "library"), configKindOne("library"));
  assert.equal(configItemWords("profile", "hd"), `${configKindOne("profile")} hd`);
});

test("a tracker's file is in trouble when it does not load, not while it only waits for a secret", () => {
  const unset = { field: "api_key", message: "Secret is not set", cause: { code: "unset_secret" } } as const;
  const refused = { field: "rate_limit.calls", message: "required" };
  assert.equal(trackerTroubleWord({ item: {}, errors: [] }), null);
  assert.equal(trackerTroubleWord({ item: {}, errors: [unset] }), null);
  assert.equal(trackerTroubleWord({ item: {}, errors: [unset, refused] }), itemTroubleWord({ item: {}, errors: [refused] }));
  assert.equal(trackerTroubleWord({ item: null, errors: [refused] }), itemTroubleWord({ item: null, errors: [] }));
});

test("a typed name becomes one a file can have", () => {
  const cases = { "My 1080p (Small)": "my-1080p-small", "Ünïcode  Crème": "unicode-creme", "._-Abc": "abc", "a - b": "a-b", ["x".repeat(130)]: "x".repeat(100), "()": "" };
  for (const [typed, name] of Object.entries(cases)) assert.equal(typedName(typed), name, typed);
});

test("a tracker's state: unset unlisted, then off, sign-in stopped, refused, paused, failing, down, working, not checked", () => {
  const listed = (more: Partial<ListedTracker> = {}) =>
    ({ id: "site", rate_limit: { calls: "10/m", at_once: 5 }, standing: "none", ...more }) as ListedTracker;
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
  assert.equal(trackerState(listed(), undefined, true), "not_read", "never called");
  assert.equal(trackerState(listed(), feed({ polled_at: null, worked_at: null }), true), "not_read", "its feed never polled");
  assert.equal(trackerState(listed(), feed({ worked_at: null, error: "y" }), true), "not_read", "a poll that failed did not work");
  assert.equal(trackerState(listed(), feed({ has_feed: false, polled_at: null }), true), "working", "a search answered, no feed, no access");
  // A Tracker Config leaves out reads Invalid, not Not checked beside Invalid.
  assert.equal(trackerState(undefined, undefined, true, true), "ignored");
  assert.equal(trackerState(undefined, undefined, true), "unset");
  assert.equal(trackerOn("ignored"), false);
  assert.equal(trackerOn("off"), false);
});

test("a part reads as its want counts it: Choosing while its job collects, Queued until its download starts", () => {
  assert.equal(partState({ state: "searching", choosing: true, queued: false }), "choosing");
  assert.equal(partState({ state: "searching", choosing: false, queued: true }), "queued");
  assert.equal(partState({ state: "searching", choosing: false, queued: false }), "searching");
  const part = { state: "downloading", choosing: false, queued: true } as const;
  assert.equal(partState(part, { state: "downloading" }), "downloading", "the stream is newer than the read");
  assert.equal(partState(part, { state: "downloading", stuck: { kind: "stalled", since: "2026-12-13T05:00:00Z" } }), "stalled");
});

test("an episode's percent rounds down, and shows only once the client reports any", () => {
  assert.equal(inClientWords({ progress: 0 }), null);
  assert.equal(inClientWords({ progress: 0.426 }), "42%");
});

const stuck = (kind: "not_started" | "stalled") => ({ kind, since: "2026-12-01T00:00:00Z" });

test("a running download reads one word, from its state as served, in the want's order", () => {
  const moving = { state: "downloading", stopping: false, stuck: null } as const;
  assert.equal(downloadWord(moving), STATES.downloading.word);
  const complete = { ...moving, state: "completed" } as const;
  assert.equal(downloadWord(complete), STATES.processing.word);
  assert.equal(downloadWord({ ...complete, moving: false }), STATES.completed.word, "no job places it");
  for (const kind of ["not_started", "stalled"] as const) {
    assert.equal(downloadWord({ ...moving, stuck: stuck(kind) }), STATES[kind].word);
  }
  assert.equal(downloadWord({ ...moving, state: "queued", stuck: stuck("stalled") }), STATES.queued.word);
  assert.equal(downloadWord({ ...moving, stopping: true, stuck: stuck("stalled") }), STATES.stopping.word);
});

test("several downloads read as moving only once every one is complete", () => {
  const one = (over: Partial<DownloadProgress>) =>
    ({ state: "downloading", stopping: false, stuck: null, progress: 0.5, bytes: null, ...over }) as DownloadProgress;
  const complete = one({ state: "completed", progress: 1 });
  assert.equal(downloadsLabel([complete, complete]), STATES.processing.word);
  assert.equal(downloadsLabel([complete, one({ state: "queued", progress: 0 })]), STATES.queued.word);
  assert.equal(downloadsLabel([complete, one({})], false), STATES.downloading.word);
});

test("a running job in Fetch reads its download's word", () => {
  const job = { state: "running", stage: "fetch", shadowed_at: null } as const;
  const download = { state: "downloading", stopping: false, stuck: stuck("not_started") } as const;
  assert.equal(jobWord(job, download).word, downloadWord(download));
  assert.equal(jobWord(job).word, STATES.fetch.word, "no download read yet");
  assert.equal(jobWord({ ...job, no_room: "disk_full · no room" }).word, STATES.queued.word, "waits for room");
  assert.equal(jobWord({ ...job, client_download_id: null }).word, STATES.queued.word, "not in the client yet");
  assert.equal(jobWord({ ...job, stage: "process" }, download).word, STATES.process.word, "a done download stays in the client");
});

test("a library card reads a stuck download as the want does, and client down before it", () => {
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
  assert.equal(titleState(card).word, STATES.not_started.word);
  const both = { ...card, downloads: [...card.downloads, download({ stuck: stuck("stalled") })] } as typeof card;
  assert.equal(titleState(both).word, STATES.stalled.word, "the want's order");
  assert.equal(titleState({ ...card, want_state: "client_down" }).word, STATES.client_down.word);
});

test("a library card reads a paused or failed download as the want does, in the want's order", () => {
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
  assert.deepEqual(titleState(card), { word: STATES.paused.word, tone: STATES.paused.tone });
  const stalled = { ...card, downloads: [...card.downloads, download({ stuck: stuck("stalled") })] } as typeof card;
  assert.equal(titleState(stalled).word, STATES.stalled.word, "the want's order");
  const failed = { ...stalled, downloads: [...stalled.downloads, download({ state: "error" })] } as typeof card;
  assert.deepEqual(titleState(failed), { word: STATES.error.word, tone: STATES.error.tone });
});

test("a shadow choice's job reads Would take, never Downloading", () => {
  const job = { state: "running", stage: "fetch", shadowed_at: "2026-12-14T10:00:00Z" } as const;
  assert.equal(jobWord(job).word, SHADOWED_LABEL);
});

test("a title's download line: which of its states wins, and what it counts", () => {
  const now = Date.parse("2026-12-22T12:00:00Z");
  type Args = Parameters<typeof wantedWords>;
  const part = (more: object) => ({ id: "part_1", state: "missing", release_dates: {}, ...more }) as unknown as Args[1][number];
  const say = (got: object, parts = [part({})], barred?: Args[3]) =>
    wantedWords({ title: { kind: "film", locked: false }, want: { state: "missing", scope: { future: false } }, want_state: "missing", media_files: [], seasons: [], ...got } as unknown as Args[0], parts, now, barred);
  const held = { part_id: "part_1", level: 1, wants_better: true, seeks: "better" };
  const onTarget = { ...held, wants_better: false, seeks: null };
  const dated = part({ release_dates: { digital: "2026-12-29" } });
  const nothing = say({ want: null, want_state: null });

  assert.equal(say({ want: { state: "canceled" }, want_state: "canceled" }), nothing);
  assert.equal(new Set([say({}), nothing, say({ want_state: "searching" }), say({ media_files: [onTarget] })]).size, 4, "nothing more wanted is not nothing wanted");
  assert.equal(say({ want_state: "unreleased" }, [dated]), outWords(dated, now));
  assert.equal(say({ want_state: "missing" }, [dated]), outWords(dated, now), "out in cinemas, its digital date ahead");
  assert.equal(say({ want_state: "searching" }, [dated]), say({ want_state: "searching" }), "a search running wins over the date");
  assert.equal(new Set([say({ media_files: [held] }), say({ media_files: [{ ...held, seeks: "smaller" }] }), say({ media_files: [onTarget] })]).size, 3);
  assert.ok(say({ media_files: [held] }, [part({})], "no_tracker").includes(STATES.no_tracker.word));
  const locked = { kind: "film", locked: true };
  assert.equal(say({ title: locked, media_files: [held] }), say({ title: locked, media_files: [onTarget] }), "Locked wins over a better file wanted");
  assert.notEqual(say({ title: locked, media_files: [onTarget] }), say({ media_files: [onTarget] }));

  const show = { title: { kind: "show", locked: false, status: "ended" }, media_files: [held], seasons: [{ wanted: true, parts_wanted: 1 }] };
  assert.deepEqual(numbersIn(say(show, [part({ id: "part_2" }), part({ id: "part_3" })])), ["2", "1"], "missing, then to better");
  assert.deepEqual(numbersIn(say(show, [])), ["1"]);
  const future = { title: { ...show.title, status: "continuing" }, want: { state: "available", scope: { future: true } }, want_state: "available", media_files: [onTarget] };
  const waits = say({ ...show, ...future }, []);
  assert.notEqual(waits, say({ ...show, media_files: [onTarget] }, []), "an airing show waits for its next episode");
  const none = { ...show, media_files: [onTarget], seasons: [{ wanted: false, parts_wanted: 0 }] };
  assert.equal(say(none, []), nothing, "no season wanted, whatever is held");
  assert.equal(say({ ...none, title: { ...show.title, locked: true } }, []), nothing);
  assert.equal(say({ ...none, ...future }, []), waits, "New episodes alone");
});

test("a season says what runs for it, its furthest job first, and no shadow choice", () => {
  const job = (stage: Stage, more: object = {}) => ({ stage, part_ids: ["part_1"], shadowed_at: null, ...more }) as Parameters<typeof seasonRuns>[0][number];
  const parts = [{ id: "part_1" }] as Parameters<typeof seasonRuns>[1];
  assert.equal(seasonRuns([job("search")], parts)?.state, "searching");
  assert.equal(seasonRuns([job("search"), job("fetch")], parts)?.state, "downloading");
  const waits = { state: "queued", stopping: false, stuck: null } as unknown as DownloadProgress;
  assert.equal(seasonRuns([job("fetch", { download: waits })], parts)?.label, STATES.queued.word, "as its episode reads");
  assert.equal(seasonRuns([job("fetch")], [{ id: "part_1", queued: true }])?.state, "queued", "taken, with no download yet");
  assert.equal(seasonRuns([job("place")], parts)?.state, "processing");
  assert.equal(seasonRuns([job("fetch", { shadowed_at: "2026-12-14T10:00:00Z" }), job("fetch", { part_ids: ["part_2"] })], parts), undefined);
});

test("files that seek different sizes seek better ones, and a tracker's limit bars nothing", () => {
  assert.equal(seeksOf([{ seeks: "smaller" }, { seeks: null }, { seeks: "smaller" }]), "smaller");
  assert.equal(seeksOf([{ seeks: "smaller" }, { seeks: "larger" }]), "better");
  assert.equal(seeksOf([{ seeks: null }]), null);
  assert.deepEqual((["quota_spent", "rate_limited", "no_tracker", "read_only", null] as const).map(barredBy), [undefined, undefined, "no_tracker", "read_only", undefined]);
});

const running = (more: object) => ({ part_ids: ["part_1"], state: "downloading", progress: 0.61, seconds_left: 240, stuck: null, stopping: false, ...more }) as unknown as DownloadProgress;

test("under a title's state: how far its download is, or when it comes out", () => {
  const now = Date.parse("2026-12-22T12:00:00Z");
  const note = (got: object, parts: object[] = []) => stateNote({ title: { kind: "film" }, media_files: [], downloads: [], jobs: [], ...got } as unknown as Parameters<typeof stateNote>[0], parts as Parameters<typeof stateNote>[1], now);
  assert.deepEqual(numbersIn(note({ downloads: [running({})] })), ["61", "4"], "percent, then minutes left");
  assert.deepEqual(numbersIn(note({ downloads: [running({ stuck: { kind: "stalled", reason: null, since: "2026-12-22T09:00:00Z" } })] })), ["3"], "stuck: hours, no percent");
  const better = note({ media_files: [{ part_id: "part_1" }], downloads: [running({})] });
  assert.ok(better && numbersIn(better).length === 0, "an upgrade says so, not how far");
  const dated = { release_dates: { digital: "2026-12-29" } } as Parameters<typeof outWords>[0];
  assert.equal(note({}, [dated as object]), outWords(dated, now, true));
  const jobs = [{ state: "running", no_room: "disk_full · no room on media path films: needs 20 GB, has 12 GB" }];
  assert.deepEqual(numbersIn(note({ jobs })), ["20", "12"], "waits for room: needed, then free");
  assert.deepEqual(numbersIn(note({ jobs, downloads: [running({})] })), ["61", "4"], "another download runs");
  const show = note({ title: { kind: "show" }, downloads: [running({})] }, [{ id: "part_1", state: "missing" }, { id: "part_2", state: "missing" }, { id: "part_3", state: "missing" }]);
  assert.deepEqual(numbersIn(show), ["1", "2"], "one on its way is not missing");
});

test("a removal counts only the files it deletes: not one it keeps, nor one that is not on disk", () => {
  const plan = { files: 3, deletes_files: true, kept: [], files_not_found: [] };
  assert.deepEqual([filesDeleted(plan), filesDeleted({ ...plan, kept: ["a.mkv: kept"] }), filesDeleted({ ...plan, kept: ["a.mkv: kept"], files_not_found: ["b.mkv"] })], [3, 2, 1]);
  assert.equal(filesDeleted({ ...plan, files: 1, kept: ["a.mkv: kept"] }), 0);
  assert.equal(filesDeleted({ ...plan, deletes_files: false }), 0);
});

test("files left for one reason are one line, which names each", () => {
  const left = (names: string[]) => filesLeftLines("X", names.map((name) => `/s/${name}: changed · differs`));
  assert.deepEqual(left(["a", "b"]), ["X: a, b. Differs"]);
  assert.deepEqual(filesLeftLines("X", ["may not"]), ["X. May not"]);
});

test("a refusal says the values behind it, never its bare constant", () => {
  const says = (cause: string, reason: string) => saveRefusalWords({ cause, reason }).says;
  assert.equal(says("taken", "films/Paper Harbor (2018)"), "films/Paper Harbor (2018)");
  assert.equal(says("loose", "loose"), undefined);
  const shadow = says("shadow", "shadow");
  assert.ok(shadow && shadow !== "shadow", "a constant that does not say what is refused is explained");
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

test("a held file's HDR has three readings, and not known is never SDR", () => {
  const file = (hdr: string | null, hdr_unread: boolean) => ({ quality: { hdr }, hdr_unread }) as TitleFile;
  assert.equal(heldHdrLabel(file("dolby_vision_hdr10", false)), HDR_WORDS.dolby_vision_hdr10);
  assert.equal(heldHdrLabel(file(null, false)), SDR_WORD);
  assert.equal(heldHdrLabel(file(null, true)), undefined);
});

test("Proper and Repack only for a redone release", () => {
  assert.equal(revisionWord({ version: 1, repack: false }), undefined);
  assert.equal(revisionWord({ version: 2, repack: false }), "Proper");
  assert.equal(revisionWord({ version: 2, repack: true }), "Repack");
});

test("a measured rate rounds away from the end it misses", () => {
  const level = {
    resolution: "1080p",
    two_hours: { min: "1.8GB", max: "20GB", target: null },
  } as unknown as LevelSummary;
  assert.equal(perHourWithin(10.04e9, level), "10.1 GB/h");
});

test("a far moment reads today and its clock, its day this year, its year when far off", () => {
  const now = new Date(2026, 11, 13, 9, 0).getTime();
  const at = (year: number, month: number, day: number, hours: number, minutes: number) =>
    new Date(year, month, day, hours, minutes).toISOString();
  assert.equal(momentLabel(at(2026, 11, 13, 17, 33), now), "today 17:33");
  assert.equal(momentLabel(at(2026, 3, 10, 0, 1), now), "10 Apr 00:01");
  assert.equal(momentLabel(at(2038, 3, 10, 0, 1), now), "10 Apr 2038, 00:01");
});

test("a range of rates reads as saved, never rounded", () => {
  assert.equal(sizeRange(perHour("4.44GB"), perHour("4.62GB"), "/h"), "2.22 GB/h to 2.31 GB/h");
  assert.equal(sizeRange(null, perHour("4.246913578GB"), "/h"), "up to 2.123456789 GB/h", "to the byte");
  assert.equal(sizeRange(perHour("0B"), perHour("400GB"), "/h"), "up to 200 GB/h");
});

test("a release's rate reads on the side of its level's range it is on", () => {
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

test("a scan's news and its result name only what is not zero", () => {
  assert.equal(scanNews({ adopted: 0, unmatched: 0, gone: 0 }), "");
  assert.deepEqual(numbersIn(scanNews({ adopted: 2, unmatched: 0, gone: 1 })), ["2", "1"]);
  assert.deepEqual(numbersIn(scanWords({ adopted: 0, known: 46, unmatched: 0, gone: 0 })), ["46"]);
  assert.deepEqual(numbersIn(scanWords({ adopted: 0, known: 46, unmatched: 1, gone: 0 })), ["46", "1"]);
});

test("an adapter says who saved it and when; one placed at setup does not", () => {
  const now = new Date(2026, 11, 13, 9, 0).getTime();
  const savedAt = new Date(2026, 11, 13, 8, 15).toISOString();
  assert.equal(adapterSavedWords({ by: { name: "Ada", removed: false }, saved_at: savedAt }, now), "Ada · 45 mins ago");
  assert.equal(adapterSavedWords({}, now), null);
});

test("a tracker's seeding rule reads as its settings decide it", () => {
  const unmanaged = seedingWords({ enabled: false });
  assert.equal(seedingWords({ enabled: false, ratio: 2, seed_time: "5d" }), unmanaged, "conditions saved under unmanaged are not followed");
  const rule = (more: object) => seedingWords({ enabled: true, ...more });
  assert.deepEqual(numbersIn(rule({ ratio: 2, seed_time: "5d", remove_when: "any" })), ["2", "5"]);
  assert.notEqual(rule({ ratio: 2, seed_time: "5d", remove_when: "any" }), rule({ ratio: 2, seed_time: "5d", remove_when: "all" }));
  for (const one of [{ ratio: 1.5 }, { seed_time: "1d12h" }]) {
    assert.equal(rule({ ...one, remove_when: "any" }), rule({ ...one, remove_when: "all" }), "one condition has nothing to join");
  }
  // `0s` is how a person asks for at once.
  const atOnce = rule({ seed_time: "0s" });
  assert.deepEqual(numbersIn(atOnce), []);
  assert.notEqual(atOnce, unmanaged);
  assert.equal(rule({ ratio: 2, seed_time: "0s", remove_when: "any" }), atOnce);
  assert.equal(rule({ ratio: 2, seed_time: "0s", remove_when: "all" }), rule({ ratio: 2 }));
});

test("an ended job reads what became of its files", () => {
  const ended = (placed: "held" | "replaced" | "gone" | null) => jobWord({ state: "succeeded", stage: "place", placed }).word;
  assert.equal(ended("held"), STATES.available.word);
  assert.equal(ended(null), STATES.available.word);
  assert.equal(ended("gone"), GONE_LABEL);
  assert.equal(new Set([ended("held"), ended("replaced"), ended("gone")]).size, 3);
  assert.equal(jobWord({ state: "failed", stage: "place", placed: "replaced" }).word, JOB_OUTCOME_LABEL.failed);
  assert.equal(jobWord({ state: "failed", stage: "fetch", outcome: "canceled" }).word, JOB_OUTCOME_LABEL.canceled);
});

test("a miss names the trackers not searched only when none answered", () => {
  const lead = "Not searched: juniperbay";
  const read = (asked: number) => missedLead({ releases: 0, asked, unsearched: ["juniperbay"], lead } as unknown as Missed, () => "Juniper Bay");
  assert.match(read(0), /Juniper Bay$/);
  assert.equal(read(1), lead, "one answered: the server's own lead");
});

test("a film's one missing file has no count, a show's are counted, none reads nothing", () => {
  assert.equal(notFoundLabel("film", 1), NOT_FOUND);
  assert.deepEqual(numbersIn(notFoundLabel("film", 2)), ["2"]);
  assert.deepEqual(numbersIn(notFoundLabel("show", 1)), ["1"]);
  assert.equal(notFoundLabel("show", 0), undefined);
});

// A source may name a show "The Quiet Harbor (2018)" to tell it from an older namesake.
test("a name that carries its year shows the year once", () => {
  assert.equal(nameAndYear("The Quiet Harbor (2018)", 2018), "The Quiet Harbor (2018)");
  assert.equal(nameAndYear("The Quiet Harbor", 2018), "The Quiet Harbor (2018)");
  assert.equal(nameAndYear("The Quiet Harbor (2015)", 2018), "The Quiet Harbor (2015) (2018)");
  assert.equal(nameAndYear("The Quiet Harbor (2018)", null), "The Quiet Harbor (2018)");
  assert.equal(withoutYear("The Quiet Harbor (2018)", 2018), "The Quiet Harbor");
  assert.equal(withoutYear("The Quiet Harbor (UK)", 2018), "The Quiet Harbor (UK)");
});

// A served measured value carries its unit in the value, not the key.
test("a served size and span read as a page writes them", () => {
  assert.equal(sizeTextLabel("450.412345678GB"), "450 GB");
  assert.equal(sizeTextLabel(null), "");
  assert.equal(spanMinutes("2h11m"), 131);
  assert.equal(spanMinutes("1h30s"), 61);
  assert.equal(spanMinutes(undefined), undefined);
});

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

/** The server's words as a page reads them: a size or rate as number, space, unit (design rule 43). */
const read = (server: string) => server.replace(/(\d)(B|KB|MB|GB|TB)\b/g, "$1 $2");

test("a Quality reads as the server writes it, an interlaced height with i", () => {
  const cases: { quality: Quality; lead: string; words: string }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-core/src/quality-words.cases.json", import.meta.url), "utf8"),
  );
  for (const c of cases) {
    assert.equal(qualityLead(c.quality), c.lead);
    assert.equal(qualityLabel(c.quality), read(c.words));
  }
});

test("a comparison's cells read as the server writes them, a level by its Priority", () => {
  const cases: { comparison: Comparison; line: string; cells: Record<Fact, [string, string]> }[] = JSON.parse(
    readFileSync(new URL("../../crates/bowerbird-core/src/comparison-line.cases.json", import.meta.url), "utf8"),
  );
  for (const c of cases) {
    // A stored line and a served comparison read the same.
    assert.equal(comparisonWords(c.comparison), reasonWords(read(c.line)));
    assert.notEqual(reasonWords(c.line), c.line);
    for (const [fact, [held, release]] of Object.entries(c.cells) as [Fact, [string, string]][]) {
      assert.equal(factCell(fact, c.comparison.held), priorityWords(read(held)), `${c.line} ${fact}`);
      assert.equal(factCell(fact, c.comparison.release), priorityWords(read(release)), `${c.line} ${fact}`);
    }
  }
});

test("a comparison's Difference is release minus held, the score with the minimum it had to pass", () => {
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
  const swapped = { ...comparison, held: comparison.release, release: comparison.held };
  assert.deepEqual(numbersIn(differenceCell("score", comparison)), ["+171", "100"]);
  assert.equal(differenceCell("score", { ...comparison, min_increase: null }), "+171 points", "no minimum");
  assert.equal(differenceCell("size", comparison), "+1.2 GB/h");
  assert.equal(differenceCell("size", swapped), "−1.2 GB/h");
  assert.deepEqual(numbersIn(differenceCell("level", comparison)), ["1"]);
  assert.notEqual(differenceCell("level", comparison), differenceCell("level", swapped), "Level 1 is higher than level 2");
  assert.equal(differenceCell("source", comparison), undefined);
  assert.deepEqual(numbersIn(comparisonWords(comparison)), ["541", "712"]);
});

test("a Difference and a lit row show only where the engine says the release would replace the file", () => {
  const side = { beside_another: false, hdr: "sdr", language: "original", resolution: "1080p", source: "web_dl", target: null, tracker: null } as const;
  const against = (over: Partial<Comparison>): Comparison => ({
    better: false,
    decided: "score",
    parts: null,
    reason: "score_short",
    min_increase: 500,
    held: { ...side, level: 2, bytes_per_hour: 2_000_000_000, score: { total: 540, parts: [] } },
    release: { ...side, level: 1, bytes_per_hour: 3_200_000_000, score: { total: 1040, parts: [] } },
    ...over,
  });
  // The numbers are the same in every row: only the engine's answer differs.
  const rows: [string, Comparison, Fact | null][] = [
    ["below the threshold", against({}), null],
    ["a lower level", against({ reason: "level_down", decided: "level" }), null],
    ["a locked title", against({ reason: "locked", decided: null }), null],
    ["past the threshold", against({ better: true, reason: "score_up" }), "score"],
    ["a higher level", against({ better: true, reason: "level_up", decided: "level", min_increase: null }), "level"],
  ];
  for (const [name, comparison, lit] of rows) {
    assert.equal(litFact(comparison), lit, name);
    for (const fact of ["score", "size", "level"] as const) assert.equal(differenceCell(fact, comparison) != null, comparison.better, `${name}: ${fact}`);
  }
});

test("a reason's constant is put in words where it opens a line or follows other text, and nothing else is", () => {
  assert.doesNotMatch(reasonWords("measured WEB-DL 1080p: score_short · 675 → 560"), /score_short|·/);
  assert.doesNotMatch(reasonWords("sample · runs 2 mins · shortest 3 mins"), /sample|·/);
  const short = "a.mkv: runs 45 mins 12 secs, under half the film's 1 hr 40 mins";
  assert.deepEqual(numbersIn(reasonWords(short)), ["45", "1", "40"], "no seconds, as in its warning");
  assert.deepEqual(numbersIn(reasonWords("runs 1 hr 2 mins, under half the film's 3 hrs")), ["1", "2", "3"]);
  const other = (listed: string) => reasonWords(`other_length · held 58 mins · new 1 hr 35 mins · listed ${listed}`);
  assert.deepEqual(numbersIn(other("1 hr")), ["58", "1", "35", "1"]);
  assert.doesNotMatch(other("1 hr"), /listed/);
  assert.match(other("none"), /listed none$/, "nothing listed to be instead of");
  assert.match(reasonWords("not added: holds_program · setup.exe"), /^not added: [a-z][^·_]+ setup\.exe$/, "the program is named, and the sentence goes on");
  assert.equal(reasonWords("disk_full · 3 GB free"), "disk_full · 3 GB free");
  assert.equal(reasonWords("a plain reason"), "a plain reason");
});

test("a media path step shows no code, and leaves the path alone", () => {
  for (const reason of ["already_there", "picked", "rule", "default"]) {
    const said = mediaPathWords(`rule · /media/default · ${reason}`);
    assert.ok(said.startsWith("rule · /media/default · "));
    assert.ok(!said.endsWith(` · ${reason}`), reason);
  }
});

test("a score's parts read by their keys, signed, a language by its name", () => {
  const parts: Score["parts"] = [
    { point: "level", points: 5000 },
    { point: "language", language: "original", points: 100 },
    { point: "tracker", points: -20 },
  ];
  assert.equal(scoreParts(parts), "scoring.level +5000 · Original +100 · tracker -20");
});

test("one dense line per track, languages by name, unknown facts left out", () => {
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
    { kind: "Audio", line: "AC-3 5.1 · Portuguese (Brazil)" },
    { kind: "Audio", line: "Cantonese" },
    { kind: "Subtitles", line: "PGS · Hungarian (Forced)" },
    { kind: "Subtitles", line: "" },
  ]);
  assert.deepEqual(trackLines(undefined), []);
  const many = ["en", "fr", "de", "es", "it", "pt", "nl", "sv", "da", "fi"].map((language) => ({ format: "srt" as const, language }));
  assert.deepEqual(numbersIn(trackLines({ subtitles: many })[0].line), ["4"], "a long list says how many it leaves out");
  assert.deepEqual(numbersIn(trackLines({ subtitles: many.slice(0, 7) })[0].line), [], "one more is named, not counted");
  assert.deepEqual(trackLines({ video: { frame_rate: 25000 } }), [{ kind: "Video", line: "25 fps" }]);
});

test("subtitles read one line per format, each language once, a name its language says left out", () => {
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
    { kind: "Audio", line: "AC-3 5.1 · Portuguese (Brazil)" },
    { kind: "Subtitles", line: "SRT · English (SDH), Portuguese (Brazil), Portuguese (Brazilian), French" },
    { kind: "Subtitles", line: "PGS · English (Forced), German (man)" },
  ]);
});

// The reader and the page read one file, so a word added there is dropped here.
test("a name made of a kind's words is left out beside that kind, whatever the reader's file lists", async () => {
  const { default: file } = await import("../../crates/bowerbird-media-reader/src/process/track_kind_words.json", { with: { type: "json" } });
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

test("a flagged subtitle and audio track read their kind once, named or not", () => {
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

// The server says expected before found; the page says found first.
test("a doctor finding gives what was found, then what it should be, and only a cut file's sizes read as Incomplete", () => {
  const finding = (kind: Finding["kind"], more: Partial<Finding> = {}) => findingWords({ kind, ...more } as Finding);
  assert.deepEqual(numbersIn(finding("long", { found_minutes: 90, listed_minutes: 57 })), ["1", "30", "57"]);
  assert.deepEqual(numbersIn(finding("short", { found_minutes: 59, listed_minutes: 142 })), ["59", "2", "22"]);
  const cut = finding("unreadable", { cause: "cut_short", reason: "4.26GB expected, 3.64GB found" });
  assert.deepEqual(numbersIn(cut), ["3.64", "4.26"]);
  assert.notEqual(cut.split(" ")[0], finding("unreadable", { cause: "unreadable", reason: "4.26GB" }).split(" ")[0]);
});

test("a stored failure reads in plain words with its host or free room, never its code; other text is as written", () => {
  const cases = [
    ["connection_closed · tracker.example", "tracker.example"],
    ["refused · 127.0.0.1:8080", "127.0.0.1:8080"],
    ["timed_out · api.example.org", "api.example.org"],
    ["unreadable_body · api.example.org", "api.example.org"],
  ];
  const plain = cases.map(([stored, host]) => {
    const said = shownError(stored);
    assert.doesNotMatch(said, /[a-z]_[a-z]|·/);
    assert.equal(said.split(" ").at(-1), host);
    return said;
  });
  assert.equal(new Set(plain).size, 4, "each failure has its own words");
  assert.equal(shownError("disk_full · no room for 3 GB"), "no room for 3 GB");
  assert.equal(shownError("not deleted: a.mkv: no_permission · read-only, b.mkv: changed · another file"), "not deleted: a.mkv: read-only, b.mkv: another file");
  assert.equal(shownError("a.mkv: read_only · cannot write (Read-only file system (os error 30)); next"), "a.mkv: cannot write; next");
  assert.equal(shownError("a.mkv: disk_error · could not be changed (Input/output error (os error 5))"), "a.mkv: could not be changed (input/output error)");
  assert.deepEqual(filesLeft(["/a b.mkv: changed · differs; next", "/c.mkv: changed · differs; next", "d.mkv is also e.mkv"]), [
    { why: "Differs; next", files: ["/a b.mkv", "/c.mkv"] },
    { why: "D.mkv is also e.mkv", files: [] },
  ]);
  assert.equal(shownError("Ruled out · level"), "Ruled out · level");
  for (const text of ["signed out", "signed out: banned", "signed out: sign-in refused: banned"]) assert.equal(shownError(text), UNAUTHORIZED);
  assert.equal(shownError("signed out: the site asks for a CAPTCHA"), "the site asks for a CAPTCHA");
  assert.equal(shownError(null), undefined);
});

test("a failing tracker's warning says all its message holds past the tracker's id; another's says its reason", () => {
  const warning = { kind: "indexer_failing", indexer_id: "north", reason: "signed out" } as const;
  assert.equal(warningReason({ ...warning, message: "north: signed out: the site asks for a CAPTCHA" }), "the site asks for a CAPTCHA");
  assert.equal(warningReason({ ...warning, reason: UNAUTHORIZED, message: `north: ${UNAUTHORIZED}` }), UNAUTHORIZED);
  assert.equal(warningReason({ ...warning, kind: "tracker_unavailable", reason: "links refused", message: "north: links refused: more" }), "links refused");
});

test("a sign-in hold reads as its why and what the site did, past the message's kind prefixes", () => {
  assert.equal(holdWords({ why: "refused", message: "signed out: the site asks for a CAPTCHA" }), `${HOLD_WHY_WORDS.refused}: the site asks for a CAPTCHA`);
  for (const message of [UNAUTHORIZED, "signed out: sign-in refused: the form came back"]) assert.equal(holdWords({ why: "refused", message }), UNAUTHORIZED);
  assert.equal(holdWords({ why: "unanswered", message: "" }), HOLD_WHY_WORDS.unanswered);
});

test("a level's number reads as its Priority, in its name or a reason, and a name with those words is kept; a feed's error drops its tracker lead", () => {
  assert.equal(priorityWords("Level 1, 2160p"), "Priority 1, 2160p");
  assert.equal(reasonWords("Level 2, 720p, revision 2"), "Priority 2, 720p, revision 2");
  assert.equal(reasonWords("fits another film: Level 1 Harbor"), "fits another film: Level 1 Harbor");
  assert.equal(feedError("The site: daily quota of 100 spent"), "daily quota of 100 spent");
});

test("a held file's facts on its title's page", () => {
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
  assert.deepEqual(numbersIn(videoFacts({ tracks, quality, width: 3840, bytes: 45e9, running_seconds: 3600 })), ["10", "3840", "100"], "bits, width, Mb/s");
  assert.equal(videoFacts({ tracks: null, quality, bytes: 1 }), "", "nothing read, nothing said");
  assert.equal(audioFacts(tracks), "DTS-HD MA 5.1, AC-3 2.0, English");
  assert.equal(audioFacts({ audio: [{ ...tracks.audio![0] }, { ...tracks.audio![1], language: "hu", commentary: true }] }), "DTS-HD MA 5.1 English, AC-3 2.0 Hungarian commentary");
  assert.match(subtitleFacts(tracks), /^2 English, 1 Hungarian\b/, "the most first");
  assert.equal(subtitleFacts(null), "");
  assert.equal(sharedWords(["1080p", "1080p", ""]), "1080p");
  assert.equal(sharedWords(["1080p", "720p"]), "1080p, 720p");
  assert.doesNotMatch(sharedWords(["1080p", "720p", "2160p"]), /\d/, "past two, none is named");
});

test("two sizes read in the larger one's unit", () => {
  assert.equal(sizeSpan(657e6, 6.57e9), "0.657 to 6.57 GB");
  assert.equal(sizeSpan(null, 6.57e9), sizeRange(null, 6.57e9));
  assert.equal(sizeSpan(1e9, null), sizeRange(1e9, null));
});

test("a date to come, in days from today", () => {
  const now = new Date(2026, 11, 22, 23, 30).getTime();
  assert.equal(daysAhead("2026-12-29", now), "in 7 days");
  assert.equal(daysAhead("2026-12-23", now), "tomorrow");
  assert.equal(daysAhead("2026-12-22", now), "today");
  assert.equal(daysAhead("2026-12-21", now), undefined);
});

test("a refused task never shows a bare cause", () => {
  for (const [cause, word] of Object.entries(MOVE_REFUSED_LABEL)) assert.ok(taskRefusalWords(cause).includes(word));
  assert.equal(taskRefusalWords("dune is moving already"), "dune is moving already");
  const several = taskRefusalWords("shadow; overlap: Dune (2021) is there; loose");
  assert.equal(several.split("; ").length, 3);
  assert.ok(several.includes("Dune (2021) is there") && !/overlap:|(^|; )shadow|loose/.test(several));
});

test("a failed run's outcome says failed once, a stored one too", () => {
  assert.equal(failedRunWords("1 feed failed, 2 waiting"), "1 feed, 2 waiting");
  assert.equal(failedRunWords("3 feeds failed"), "3 feeds");
  assert.equal(failedRunWords("2 feeds read, 1 failed"), "2 feeds read, 1 failed");
});

test("why Choose recommends nothing names the score a release needs", () => {
  const why = (reason: string, min_increase?: number) =>
    ({ reason, min_increase, decided: reason === "score_short" ? "score" : null, parts: "S01E01", held: { score: { total: 288 } }, release: { score: { total: 304 } } }) as unknown as Comparison;
  const needed = noneRecommendedWords(why("score_short", 100));
  const said = (reason: string) => comparisonWords({ ...why(reason), parts: null });
  assert.ok(needed.includes(said("score_short")), "as every other page says it");
  assert.match(needed, /288.*304.*388/);
  assert.doesNotMatch(noneRecommendedWords(why("score_short")), /388/, "no minimum");
  assert.ok(noneRecommendedWords(why("locked", 100)).endsWith(said("locked")));
  assert.equal(noneRecommendedWords("No seeders"), "Nothing recommended: No seeders");
  assert.equal(noneRecommendedWords(null), "Nothing recommended");
});

test("a path mapping's column names whose path it holds", () => {
  assert.equal(columnWords("path_in_client", "rtorrent.path_mappings"), "Path in rTorrent");
  assert.equal(columnWords("path_in_bowerbird", "rtorrent.path_mappings"), "Path in Bowerbird");
  assert.equal(columnWords("path_in_plex", "path_mappings"), "Path in Plex");
  assert.equal(columnWords("at_once", "tmdb.rate_limit"), "At once");
});

test("a wait of days reads in days, then in weeks, and nearer than a day in hours", () => {
  const now = Date.UTC(2026, 5, 15, 12);
  const away = (hours: number) => daysLabel(new Date(now + hours * 3_600_000).toISOString(), now);
  assert.deepEqual([-30, -9 * 24 - 5, -14 * 24, -36 * 24].map(away), ["1 day ago", "9 days ago", "2 weeks ago", "5 weeks ago"]);
  assert.deepEqual([24, 4 * 24 + 19, 20.5, -3].map(away), ["in 1 day", "in 5 days", "in 21 hrs", "3 hrs ago"]);
  assert.equal(daysLabel(new Date(now - 60_000).toISOString(), now, true), "now");
});

test("files not deleted give each cause once, without what comes next", () => {
  const kept = ["/films/a.mkv: no_permission · may not (Permission denied (os error 13)); next", "/films/b.mkv: no_permission · may not; next"];
  assert.ok(filesNotDeleted({ files: [], kept }).endsWith(": may not"));
  assert.notEqual(filesNotDeleted({ files: ["/films/c.mkv"], kept }), filesNotDeleted({ files: [], kept }), "some or all");
  assert.equal(filesNotDeleted({ files: ["/films/c.mkv"], kept: [] }), "");
});

test("what the limit holds back names the limit and how much of it is used", () => {
  const limit = { bytes: 70.9e9, at_most: "80GB/d" };
  assert.deepEqual(numbersIn(notDeletedWords("limit_reached", limit)), ["70.9", "80"]);
  assert.deepEqual(numbersIn(notDeletedWords("over_limit", limit)), ["80"]);
  assert.deepEqual(numbersIn(notDeletedWords("moving", limit)), []);
});

test("approving a show names its seasons with a row of their own, and all that goes", () => {
  const gb = (n: number) => n * 1e9;
  const alone = approvalWords({ bytes: gb(15), whole_show: null });
  const whole = approvalWords({ bytes: gb(15), whole_show: { bytes: gb(47), seasons: [1, 3], kept: [2] } });
  const kept = approvalWords({ bytes: gb(15), whole_show: { bytes: gb(15), seasons: [], kept: [2] } });
  assert.deepEqual([alone, whole, kept].map(numbersIn), [["15"], ["1", "3", "47", "2"], ["15", "2"]]);
});

test("only a whole show's Keep speaks of its seasons", () => {
  const [show, season, film] = [keepHint({ kind: "show" }, null), keepHint({ kind: "show" }, 3), keepHint({ kind: "film" }, null)];
  assert.notEqual(show, film);
  assert.equal(season, film);
  assert.ok(HINTS[show] && HINTS[film]);
});

test("a mark reads as approved, as approving itself on its day, or as waiting", () => {
  const now = Date.parse("2026-12-29T12:00:00Z");
  const at = (days: number) => new Date(now + days * 86_400_000).toISOString();
  const waits = deletionWords({ approved_at: null, approves_at: null }, now);
  const timed = deletionWords({ approved_at: null, approves_at: at(10) }, now);
  const approved = deletionWords({ approved_at: at(-1), approves_at: null }, now);
  assert.equal(new Set([waits, timed, approved]).size, 3);
  assert.deepEqual([waits, timed, approved].map(numbersIn), [[], ["10"], []]);
  assert.equal(deletionWords({ approved_at: null, approves_at: at(0) }, now), approved, "due, it is approved within the hour");
});
