// What a person reads: film, show, season, episode, never Title or Part.
import type {
  CleanupReason,
  CleanupState,
  LastRun,
  LimitUsed,
  Counts,
  SourceList,
  IndexerLeftOut,
  NameLeftOut,
  RuleLeftOut,
  SiteLeftOut,
  SourceNameKind,
  NotDeleted,
  NotSearched,
  Pending,
  SearchFailure,
  SearchTerms,
  SaveLooks,
  Seeks,
  TaskChange,
  TasksWaiting,
  Finding,
  Audio,
  AudioTrack,
  Codec,
  FileFact,
  FileFacts,
  SubtitleFormat,
  Tracks,
  BestMissed,
  ChosenWhy,
  Comparison,
  ComparisonReason,
  RefusalCause,
  MediaPathReason,
  Fact,
  Facts,
  Point,
  Score,
  ScorePart,
  Target,
  Hdr,
  HdrSeen,
  TaskState,
  Missed,
  Span,
  AttemptOutcome,
  CompareOutcome,
  GrabbedFrom,
  RecordKind,
  TheirNothing,
  ClientState,
  ConfigAction,
  DatedPart,
  TitleReadOutput,
  DecidedBy,
  DownloadProgress,
  DownloadSummary,
  Stuck,
  ErrorKind,
  Feed,
  Field,
  HoldWhy,
  SignInHold,
  Item,
  Job,
  JobOutcome,
  JobState,
  JobSummary,
  Kind,
  LevelSummary,
  ListedTracker,
  ListedAdapter,
  ListedCheck,
  MetadataSourceName,
  MoveRefused,
  OperationError,
  Part,
  Placed,
  ShowStatus,
  Quality,
  Rate,
  RecognizedBy,
  Resolution,
  Revision,
  RunCause,
  SeedingRule,
  Title,
  TitleFile,
  TitleSummary,
  Scope,
  Size,
  PartNumber,
  Stage,
  StepResult,
  Unchecked,
  Unmatchable,
  WantDetail,
  WantState,
  Warning,
  WarningAnswer,
  WarningKind,
  FixtureExpect,
  WebhookSave,
} from "./types";
import { CLIENT_NAMES } from "./download-client.ts";
import { STATES, type Said, type State, type Tone } from "./states.ts";
import { trackerAnswers } from "./tracker-answers.ts";
import { frequencyWords, timeAmount, timeWord } from "./units.ts";
import KIND_PHRASES from "../../crates/bowerbird-files/src/process/track_kind_words.json" with { type: "json" };

export const kindWord = (kind: Kind) => (isShow(kind) ? "Show" : "Film");

/** The Numbering Tags the add dialog offers; what one does to a show is its hint, `tag.<name>`. */
export const NUMBERING_TAGS: Record<string, { label: string }> = {
  daily: { label: "Daily" },
  anime: { label: "Anime" },
};

/** Choose's two answers: Bowerbird chooses, or the person does. */
export const RELEASE_CHOICE_LABEL = { best: "Best", pick: "Choose" } as const;

/** A download cancel's two choices: the first opens Choose, and what is saved there replaces it. */
export const SELECT_DIFFERENT_LABEL = "Choose another";
export const CANCEL_AND_REMOVE_LABEL = "Cancel and remove";

/** A Release the Profile, a Rule or a Refusal turns down, wherever a list shows one. */
export const RULED_OUT_LABEL = "Ruled out";

/** What becomes of a running download that a new Profile rules out. */
export const REMOVED_ONCE_REPLACED = "Removed with its files once Bowerbird finds another release that fits";

/** Releases were found and Best would take none of them: Choose's head, a last search. */
export const NONE_FITS_LABEL = "None fits";

/** The metadata source answered and nothing fits the name and year. Never Not found, a media file's. */
export const NO_MATCH_LABEL = "No match";

/** A `no_match` Warning's action: the Want's page, where a person picks the match. */
export const MATCH_BY_HAND_LABEL = "Match by hand";

/** The Library has no Media path. */
export const NO_MEDIA_PATH_LABEL = "No media path";

export const isShow = (kind: Kind) => kind === "show";

/** A Part not wanted because its file went, while its `file_gone` Warning is open. */
export const GONE_LABEL = "Gone";

export const MATCH_LABEL = "Match";

/** Among Change match's film entries, one listed more than a tenth off the held file's running time; a held film a `file_longer` names. */
export const LENGTH_LABEL = { shorter: "Shorter", longer: "Longer" } as const;

/** A Title taken out of the library; asking for it again brings it back. */
export const REMOVED_LABEL = "Removed";

/** What the check beside a Save button means. */
export const DONE_LABEL = { Save: "Saved", Apply: "Saved", Preview: "Saved", Done: "Done", Search: "Searching", "Switch to active": "Switched" } as const;

/** What the cross beside it says. */
export const NOT_DONE_LABEL: Record<keyof typeof DONE_LABEL, string> = { Save: "Not saved", Apply: "Not saved", Preview: "Not saved", Done: "Not done", Search: "Not searched", "Switch to active": "Not switched" };
export const NOT_ADDED_LABEL = "Not added";

/** The same beside a form's own add button. */
export const ADDED_LABEL = "Added";

/** The Tuner's Save, when only its last step failed. */
export const DEFAULT_NOT_SAVED = "Saved. Default profile unchanged";

/** Why one of Radarr's or Sonarr's rules is not brought in. */
export const RULE_LEFT_OUT: Record<RuleLeftOut, string> = {
  quality_profile: "Not imported: tests a quality profile",
  root_folder: "Not imported: tests a root folder",
  monitored: "Not imported: tests the monitored state",
  runtime: "Not imported: tests the length",
  other: "Not imported: no condition can say it",
};

/** What a List's Preview counts, in its order. */
export const LIST_COUNTS: Record<Exclude<keyof Counts, "total">, string> = {
  known: "Already in the library or on Wants",
  away: "Removed or canceled here, not added again",
  barred: "Kept off lists in Radarr or Sonarr, not added",
  unidentified: "No TMDB, TheTVDB or IMDb id, not added",
  wanted: "Newly wanted",
};

export const LIST_COMES_OFF = "Turned off after import";
export const LIST_NEEDS_KEY = `${LIST_COMES_OFF}: add a client_id in Connections`;
/** Of a list's folder in its app. */
export const listFolder = (path: string) => `Folder ${path} not imported`;

/** Why one of Radarr's or Sonarr's lists is not brought in. */
export const listLeftOut = ({ left_out, their_kind }: Pick<SourceList, "left_out" | "their_kind">): string =>
  left_out === "address" ? "Not imported: no address a list can read" : `Not imported: ${their_kind}`;

/** What to do about a list left out; undefined where there is nothing. */
export const listAdvice = ({ left_out, their_kind }: Pick<SourceList, "left_out" | "their_kind">): string | undefined =>
  left_out === "kind" && /imdb/i.test(their_kind) ? "Add it on mdblist.com, then as a Custom address" : undefined;

/** Why one of Radarr's or Sonarr's indexers is not brought in. */
export const INDEXER_LEFT_OUT: Record<IndexerLeftOut, string> = {
  usenet: "Not imported: Usenet",
  kind: "Not imported: no adapter for it",
  address: "Not imported: no address a tracker can use",
  off: "Not imported: switched off",
};

/** Why one of Prowlarr's sites is no tracker here. `tracker`: the one that reads it. */
export const siteLeftOut = (left_out: SiteLeftOut, tracker?: string | null): string =>
  ({
    usenet: INDEXER_LEFT_OUT.usenet,
    categories: "Not imported: no films or shows",
    tracker: `Not imported: ${tracker ?? "another tracker"} reads it`,
  })[left_out];

/** Radarr's and Sonarr's names for folders and files. */
export const SOURCE_NAME: Record<SourceNameKind, string> = {
  film_folder: "Film folder",
  film_file: "Film file",
  show_folder: "Show folder",
  season_folder: "Season folder",
  specials_folder: "Specials folder",
  episode_file: "Episode file",
  daily_episode_file: "Daily episode file",
  anime_episode_file: "Anime episode file",
  colon: "Colon, as in Dune: Part Two",
  forbidden_character: "Slash and others, as in Face/Off",
  several_episodes: "File of several episodes",
};

/** Why one of them is not brought in. */
export const NAME_LEFT_OUT: Record<NameLeftOut, string> = {
  renaming_off: "Not imported: renaming off",
  no_setting: "Not imported: no such setting here",
  spaces: "Not imported: no spaces",
  no_title_year: "Not imported: does not start with Title (Year)",
  no_episode: "Not imported: no season and episode",
  no_season: "Not imported: not a season's name",
  other: "Not imported: no such name here",
};

/** What the same button reads while its request runs. */
export const DOING_LABEL = { Save: "Saving…", Apply: "Applying…", Preview: "Saving…", Done: "Done", Search: "Searching…", "Switch to active": "Switching…" } as const;
export const ADDING_LABEL = "Adding…";

/** The save button while what it would do is asked. */
export const CHECKING_LABEL = "Checking…";

/** A Tracker or an app that answered; on setup's Import step its films and shows then come in. */
export const CONNECTED_LABEL = "Connected";
export const IMPORTED_LABEL = "Imported";

/** An onboarding step passed over with Skip. */
export const SKIPPED_LABEL = "Skipped";

/** A Library scan that ended. */
export const SCANNED_LABEL = "Scanned";

/** Run Doctor's end, beside its button: the Titles with a finding. */
export const doctorWords = (titles: number): string => (titles === 0 ? "No findings" : `${countOf(titles, "title")} with findings`);

/** An onboarding step's mark in the step line. */
/** The folders an import waits for in setup: their list, and the mark of the step that has it. */
export const FOLDERS_TO_CONFIRM = "Folders to confirm";

export const STEP_MARK_WORDS = { done: "Done", skipped: SKIPPED_LABEL } as const;

/** The way out of a confirm that cancels something: there, Cancel would read as the action. */
export const KEEP_LABEL = "Keep";
export const CANCELING_LABEL = "Canceling…";

/** What a delete's button reads while it runs, by its word at rest. */
export const DELETING_LABEL = { Delete: "Deleting…", Remove: "Removing…", Revoke: "Revoking…" } as const;
export type DeleteWord = keyof typeof DELETING_LABEL;

export const ROTATING_LABEL = "Rotating…";

/** In a Tracker's delete dialog. */
export const TRACKER_SECRETS_GO = "Also deletes the secrets only it uses";
export const COMES_BACK = "If Prowlarr has this site, it comes back through Prowlarr";

/** A run under way: a Schedule's or a scan's, from its start until its result shows. */
export const RUNNING_LABEL = "Running";

/** A Schedule's last run that failed: its state word, before what it said. */
export const RUN_FAILED_LABEL = "Failed";

/** What a failed run said, beside its state word: "1 Feed failed, 2 waiting" reads "1 Feed, 2 waiting". */
export const failedRunWords = (outcome: string) => outcome.replace(/^(\d+ feeds?) failed\b/i, "$1");

/** What started a Schedule's run other than its time or a person. */
export const RUN_CAUSE_LABEL: Record<RunCause, string> = {
  first_tracker: "Tracker",
  watch_sync_on: "Sync on",
  watch_sync_off: "Sync off",
  lets_encrypt_on: "Let's Encrypt on",
  prowlarr_saved: "Prowlarr saved",
  list_saved: "List saved",
};

/** The custom certificate's state while its files cannot be used, as its Warning's pill; one in use shows only when it ends. */
export const CERTIFICATE_FAILED = "Files refused";

/** `new_releases`'s outcome with no Feed, as `polled` in `bowerbird/src/schedule_work.rs` words it. */
export const NO_FEED_OUTCOME = "no feed";

/** A `stuck_downloads` run's outcome when no download client is set up or it did not answer, as the server writes it. */
export const NO_CLIENT_OUTCOME = "no download client answered";

/** A run's outcome as Last run reads it: the server's `waiting until <time>` in local time. */
export function runWords(outcome: string, now: number): string {
  const until = /^waiting until (\S+)$/.exec(outcome)?.[1];
  return until ? waitingUntilLabel(until, now) : capitalized(outcome);
}

/** A Feed's error under its Tracker's name, which the server's lead would say twice; older builds stored `Tracker <id>: `. */
export const feedError = (id: string, error: string | null) => shownError([`Tracker ${id}: `, "The site: "].reduce<string | null>((text, lead) => text?.replace(lead, "") ?? null, error));

/** A Feed no poll has read. */
export const NOT_YET = "Not yet";

/** The signed-in user's New Want Profile, which the Tuner's `profiles.default` changes. */
export const DEFAULT_PROFILE_LABEL = "Default";

/** Beside Missing: the last search found only Releases whose numbers read two ways. */
export const UNSURE_LABEL = "Unsure";

/** A succeeded Job reads In Library only while its file is held. */
const PLACED_LABEL: Record<Placed, { word: string; tone?: Tone } | undefined> = {
  held: undefined,
  replaced: { word: "Replaced", tone: "off" },
  gone: { word: GONE_LABEL, tone: "off" },
};

/** A held Title a running Job is upgrading. */
export const UPGRADING = "Upgrading";

/** Seasons newest first, Specials (season 0) last; an unnumbered group sorts as 0, before Specials. */
export const newestFirst = <T extends { season: number | null }>(groups: T[]) =>
  specialsLast([...groups].sort((a, b) => (b.season ?? 0) - (a.season ?? 0)));

/** Specials (season 0) after every other season. */
export const specialsLast = <T extends { season: number | null }>(groups: T[]) => [
  ...groups.filter((group) => group.season !== 0),
  ...groups.filter((group) => group.season === 0),
];

/** `name` without a trailing "(2018)" that repeats `year`: a source adds it to tell namesakes apart. */
export const withoutYear = (name: string, year?: number | null) =>
  year != null && name.endsWith(` (${year})`) ? name.slice(0, -` (${year})`.length).trimEnd() : name;

/** "Heat (1995)": the year once, though the name may carry it already. */
export const nameAndYear = (name: string, year?: number | null) =>
  year != null ? `${withoutYear(name, year)} (${year})` : name;

/** Pieces of one line joined by " · ", empty ones left out, so no line ends on a separator. */
export const dotJoined = (pieces: (string | false | null | undefined)[]) => pieces.filter(Boolean).join(" · ");

export const wholeNumber = (n: number): string => n.toLocaleString("en-US");

/** `countOf` for a number that may pass a thousand: "1,297 files". */
export const wholeCountOf = (n: number, one: string): string => `${wholeNumber(n)} ${n === 1 ? one : `${one}s`}`;

/** "1 episode", "4 releases": every count says what it counts. */
export const countOf = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** Removing a Title asks this wherever it is offered, from `title_delete`'s plan. With no plan, no files sentence. */
export function removeWords(plan: { files: number; deletes_files: boolean }, wanted: boolean): string {
  const one = plan.files === 1;
  const its = one ? "its file" : `its ${plan.files} files`;
  const files = plan.files > 0 && (plan.deletes_files ? `${its} ${one ? "is" : "are"} permanently deleted` : `${its} ${one ? "stays" : "stay"} on disk, out of the library`);
  return capitalized([wanted && "its want is canceled", files].filter(Boolean).join(" and ") || "it has no files on disk");
}

/** "1 file, 4.75 GB. Nothing is copied": a move's files. */
export const filesMoved = (files: number, bytes: number, copies: boolean): string => `${countOf(files, "file")}, ${sizeLabel(bytes)}. ${copies ? "Each file is copied" : "Nothing is copied"}`;

/** In Change match, the entry the Title has now. */
export const MATCHED_NOW = "matched now";

/**
 * What removals do to their files, as `removeWords` words it, from the bytes their plans delete
 * and keep: "Permanently deletes 297 MB", "files stay on disk", or nothing with no bytes.
 */
export const removalFilesWords = (deleted: number, kept: number): string | undefined =>
  deleted > 0 ? `Permanently deletes ${sizeLabel(deleted)}` : kept > 0 ? "files stay on disk" : undefined;

/** A filtered list's count, "0 of 17 titles"; with no `whole`, plain `countOf`. */
export const countOfWhole = (n: number, whole: number | undefined, one: string) =>
  whole === undefined ? countOf(n, one) : `${n} of ${countOf(whole, one)}`;

/** "34 episodes", "3 specials" or "34 episodes and 3 specials": season 0 is counted apart. */
export function episodeCount(parts: { season: number | null }[]): string {
  const specials = parts.filter((part) => part.season === 0).length;
  const episodes = parts.length - specials;
  const words = [episodes > 0 && countOf(episodes, "episode"), specials > 0 && countOf(specials, "special")].filter(Boolean);
  return words.join(" and ") || countOf(0, "episode");
}

/**
 * A fold of `title.match_updated`, given each one's Title id and change: "Matched 485 Titles",
 * "Matched 485 Titles, updated 12", "Updated 3 Titles". A first scan logs a match per Title.
 */
export function titleRunLabel(changes: { id: string; change: string }[]): string {
  const matched = new Set(changes.filter((c) => c.change === "matched").map((c) => c.id));
  const updated = new Set(changes.filter((c) => !matched.has(c.id)).map((c) => c.id));
  if (matched.size === 0) return `Updated ${countOf(updated.size, "title")}`;
  const label = `Matched ${countOf(matched.size, "title")}`;
  return updated.size === 0 ? label : `${label}, updated ${updated.size}`;
}

/** A file a refused scan found missing from its path. */
export const NOT_FOUND = "Not found";

/** "Not found" for a film's one file, "3 not found" for a show's or a film's pieces; none at 0. */
export function notFoundLabel(kind: Kind, n: number): string | undefined {
  if (n === 0) return undefined;
  return kind === "film" && n === 1 ? NOT_FOUND : `${n} not found`;
}

/** A card's line for the same, with no count (design rule 74). It names the files, so it never reads as a state word. */
export function filesNotFoundLabel(n: number): string | undefined {
  if (n === 0) return undefined;
  return n === 1 ? "File not found" : "Files not found";
}

/** The Want states a person can clear, or that say why nothing is searched: named as they are, not by what is looked for. */
const TROUBLED: WantState[] = ["needs_pick", "not_merged", "error", "client_down", "no_tracker", "not_loaded", "read_only", "no_place", "choosing", "queued", "processing", "paused", "not_started"];

export const troubled = (state: WantState): boolean => TROUBLED.includes(state);

/** What a last search that took nothing came to; undefined when it took a Release, still runs, or its misses say why none was taken. */
export const lastSearchWord = (last: AttemptOutcome | undefined): string | undefined =>
  last === "nothing_found_yet" || last === "failed" || last === "canceled" ? ATTEMPT_OUTCOME_LABEL[last] : undefined;

/** What a held file's Want takes in its place, one word for several: "better" where they differ. */
export function seeksOf(files: Pick<TitleFile, "seeks">[]): Seeks | null {
  const all = new Set(files.flatMap(({ seeks }) => seeks ?? []));
  return all.size > 1 ? "better" : ([...all][0] ?? null);
}

/** What is wanted: "8 missing episodes wanted, and better files for 3", "Smaller file wanted"; undefined for nothing. */
export function soughtWords(show: boolean, { missing, better, seeks }: Pick<SaveLooks, "missing" | "better" | "seeks">): string | undefined {
  const word = seeks ?? "better";
  if (!show) return better > 0 ? `${capitalized(word)} file wanted` : missing > 0 ? FILE_WANTED : undefined;
  if (missing === 0) return better > 0 ? `${capitalized(word)} files wanted for ${countOf(better, "episode")}` : undefined;
  return `${countOf(missing, "missing episode")} wanted${better > 0 ? `, and ${word} files for ${better}` : ""}`;
}

/** Why a search would start nothing until a person acts; undefined while one may, or waits only for its Trackers. */
export const barredBy = (why: NotSearched | null | undefined): NotSearched | undefined =>
  why && why !== "quota_spent" && why !== "rate_limited" && why !== "unanswered" && why !== "canceled" ? why : undefined;

/** Whether a better file is looked for in this one's place: never while its Title is Locked. */
export const seeksBetter = (title: Pick<TitleReadOutput["title"], "locked">, file: Pick<TitleFile, "wants_better">): boolean => file.wants_better && !title.locked;

/** A Title page's Download line with no Download: what is wanted. `barred`: why nothing can be searched. */
export function wantedWords(got: Pick<TitleReadOutput, "title" | "want" | "want_state" | "media_files" | "seasons">, parts: DatedPart[], now: number, barred?: NotSearched): string {
  const { title, want, want_state: state, media_files: files } = got;
  // Its episodes and dates are not known yet; the Match line says how its look-up goes.
  if (state === "not_matched" && files.length === 0) return isShow(title.kind) ? "Episodes wanted" : FILE_WANTED;
  const looking = !!want && want.state !== "canceled";
  const better = new Set(files.filter((file) => seeksBetter(title, file)).map((file) => file.part_id)).size;
  const missing = looking ? parts.filter((part) => part.state === "missing" || part.state === "searching").length : 0;
  const show = isShow(title.kind);
  const waiting = looking && show && (state === "unreleased" || state === "may_return" || (want.scope.future && title.status !== "ended"));
  if (show && !waiting && !someSeasonWanted(got)) return NOTHING_WANTED;
  if (show || better > 0) {
    const sought = soughtWords(show, { missing, better, seeks: seeksOf(files) });
    if (sought) return barred ? `${CANNOT_SEARCH}: ${STATES[barred].word}` : sought;
  } else if (files.length === 0) {
    if (!looking) return NOTHING_WANTED;
    if (state === "searching") return "Searching your trackers";
    return outWords(parts[0], now) ?? (state === "unreleased" ? STATES.unreleased.word : FILE_WANTED);
  }
  if (waiting) return "Waiting for new episodes";
  return files.length > 0 && title.locked ? LOCKED_WORDS : NOTHING_MORE_WANTED;
}

export const someSeasonWanted = ({ seasons }: Pick<TitleReadOutput, "seasons">) => seasons.some((group) => group.wanted || group.parts_wanted > 0);

/** A Title page's line for what is wanted or downloads. */
export const DOWNLOAD_LINE = "Download";
const FILE_WANTED = "File wanted";
export const NOTHING_WANTED = "Nothing wanted";
export const NOTHING_MORE_WANTED = "Nothing more wanted";
export const LOCKED_WORDS = "Locked: no better files";
export const CANNOT_SEARCH = "Cannot search";
export const ALREADY_RUNNING = "Already running";
export const NOTHING_TO_SEARCH = "Nothing left to search for";

/** "Digital release in 7 days", from the date it can first be had; `dated`: "Digital release 29 Dec 2026, in 7 days". Nothing once that has come. */
export function outWords(part: DatedPart | undefined, now: number, dated = false): string | undefined {
  const { digital, physical } = part?.release_dates ?? {};
  const [date, name] = digital ? [digital, "Digital release"] : physical ? [physical, "Disc release"] : [part?.out_date, "Out"];
  const ahead = date && daysAhead(date, now);
  return ahead ? `${name} ${dated ? `${dateLabel(date)}, ` : ""}${ahead}` : undefined;
}

type Running = Pick<TitleReadOutput, "media_files"> & { downloads: DownloadProgress[] };

const fetched = (downloads: DownloadProgress[]): Set<string> => new Set(downloads.flatMap((download) => download.part_ids));

/** Why a running Job does not start its download yet: its Media path has no room. */
export const noRoom = (job: { state: JobState; no_room?: string | null }): string | undefined =>
  job.state === "running" && job.no_room ? capitalized(shownError(job.no_room)) : undefined;

/** What stands under a Title page's state: how far its Download is, what it waits for, or when a film comes out. */
export function stateNote(got: Running & Pick<TitleReadOutput, "title" | "jobs">, parts: DatedPart[], now: number): string | undefined {
  const downloads = got.downloads.filter((download) => !download.stopping);
  const [first] = downloads;
  const waits = got.jobs.map((job) => noRoom(job)).find(Boolean);
  if (!first && waits) return waits;
  if (!first) return !isShow(got.title.kind) && got.media_files.length === 0 ? outWords(parts[0], now, true) : undefined;
  if (downloads.every(isMoving)) return undefined;
  if (upgradesOnly({ ...got, downloads })) return downloads.length === 1 ? "A better file is downloading" : "Better files are downloading";
  if (isShow(got.title.kind)) {
    const coming = fetched(downloads);
    const missing = parts.filter((part) => !coming.has(part.id) && (part.state === "missing" || part.state === "searching")).length;
    return [countOf(coming.size, "episode"), missing > 0 && `${missing} missing`].filter(Boolean).join(", ");
  }
  if (first.stuck) return `For ${durationLabel(Math.max(1, (now - new Date(first.stuck.since).getTime()) / 1000))}`;
  if (first.state !== "downloading") return undefined;
  return [percent(first.progress), first.seconds_left != null && `${durationLabel(Math.max(1, first.seconds_left))} left`].filter(Boolean).join(", ");
}

/** Whether every Part on its way is held already. */
export const upgradesOnly = ({ media_files: files, downloads }: Running): boolean => {
  const held = new Set<string>(files.map((file) => file.part_id));
  return downloads.length > 0 && [...fetched(downloads)].every((id) => held.has(id));
};

/** A show's running Downloads on its Download line: "2 episodes downloading, 41%", "2 episodes moving…". */
export function downloadsLine(downloads: DownloadProgress[]): string {
  const label = downloadsLabel(downloads, false);
  const line = `${countOf(fetched(downloads).size, "episode")} ${label?.toLowerCase() ?? ""}`.trim();
  return label === STATES.processing.word ? line : `${line}, ${percent(downloadsFraction(downloads))}`;
}

/** A film's running Download on its Download line: how far, how fast, from how many, how much. */
export function downloadLine(download: DownloadShown, now: number): string {
  const { lead, rest } = downloadWords({ ...download, upload_bytes_per_second: null, leechers: null }, now);
  return [...lead, ...rest].join(", ");
}

/** A Want state's hint id for its Kind: a film not out yet waits for one date, not for more episodes. */
export function wantStateTip(state: WantState, kind: Kind | undefined): string {
  return state === "unreleased" && kind === "film" ? "want.unreleased.film" : `want.${state}`;
}

/** What runs for a season, beside its count: its furthest Job's state, and its Downloads' word; undefined for none, or only Shadow choices. */
export function seasonRuns(
  jobs: (Pick<Job, "stage" | "part_ids" | "shadowed_at"> & { download?: DownloadProgress | null })[],
  parts: Pick<DatedPart, "id" | "queued">[],
): { state: State; label?: string } | undefined {
  const its = jobs.filter((job) => !job.shadowed_at && job.part_ids.some((id) => parts.some((part) => part.id === id)));
  // Its Release taken, its Download not started: as its episode reads.
  const queued = (job: { part_ids: string[] }) => parts.some((part) => part.queued && job.part_ids.includes(part.id));
  const fetching = its.filter(({ stage }) => stage === "fetch");
  if (fetching.length > 0 && fetching.every(queued)) return { state: "queued" };
  if (fetching.length > 0) return { state: "downloading", label: downloadsLabel(fetching.flatMap(({ download }) => download ?? [])) };
  if (its.some(({ stage }) => stage !== "search" && stage !== "decide")) return { state: "processing" };
  return its.length > 0 ? { state: "searching" } : undefined;
}

/** What a failed Job came to (vocabulary.md, Job outcome). */
export const JOB_OUTCOME_LABEL: Record<JobOutcome, string> = {
  nothing_found: "Nothing found",
  none_fit: NONE_FITS_LABEL,
  canceled: "Canceled",
  failed: "Failed",
};

/** What a Want's last search or match try came to. */
export const ATTEMPT_OUTCOME_LABEL: Record<AttemptOutcome, string> = {
  searching: "Searching",
  choosing: "Choosing",
  taken: "Taken",
  // Never shown: a page shows only a Shadow choice's time.
  shadowed: "Would take",
  none_fit: JOB_OUTCOME_LABEL.none_fit,
  nothing_found_yet: "Nothing found yet",
  canceled: JOB_OUTCOME_LABEL.canceled,
  failed: JOB_OUTCOME_LABEL.failed,
  not_found: NO_MATCH_LABEL,
  several: "Several matches",
  refused: "Match refused",
  unanswered: "No answer",
};

/** A Title not matched yet, by what its last look-up came to. */
export const lookUpState = (outcome: AttemptOutcome): Said => {
  if (outcome === "canceled") return { word: "Look-up canceled", tone: "off" };
  return { word: ATTEMPT_OUTCOME_LABEL[outcome], tone: outcome === "not_found" ? STATES.needs_pick.tone : undefined };
};

/** Why a Title has no match yet, where its state does not say it all. */
export const NO_MATCH_YET: Partial<Record<AttemptOutcome, string>> = {
  not_found: "The metadata source has nothing for this name",
  unanswered: "The metadata source did not answer",
};

/**
 * A Want's second line, the counts behind its word: `2 missing · 3 to upgrade · next 14 Jan
 * 2027`. `refused`, shown apart as a link, is 0 when the line leaves it out. A running Download's
 * bar says the rest.
 */
export function wantLine(
  want: Pick<WantDetail, "state" | "matched" | "progress" | "out_date" | "refusals"> & {
    title: Pick<Title, "kind">;
  },
): { words: string[]; refused: number } {
  const { state, progress } = want;
  if (!want.matched || state === "canceled") return { words: [], refused: 0 };
  const words: string[] = [];
  const out = progress.parts - progress.unreleased;
  // Held and out are on the card and Title page ("1 of 1"); only what is short is said here.
  if (isShow(want.title.kind) && out > 0 && progress.available < out && progress.missing > 0) {
    words.push(`${progress.missing} missing`);
  }
  // A done Want is searched only for a file off target, so only those count.
  if (state === "off_target") words.push(`${progress.off_target} to upgrade`);
  else if (progress.wants_better > 0 && state !== "available") words.push(`${progress.wants_better} to upgrade`);
  if (want.out_date) words.push(`${isShow(want.title.kind) ? "next" : "out"} ${dateLabel(want.out_date)}`);
  return { words, refused: state === "missing" ? want.refusals : 0 };
}

/** A Part's state, as its Want counts it; while it downloads, the stream's `download` is newer than the read. */
export function partState(part: Pick<DatedPart, "state" | "choosing" | "queued">, download?: DownloadWordOf): State {
  if (part.choosing) return "choosing";
  if (part.state === "downloading" && download) return downloadState(download);
  return part.queued ? "queued" : part.state;
}

/** An episode row's second column while it downloads: the client's percent once it has reported any. */
export function inClientWords(download: Pick<DownloadProgress, "progress">): string | null {
  return download.progress > 0 ? percent(download.progress) : null;
}

export const pillClass = (tone: Tone): string => (tone ? `pill pill-${tone}` : "pill");

// As `bowerbird_core::words` writes them in reasons, so a page and a reason agree.
export const SOURCE_WORDS: Record<string, string> = {
  cam: "CAM",
  telesync: "telesync",
  telecine: "telecine",
  workprint: "workprint",
  dvd: "DVD",
  tv: "TV",
  web_dl: "WEB-DL",
  web_rip: "WEBRip",
  blu_ray: "Blu-ray",
};

const CODEC_WORDS: Record<Codec, string> = {
  xvid: "XviD",
  divx: "DivX",
  mpeg4_part2: "MPEG-4",
  mpeg1: "MPEG-1",
  mpeg2: "MPEG-2",
  vc1: "VC-1",
  h264: "H.264",
  h265: "HEVC",
  h266: "VVC",
  av1: "AV1",
  vp9: "VP9",
};

export const HDR_WORDS: Record<Hdr, string> = {
  hdr10: "HDR10",
  hdr10_plus: "HDR10+",
  dolby_vision: "Dolby Vision",
  hlg: "HLG",
  dolby_vision_hdr10: "Dolby Vision + HDR10",
  dolby_vision_hdr10_plus: "Dolby Vision + HDR10+",
  dolby_vision_hlg: "Dolby Vision + HLG",
};

export const SDR_WORD = "SDR";

/** HDR in one short word, for a table column. */
export const HDR_SHORT: Record<HdrSeen, string> = {
  sdr: SDR_WORD,
  unread: "Unread",
  hdr10: "HDR10",
  hdr10_plus: "HDR10+",
  dolby_vision: "DV",
  hlg: "HLG",
  dolby_vision_hdr10: "DV HDR10",
  dolby_vision_hdr10_plus: "DV HDR10+",
  dolby_vision_hlg: "DV HLG",
};

/** A running Task waiting until no search of its Title runs. */
export const SEARCHING = "Searching";

export const TASK_WORDS: Record<TaskState, string> = {
  queued: "Queued",
  running: "Running",
  done: "Done",
  failed: "Failed",
  canceled: "Canceled",
};

/** A Task's change in a word or two: `Unlock`, `Move to films`. */
export function changeWords(change: TaskChange): string {
  switch (change.kind) {
    case "title.set_profile":
      return `Profile ${change.profile_id}`;
    case "title.set_locked":
      return change.locked ? "Lock" : "Unlock";
    case "file.move":
      return `Move to ${change.media_path_id}`;
    case "title.remove":
      return "Remove";
    case "title.clean_up":
      return "Clean up";
    case "season.clean_up":
      return `Clean up season ${change.season}`;
    case "file.replace":
      return "Replace";
    case "file.ignore":
      return change.ignored ? "Ignore" : "Unignore";
    case "file.keep":
      return "Keep";
    case "title.lookup":
      return "Look up details";
    case "webhook.send":
      return "Send webhook";
    case "title.refresh":
      return "Refresh";
    case "title.search":
    case "title.search_missing":
    case "title.preview":
      return "Search";
    case "media_path.scan":
      return "Scan";
  }
}

/** A Task's change as a noun, for what a Cancel ends. */
const TASK_NOUN: Record<TaskChange["kind"], string> = {
  "title.set_profile": "change",
  "title.set_locked": "change",
  "file.move": "move",
  "title.remove": "removal",
  "title.clean_up": "cleanup",
  "season.clean_up": "cleanup",
  "file.replace": "replacement",
  "file.ignore": "change",
  "file.keep": "change",
  "title.lookup": "look-up",
  "title.refresh": "refresh",
  "title.search": "search",
  "title.search_missing": "search",
  "title.preview": "search",
  "media_path.scan": "scan",
  "webhook.send": "webhook",
};

export const cancelTaskWords = (change: Pick<TaskChange, "kind">): string => `Cancel ${TASK_NOUN[change.kind]}`;

/** How many of each kind wait that are of no Title: `3 webhooks`, `1 scan`. */
export const untitledWords = (untitled: TasksWaiting["untitled"]): string[] => untitled.map(({ kind, tasks }) => countOf(tasks, TASK_NOUN[kind as TaskChange["kind"]]));

/** `Cancel the look-ups and searches of 6 titles, 3 webhooks and 1 scan?` */
export function cancelAllWords({ titles, untitled, kinds }: Pick<TasksWaiting, "titles" | "untitled" | "kinds">): string {
  const list = new Intl.ListFormat("en-GB");
  const nouns = new Set(kinds.filter((kind) => !untitled.some((of) => of.kind === kind)).map((kind) => TASK_NOUN[kind as TaskChange["kind"]]));
  const many = [...nouns].map((noun) => (/(ch|sh)$/.test(noun) ? `${noun}es` : `${noun}s`));
  const ofTitles = titles > 0 ? [`the ${list.format(many)} of ${countOf(titles, "title")}`] : [];
  return `Cancel ${list.format([...ofTitles, ...untitledWords(untitled)])}?`;
}

export const hdrLabel = (hdr: Hdr | null | undefined) => (hdr ? HDR_WORDS[hdr] : undefined);

/** A comparison's rows, in the order its table shows them. */
export const FACTS: Fact[] = ["level", "source", "hdr", "size", "language", "tracker", "score"];

export const FACT_LABEL: Record<Fact, string> = {
  level: "Level",
  source: "Source",
  hdr: "HDR",
  size: "Size per hour",
  language: "Language",
  tracker: "tracker",
  score: "Score",
};

/** The heads of what is held and what replaces it, held first (rule 73). */
export const YOUR_FILE = "Your file";
export const NEW_FILE = "New file";
/** Where a row sums several, as a season does. */
export const YOUR_FILES = "Your files";
export const NEW_FILES = "New files";

/** A comparison's columns: the held file against a Release, or against a downloaded video. */
export const COMPARISON_COLUMN_LABEL = { held: YOUR_FILE, new: NEW_FILE, difference: "Diff" } as const;

/** Why a Release betters the held file or not, the same on every page. */
export const COMPARISON_WORDS: Record<ComparisonReason, string> = {
  level_up: "Higher level",
  level_down: "Lower level",
  held_pre_release: "Your file a cam or other early copy",
  held_no_level: "Your file below every level",
  held_incomplete: "Your file incomplete",
  language_unlisted: "Language not in your list",
  language_up: "Better language",
  language_down: "Worse language",
  score_up: "Higher score",
  score_short: "Score not high enough",
  done: "Nothing better wanted",
  same_file: "Same file",
  maybe_same_file: "Maybe the same file",
  file_shared: "File shared with other episodes",
  picked: "Your file picked by hand",
  locked: "Locked",
};

/** "Score not high enough: 6267 → 6306, S13E19". */
export function comparisonWords(comparison: Comparison): string {
  const { decided, held, release, parts, reason } = comparison;
  const words = COMPARISON_WORDS[reason as ComparisonReason] ?? reason;
  return [decided ? `${words}: ${factCell(decided, held)} → ${factCell(decided, release)}` : words, parts].filter(Boolean).join(", ");
}

/** Why a downloaded video was refused, by the constant that opens its stored line. */
const REFUSAL_WORDS: Partial<Record<RefusalCause, string>> = {
  sample: "Too short",
  other_length: "Different length",
  no_audio: "Audio missing",
  wrong_language: "Wrong language",
  below_claim: COMPARISON_WORDS.level_down,
  no_video: "No video",
  not_media: "No video",
  holds_program: "Holds a program",
  larger_than_listed: "Larger than listed",
  canceled: "Canceled",
};

/** Why a Title's files go to a Media path. */
const MEDIA_PATH_REASON_WORDS: Record<MediaPathReason, string> = {
  already_there: "Files already there",
  picked: "Picked by hand",
  rule: "Tags match",
  default: "No tags match",
};

/** A Media path Step's stored line, `shows · /media/shows · already_there`, with its reason in words. */
export const mediaPathWords = (line: string): string =>
  line.replace(/(?<= · )[a-z_]+$/, (reason) => MEDIA_PATH_REASON_WORDS[reason as MediaPathReason] ?? reason);

const REASON_WORDS: Record<string, string | undefined> = { ...COMPARISON_WORDS, ...REFUSAL_WORDS };

/** A length found against the one listed, the one way every page says it. */
const insteadOf = (found: string, listed: string) => `${found} instead of ${listed}`;

/** A line the server wrote, its sizes as `sizeLabel` writes them: `9.2GB/h` reads "9.2 GB/h". */
export const spacedSizes = (line: string) => line.replace(/(\d)([KMGT]B)\b/g, "$1 $2");

/** A refusal's found and listed lengths as its Warning says them. A film under half its time drops the seconds, which its Warning does not count. */
const insteadWords = (line: string) =>
  line
    .replace(/\bruns (.+?)(?:(?<=mins?) \d+ secs?)?, under half the (?:film|episode)'s (.+)$/, (_, found: string, listed: string) => `runs ${insteadOf(found, listed)}`)
    .replace(/(?<=\bother_length · .* · new )(.+) · listed (?!none$)(.+)$/, (_, found: string, listed: string) => insteadOf(found, listed));

/**
 * A served or stored reason line with its constant in words: `score_short · 675 → 560 · S01E02` reads
 * "Score not high enough: 675 → 560, S01E02", as `comparisonWords` writes it. The constant may follow other text, in lower case then.
 */
export function reasonWords(line: string): string {
  if (REASON_WORDS[line]) return REASON_WORDS[line];
  return insteadWords(priorityWords(spacedSizes(line))).replace(/(^|: )([a-z_]+) · (.*)$/, (whole, before: string, reason: string, rest: string) => {
    const words = REASON_WORDS[reason];
    if (!words) return whole;
    // With no deciding fact, only the episodes follow.
    const onlyParts = reason in COMPARISON_WORDS && !rest.includes(" → ");
    return `${before}${before ? words.charAt(0).toLowerCase() + words.slice(1) : words}${onlyParts ? ", " : ": "}${rest.replaceAll(" · ", ", ")}`;
  });
}

/** Why Choose recommends nothing: the Release held against the file as every page says it, then the score one needs. No episodes: the dialog names what it is for. */
export function noneRecommendedWords(why: Comparison | string | null): string {
  if (why === null) return NONE_RECOMMENDED;
  if (typeof why === "string") return `${NONE_RECOMMENDED}: ${why}`;
  const { reason, held, min_increase: min } = why;
  const needed = reason === "score_short" && held.score && min != null && `${held.score.total + min} needed`;
  return `${NONE_RECOMMENDED}: ${[comparisonWords({ ...why, parts: null }), needed].filter(Boolean).join(", ")}`;
}
const NONE_RECOMMENDED = "Nothing recommended";

/** What a row of a Release list is, where the list says it in a word too. */
export const RELEASE_ROW_LABEL = { held: YOUR_FILE, same: "Same release", maybe: "Same file?", best: "Recommended", chosen: "Chosen" } as const;

/** What told that an adopted file is a Release's. */
export const RECOGNIZED_BY: Record<RecognizedBy, string> = { size: "Inferred · size", file_list: "Inferred · file list" };

export const UNKNOWN_FACT = "unknown";
export const INCOMPLETE_WORD = "incomplete";

/** A refusal's comparison rows, in the order its table shows them. */
export const FILE_FACTS: FileFact[] = ["running", "audio", "resolution", "size"];

export const FILE_FACT_LABEL: Record<FileFact, string> = {
  running: "Running time",
  audio: "Audio",
  resolution: "Resolution",
  size: "Size per hour",
};

/** One side's cell in a refusal's comparison, as lines: audio one per track. */
export function fileFactLines(fact: FileFact, side: FileFacts): string[] {
  switch (fact) {
    case "running":
      return [side.running_seconds == null ? UNKNOWN_FACT : durationLabel(side.running_seconds)];
    case "audio":
      if (side.audio == null) return ["unread"];
      return side.audio.length === 0 ? ["none"] : side.audio.map(audioLine);
    case "resolution":
      return [side.resolution ?? "unread"];
    case "size":
      return [side.bytes_per_hour == null ? UNKNOWN_FACT : `${sizeLabel(side.bytes_per_hour)}/h`];
  }
}

/** A Level's number as pages write it: the server's `Level 2, 1080p`, or an older build's `level 2`, reads "Priority 2, 1080p". */
export const priorityWords = (text: string) => text.replace(/\blevel (\d+)(?=,| [·→]|$)/gi, "Priority $1");

/** One side's cell in a comparison's row, as `words::fact_cell` writes it, a size spaced and a Level by its Priority: "Priority 1, 2160p", "HDR10", "6.1 GB/h". */
export function factCell(fact: Fact, side: Facts, tracker: (id: string) => string = (id) => id): string {
  switch (fact) {
    case "level": {
      const level = side.level == null ? "Below" : `Priority ${side.level}`;
      const shown = side.resolution ? `${level}, ${side.resolution}` : level;
      return side.incomplete ? `${shown}, ${INCOMPLETE_WORD}` : shown;
    }
    case "source": {
      const named = side.source ? (SOURCE_WORDS[side.source] ?? side.source) : UNKNOWN_FACT;
      return side.upscaled ? `${named} upscaled` : named;
    }
    case "hdr":
      return side.hdr === "sdr" ? SDR_WORD : side.hdr === "unread" ? "unread" : HDR_WORDS[side.hdr];
    case "size": {
      const rate = (bytes: number) => `${sizeLabel(bytes)}/h`;
      if (side.bytes_per_hour == null) return UNKNOWN_FACT;
      return side.bytes_per_hour_up_to != null ? `${rate(side.bytes_per_hour)}–${rate(side.bytes_per_hour_up_to)}` : rate(side.bytes_per_hour);
    }
    case "language":
      return `${side.language}${side.beside_another ? " and another" : ""}`;
    case "tracker":
      return side.tracker ? tracker(side.tracker) : UNKNOWN_FACT;
    case "score":
      return side.score ? `${side.score.total}` : NOT_SCORED;
  }
}

export const signed = (n: number) => (n < 0 ? `−${-n}` : n === 0 ? "0" : `+${n}`);

/** "+1.2 GB": a signed size. */
export const signedSize = (bytes: number) => `${bytes < 0 ? "−" : "+"}${sizeLabel(Math.abs(bytes))}`;

/** The row a comparison lights: the deciding one, only where the Release would replace the held file. */
export const litFact = ({ better, decided }: Comparison): Fact | null => (better ? decided : null);

/** A fact's Release minus held, where it is a number and the Release would replace the file: `+171 points · threshold 100`, `+1.2 GB/h`, `1 higher`. */
export function differenceCell(fact: Fact, comparison: Comparison): string | undefined {
  const { better, held, release } = comparison;
  if (!better) return undefined;
  switch (fact) {
    case "score": {
      if (!held.score || !release.score) return undefined;
      const min = comparison.min_increase;
      return dotJoined([`${signed(release.score.total - held.score.total)} points`, min != null && `threshold ${min}`]);
    }
    case "size":
      if (held.bytes_per_hour == null || release.bytes_per_hour == null || held.bytes_per_hour_up_to != null) return undefined;
      return `${signedSize(release.bytes_per_hour - held.bytes_per_hour)}/h`;
    case "level": {
      if (held.level == null || release.level == null || held.level === release.level) return undefined;
      const by = Math.abs(held.level - release.level);
      return `${by} ${release.level < held.level ? "higher" : "lower"}`;
    }
    default:
      return undefined;
  }
}

/** The points set under `scoring`. */
const SCORED: Point[] = ["level", "on_target", "full_season", "hdr", "dolby_vision", "hdr10_plus", "recorded_from_tv", "upscaled"];

/** A score's row by its key: `scoring.hdr`, or the language it is for. A point an older build stored reads as stored. */
export const pointKey = ({ point, language }: ScorePart) => (language ? choiceWords(language) : (SCORED as string[]).includes(point) ? `scoring.${point}` : point);

/** "scoring.level +5000 · Original +100 · scoring.hdr +200": a score's parts, signed. */
export const scoreParts = (parts: ScorePart[]) => dotJoined(parts.map((part) => `${pointKey(part)} ${part.points > 0 ? "+" : ""}${part.points}`));

/** A score but for its points for a whole season, and those: they choose between packs and episodes and say nothing of the video. */
export function packApart(score: Score): { score: Score; pack: ScorePart[] } {
  const pack = score.parts.filter((part) => part.point === "full_season");
  const points = pack.reduce((sum, part) => sum + part.points, 0);
  return { score: { total: score.total - points, parts: score.parts.filter((part) => !pack.includes(part)) }, pack };
}

/** "1250 points". */
export const pointsLabel = (points: number) => `${points} ${points === 1 || points === -1 ? "point" : "points"}`;

const rateWords = (rate: string) => {
  const bytes = rateBytes(rate);
  return bytes == null ? rate : rateLabel(bytes);
};

/** "target 9 GB/h ±20%": a side's own Level's target, under its size. */
export const targetLabel = (target: Target) => `target ${rateWords(target.rate)} ±${target.tolerance}`;

/** "max 23 GB/h": its own Level's, under a size over it. */
export const overMaxLabel = (max: Rate) => {
  const bytes = rateBytes(max);
  return `max ${bytes == null ? max : rateLabel(bytes)}`;
};

const AUDIO_WORDS: Record<Audio, string> = {
  aac: "AAC",
  ac3: "AC-3",
  eac3: "E-AC-3",
  dts: "DTS",
  dts_hd: "DTS-HD",
  dts_hd_ma: "DTS-HD MA",
  dts_hd_hra: "DTS-HD HRA",
  dts_express: "DTS Express",
  dts_x: "DTS:X",
  truehd: "TrueHD",
  flac: "FLAC",
  opus: "Opus",
  vorbis: "Vorbis",
  mp2: "MP2",
  mp3: "MP3",
  pcm: "PCM",
};

/** "Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8 GB": the one way a quality is written. */
export function qualityLabel(quality: Quality): string {
  // A scanned file's Quality comes from its name; its resolution and HDR may come from its headers.
  const words = [
    leadWords(quality) ?? "Quality unknown",
    quality.three_d && "3D",
    quality.upscaled && "upscaled",
    quality.codec && CODEC_WORDS[quality.codec],
    hdrLabel(quality.hdr),
    quality.audio && AUDIO_WORDS[quality.audio],
    quality.size != null ? sizeLabel(quality.size) : undefined,
  ].filter(Boolean);
  return words.join(", ");
}

/** A measured size rounded as `Size::measured` rounds, to three significant digits, read as design rule 43 asks: "1.37 GB", "658 MB". */
export function sizeLabel(bytes: number): string {
  const whole = Math.round(bytes);
  const step = thirdDigit(whole);
  return sizeText(Math.floor((whole + Math.floor(step / 2)) / step) * step);
}

/** A served Size as `sizeLabel` writes it; empty for none. */
export function sizeTextLabel(size: Size | null | undefined): string {
  const bytes = size ? sizeBytes(size) : null;
  return bytes == null ? "" : sizeLabel(bytes);
}

/** A served Span's whole minutes, as a running time shows; undefined for none. */
export function spanMinutes(span: Span | null | undefined): number | undefined {
  const seconds = span ? spanSeconds(span) : null;
  return seconds == null ? undefined : Math.round(seconds / 60);
}

/** The place of the third significant digit of `bytes`: 1 below 1,000. */
function thirdDigit(bytes: number): number {
  let step = 1;
  while (Math.floor(bytes / step) >= 1000) step *= 10;
  return step;
}

/** Bytes in the largest unit they fill, number, space, unit (design rule 43): "700 MB", "1.5 TB", "0 B". Fields write `Size`'s own form in units.ts. */
function sizeText(bytes: number): string {
  const [unit, power] = Object.entries(SIZE_POWERS).find(([, power]) => bytes >= 10 ** power) ?? ["B", 0];
  return `${Number((bytes / 10 ** power).toFixed(power))} ${unit}`;
}

/** A condition's size, which it holds as a number of GB: every digit of it, never rounded. */
export const gbText = (gb: number) => sizeText(Math.round(gb * 1e9));

/** "1.5TB" as a number of GB; null for no size. */
export function gbOf(text: string): number | null {
  const bytes = sizeBytes(text);
  return bytes === null ? null : bytes / 1e9;
}

/** "Proper" or "Repack" for a redone release; nothing for a first one. */
export function revisionWord(revision: Revision): string | undefined {
  if (revision.version <= 1) return undefined;
  return revision.repack ? "Repack" : "Proper";
}

const DURATION_UNITS: [number, string][] = [
  [86_400, "d"],
  [3_600, "h"],
  [60, "m"],
];

/**
 * The one way a length of time reads (ui.md, "A size and a duration read one way"): its largest unit and
 * the next, the next left out at 0: "45 secs", "3 mins", "2 hrs 11 mins", "3 days 4 hrs". From a day, whole
 * hours. The server's `duration_words` writes the same units, seconds kept.
 */
export function durationLabel(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  if (whole < 60) return timeAmount(whole, "s");
  const step = whole < 86_400 ? 60 : 3_600;
  const rounded = Math.round(whole / step) * step;
  const at = DURATION_UNITS.findIndex(([unit]) => rounded >= unit);
  const [unit, word] = DURATION_UNITS[at];
  const lead = timeAmount(Math.floor(rounded / unit), word);
  const next = DURATION_UNITS[at + 1];
  const rest = next && unit > 60 ? Math.floor((rounded % unit) / next[0]) : 0;
  return rest > 0 && next ? `${lead} ${timeAmount(rest, next[1])}` : lead;
}

/** A served Span as `durationLabel` writes it: `2h10m` reads "2 hrs 10 mins"; as served when it does not parse. */
export function spanLabel(span: Span): string {
  const seconds = spanSeconds(span);
  return seconds == null ? span : durationLabel(seconds);
}

/** An import row the Library has every film or episode of. */
export const HELD_ALREADY = "Already in the library";

/** Organize's duplicate and the Import tab's extra video: one case, one wording. */
export const DUPLICATE_FILE = "Duplicate file";

/** Under a minute is served as 0, which is no length in seconds. */
const minutesFound = (found: number, listed: number) => insteadOf(found ? durationLabel(found * 60) : timeAmount(0, "m"), durationLabel(listed * 60));

/** "4.26GB expected, 3.64GB found" as "3.64 GB of 4.26 GB", "57 min listed, 90 min found" as "1 hr 30 mins instead of 57 mins"; anything else as it is. */
export const sizesFound = (reason: string) =>
  reason
    .replace(/^([\d.]+) ?([KMGT]B|bytes) expected, ([\d.]+) ?([KMGT]B|bytes) found$/, "$3 $4 of $1 $2")
    .replace(/^(\d+) min listed, (\d+) min found$/, (_, listed: string, found: string) => minutesFound(Number(found), Number(listed)));

/** What the file's headers say, each absent until a scan or Verify read it. */
export function headerLabels(file: TitleFile): { runtime?: string; picture?: string; bitrate?: string } {
  const seconds = file.running_seconds;
  return {
    runtime: seconds ? durationLabel(seconds) : undefined,
    picture: file.width && file.height ? `${file.width}\u00d7${file.height}` : undefined,
    // Overall: the whole file's bytes over its length, audio and subtitles included.
    bitrate: seconds ? bitrateLabel((file.bytes * 8) / seconds) : undefined,
  };
}

const SUBTITLE_FORMAT_WORDS: Record<SubtitleFormat, string> = {
  srt: "SRT",
  ass: "ASS",
  webvtt: "WebVTT",
  timed_text: "Timed text",
  pgs: "PGS",
  vobsub: "VobSub",
  dvb: "DVB",
  teletext: "Teletext",
};

/** "5.1" for 6 channels, "7.1" for 8, "2.0" for 2; any other count as "3 ch". */
function channelsLabel(channels: number): string {
  const layouts: Record<number, string> = { 1: "1.0", 2: "2.0", 6: "5.1", 8: "7.1" };
  return layouts[channels] ?? `${channels} ch`;
}

const LANGUAGE_NAMES = new Intl.DisplayNames(["en"], { type: "language", languageDisplay: "standard" });

/** "Brazilian Portuguese": how a track's own name may say its language. */
const DIALECT_NAMES = new Intl.DisplayNames(["en"], { type: "language" });

/** "English" for `en`, "Portuguese (Brazil)" for `pt-BR`, as `choiceWords` names a Language; the tag itself when it names no language. */
function languageName(tag: string, names = LANGUAGE_NAMES): string {
  try {
    return names.of(tag) ?? tag;
  } catch {
    return tag;
  }
}

/** Words of a name that state a kind the track's served flags already draw: shared with the file reader. */
export const KIND_WORDS: Record<"hearing_impaired" | "commentary" | "forced", string[]> = Object.fromEntries(
  Object.entries(KIND_PHRASES).map(([kind, phrases]) => [kind, phrases.flat()]),
) as Record<"hearing_impaired" | "commentary" | "forced", string[]>;

/**
 * A track's name beside its language and kinds, only where it says more: "Brazilian" beside Portuguese (Brazil),
 * "SDH" on a hearing-impaired track and "English SDH" on an English one are left out.
 */
function trackName(
  tag: string | null | undefined,
  name: string | null | undefined,
  kinds: Partial<Record<keyof typeof KIND_WORDS, boolean | null>> = {},
): string | undefined {
  if (!name) return undefined;
  const said = new Set<string>(tag && `${languageName(tag)} ${languageName(tag, DIALECT_NAMES)}`.toLowerCase().match(/\p{L}+/gu));
  for (const kind of Object.keys(KIND_WORDS) as (keyof typeof KIND_WORDS)[]) {
    if (kinds[kind]) KIND_WORDS[kind].forEach((word) => said.add(word));
  }
  const words = name.toLowerCase().match(/\p{L}+/gu) ?? [];
  return words.length > 0 && words.every((word) => said.has(word)) ? undefined : name;
}

/** "E-AC-3 5.1 · English · Default". */
function audioLine(audio: AudioTrack): string {
  const codec = [audio.codec && AUDIO_WORDS[audio.codec], audio.channels != null && channelsLabel(audio.channels)];
  const language = audio.language ? languageName(audio.language) : undefined;
  return dotJoined([codec.filter(Boolean).join(" "), audio.atmos && "Atmos", language, audio.commentary && "Commentary", audio.default && "Default", trackName(audio.language, audio.name, audio)]);
}

/**
 * One dense line per video and audio track a file's headers state, video first: "TrueHD 7.1 · English · Default · Main";
 * subtitles one line per format, each language once: "SRT · English (SDH), Portuguese (Brazilian)".
 */
export function trackLines(tracks: Tracks | null | undefined): { kind: string; line: string }[] {
  if (!tracks) return [];
  const lines: { kind: string; line: string }[] = [];
  const video = tracks.video;
  if (video) {
    const rate = video.frame_rate == null ? undefined : `${Number((video.frame_rate / 1000).toFixed(3))} fps`;
    const line = dotJoined([video.codec && CODEC_WORDS[video.codec], video.bit_depth != null && `${video.bit_depth}-bit`, rate]);
    if (line) lines.push({ kind: "Video", line });
  }
  for (const audio of tracks.audio ?? []) lines.push({ kind: "Audio", line: audioLine(audio) });
  const byFormat = new Map<string, Set<string>>();
  for (const subtitle of tracks.subtitles ?? []) {
    const format = subtitle.format ? SUBTITLE_FORMAT_WORDS[subtitle.format] : "";
    const language = subtitle.language ? languageName(subtitle.language) : undefined;
    const marks = [trackName(subtitle.language, subtitle.name, subtitle), subtitle.hearing_impaired && "SDH", subtitle.commentary && "Commentary", subtitle.forced && "Forced"].filter(Boolean).join(", ");
    const said = [language, marks && (language ? `(${marks})` : marks)].filter(Boolean).join(" ");
    const languages = byFormat.get(format) ?? new Set<string>();
    if (said) languages.add(said);
    byFormat.set(format, languages);
  }
  for (const [format, languages] of byFormat) {
    lines.push({ kind: "Subtitles", line: dotJoined([format, cappedWords([...languages])]) });
  }
  return lines;
}

/** A held file's quality in short words: "2160p WEB-DL DV HDR10". */
export const shortQuality = (quality: Quality, revision?: Revision): string => {
  const { resolution, source, modifier, hdr } = quality;
  return [resolution, source && (SOURCE_WORDS[source] ?? source), modifier, hdr && HDR_SHORT[hdr], quality.upscaled && "upscaled", revision && revisionWord(revision)].filter(Boolean).join(" ");
};

/** "HEVC, 10-bit, 3840 px wide, 91.6 Mb/s": what a file's headers say of its picture. */
export function videoFacts(file: Pick<TitleFile, "tracks" | "quality" | "width" | "bytes" | "running_seconds">): string {
  const video = file.tracks?.video;
  const codec = video?.codec ?? file.quality.codec;
  return [
    codec && CODEC_WORDS[codec],
    video?.bit_depth != null && `${video.bit_depth}-bit`,
    file.width && `${file.width} px wide`,
    file.running_seconds && bitrateLabel((file.bytes * 8) / file.running_seconds),
  ]
    .filter(Boolean)
    .join(", ");
}

/** "DTS-HD MA 5.1, AC-3 5.1, English": each audio track, its language once where they share it. */
export function audioFacts(tracks: Tracks | null | undefined): string {
  const audio = tracks?.audio ?? [];
  const languages = audio.map((track) => (track.language ? languageName(track.language) : undefined));
  const shared = languages.every((language) => language === languages[0]) ? languages[0] : undefined;
  const each = audio.map((track, index) =>
    [track.codec && AUDIO_WORDS[track.codec], track.channels != null && channelsLabel(track.channels), track.atmos && "Atmos", !shared && languages[index], track.commentary && "commentary"]
      .filter(Boolean)
      .join(" "),
  );
  return [...each, shared].filter(Boolean).join(", ");
}

/** The most subtitle languages one line names. */
const NAMED = 6;

/** "English, French, 33 more": a list too long for one line, cut with how many it leaves out. */
export const cappedWords = (words: string[]): string =>
  (words.length > NAMED + 1 ? [...words.slice(0, NAMED), `${words.length - NAMED} more`] : words).join(", ");

/** "3 English, one for the hard of hearing": how many subtitles in each language, the most first. */
export function subtitleFacts(tracks: Tracks | null | undefined): string {
  const subtitles = tracks?.subtitles ?? [];
  const counts = new Map<string, number>();
  for (const { language } of subtitles) {
    const name = language ? languageName(language) : "of no stated language";
    counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  const deaf = subtitles.filter((track) => track.hearing_impaired).length;
  const each = [...counts].sort((a, b) => b[1] - a[1]).map(([name, count]) => (counts.size === subtitles.length && count === 1 ? name : `${count} ${name}`));
  return [cappedWords(each), deaf > 0 && `${deaf === 1 ? "one" : deaf} for the hard of hearing`].filter(Boolean).join(", ");
}

/** The words several files share, once; past two different ones, Mixed. */
export const sharedWords = (words: string[]): string => {
  const distinct = [...new Set(words.filter(Boolean))];
  return distinct.length > 2 ? "Mixed" : distinct.join(", ");
};

/** "7.13 to 80.2 GB": two sizes in the larger one's unit. */
export function sizeSpan(min: number | null, max: number | null): string {
  if (min == null || min <= 0 || max == null) return sizeRange(min, max);
  const [, unit] = sizeLabel(max).split(" ");
  const scale = SIZE_SCALE[unit];
  return scale && min < max ? `${Number((min / scale).toPrecision(3))} to ${sizeLabel(max)}` : sizeRange(min, max);
}

const SIZE_SCALE: Record<string, number> = { MB: 1e6, GB: 1e9, TB: 1e12 };

/** The size panel's headline: "18.9 GB, target 19.8 GB", "7.13 GB an episode, target 7.8 GB", "Target 660 MB an episode". */
export function sizeHeading({ show, held, target }: { show: boolean; held?: number; target: number | null }): string {
  const each = show ? " an episode" : "";
  const aim = target === null ? undefined : sizeLabel(target);
  if (held !== undefined) return [`${sizeLabel(held)}${each}`, aim && `target ${aim}`].filter(Boolean).join(", ");
  return aim ? `Target ${aim}${each}` : "Any size in range";
}

/** "in 7 days", from the start of today; nothing for a day gone by. */
export function daysAhead(date: string, now: number): string | undefined {
  const [year, month, day] = date.split("-").map(Number);
  const today = new Date(now);
  const days = Math.round((Date.UTC(year, month - 1, day) - Date.UTC(today.getFullYear(), today.getMonth(), today.getDate())) / 86_400_000);
  if (!(days >= 0)) return undefined;
  return days === 0 ? "today" : days === 1 ? "tomorrow" : `in ${timeAmount(days, "d")}`;
}

/** A held file's HDR: its HDR, SDR once its headers show none, absent while not known. */
export const heldHdrLabel = (file: TitleFile) => hdrLabel(file.quality.hdr) ?? (file.hdr_unread ? undefined : SDR_WORD);

/** Bits per second as a video's bitrate is written, to three significant digits like a size: "12.3 Mb/s". */
export function bitrateLabel(bitsPerSecond: number): string {
  return `${Number((bitsPerSecond / 1e6).toPrecision(3))} Mb/s`;
}

/** qBittorrent keeps its small q, and a function its name: `webhook_send()`. */
export const capitalized = (words: string) => (words.startsWith(CLIENT_NAMES.qbittorrent) || /^\w+\(/.test(words) ? words : words.charAt(0).toUpperCase() + words.slice(1));

/**
 * An episode's name in the case its neighbors use: a name the source gave all in capitals ("THE LONG NIGHT") reads
 * "The Long Night". A single word is left, since it is more likely an acronym; so is a Roman numeral ("PART II").
 */
export function episodeName(name: string): string {
  if (/\p{Ll}/u.test(name) || (name.match(/\p{L}{2,}/gu) ?? []).length < 2) return name;
  return name
    .split(/(\s+)/)
    .map((word) => (/^[^\p{L}]*[IVX]+[^\p{L}]*$/u.test(word) ? word : word.toLowerCase().replace(/\p{L}/u, (letter) => letter.toUpperCase())))
    .join("");
}

/** "Public Media" for "November 16, 2025: Public Media": Aired is its own column. */
export const undated = (name: string): string => name.replace(/^[A-Z][a-z]+ \d{1,2}, \d{4}: (?=\S)/, "");

export const pad = (n: number) => String(n).padStart(2, "0");

export function episodeCode(season?: number | null, number?: number | null): string {
  if (season == null || number == null) return "";
  return `S${pad(season)}E${pad(number)}`;
}

export function seasonLabel(season?: number | null): string {
  if (season == null) return "";
  return season === 0 ? "Specials" : `Season ${season}`;
}

export const SHOW_STATUS_LABEL: Record<ShowStatus, string> = {
  continuing: "Ongoing",
  ended: "Ended",
};

export function scopeLabel(scope: Scope, kind: Kind): string {
  if (!isShow(kind)) return "";
  const future = scope.future ? ", and new episodes" : "";
  if (scope.selection === "all") return `Every episode${future}`;
  const { seasons, seasonless } = scope.selection;
  const pieces = [
    ...seasons.map((s) => seasonLabel(s)),
    ...(seasonless ? ["Episodes with no season"] : []),
  ];
  if (pieces.length === 0) return scope.future ? "New episodes only" : "Nothing";
  return pieces.join(", ") + future;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "11 Dec 2026", which no locale misreads. A bare date stays that day in every timezone. */
export function dateLabel(value: string): string {
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (day) return `${Number(day[3])} ${MONTHS[Number(day[2]) - 1]} ${day[1]}`;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return `${date.getDate()} ${MONTHS[date.getMonth()]} ${date.getFullYear()}`;
}

/** "16 Nov": a day whose year is said already. */
export const dayLabel = (value: string): string => dateLabel(value).replace(/ \d{4}$/, "");

export const WANTED_LABEL = "Wanted";

/** What the held file shows, in few letters: `1080p`, `2160p HDR`, for any HDR format. */
export function heldPicture(row: Pick<TitleSummary, "resolution"> & { hdr: HdrSeen | null }): string {
  const hdr = row.hdr !== null && row.hdr !== "sdr" && row.hdr !== "unread";
  return `${row.resolution ?? HDR_SHORT.unread}${hdr ? " HDR" : ""}`;
}

/** "14:05", local time. */
function clock(date: Date): string {
  return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** "11 Dec 2026, 14:05", local time. */
export function timeLabel(rfc3339: string): string {
  const date = new Date(rfc3339);
  if (Number.isNaN(date.getTime())) return rfc3339;
  return `${dateLabel(rfc3339)}, ${clock(date)}`;
}

/** "06:30" for a time today, else as `timeLabel`. */
export function clockLabel(rfc3339: string, now: number): string {
  const date = new Date(rfc3339);
  return date.toDateString() === new Date(now).toDateString() ? clock(date) : timeLabel(rfc3339);
}

/** "every 15 mins", "every 1 day". */
export function whenLabel(when: Span): string {
  return `every ${spanLabel(when)}`;
}

const SPAN = /^(?:(\d+)w)?(?:(\d+)d)?(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?$/;
const SPAN_UNITS = [604_800, 86_400, 3_600, 60, 1];

/** A Span's seconds, as `Span` reads it: whole-number parts, largest first; null when it does not parse. */
export function spanSeconds(text: string): number | null {
  const match = SPAN.exec(text);
  if (!match || text === "") return null;
  const parts = SPAN_UNITS.map((_, index) => Number(match[index + 1] ?? 0));
  // The server holds each part in a u32.
  if (parts.some((part) => part > 0xffff_ffff)) return null;
  return parts.reduce((sum, part, index) => sum + part * SPAN_UNITS[index], 0);
}

const SIZE = /^(\d+)(?:\.(\d+))?(TB|GB|MB|KB|B)$/;
const SIZE_POWERS: Record<string, number> = { TB: 12, GB: 9, MB: 6, KB: 3, B: 0 };

/** A Size's bytes, as `Size` reads it: `700MB`, `1.5TB`, powers of 1,000, never part of a byte; null when it does not parse. */
export function sizeBytes(text: string): number | null {
  const match = SIZE.exec(text);
  if (!match) return null;
  const power = SIZE_POWERS[match[3]];
  const fraction = (match[2] ?? "").replace(/0+$/, "");
  if (fraction.length > power) return null;
  const bytes = Number(match[1]) * 10 ** power + Number(fraction.padEnd(power, "0") || 0);
  // The server holds it in a u64.
  return bytes < 2 ** 64 ? bytes : null;
}

/** A Rate's bytes per hour, as `Rate` reads it: a Size and `/h`; null when it does not parse. */
export function rateBytes(text: string): number | null {
  return text.endsWith("/h") ? sizeBytes(text.slice(0, -2)) : null;
}

/** `SizePer` as the server reads it: a Size in a day or a week, such as `500GB/d`. */
export function sizePerBytes(text: string): number | null {
  return /\/[dw]$/.test(text) ? sizeBytes(text.slice(0, -2)) : null;
}

/** Whether `Frequency` reads it: a count, `/`, then a unit letter or a Span other than 0: `6/m`, `1/2h`. */
export function isFrequency(text: string): boolean {
  const match = /^(\d+)\/(.+)$/.exec(text);
  if (!match || Number(match[1]) > 0xffff_ffff) return false;
  const per = /^[wdhms]$/.test(match[2]) ? `1${match[2]}` : match[2];
  return (spanSeconds(per) ?? 0) > 0;
}

/** A Percent's number, as `Percent` reads it: `10%`, `12.5%`; null when it does not parse. */
export function percentValue(text: string): number | null {
  return /^\d+(\.\d+)?%$/.test(text) ? Number(text.slice(0, -1)) : null;
}

/** The bounds of a Schedule's `when`, as `bowerbird_core::schedule` holds them. */
const SHORTEST_EVERY = 60;
const LONGEST_EVERY = 365 * 86_400;

/** Why `typed` cannot be a Schedule's `when`, if it cannot. A zero or a negative length is under the bound. */
export function everyError(typed: string): string | undefined {
  if (/^-|^0+$/.test(typed)) return `At least ${timeAmount(1, "m")}`;
  const seconds = spanSeconds(typed);
  if (seconds === null) return A_NUMBER;
  if (seconds < SHORTEST_EVERY) return `At least ${timeAmount(1, "m")}`;
  return seconds > LONGEST_EVERY ? `At most ${timeAmount(365, "d")}` : undefined;
}

/** Why `typed` cannot be a Token's lifetime, if it cannot. Empty is allowed. */
export function lifetimeProblem(typed: string | undefined): string | undefined {
  if (typed === undefined) return undefined;
  const seconds = spanSeconds(typed);
  if (seconds === null) return A_NUMBER;
  return seconds === 0 ? `At least ${timeAmount(1, "s")}` : undefined;
}

/**
 * The one way a moment reads (ui.md, "A moment reads one way"): "just now", "40 secs ago", "3 hrs ago"
 * within the last day; "in 40 secs", "in 5 mins" within the next hour; else as `dayTimeLabel`.
 * `due`: a moment something is waiting for, which reads "now" once it has passed.
 */
export function momentLabel(rfc3339: string, now: number, due = false): string {
  const then = new Date(rfc3339).getTime();
  if (Number.isNaN(then)) return rfc3339;
  const ahead = Math.floor((then - now) / 1000);
  if (ahead >= 10) {
    if (ahead < 60) return `in ${timeAmount(ahead, "s")}`;
    if (ahead < 3600) return `in ${timeAmount(Math.floor(ahead / 60), "m")}`;
    return dayTimeLabel(rfc3339, now);
  }
  if (due) return "now";
  const ago = -ahead;
  if (ago < 10) return "just now";
  if (ago < 60) return `${timeAmount(ago, "s")} ago`;
  if (ago < 3600) return `${timeAmount(Math.floor(ago / 60), "m")} ago`;
  if (ago < 86400) return `${timeAmount(Math.floor(ago / 3600), "h")} ago`;
  return dayTimeLabel(rfc3339, now);
}

/**
 * How far off a moment is in days, for a wait counted in days: "9 days ago", "3 weeks ago" from two weeks on, "in 5 days";
 * nearer than a day in hours or minutes. `due` as `momentLabel`'s.
 */
export function daysLabel(rfc3339: string, now: number, due = false): string {
  const seconds = (new Date(rfc3339).getTime() - now) / 1000;
  if (seconds >= 86_400) return `in ${timeAmount(Math.ceil(seconds / 86_400), "d")}`;
  if (seconds >= 3_600) return `in ${timeAmount(Math.ceil(seconds / 3_600), "h")}`;
  if (due || seconds > -86_400) return momentLabel(rfc3339, now, due);
  const days = Math.floor(-seconds / 86_400);
  return `${days < 14 ? timeAmount(days, "d") : timeAmount(Math.floor(days / 7), "w")} ago`;
}

/** Where a mark for cleanup stands, the same words on every page. */
export function deletionWords({ approved_at, approves_at }: Pick<CleanupState, "approved_at" | "approves_at">, now: number): string {
  if (!approved_at && !approves_at) return "Deleted if approved and room is needed";
  // The timer's approval is due within the hour once its day has come.
  const wait = !approved_at && approves_at ? /^in (.*)$/.exec(daysLabel(approves_at, now, true)) : null;
  return wait ? `Deleted after ${wait[1]} if room is needed` : "Deleted when room is needed";
}

/** What Shadow holds back, wherever a page says so. */
const SHADOW_FILES = "Bowerbird moves and deletes no files in shadow";

const NOT_DELETED: Record<Exclude<NotDeleted, "over_limit" | "limit_reached">, string> = {
  shadow: `Not deleted: ${SHADOW_FILES}`,
  not_loaded: "Not deleted: Media path not loaded",
  read_only: "Not deleted: read-only folder",
  moving: "Not deleted yet: download moving in",
  changed: "Not deleted yet: file changed since the last scan",
  shared: "Not deleted: file shared with another season",
  refused: "Not deleted: a link, or another title's file",
  not_found: "Not deleted: files not found",
};

/** Why something approved is not deleted though room is needed, under where it stands. The limit is named as Settings names it, with how much of it is used. */
export function notDeletedWords(why: NotDeleted, limit: LimitUsed | null): string {
  if (why !== "over_limit" && why !== "limit_reached") return NOT_DELETED[why];
  const [name, most] = ["cleanup.delete_at_most", limit && writtenWords(limit.at_most)];
  if (why === "over_limit") return `Not deleted: larger than ${name}${most ? `, ${most}` : ""}`;
  return `Not deleted yet: ${name}${limit ? `, ${sizeLabel(limit.bytes)} used of ${most}` : ""}`;
}

/** Why room was needed. */
const CLEANUP_REASONS: Record<CleanupReason, string> = {
  low_space: "Low space",
  no_room_for_download: "No room for a download",
  no_room_to_place: "No room to place a file",
};

/** Why Cleanup deleted, and whether some files stayed. */
export const cleanedUpWhy = ({ reason, kept }: { reason: CleanupReason; kept: string[] }): string => CLEANUP_REASONS[reason] + (kept.length > 0 ? " · files left" : "");

export const KEPT_FROM_CLEANUP = "Kept from cleanup";

export const KEPT_FOR_GOOD = "Kept. No automation marks it for cleanup again.";

/** Why a button or switch of what is marked for cleanup is off. */
export const KEEP_FIRST = "In cleanup: Keep it first";

/** Why its Wanted tick is off. */
export const KEEP_WANTS = "In cleanup: Keep turns it on";

export const NO_UPGRADES = "No upgrades";

/** A marked film, show or season in a sentence: "Heroes Season 3". */
export const cleanupName = (name: string, season: number | null): string => (season === null ? name : `${name} ${seasonLabel(season)}`);

/** What approving a row leads to; a whole show's names its seasons with a row of their own. */
export function approvalWords({ bytes, whole_show: whole }: Pick<Pending, "bytes" | "whole_show">): string {
  const named = (seasons: number[]) => new Intl.ListFormat("en").format(seasons.map(seasonLabel));
  const taken = whole && whole.seasons.length > 0 ? `its files, with those of ${named(whole.seasons)}, ${sizeLabel(whole.bytes)} in all,` : `its files, ${sizeLabel(bytes)},`;
  const kept = whole && whole.kept.length > 0 ? `. ${named(whole.kept)} ${whole.kept.length > 1 ? "stay" : "stays"} kept` : "";
  return `Deletes nothing by itself. When room is needed, now or later, ${taken} are deleted permanently${kept}`;
}

/** The tooltip of Keep: a whole show's takes in every season. */
export const keepHint = ({ kind }: Pick<Title, "kind">, season: number | null): string => (season === null && isShow(kind) ? "cleanup.keep_show" : "cleanup.keep");

/** "today 17:33", "13 Dec 16:31" this year, else "10 Apr 2038, 00:01". */
function dayTimeLabel(rfc3339: string, now: number): string {
  const date = new Date(rfc3339);
  if (Number.isNaN(date.getTime())) return rfc3339;
  const today = new Date(now);
  if (date.getFullYear() !== today.getFullYear()) return timeLabel(rfc3339);
  return date.toDateString() === today.toDateString()
    ? `today ${clock(date)}`
    : `${date.getDate()} ${MONTHS[date.getMonth()]} ${clock(date)}`;
}

/** Where the Parts sit in a show; none for a film. */
export function partNumbers(parts: Part[]): PartNumber[] {
  return parts.flatMap((part) =>
    part.season == null || part.number == null ? [] : [{ season: part.season, number: part.number }],
  );
}

/** "S01E01–E03, S02E05": a run of episodes reads as a range. */
export function episodesLabel(numbers: PartNumber[]): string {
  const runs: { season: number; first: number; last: number }[] = [];
  for (const { season, number } of numbers) {
    const run = runs[runs.length - 1];
    if (run && run.season === season && run.last + 1 === number) run.last = number;
    else runs.push({ season, first: number, last: number });
  }
  return runs
    .map((run) => episodeCode(run.season, run.first) + (run.last > run.first ? `–E${pad(run.last)}` : ""))
    .join(", ");
}

/** A reason in a few words, for a filter. */
export const UNMATCHABLE_SHORT: Record<Unmatchable, string> = {
  no_title: "No title",
  no_year: "No year",
  no_video: "No video",
  titles_below: "Titles below",
  disc_folder: "Disc folder",
  extra_video: DUPLICATE_FILE,
  no_episode: "No episode number",
  no_show_folder: "Outside a show folder",
  not_utf8: "Name not UTF-8",
  unreadable: "Unreadable",
  leads_outside: "Links outside",
  not_imported: "Not imported",
  auto_adopt_off: "Not imported",
  unscanned: "Unscanned",
  removed: "Title removed",
};

const notRecognized = (files: number) => `${files} not recognized`;

/** "120 known, 3 new, 2 not recognized": what one Media path's scan found; empty when nothing. */
export function scanWords(scan: { adopted: number; known: number; unmatched: number; gone: number }): string {
  return [scan.known > 0 && `${scan.known} known`, scanNews(scan)].filter(Boolean).join(", ");
}

/** What a scan found besides files already known: "2 new, 1 not recognized"; empty when nothing. */
export function scanNews(scan: { adopted: number; unmatched: number; gone: number }): string {
  const words = [];
  if (scan.adopted > 0) words.push(`${scan.adopted} new`);
  if (scan.unmatched > 0) words.push(notRecognized(scan.unmatched));
  if (scan.gone > 0) words.push(`${scan.gone} gone from disk`);
  return words.join(", ");
}

/** Why a folder's check left a cross; the cause it gave follows. */
export const FOLDER_REASON = {
  missing: "No folder",
  read_only: "Read-only",
  failed: "Check failed",
} as const;

/** The attention mark of a download folder whose files cannot share their space with the download. */
export const WILL_BE_COPIED = "Files will be copied and take their space twice.";

/** A Media path whose files are copied from its download folder, in Settings > Storage, setup and its Warning. */
export const FILES_COPIED = "Files take space twice";

export const PASSWORD_ENABLED = "auth.password.enabled";
export const ALLOWED_EMAILS = "auth.allowed_emails";
/** The server's refusal, shown before a save where both lists were stored empty. */
export const ALLOWS_NO_ONE = "fill in this or allowed_domains, or nobody can sign in";
export const OIDC_NEEDS_NAME = "Set server.public_url in Advanced first";
export const ALLOWED_DOMAINS = "auth.allowed_domains";
export const PASSWORD_LIMITS = ["auth.password.tries", "auth.password.hourly_tries"];
export const OIDC = "auth.oidc";
export const SIGN_IN_PROVIDER = "auth.provider";
export const signedOutAt = (proxy: string) => `Signed out at ${proxy}`;

const CHOICE_NAMES: Record<string, string> = {
  auth: "Sign-in",
  naming: "Names of newly added folders",
  oidc: "OIDC",
  address: "Custom address",
  http: "HTTP",
  plex_watchlist: "Plex Watchlist",
  portuguese_br: "Portuguese (Brazil)",
  ...CLIENT_NAMES,
  sd: "SD",
  spanish_latino: "Spanish (Latin America)",
  xfs: "XFS",
  zfs: "ZFS",
};

/**
 * A settings group's name or a choice's value in words: `tvdb` reads "TheTVDB".
 * A name `field` serves wins; a Language reads the same without one, as on an Adapter's page.
 */
export function choiceWords(value: string, field?: Pick<Field, "choices" | "choice_names"> & Partial<Pick<Field, "key">>): string {
  const served = field?.choice_names?.[field.choices.indexOf(value)];
  if (served) return served;
  if (Object.hasOwn(CHOICE_NAMES, value)) return CHOICE_NAMES[value];
  if (Object.hasOwn(METADATA_SOURCE_LABEL, value)) {
    const source = value as MetadataSourceName;
    const kind = field?.key === "metadata.films" ? "films" : field?.key === "metadata.shows" ? "shows" : undefined;
    return kind ? sourceWords(source, kind) : METADATA_SOURCE_LABEL[source];
  }
  return capitalized(value.replaceAll("_", " "));
}

/** A settings group's key as a heading: `tmdb.rate_limit` reads "Rate limit". */
export const groupWords = (key: string) => choiceWords(key.slice(key.lastIndexOf(".") + 1));

/** What one entry of a list setting is, by the setting's own name. */
const ENTRY_WORDS: Record<string, string> = {
  allowed_domains: "domain",
  allowed_emails: "email",
  categories: "category",
  hosts: "host",
  languages: "language",
  link_access: "secret",
  path_mappings: "path mapping",
  plain_params: "plain value",
  search: "kind",
  sign_in: "sign-in",
  tags: "tag",
};

/** What a list setting's add button names: `deluge.path_mappings` adds a "path mapping". */
export const entryWord = (key: string) => ENTRY_WORDS[key.slice(key.lastIndexOf(".") + 1)] ?? "value";

/** The head of a list setting's column: `path_in_client` in `deluge.path_mappings` reads "Path in Deluge". */
export function columnWords(key: string, setting: string): string {
  const whose = /^path_in_(.+)$/.exec(key)?.[1];
  return whose ? `Path in ${choiceWords(whose === "client" ? setting.split(".")[0] : whose)}` : groupWords(key);
}

/**
 * A Config kind's one name on a page. Its plural is the name and "s", so a list's heading and its Add never name
 * the thing two ways; the Library is one item.
 */
const CONFIG_KIND_WORDS: Record<string, string> = {
  tracker: "tracker",
  adapter: "adapter",
  profile: "profile",
  library: "library",
  automation: "automation",
  jellyfin_sink: "Jellyfin server",
  plex_server: "Plex server",
  list: "list",
};

export const configKindOne = (kind: string) => CONFIG_KIND_WORDS[kind];

export const configKindMany = (kind: string) => {
  const one = configKindOne(kind);
  return one === undefined || kind === "library" ? one : `${one}s`;
};

/** An id equal to its kind (`library`) reads as the kind alone: "Library". `name` stands for the id (a Tracker's). */
export const configItemWords = (kind: string, id: string, name = id) => {
  const one = configKindOne(kind);
  return id === kind ? one : `${one} ${name}`;
};

/** A Name as typed, made one `is_file_stem` takes: `My 1080p (Small)` is `my-1080p-small`. */
export const typedName = (typed: string) =>
  typed
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9._-]/g, "")
    .replace(/-{2,}/g, "-")
    .replace(/^[._-]+/, "")
    .slice(0, 100);

/** `DISPLAY_NAME_MAX` in bowerbird-auth's user.rs, counted in characters as Rust does. */
export const DISPLAY_NAME_MAX = 64;

export const displayNameProblem = (name: string) => ([...name.trim()].length > DISPLAY_NAME_MAX ? `At most ${DISPLAY_NAME_MAX} characters` : undefined);

/** `Email::from_str`'s loose check: one `@` with something on either side, no spaces. */
export function emailProblem(email: string) {
  const [local, domain, ...more] = email.trim().split("@");
  const valid = local !== "" && domain !== undefined && domain !== "" && more.length === 0 && !/\s/.test(email.trim());
  return valid ? undefined : "An email address, like ada@example.org";
}

/** `PASSWORD_MIN` in bowerbird-auth's user.rs, counted in characters as Rust does. */
export const PASSWORD_MIN = 10;

/** A new password too short; nothing while the box is empty. */
export const passwordProblem = (password: string) =>
  password !== "" && [...password].length < PASSWORD_MIN ? `At least ${PASSWORD_MIN} characters` : undefined;

/** A typed-again password that differs; nothing while the second box is empty. */
export const passwordMismatch = (password: string, again: string) => (again !== "" && again !== password ? "Passwords differ" : undefined);

/** What an empty field that must be filled says, on every form. */
export const REQUIRED = "Required";

/** What a Media path still needs, by what it lacks. Setup's Next waits for it. */
export const LACKS = { download_folder: REQUIRED, kind: "films, shows or both", tags: "at least one tag" };

/** The one mark beside a Field's key. */
export type FieldMark = "File" | "Prowlarr";

export const CONFIG_ACTION_LABEL: Record<ConfigAction, string> = {
  create: "added",
  update: "changed",
  delete: "removed",
  reset: "reset",
};

/** Activity's words before the hosts a save added to an Adapter. */
export const HOSTS_ADDED_LABEL = "hosts added";

/** A stored Span with its units, nothing rounded: `1h30m` reads "1 hr 30 mins". Undefined for any other text. */
function spanWords(text: string): string | undefined {
  const match = SPAN.exec(text);
  if (!match || !/\d/.test(text)) return undefined;
  return ["w", "d", "h", "m", "s"]
    .map((letter, index) => (Number(match[index + 1] ?? 0) > 0 ? timeAmount(Number(match[index + 1]), letter) : ""))
    .filter(Boolean)
    .join(" ") || timeAmount(0, "s");
}

/** A stored Frequency, Size or Rate with its unit: `10/m` reads "10 per min", `40GB` "40 GB". Undefined for any other text. */
function writtenWords(text: string): string | undefined {
  if (isFrequency(text)) return frequencyWords(text);
  const size = sizeBytes(text);
  const rate = rateBytes(text);
  const per = sizePerBytes(text);
  if (per !== null) return `${sizeText(per)} per ${timeWord(text.slice(-1), 1)}`;
  return size !== null ? sizeText(size) : rate !== null ? rateLabel(rate) : undefined;
}

/**
 * A changed setting's or Config field's value as Activity tells it: "on", "Not set", "english, german".
 * Undefined for a group or a list of groups, which a line names by key alone.
 * Not `shownValue` (fields.tsx): Activity has no schema, so a choice reads raw and unset is one word.
 * A URL's `user:password@` is dropped: it is not a Secret field.
 */
export function changedValueWords(value: unknown): string | undefined {
  if (value === null || value === undefined || value === "") return NOT_SET;
  if (typeof value === "boolean") return value ? "on" : "off";
  if (typeof value === "number") return String(value);
  // A whole source or a long text says only that it changed.
  if (typeof value === "string" && value.length > 80) return undefined;
  if (typeof value === "string") return spanWords(value) ?? writtenWords(value) ?? value.replace(/^([a-z][a-z0-9+.-]*:\/\/)[^/@\s]*@/i, "$1");
  if (!Array.isArray(value)) return undefined;
  if (value.length === 0) return NOT_SET;
  const items = value.map(changedValueWords);
  return items.every((item, index) => item !== undefined && !Array.isArray(value[index])) ? items.join(", ") : undefined;
}

/** A Feed with a gap open (`feed_list` `gap_open`), after its Tracker's name. */
export const FEED_GAP_LABEL = "had more releases than Bowerbird read";

export const UNCHECKED_LABEL: Record<Unchecked, string> = {
  disc: "Disc image",
  container: "Unreadable format",
  cannot_open: "Cannot open",
  unreadable: "Unreadable",
  empty: "Empty",
  cut_short: "Cut short",
};

/** A held file's resolution, or why it has none. */
export const resolutionWord = (file: { resolution: Resolution | null; no_resolution: Unchecked | null }): string =>
  file.resolution ?? (file.no_resolution ? UNCHECKED_LABEL[file.no_resolution] : HDR_SHORT.unread);

/** The one word beside a file or a Title's size. */
export const UNCHECKED_WORD: Record<Unchecked, string> = {
  disc: "unchecked",
  container: "unchecked",
  cannot_open: "unchecked",
  unreadable: "unreadable",
  empty: "empty",
  cut_short: "cut short",
};

/** A film's state while its held file is not whole. */
export function notWhole(summary: Pick<TitleSummary, "title" | "unchecked">): { word: string; tone: Tone } | undefined {
  if (summary.title.kind !== "film" || !summary.unchecked) return undefined;
  return { word: UNCHECKED_LABEL[summary.unchecked], tone: "trouble" };
}

/** "Cut short: 800 MB of 6.2 GB", as Verify says it; the label alone for any other reason. */
export function uncheckedLabel(file: TitleFile): string | undefined {
  if (!file.unchecked) return undefined;
  const label = UNCHECKED_LABEL[file.unchecked];
  const whole = file.declared_bytes;
  if (file.unchecked !== "cut_short" || whole == null) return label;
  return `${label}: ${sizeLabel(file.bytes)} of ${sizeLabel(whole)}`;
}

/** Bytes per hour, unrounded, in the largest unit it fills: "700 MB/h", "2.22 GB/h". */
export function rateLabel(bytesPerHour: number): string {
  return `${sizeText(Math.round(bytesPerHour))}/h`;
}

/**
 * A two-hour Size as bytes per hour; null for none. The server sends exactly twice a Rate, so the hour is whole
 * bytes; a rounded `Size::measured` here would not be.
 */
export function perHour(twoHours: Size | null | undefined): number | null {
  const bytes = twoHours == null ? null : sizeBytes(twoHours);
  return bytes == null ? null : bytes / 2;
}

/** A Level's ends in bytes per hour, defaults filled in. */
function levelEnds(level?: LevelSummary): [number | null, number | null] {
  return [perHour(level?.two_hours.min), perHour(level?.two_hours.max)];
}

/**
 * Measured bytes per hour beside `level`'s ends as `words::per_hour` on the server writes it: as
 * `sizeLabel` rounds, or to as many places as the ends have, rounded away from an end it misses,
 * so 2.234 GB/h beside "to 2.23 GB/h" reads "2.24 GB/h".
 */
export function perHourWithin(bytesPerHour: number, level?: LevelSummary): string {
  const bytes = Math.round(bytesPerHour);
  const [min, max] = levelEnds(level);
  const place = (end: number) => {
    let place = 1;
    while (place < 1e15 && end % (place * 10) === 0) place *= 10;
    return place;
  };
  const ends = [min, max].filter((end): end is number => end != null && end > 0);
  const step = Math.max(1, Math.min(thirdDigit(bytes), ...ends.map(place)));
  // Judging allows one byte of slack, so a figure within it of an end is inside.
  let shown: number;
  if (max != null && bytes > max + 1) shown = Math.ceil(bytes / step) * step;
  else if (min != null && bytes + 1 < min) shown = Math.floor(bytes / step) * step;
  else shown = Math.min(Math.max(Math.round(bytes / step) * step, min ?? 0), max ?? Infinity);
  return rateLabel(shown);
}

export const ANY_SIZE = "any size";

/** "10 GB/h to 30 GB/h", "from 10 GB/h", "up to 30 GB/h", or "any size"; without `per`, sizes. */
export function sizeRange(min: number | null, max: number | null, per: "" | "/h" = ""): string {
  const label = per ? rateLabel : sizeLabel;
  if (min != null && max != null && min > 0) return `${label(min)} to ${label(max)}`;
  if (min != null && min > 0) return `from ${label(min)}`;
  if (max != null) return `up to ${label(max)}`;
  return ANY_SIZE;
}

/** A Media path whose disk may not be mounted (BEHAVIORS.md 8.4), as its Warning and its scan's refusal name it. */
export const NOT_LOADED_LABEL = "Media path not loaded";

/** The reasons `Absent` gives (crates/bowerbird-library/src/absent.rs): a `scan_refused` carries no cause of its own. */
const NOT_LOADED_REASON = /^\/.* (does not exist$|does not read: |holds none of the \d+ media files? recorded there$)/;

const isNotLoaded = (warning: Pick<Warning, "kind" | "reason">) => warning.kind === "scan_refused" && NOT_LOADED_REASON.test(warning.reason ?? "");

/** A Warning's kind as its pill, beside the subject it names (Title, source, Tracker, Media path). */
export const WARNING_KIND_LABEL: Record<WarningKind, string> = {
  not_imported: "Not imported",
  still_wanted: "Still wanted?",
  file_gone: "File gone",
  videos_beside: "Extra videos",
  scan_refused: "Scan refused",
  metadata_unavailable: "Not answering",
  parts_unlisted: "Not in the episode list",
  indexer_failing: "Failing",
  read_only: "Read-only",
  client_unavailable: "Not answering",
  no_media_path: "No media path",
  file_incomplete: "Incomplete",
  not_merged: "Not merged",
  tracker_unavailable: "Not answering",
  history_unreadable: "History not read",
  unknown_key: "Unknown",
  metadata_expired: "Expired",
  relay_too_old: "Too old",
  save_path_overlap: "Overlap",
  password_sign_in: "On",
  provider_allows_no_one: "No one allowed",
  setting_needed: "Needed",
  certificate_failed: CERTIFICATE_FAILED,
  certificate_ending: "Ends soon",
  no_match: NO_MATCH_LABEL,
  file_longer: LENGTH_LABEL.longer,
  media_path_full: "Full",
  files_copied: "Copied",
  hardlink_refused: "Refused",
  automation_failed: "Failed",
  webhook_failed: "Webhook failed",
};

/** What was found, for a Warning that names no reason, Title, Release or file. */
export const WARNING_FOUND_LABEL: Partial<Record<WarningKind, string>> = {
  still_wanted: "No release found",
  read_only: "Takes no new files",
  client_unavailable: "No downloads start",
  unknown_key: "Left out at start",
  password_sign_in: "On along with a provider",
  provider_allows_no_one: "No allowed emails or domains",
};

/** A Library Doctor finding's word, the one the same file's Warning has. */
const FINDING_WORDS: Record<Finding["kind"], string> = {
  short: LENGTH_LABEL.shorter,
  long: WARNING_KIND_LABEL.file_longer,
  unreadable: UNCHECKED_LABEL.unreadable,
  no_audio: "Audio missing",
  duplicate: DUPLICATE_FILE,
};

/** A Library Doctor finding as its word and values: "Longer · 1 hr 30 mins instead of 57 mins", "Incomplete · 3.64 GB of 4.26 GB". */
export function findingWords(finding: Finding): string {
  if (finding.kind === "duplicate") return DUPLICATE_FILE;
  if (finding.found_minutes != null && finding.listed_minutes != null)
    return dotJoined([FINDING_WORDS[finding.kind], minutesFound(finding.found_minutes, finding.listed_minutes)]);
  const reason = finding.other ?? finding.reason ?? "";
  // Only a file cut short is given by its size, and its Warning says Incomplete.
  const word = /^[\d.]+ ?([KMGT]B|bytes)\b/.test(reason) ? WARNING_KIND_LABEL.file_incomplete : FINDING_WORDS[finding.kind];
  return dotJoined([word, ...(reason && reason !== word.toLowerCase() ? [sizesFound(reason)] : [])]);
}

/** A closed Warning's end, after its subject; "closed", said of its pill's word, where no truer word fits every way its kind closes. */
export const WARNING_CLOSED_LABEL: Record<WarningKind, string> = {
  still_wanted: "no longer waiting",
  file_gone: "back on disk",
  videos_beside: "closed",
  scan_refused: "no longer refused",
  metadata_unavailable: "answering again",
  parts_unlisted: "closed",
  indexer_failing: "no longer failing",
  read_only: "no longer read-only",
  // Not "again": a client never set up was never answering.
  client_unavailable: "answering",
  no_media_path: "closed",
  file_incomplete: "closed",
  not_merged: "closed",
  not_imported: "closed",
  tracker_unavailable: "closed",
  history_unreadable: "read again",
  unknown_key: "gone",
  metadata_expired: "closed",
  relay_too_old: "closed",
  save_path_overlap: "no longer overlaps",
  // Its pill, "On", names no Warning beside "closed".
  password_sign_in: "Warning closed",
  provider_allows_no_one: "closed",
  setting_needed: "closed",
  certificate_failed: "no longer refused",
  certificate_ending: "closed",
  no_match: "matched",
  file_longer: "closed",
  media_path_full: "no longer full",
  files_copied: "no longer copied",
  hardlink_refused: "closed",
  automation_failed: "closed",
  webhook_failed: "sent",
};

/** A `setting_needed`'s subject: each key `SettingsSection::needs` names, in words. */
const NEEDED_WORDS: Record<string, string> = {
  "auth.provider": "Sign-in provider",
  "auth.oidc.issuer": "OIDC issuer",
  "auth.oidc.client_id": "OIDC client ID",
  "auth.google_iap.audience": "Google IAP audience",
  "auth.cloudflare_access.team": "Cloudflare Access team",
  "auth.cloudflare_access.audience": "Cloudflare Access audience",
  "auth.pomerium.url": "Pomerium address",
  "auth.aws.load_balancer": "AWS load balancer",
  "server.public_url": "DNS name",
  "server.custom_certificate.certificate_path": "Certificate file",
  "server.custom_certificate.key_path": "Certificate key file",
  "prowlarr.url": "Prowlarr address",
  "prowlarr.api_key": "Prowlarr API key",
  "compare.sonarr.url": "Sonarr address",
  "compare.sonarr.api_key": "Sonarr API key",
  "compare.radarr.url": "Radarr address",
  "compare.radarr.api_key": "Radarr API key",
};

export const neededWords = (warning: Pick<Warning, "reason">) => NEEDED_WORDS[warning.reason ?? ""] ?? warning.reason ?? "";

/** What follows a closed Warning's subject: " matched", or ": No Media path closed" where its word alone would not say which Warning it was. */
export function warningClosedWords(warning: Pick<Warning, "kind" | "client" | "reason">, saved?: WebhookSave | null): string {
  if (saved) return `: ${WEBHOOK_SAVE_WORDS[saved.change]}${saved.not_sent > 0 ? ` · ${countOf(saved.not_sent, "waiting webhook")} not sent` : ""}`;
  if (isNotLoaded(warning)) return " loaded again";
  const word = WARNING_CLOSED_LABEL[warning.kind];
  return word === "closed" ? `: ${warningWord(warning)} closed` : ` ${word}`;
}

/** A Warning's pill: a `client_unavailable` says the client's state, an unreadable file the word its card uses, a file that will not open says so, a Media path not loaded says that. */
export function warningWord(warning: Pick<Warning, "kind" | "client" | "reason">): string {
  if (warning.kind === "client_unavailable" && warning.client && warning.client !== "ready") return CLIENT_STATE_WORDS[warning.client];
  if (isNotLoaded(warning)) return NOT_LOADED_LABEL;
  if (warning.kind === "file_incomplete" && warning.reason === "unreadable") return UNCHECKED_LABEL.unreadable;
  if (warning.kind === "file_incomplete" && warning.reason === "cannot open") return UNCHECKED_LABEL.cannot_open;
  if (warning.kind === "file_incomplete" && / min listed, /.test(warning.reason ?? "")) return LENGTH_LABEL.shorter;
  return WARNING_KIND_LABEL[warning.kind];
}

/** What the save that closed a `webhook_failed` did to its Automation. */
const WEBHOOK_SAVE_WORDS: Record<WebhookSave["change"], string> = { saved: "saved", turned_off: "turned off", url_removed: "URL removed", deleted: "deleted" };

/** Whether a Warning is about an Automation: its reason is the Automation's id. */
export const isAutomations = (kind: WarningKind) => kind === "automation_failed" || kind === "webhook_failed";

/** An Automation's Warning's message as the Automation's name and its error. */
export function failedAutomation(message: string): { name: string; error: string } {
  const at = /: (line \d+|webhook: )/.exec(message)?.index ?? message.indexOf(": ");
  if (at < 0) return { name: message, error: "" };
  return { name: message.slice(0, at), error: runError(message.slice(at + 2)) };
}

/** An Automation's error, its place as its page writes it: "4:67 no field nme". */
export const runError = (error: string) => shownError(error.replace(/^line (\d+)(?:, column (\d+))?: /, (_, line, column) => (column ? `${line}:${column} ` : `${line} `)));

/** Why its last run failed, and its last webhook. */
export const runErrors = (run: LastRun | null | undefined): string[] => [run?.error, run?.webhook_error].flatMap((error) => (error ? [runError(error)] : []));

/** A Warning's reason, without the "webhook" its pill says; a failing Tracker's goes on with the Adapter's own words, such as how to sign in again. */
export function warningReason(warning: Pick<Warning, "kind" | "indexer_id" | "reason" | "message">): string {
  const lead = `${warning.indexer_id}: `;
  const whole = warning.kind === "indexer_failing" && warning.message.startsWith(`${lead}${warning.reason}: `);
  if (isAutomations(warning.kind)) return failedAutomation(warning.message).error.replace(/^webhook: /i, "");
  return shownError(whole ? warning.message.slice(lead.length) : (warning.reason ?? ""));
}

/** Who an Event Bowerbird caused itself is by (vocabulary.md, Caller). */
export const BOWERBIRD = "Bowerbird";

/** Who opens an Event's line, where no person's or Token's name is known. */
export const unnamedCaller = (by: string) => (by === "automation" ? "An automation" : by === "bowerbird" ? BOWERBIRD : by);

export type TrackerState = "unset" | "ignored" | "off" | "sign_in_held" | "refused" | "paused" | "failing" | "down" | "working" | "not_read";

/** A Feed or a Tracker nothing was read from yet. */
export const NOT_READ_LABEL = "Not checked";

/** What a site without a key is marked with, in place of its key. */
export const NO_API_KEY = "No API key";

/** A saved key goes nowhere new until it is typed again. */
export const KEY_AGAIN = "Type the key again to test it";

/** The one reason for a refused key, token, or user name and password: `words::UNAUTHORIZED` in bowerbird-core. */
export const UNAUTHORIZED = "Unauthorized";

/** A value nobody gave. */
export const NOT_SET = "Not set";

/** A Config item the running process leaves out. */
export const INVALID = "Invalid";

/** `unset`, which lacks its key or password, was never checked either; `down` and `refused` say what `CLIENT_STATE_WORDS` says. */
export const TRACKER_STATE_WORDS: Record<TrackerState, string> = {
  unset: NOT_READ_LABEL,
  ignored: INVALID,
  off: "Off",
  sign_in_held: "Sign-in stopped",
  refused: UNAUTHORIZED,
  paused: "Paused",
  failing: "Failing",
  down: "Not answering",
  working: CONNECTED_LABEL,
  not_read: NOT_READ_LABEL,
};

/**
 * Invalid when `tracker_list` lacks it because Config leaves its item out, unset when it lacks it otherwise; else the first that holds: switched
 * off (its item's `enabled`), a Sign-in hold, a key the site refused, the Rate limit refusing calls, the Feed's failing
 * cause, its polls and searches unanswered, a Site session, a key the site answered, no answer yet. `working` says a
 * call worked, so a Tracker never answered is not that.
 */
export function trackerState(listed: ListedTracker | undefined, feed: Feed | undefined, on: boolean, ignored = false): TrackerState {
  if (!listed) return ignored ? "ignored" : "unset";
  if (!on) return "off";
  if (listed.standing === "sign_in_held") return "sign_in_held";
  if (listed.standing === "refused") return "refused";
  if (listed.refused_until) return "paused";
  if (feed?.failing) return "failing";
  if (feed?.unanswered_since) return "down";
  if (listed.standing === "signed_in" || listed.standing === "working" || feed?.worked_at) return "working";
  return "not_read";
}

/** The word Trackers says for a Tracker whose last Feed poll failed. */
export function feedTroubleWord(listed: ListedTracker | undefined, feed: Feed): string {
  const state = trackerState(listed, feed, true);
  return TRACKER_STATE_WORDS[state === "unset" || state === "working" || state === "not_read" ? "down" : state];
}

/** What a field that holds a number before its unit says to anything else. */
export const A_NUMBER = "A number, at least 0";

/** A Check or save that failed, and a Check that passed. */
export const TEST_FAILED = "Failed";
export const TEST_PASSED = "Passed";
/** A Check that passed, with something to know. */
export const ATTENTION_LABEL = "Attention";

/** Why a Tracker's search failed: one fixed line each, the Tracker state's own word where it has one. */
export const SEARCH_FAILURE_WORDS: Record<SearchFailure, string> = {
  refused: UNAUTHORIZED,
  unanswered: TRACKER_STATE_WORDS.down,
  rate_limited: TRACKER_STATE_WORDS.paused,
  quota_spent: STATES.quota_spent.word,
  unreadable: "Answer not understood",
  failed: TEST_FAILED,
};

/** What leads a failed read's error. */
export const LOADING_FAILED = "Loading failed";
/** No answer came to a call, as while Bowerbird restarts. */
export const NO_ANSWER = "Bowerbird did not answer";

/** What a search came to: "12 Releases", or why it failed. */
export const cameTo = ({ failed, releases }: Pick<SearchTerms, "failed" | "releases">) => (failed ? SEARCH_FAILURE_WORDS[failed] : countOf(releases, "release"));

/** "Juniper Bay: Not answering, Fern: Unauthorized": the Trackers that failed, where a line has no room for `TrackerAnswers`. */
export const failedWords = (terms: SearchTerms[], tracker: (id: string) => string): string =>
  trackerAnswers(terms)
    .flatMap(({ tracker: id, failed }) => (failed ? [`${tracker(id)}: ${SEARCH_FAILURE_WORDS[failed]}`] : []))
    .join(", ");

/** Bowerbird calls it: unset, ignored, off, sign_in_held and paused it does not. */
export const trackerOn = (state: TrackerState) => !["unset", "ignored", "off", "sign_in_held", "paused"].includes(state);

/** An Adapter's failed check on its fixtures (vocabulary.md, Adapter check), with its problem count, and one that passes. */
export const ADAPTER_CHECK_FAILS = "Fails";
export const ADAPTER_CHECK_PASSES = "Passes";
export const adapterCheckWords = (check: ListedCheck): string => (check.passes ? ADAPTER_CHECK_PASSES : `${ADAPTER_CHECK_FAILS} ${check.total}`);

/** What a fixture should yield: a page by default, else a named failure or a least count of Listings. */
export function fixtureExpectWords(expect: FixtureExpect | null | undefined): string {
  if (!expect) return "Page";
  return "failure" in expect ? expect.failure : `At least ${expect.at_least}`;
}

/** The hosts an Adapter's save added, as `Written.hosts_added` names them. */
export const HOSTS_ADDED = "Hosts added";

/** A Copy button once the clipboard answered. */
export const COPY_WORDS = { copied: "Copied", failed: "Failed" } as const;

export const AGENT_INSTRUCTIONS = "Agent instructions";

export const SET_UP_WITH_TAILSCALE = "Set up with Tailscale";

/** A Config item the running process leaves out: its file is not valid YAML, or a field is refused. */
export function itemTroubleWord(file: Pick<Item, "item" | "errors">): string | null {
  if (file.item === null) return NOT_VALID_YAML;
  return file.errors.length > 0 ? INVALID : null;
}

/** `UNSET_SECRET` in bowerbird-settings' items.rs. */
const UNSET_SECRET = /^Secret is not set$/;

/** `itemTroubleWord` for a Tracker's file: one that only waits for a Secret is not wrong. */
export const trackerTroubleWord = (file: Pick<Item, "item" | "errors">) =>
  itemTroubleWord({ item: file.item, errors: file.errors.filter((error) => !UNSET_SECRET.test(error.message)) });

export const NOT_VALID_YAML = "Not valid YAML";

/** Who saved an Adapter in Config and when; null for one placed at setup and not saved since, or once its Event is pruned. */
export function adapterSavedWords(adapter: Pick<ListedAdapter, "by" | "saved_at">, now: number): string | null {
  if (!adapter.by || !adapter.saved_at) return null;
  return `${adapter.by.name} · ${momentLabel(adapter.saved_at, now)}`;
}

/**
 * A Tracker's seeding rule: Left to the client, At once, or its conditions joined by `·` under any and `+` under all
 * (`ratio 2 · 5 d`). A `0s` seed time is met at once: under any it is the whole rule, under all it adds nothing.
 */
export function seedingWords(rule: SeedingRule): string {
  if (!rule.enabled) return "Left to the client";
  const all = rule.remove_when === "all";
  const atOnce = rule.seed_time != null && spanSeconds(rule.seed_time) === 0;
  if (atOnce && (!all || rule.ratio == null)) return "At once";
  const terms = [rule.ratio != null && `ratio ${rule.ratio}`, !atOnce && rule.seed_time != null && spanLabel(rule.seed_time)].filter(Boolean);
  return terms.join(all ? " + " : " · ");
}

/** Older builds stored a transport failure as the library's chain: `host[ through proxy p]: error sending request: …`. */
const STORED_CHAIN = /^([^\s:]+(?::\d+)?)(?: through proxy \S+)?: (error (?:sending request|decoding response body|trying to connect)\b.*)$/s;

const CHAIN_WORDS: [RegExp, string][] = [
  [/timed out|deadline/i, "timed_out"],
  [/dns error|failed to lookup|name or service not known/i, "dns_failed"],
  [/connection refused|tunnel error/i, "refused"],
  [/close_notify|connection closed|connection reset|incomplete message|broken pipe|reading a body from connection/i, "connection_closed"],
  [/certificate|tls|ssl|handshake/i, "tls_failed"],
];

/** Each transport word `NoAnswer::as_str` writes, and `HttpError::Unreadable`'s, in plain words before the host. */
const NO_ANSWER_WORDS: Record<string, string> = {
  timed_out: "no answer in time from",
  dns_failed: "no address found for",
  refused: "connection refused by",
  connection_closed: "connection dropped by",
  tls_failed: "secure connection failed with",
  failed: "no answer from",
  unreadable_body: "unreadable answer from",
};

/** `DiskFault`'s words and `NO_SAFE_MOVE`'s: the text after one says it in full. */
const DISK_FAULTS = ["disk_full", "read_only", "no_permission", "disk_error", "no_safe_move"];

/** The download client is off, in the banner and as a Job's reason. */
export const NO_CLIENT = "No download client";

/** The last part of an error that opens with its code: `connection_closed · tracker.example`, `disk_full · no room for 3 GB`. */
const CODED = /(^|: )([a-z_]+) · (.+)$/s;

/**
 * A stored error as a person reads it, its code left to the API and MCP: "connection dropped by tracker.example",
 * "no room for 3 GB". An old transport chain reads the same.
 */
export function shownError(text: string): string;
export function shownError(text: string | null | undefined): string | undefined;
export function shownError(text: string | null | undefined): string | undefined {
  if (text == null) return undefined;
  if (text === "no download client configured") return NO_CLIENT;
  // As older builds stored a refused key or password. What is not one says it whole, without the state before it.
  text = text.replace(/^signed out: (?=the site (asks for|set no) |today's )/, "").replace(/^signed out(: .*)?$/s, UNAUTHORIZED);
  const chain = STORED_CHAIN.exec(text);
  const coded = chain ? `${CHAIN_WORDS.find(([pattern]) => pattern.test(chain[2]))?.[1] ?? "failed"} · ${chain[1]}` : text;
  const said = coded.replace(CODED, (whole, before: string, code: string, rest: string) => {
    if (DISK_FAULTS.includes(code)) return before + rest;
    return NO_ANSWER_WORDS[code] && !/\s/.test(rest) ? `${before}${NO_ANSWER_WORDS[code]} ${rest}` : whole;
  });
  return said === text ? reasonWords(text) : said;
}

export const HOLD_WHY_WORDS: Record<HoldWhy, string> = {
  refused: "Refused",
  unexpected: "Unexpected",
  unanswered: "No answer",
};

/** A Sign-in hold's why, then what the site did: the message's last part. A refused password says it whole. */
export function holdWords(hold: Pick<SignInHold, "why" | "message">): string {
  const said = shownError(hold.message).split(": ").at(-1)?.trim();
  if (said === UNAUTHORIZED) return said;
  return said ? `${HOLD_WHY_WORDS[hold.why]}: ${said}` : HOLD_WHY_WORDS[hold.why];
}

/** Each Metadata source's one name, the one `MetadataSourceName::label` gives agents. */
export const METADATA_SOURCE_LABEL: Record<MetadataSourceName, string> = {
  tmdb: "TMDB",
  tvdb: "TheTVDB",
  relay: "Relay",
};

/** `metadata.films` or `metadata.shows`. */
export type SourceKind = "films" | "shows";

/** The source a relay passes for each kind. */
export const RELAYED: Record<SourceKind, MetadataSourceName> = { films: "tmdb", shows: "tvdb" };

/** Whose data a source serves when it is not its own: a relay's, the one it passes for the kind. */
function upstreamOf(source: MetadataSourceName, kind: SourceKind): MetadataSourceName | undefined {
  return source === "relay" ? RELAYED[kind] : undefined;
}

/** A source for one kind: "Relay (TheTVDB)", "TMDB". */
export function sourceWords(source: MetadataSourceName, kind: SourceKind): string {
  const upstream = upstreamOf(source, kind);
  const name = METADATA_SOURCE_LABEL[source];
  return upstream ? `${name} (${METADATA_SOURCE_LABEL[upstream]})` : name;
}

/** A speed's mark on Downloads; the keys are `bowerbird_downloads_speed_bytes`'s `direction`. */
export const DIRECTION_WORDS: Record<string, string> = { down: "↓", up: "↑" };

export const speedLabel = (bytesPerSecond: number) => `${sizeLabel(bytesPerSecond)}/s`;

/** "↓ 1.2 MB/s", the arrow kept on the number's line. */
export const speedWords = (direction: "down" | "up", bytesPerSecond: number) =>
  `${DIRECTION_WORDS[direction]} ${speedLabel(bytesPerSecond)}`;

export const WARNING_ANSWER_LABEL: Record<WarningAnswer, string> = {
  keep: "Keep looking",
  cancel: "Stop looking",
  want: "Want it again",
  remove: "Remove",
};

/** `keep` means "keep looking" only for `still_wanted`; on the others it leaves the files or the Media path be. */
export function warningAnswerLabel(kind: WarningKind, answer: WarningAnswer): string {
  if (answer !== "keep") return WARNING_ANSWER_LABEL[answer];
  if (kind === "read_only") return "Keep read-only";
  if (kind === "parts_unlisted") return "Never warn again";
  return kind === "videos_beside" ? "Keep them" : WARNING_ANSWER_LABEL.keep;
}

/** A Job's one word and its tone: a running one's Stage, or in Fetch its `download`'s word; an ended one's outcome. */
export function jobWord(
  job: Pick<JobSummary, "state" | "stage"> &
    Partial<Pick<JobSummary, "placed" | "shadowed_at" | "canceled" | "taken_over" | "outcome" | "no_room" | "client_download_id">>,
  download?: DownloadWordOf | null,
): Said & { tip?: string } {
  const placed = job.state === "succeeded" && job.placed ? PLACED_LABEL[job.placed] : undefined;
  if (placed) return placed;
  if (job.state === "running") {
    if (job.shadowed_at) return { word: SHADOWED_LABEL };
    // Its Release is not in the client yet.
    if (job.no_room || (job.stage === "fetch" && job.client_download_id === null)) return STATES.queued;
    return STATES[job.stage === "fetch" && download ? downloadState(download) : job.stage];
  }
  if (job.state === "failed") {
    const outcome = job.outcome ?? "failed";
    if (outcome === "canceled") return STATES.canceled;
    return { word: JOB_OUTCOME_LABEL[outcome], tip: `job.${outcome}` };
  }
  if (job.state === "succeeded") return job.stage === "move" ? { word: MOVED_LABEL } : STATES.available;
  if (job.taken_over) return { word: TAKEN_OVER_LABEL, tone: "off" };
  return STATES[job.state];
}

/** A Job holding a Shadow choice; a Title's page leaves such a Job out. */
export const SHADOWED_LABEL = "Would take";

/** A Job whose Parts another Job took: its row's word and its Job story's for that step. */
const TAKEN_OVER_LABEL = "Taken over";

/** "by Ada's pick": what took a Taken over Job's Parts, when a person picked it; "" otherwise. */
export function takenOverLabel(job: Pick<JobSummary, "taken_over">): string {
  if (!job.taken_over?.picked) return "";
  const name = job.taken_over.by?.name;
  return name ? `by ${name}'s pick` : "by a pick";
}

/** The Release a Job row names: its own, else the one that took it over. */
export function jobReleaseName(job: Pick<JobSummary, "release_name" | "taken_over" | "last_step">): string | null {
  return job.release_name ?? (job.taken_over ? (job.last_step?.release_name ?? null) : null);
}

/** The closest Release a search that took nothing saw: its last step's `missed.best`; null when none came close. */
export function closestRelease(job: Pick<JobSummary, "release_name" | "last_step">): BestMissed | null {
  const detail = job.last_step?.detail;
  return job.release_name == null && detail?.name === "missed" ? detail.missed.best : null;
}

/** "by Ada": who canceled the Download a Job ended on; "" when no one is named. */
export function canceledByLabel(job: Pick<JobSummary, "canceled">): string {
  const name = job.canceled?.by?.name;
  return name ? `by ${name}` : "";
}

/** "try 3": the send a succeeded Job placed, counting forgotten refusals; "" on its first. */
export function triesLabel(job: Pick<JobSummary, "state" | "refusals">): string {
  const refused = job.refusals.length;
  return job.state === "succeeded" && refused > 0 ? `try ${refused + 1}` : "";
}

/** A move that ended with the Title in its new Media path: its Event, or a Move to Job stored by an older build. */
export const MOVED_LABEL = "Moved";

/** Why Move to refuses, one word each; the served reason follows it. */
export const MOVE_REFUSED_LABEL: Record<MoveRefused, string> = {
  shadow: "Shadow",
  busy: "Busy",
  absent: "Not loaded",
  read_only: "Read-only",
  overlap: "Overlap",
  taken: "Taken",
  no_room: "No room",
  other_kind: "Other kind",
  shared_folder: "Shared folder",
  loose: "Loose",
  split: "Split",
  changed: "Changed",
};

/** The causes whose word alone does not say what is refused. */
const MOVE_REFUSED_WHY: Partial<Record<MoveRefused, string>> = { shadow: SHADOW_FILES };

/** Why a save or a move is refused: its constant's word, then the values behind it, or what the constant means where there are none. */
export function saveRefusalWords({ cause, reason }: { cause: string; reason: string }): { word?: string; says?: string } {
  const known = cause as MoveRefused;
  return { word: MOVE_REFUSED_LABEL[known], says: reason && reason !== cause ? reason : MOVE_REFUSED_WHY[known] };
}

/** The same on one line; a reason that names the word already is not led by it. */
export function saveRefusalLine(one: { cause: string; reason: string }): string {
  const { word, says } = saveRefusalWords(one);
  return word && says?.includes(word) ? says : [word, says].filter(Boolean).join(": ");
}

/** Why a Task is refused or failed: each `cause` or `cause: values` of the server's one line in words, any other reason as a stored error reads. */
export function taskRefusalWords(refused: string): string {
  const words = refused.split("; ").map((part) => {
    const [cause] = part.split(": ", 1);
    return cause in MOVE_REFUSED_LABEL ? saveRefusalLine({ cause, reason: part.slice(cause.length + 2) }) : part;
  });
  const said = words.join("; ");
  return said === refused ? shownError(refused) : said;
}

/** A Want's state as its Title reads it: a show that waits only for later episodes reads In Library (BEHAVIORS.md 1.6). */
export const titleWantState = (state: WantState, holds: boolean): WantState =>
  state === "may_return" || (state === "unreleased" && holds) ? "available" : state;

/**
 * A Title's one state, on its card and a show's page: trouble first, then a Download, then the
 * Want's state or what is held. A show that holds everything out reads In Library (BEHAVIORS.md 1.6).
 * Only a Library card says a Download's percent here: a Title's page shows it beside the state.
 */
export function titleState(
  summary: Pick<
    TitleSummary,
    | "title"
    | "parts_out"
    | "parts_available"
    | "parts_unreleased"
    | "want_state"
    | "look_up"
    | "downloads"
    | "upgrading"
    | "unchecked"
  >,
  on: "library" | "page" = "library",
): Said {
  const { parts_out: out, parts_available: available, parts_unreleased: unreleased } = summary;
  const downloading = downloadsLabel(summary.downloads, on === "library");
  // A matched show may list no Part yet.
  if (out === 0 && unreleased === 0 && summary.want_state == null) return STATES.skipped;
  // Client down comes before any Download's word, as in the Want's order.
  if (downloading && summary.want_state !== "client_down") {
    const worded = summary.downloads.find((d) => !d.stopping && downloadWord(d) === downloading);
    return { word: downloading, tone: worded && STATES[downloadState(worded)].tone };
  }
  if (summary.want_state === "not_matched" && summary.look_up) return lookUpState(summary.look_up);
  if (summary.want_state) return STATES[titleWantState(summary.want_state, available > 0)];
  if (out === 0) return STATES.unreleased;
  if (available >= out) {
    if (summary.upgrading) return { word: UPGRADING };
    return notWhole(summary) ?? STATES.available;
  }
  return STATES.missing;
}

/** A Want's state on its card: the word its tab on Wants has; while it downloads, with how far; not matched yet, by its last look-up. */
export function wantCardState(state: WantState, { downloads, look_up }: Pick<TitleSummary, "downloads" | "look_up">): Said {
  if (state === "not_matched" && look_up) return lookUpState(look_up);
  const word = state === "downloading" ? downloadsLabel(downloads) : undefined;
  return word ? { word } : STATES[state];
}

/** A Download as a page draws it: the client's figures, with the stream's age when it has one. */
export type DownloadShown = Omit<DownloadProgress, "part_ids" | "reported_at"> & { reported_at?: string } & Partial<Pick<DownloadSummary, "checking">>;

/** What `downloadWord` reads: a Download as `title_read`, `job_list` and `download_list` serve it. */
export type DownloadWordOf = Pick<DownloadProgress, "state" | "stopping" | "stuck"> & Partial<Pick<DownloadSummary, "moving" | "checking">>;

/** Complete, on its way into the Library. Only `download_list` lists others that are complete, so only it serves `moving`. */
export const isMoving = (d: Pick<DownloadWordOf, "state" | "moving">): boolean => d.state === "completed" && d.moving !== false;

/**
 * A Download's one state, the same on every page: Stopping, Checking, Queued, Not started, Stalled, Moving…, then its state, in the
 * Want's order (vocabulary.md, Download words). The client's own word (`message`) is never one.
 */
export function downloadState(d: DownloadWordOf): State {
  if (d.stopping) return "stopping";
  if (d.checking) return "checking";
  if (d.state === "queued") return "queued";
  if (d.stuck) return d.stuck.kind;
  return isMoving(d) ? "processing" : d.state;
}

export const downloadWord = (d: DownloadWordOf): string => STATES[downloadState(d)].word;

/** What the client says of a Download: a Stuck one's why, such as its Tracker's error, in
 * place of the client's bare word. `client` is its name. Null when it says nothing. */
export function clientSays(d: DownloadWordOf & Pick<DownloadProgress, "message">, client: string): string | null {
  const said = d.stuck?.reason ?? d.message;
  return said ? `${client}: ${said}` : null;
}

/** What leads to the client's settings while there is none: on Downloads, its Warning and the banner. */
export const CLIENT_SET_UP = "Set up";

/** The download client's state, for its Warning and setup's step, and for both Downloads pages when it gave no reason; one that answers has no word. */
export const CLIENT_STATE_WORDS: Record<Exclude<ClientState, "ready">, string> = {
  off: NO_CLIENT,
  down: "Not answering",
  refused: UNAUTHORIZED,
  error: "Error",
};

/** "Not started for 5 hrs", "Stalled for 3 days 2 hrs": how long a running Download has had no byte, no new one, or too few. */
export function stuckWords(stuck: Stuck, now: number): string {
  const seconds = Math.max(1, (now - new Date(stuck.since).getTime()) / 1000);
  return `${STATES[stuck.kind].word} for ${durationLabel(seconds)}`;
}

/** Where there is no room for an outage's or a fault's chain of causes; `ErrorBox` shows it in full. */
const ERROR_KIND_LABEL: Partial<Record<ErrorKind, string>> = {
  unavailable: "Unavailable",
  internal: "Error",
};

/** An operation's refusal as a page says it: its kind for an outage or a fault, else its message, capitalized. */
export function errorWords(error: OperationError): string {
  return ERROR_KIND_LABEL[error.kind] ?? capitalized(error.message);
}

export const percent = (fraction: number) => `${Math.floor(Math.min(1, Math.max(0, fraction)) * 100)}%`;

/**
 * A Download's down speed and seeders as every page shows them: speed while it reads Downloading, seeders
 * while the client still fetches it, stuck included. Null where not shown or not reported.
 */
export function downloadFigures(
  d: DownloadWordOf & Pick<DownloadProgress, "bytes_per_second" | "seeders">,
): { speed: number | null; seeders: number | null } {
  const fetching = !d.stopping && d.state === "downloading";
  const moving = downloadWord(d) === STATES.downloading.word;
  return { speed: moving ? d.bytes_per_second : null, seeders: fetching ? d.seeders : null };
}

/**
 * A Download's bar, as the client reported it; each figure the client did not give is left out. `lead` is what a
 * person watches: percent, down speed and time left while it moves, else `downloadWord`, a stuck one's with how
 * long. `rest` follows muted.
 */
export function downloadWords(d: DownloadShown, now: number, stated = false): { lead: string[]; rest: string[] } {
  const word = downloadWord(d);
  if (d.stopping) return { lead: [word], rest: [] };
  const downloading = d.state === "downloading";
  const { speed, seeders } = downloadFigures(d);
  const lead =
    word === STATES.downloading.word
      ? [
          percent(d.progress),
          speed != null ? speedWords("down", speed) : null,
          d.seconds_left != null ? `${durationLabel(Math.max(1, d.seconds_left))} left` : null,
        ]
      : d.stuck && downloading
        ? [stuckWords(d.stuck, now), d.progress > 0 ? percent(d.progress) : null]
        : [word];
  const rest = [
    downloading && d.upload_bytes_per_second != null ? speedWords("up", d.upload_bytes_per_second) : null,
    seeders != null ? countOf(seeders, "seeder") : null,
    downloading && d.leechers != null ? countOf(d.leechers, "leecher") : null,
    d.bytes && d.bytes_done != null ? `${sizeLabel(d.bytes_done)} of ${sizeLabel(d.bytes)}` : d.bytes ? sizeLabel(d.bytes) : null,
  ];
  const given = (word: string | null): word is string => !!word;
  return { lead: lead.filter(given).filter((part) => !stated || part !== word), rest: rest.filter(given) };
}

/** The Live read asks every 2 s (`live_progress::READ_EVERY`); older than this, the figures stopped moving. */
const STALE_AFTER_SECONDS = 5;

/** A stale report's age, "reported 6 secs ago", to the second for its first minute (never "just now"); null while fresh. */
export function reportAgeLabel(rfc3339: string, now: number): string | null {
  const seconds = Math.floor((now - new Date(rfc3339).getTime()) / 1000);
  if (seconds <= STALE_AFTER_SECONDS) return null;
  return `reported ${seconds < 60 ? `${timeAmount(seconds, "s")} ago` : momentLabel(rfc3339, now)}`;
}

/** How far several Downloads are together, weighted by size when the client gives every size. */
function downloadsFraction(downloads: DownloadProgress[]): number {
  if (downloads.length === 0) return 0;
  if (downloads.every((d) => d.bytes != null && d.bytes > 0)) {
    const total = downloads.reduce((sum, d) => sum + (d.bytes ?? 0), 0);
    return downloads.reduce((sum, d) => sum + d.progress * (d.bytes ?? 0), 0) / total;
  }
  return downloads.reduce((sum, d) => sum + d.progress, 0) / downloads.length;
}

/** One of these, on any Download, is what they read. */
const FIRST_DOWNLOAD_STATES = ["error", "stalled", "not_started", "paused"] satisfies State[];

/**
 * Several Downloads' one word, in the Want's order: Error, Stalled, Not started or Paused while one is, Queued
 * while every one not complete waits, Moving… or Stopping while every one is, else "Downloading 61%".
 */
export function downloadsLabel(served: DownloadProgress[], withPercent = true): string | undefined {
  if (served.length === 0) return undefined;
  const downloads = served.filter((d) => !d.stopping);
  if (downloads.length === 0) return STATES.stopping.word;
  const states = downloads.map(downloadState);
  const first = FIRST_DOWNLOAD_STATES.find((state) => states.includes(state));
  if (first) return STATES[first].word;
  if (states.every((state) => state === "processing")) return STATES.processing.word;
  if (states.every((state) => state === "queued" || state === "processing")) return STATES.queued.word;
  const { word } = STATES.downloading;
  return withPercent ? `${word} ${percent(downloadsFraction(downloads))}` : word;
}

/** A Job's Step in words, never its name; `null` hides it. An unknown Step reads as its Stage. */
export function stepWords(step: string, stage: Stage): string | null {
  return STEP_WORDS[step] ?? STATES[stage].word;
}

const STEP_WORDS: Record<string, string> = {
  processor: "Unpacked",
  indexers: "Searching",
  profile: "Choosing",
  "media file": "Choosing",
  choose: "Choosing",
  "download client": "Download",
  shadow: "Shadow",
  room: "Download",
  refuse: "Refused",
  replace: "Replaced",
  "finish first": "Finishing",
  verify: "Checked",
  matcher: "Recognized",
  "media path choice": "Media path",
  "placement script": "Media path",
  library: "Library",
  naming: "Named",
  guard: "Kept a file safe",
  placer: "Placed",
  "cross-seed": "Cross-seed",
  "needs help": "Needs help",
  cancel: "Stopped",
  "step aside": TAKEN_OVER_LABEL,
  engine: "Stopped",
};

/** A Level whose `remux_only` is on, where the Level is drawn. */
export const REMUX_ONLY_WORD = "Remux only";

/** A Level whose `prefer_hdr` is on, where the Level is drawn. */
export const PREFER_HDR_WORD = "Prefer HDR";
/** Tuner names for the engine settings it shows; the stored keys stay `engine.<key>`. */

/** What set the picked Release above the next best. */
const DECIDED_BY_WORDS: Record<Exclude<DecidedBy, "only">, string> = {
  level: "by level",
  language: "by language",
  score: "by score",
  size: "by size",
  revision: "by PROPER or REPACK",
  seeders: "by seeders",
  indexer: "by tracker priority",
  tie: "a tie",
};

/** Why the chosen Release won: "the only release that fits", or "best of 4 that fit, by score". A retired word an older build stored reads as stored. */
export function chosenWords({ acceptable, decided_by }: ChosenWhy): string {
  if (decided_by === "only") return "the only release that fits";
  return `best of ${acceptable} that fit, ${(DECIDED_BY_WORDS as Partial<Record<DecidedBy, string>>)[decided_by] ?? decided_by}`;
}

/** "alpha", "alpha and beta", "alpha, beta and gamma"; with `or`, "alpha, beta or gamma". */
export function listWords(items: readonly string[], last: "and" | "or" = "and"): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} ${last} ${items[items.length - 1]}`;
}

/** "Blu-ray 2160p remux": a Quality's source, resolution and modifier. */
export const qualityLead = (quality: Quality) => leadWords(quality) ?? "quality unknown";

/** A Release's quality as tags: `2160p`, `WEB-DL`, `DV`, `HDR10`, `upscaled`. */
export const qualityTags = (quality: Quality): string[] =>
  [
    quality.resolution,
    quality.source && (SOURCE_WORDS[quality.source] ?? quality.source),
    ...(quality.hdr ? HDR_SHORT[quality.hdr].split(" ") : []),
    quality.upscaled && "upscaled",
  ].filter((tag): tag is string => !!tag);

// Kept in step with `bowerbird_core::words::quality_lead` by quality-words.cases.json.
function leadWords(quality: Quality): string | undefined {
  const lead = [
    quality.source && (SOURCE_WORDS[quality.source] ?? quality.source),
    quality.resolution && (quality.interlaced ? quality.resolution.replace(/p$/, "i") : quality.resolution),
    quality.modifier,
  ].filter(Boolean);
  return lead.length ? lead.join(" ") : undefined;
}

/** A miss's served `lead` (`Missed::write_words`), Trackers by name where none answered. */
export function missedLead(missed: Missed, tracker: (id: string) => string): string {
  const noneAnswered = missed.releases === 0 && missed.asked === 0 && missed.unsearched.length > 0;
  return noneAnswered ? `Not searched: ${missed.unsearched.map(tracker).join(", ")}` : missed.lead;
}

/** "closest: WEB-DL 2160p, no Level for 2160p": the Release a miss came nearest to taking. */
export const closestWords = (best: BestMissed) => `closest: ${[qualityLead(best.quality), best.lacked].filter(Boolean).join(", ")}`;

/** Why a failed Job ended: a miss's lead, else its last step's reason. Its Steps show the rest of a miss. */
export function endedReason(step: StepResult, tracker: (id: string) => string): string {
  if (step.detail?.name !== "missed") return shownError(step.reason);
  // Nothing found is the Job's own word: the lead would say it twice.
  return step.detail.missed.outcome === "nothing_found" ? "" : missedLead(step.detail.missed, tracker);
}

/** A Compare row's word. */
export const COMPARE_OUTCOME_WORDS: Record<CompareOutcome, string> = {
  matched: "Matched",
  differed: "Differed",
};

/** The Preview dialog, before a save of the Tuner or one that starts work. */
export const PREVIEW_WORDS = {
  title: "Preview",
  calculating: "Calculating…",
  about: "about",
  searches: "Searches",
  replacements: "Replacements",
  unknown: "Left out: Never searched",
  nothing: "Nothing is searched or replaced.",
  no_tags: "No title's tags change",
  /** The switch of a change of many Titles. */
  start: "Start searches and replacements",
  searched: "searched",
};

/** Library search: its page and its line on the Tuner. */
/** A Tracker page says it of a site with no search, a library search of what it could not ask for. */
export const NOT_SEARCHED = "Not searched";

export const LIBRARY_SEARCH_WORDS = {
  title: "Library search",
  start: "Search library",
  cancel: "Cancel search",
  changed: "Tuner values changed",
  toSearch: (titles: number) => `${countOf(titles, "title")} to search`,
  active: "Library search is running",
  holds: "Cancel it to edit these values",
  done: "Library search is done",
  doneHolds: "Apply or cancel it to edit these values",
  notSearched: NOT_SEARCHED,
  /** Why the rest waits: a daily limit used up, no answer, or a pause a site asked for. */
  waitsFor: (trackers: string[], why: NotSearched) =>
    `${trackers.join(" and ")}${why === "quota_spent" ? `'s daily search limit is used up` : why === "unanswered" ? " not answering" : " asked for a pause"}`,
};

/** "Waiting until 00:00", the day named when it is not today. */
export function waitingUntilLabel(until: string, now: number): string {
  const date = new Date(until);
  const today = date.toDateString() === new Date(now).toDateString();
  return `${STATES.rate_limited.word} until ${today ? clock(date) : dayTimeLabel(until, now)}`;
}

/** "about 12 mins left", at the pace so far; undefined before the first is done. */
export function timeLeftLabel(startedAt: string | null, done: number, of: number, now: number): string | undefined {
  if (!startedAt || done === 0 || done >= of) return undefined;
  const each = Math.max(0, now - new Date(startedAt).getTime()) / 1000 / done;
  return `about ${durationLabel(Math.max(60, each * (of - done)))} left`;
}

/** The mode, where a page says it is on. */
export const SHADOW = "Shadow";

/** The two ways out of setup in Shadow. */
export const SWITCH_TO_ACTIVE = "Switch to active";
export const CONTINUE_IN_SHADOW = "Continue in shadow";
/** What covers the window on the way to the Library: a switch, or setup's end. */
export const SWITCHING_TO_ACTIVE = "Switching to active 🎉";
export const SETUP_COMPLETE = "Setup complete 🎉";

/** Why their side chose nothing, `app` being Sonarr or Radarr. */
export const THEIR_NOTHING_WORDS: Record<TheirNothing, (app: string) => string> = {
  met: (app) => `Your file meets ${app}'s cutoff`,
  not_met: (app) => `Your file below ${app}'s cutoff`,
  no_file: (app) => `No file in ${app}`,
  not_read: (app) => `File in ${app} not read`,
  not_connected: (app) => `${app} not connected`,
};

/** What found their grab. */
export const GRABBED_FROM_WORDS: Record<GrabbedFrom, string> = {
  feed: "By feed",
  search: "By search",
  pick: "Picked by hand",
  push: "Sent by another app",
};

/** A cell that chose nothing. */
export const NOTHING = "Nothing";
/** One that still looks for a better file. */
export const NOTHING_YET = "Nothing yet";
/** One whose choice has no score. */
export const NOT_SCORED = "Not scored";

/** Why on a Compare row, `app` being Sonarr or Radarr. */
export const COMPARE_WHY = {
  onlyBowerbird: "Only Bowerbird chose",
  notBetter: "Not better than your file",
  notInBowerbird: "Not in Bowerbird",
  notWanted: "Not looking for it",
  notMatched: "Looking up",
  notListed: "Episode not known yet",
  choosing: STATES.choosing.word,
  lost: "Lost to a better release",
  neverSaw: (app: string) => `Never saw ${app}'s release`,
  ruledOut: (app: string) => `${app}'s release ruled out`,
  refused: "Refused",
  notKept: "Reason not kept",
  noProfile: "No profile",
  sizeUnknown: "Size unknown",
  otherPart: (named: string) => `Another episode in its name: ${named}`,
};

/** What set Bowerbird's score above theirs, or below: the one point the two differ in most. */
export function gapWords(point: Point | undefined, higher: boolean, has: boolean, target?: Target | null): string {
  switch (point) {
    case "on_target":
      return [`Size ${higher ? "closer to" : "further from"} target`, target && rateWords(target.rate)].filter(Boolean).join(" ");
    case "level":
      return higher ? COMPARISON_WORDS.level_up : COMPARISON_WORDS.level_down;
    case "language":
      return higher ? COMPARISON_WORDS.language_up : COMPARISON_WORDS.language_down;
    case "tracker":
      return `${higher ? "Higher" : "Lower"} tracker priority`;
    case "hdr":
      return has ? "HDR" : "No HDR";
    case "dolby_vision":
      return has ? HDR_WORDS.dolby_vision : `No ${HDR_WORDS.dolby_vision}`;
    case "hdr10_plus":
      return has ? "HDR10+" : "No HDR10+";
    case "upscaled":
      return has ? "Upscaled" : "Not upscaled";
    case "recorded_from_tv":
      return has ? "TV recording" : "Not a TV recording";
    default:
      return higher ? COMPARISON_WORDS.score_up : "Lower score";
  }
}

const RATE = String.raw`([\d.]+ ?[KMGT]?B\/h)`;

/** Why a Release is ruled out, from the end of the server's line. The first that fits is taken. */
const RULED_OUT_WORDS: [RegExp, (...found: string[]) => string][] = [
  [new RegExp(`${RATE}, max ${RATE}(, running time assumed)?$`), (size, max, assumed = "") => `Too big for its level: ${size}, max ${max}${assumed}`],
  [new RegExp(`${RATE}, min ${RATE}(, running time assumed)?$`), (size, min, assumed = "") => `Too small for its level: ${size}, min ${min}${assumed}`],
  [/no level for (\S+)$/, (resolution) => `Outside the profile: no level for ${resolution}`],
  [/of unknown resolution, which no level takes$/, () => "Outside the profile: resolution unknown"],
  [/not a remux, and (\S+) is remux only$/, (resolution) => `Outside the profile: only a remux at ${resolution}`],
  [/of unknown size, and .+ has a size range$/, () => COMPARE_WHY.sizeUnknown],
  [/\ba (\S+): always refused$/, (source) => `${capitalized(source)}: always refused`],
  [/^year (\d+), not (.+)$/, (named, year) => `Other title: year ${named}, not ${year}`],
  [/^names "(.*?)", not ".*"$/, (named) => `Other title: named "${named}"`],
  [/^(tmdb|tvdb|imdb) id \S+, not \S+$/, (source) => `Other title: another ${source === "imdb" ? "IMDb" : METADATA_SOURCE_LABEL[source as MetadataSourceName]} id`],
  [/^id agrees, name is none of the title's$/, () => "Other title: right id, another name"],
  [/^alternative title, no year in name$/, () => "Other title: alternative name with no year"],
  [/^fits (\d+ (?:films|shows)) of this name$/, (titles) => `Same name: fits ${titles}`],
  [/^(?:0 seeders|too few seeders|with no seeders)$/, () => "No seeders"],
  [/^(.+) audio, not in languages$/, (languages) => `${languages} audio`],
  [/^hardcoded subtitles/, () => "Hardcoded subs"],
  [/^extras, names no episode$/, () => "Extras"],
  [/^disc image/, () => "Disc image"],
  [/^does not hold (.+)$/, (named) => `Other episodes: no ${named}`],
  [/^holds none of the job's \d+ parts$/, () => "Other episodes: none of the wanted ones"],
  [/^names no episode$/, () => "Other episodes: none in its name"],
  [/^names no part: no aired season has it$/, () => "Other episodes: none that aired"],
  [/^part of a season, without naming which episodes$/, () => "Other episodes: part of a season, episodes not named"],
  [/^(?:also )?holds (.+), left out by hand$/, (named) => `Left out: ${named}`],
  [/^(?:also )?holds (.+), which is skipped$/, (named) => `Other episodes: also holds ${named}, left out`],
  [/^(?:also )?holds (.+), which is unreleased$/, (named) => `Other episodes: also holds ${named}, not out yet`],
  [/^(?:also )?holds (.+), which is /, (named) => `Other episodes: also holds ${named}, in another job`],
  [/^a full season, and only (.+) is missing: /, (named) => `Episode missing: ${named}`],
  [/^a full season that would only bring (.+): its own /, (named) => `Better for one episode: ${named}`],
  [/^only (.+) are missing, one per season: /, (named) => `Episodes missing: ${named}, one per season`],
  [/^a pack that would only bring (.+), one per season: /, (named) => `Better for one episode per season: ${named}`],
  [/^a pack of several seasons, and a narrower release /, () => "Smaller pack fits"],
  [/^a pack of several seasons that would only bring /, () => "Smaller pack fits: each season searched first"],
  [/^nothing it holds is wanted$/, () => "Nothing in it wanted"],
  [/^Tracker not used for it$/, () => "Tracker not used for this title"],
  [/^Source did not list it$/, () => "Episode not known then"],
];

/** Why Bowerbird ruled their Release out, from a served or stored line: "Other title: year 2025, not 2026". A line it does not know stays. */
export function ruledOutWords(line: string): string {
  const before = /^refused before: (.+)$/.exec(line)?.[1];
  if (before) {
    const words = reasonWords(before);
    // A constant's words start with a capital, and stand mid-sentence here.
    const why = /^[a-z_]+(?: · |$)/.test(before) ? words.charAt(0).toLowerCase() + words.slice(1) : words;
    return `${COMPARE_WHY.refused}: ${why}`;
  }
  const spaced = spacedSizes(line);
  const turned = /^turned down: (.+)$/.exec(spaced)?.[1];
  // Two Rules at once stand apart by "; ", which a quoted name may hold too.
  const reasons = turned?.split(/; (?=(?:[^"]*"[^"]*")*[^"]*$)/) ?? [spaced];
  return reasons
    .map((reason) => {
      for (const [pattern, words] of RULED_OUT_WORDS) {
        const found = pattern.exec(reason);
        if (found) return words(...found.slice(1));
      }
      return capitalized(reasonWords(reason));
    })
    .join(" · ");
}

/** What a line of theirs records; a grab needs no word. */
export const RECORD_KIND_WORDS: Record<Exclude<RecordKind, "grabbed">, string> = {
  imported: IMPORTED_LABEL,
  failed: "Download failed",
  deleted: "File deleted",
};
