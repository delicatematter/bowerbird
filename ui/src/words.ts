// What a person reads: film, show, season, episode, never Title or Part.
import type {
  When,
  ClientState,
  ConfigAction,
  DecidedBy,
  DownloadProgress,
  DownloadState,
  Feed,
  HoldWhy,
  JobState,
  JobSummary,
  Kind,
  LevelSummary,
  ListedIndexer,
  MetadataSourceName,
  Missed,
  Part,
  PartGroup,
  PartState,
  ShowStatus,
  PlacementMethod,
  ProfileSummary,
  Quality,
  Revision,
  TitleFile,
  TitleSeason,
  TitleSummary,
  RuledOut,
  Scope,
  PartNumber,
  Stage,
  StepResult,
  Unchecked,
  Unmatchable,
  WantProgress,
  WantState,
  WarningAnswer,
  WarningKind,
} from "./types";

export const KIND_LABEL: Record<Kind, string> = {
  film: "Film",
  show: "Show",
  daily_show: "Daily show",
  anime: "Anime",
};

/** A Library tab's word for a Tag `title_list` serves in `holds`. */
export const holdsLabel = (tag: string) =>
  tag === "film" ? "Films" : tag === "show" ? "Shows" : tag.charAt(0).toUpperCase() + tag.slice(1).replace(/-/g, " ");

export const isShow = (kind: Kind) => kind !== "film";

export const PART_STATE_LABEL: Record<PartState, string> = {
  unreleased: "Not out yet",
  missing: "Missing",
  searching: "Searching",
  downloading: "Downloading",
  processing: "Processing",
  available: "In library",
  needs_help: "Needs help",
  skipped: "Not wanted",
};

/** A Part not wanted because its file went, while its `file_gone` Warning is open. */
export const GONE_LABEL = "Gone";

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

/** "1 episode", "4 releases": every count says what it counts. */
export const countOf = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** "1 needs help", "3 need help": Parts in `needs_help`. */
export const helpLabel = (n: number) => `${n} ${n === 1 ? "needs" : "need"} help`;

/** A Want's one word; the server's `state` decides which, in this order. */
export const WANT_STATE_LABEL: Record<WantState, string> = {
  needs_pick: "Needs a pick",
  not_matched: "Not matched",
  needs_help: "Needs help",
  downloading: "Downloading",
  queued: "Queued",
  processing: "Processing",
  read_only: "Read-only",
  choosing: "Choosing",
  searching: "Searching",
  missing: "Missing",
  unreleased: "Not out yet",
  available: "In library",
};

/** A show's Parts by state after the one in the Library, the same words in lower case. */
const COUNTED: [keyof WantProgress, string][] = [
  ["needs_help", ""],
  ["downloading", "downloading"],
  ["queued", "queued"],
  ["processing", "processing"],
  ["choosing", "choosing"],
  ["searching", "searching"],
  ["missing", "missing"],
  ["unreleased", "not out yet"],
];

/**
 * "23 of 27 wanted episodes in library · 4 not out yet", the same on every page. `parts` is
 * the base `unit` names: a Want's Parts out or not, a season's episodes, a show's aired ones.
 * An empty `unit` leaves the count bare, beside a label that names it.
 */
export function countsWords(
  progress: Partial<WantProgress> & { parts: number; available: number },
  unit = "wanted episode",
): string {
  const total = unit ? countOf(progress.parts, unit) : progress.parts;
  return [`${progress.available} of ${total} in library`, ...restWords(progress)].join(" · ");
}

function restWords(progress: Partial<WantProgress>): string[] {
  return COUNTED.flatMap(([field, word]) => {
    const n = progress[field] ?? 0;
    if (n === 0) return [];
    return [field === "needs_help" ? helpLabel(n) : `${n} ${word}`];
  });
}

/** What `countsWords` lists after held of out, from the server's counts. */
export function restOf(counts: RestCounts) {
  return {
    missing: counts.parts_missing,
    needs_help: counts.parts_needs_help,
    processing: counts.parts_processing,
    unreleased: counts.parts_unreleased,
  };
}

type RestCounts = Pick<PartGroup, "parts_missing" | "parts_needs_help" | "parts_processing" | "parts_unreleased">;

/** A season's head: held and out counted apart while some episodes have not aired. */
export function seasonWords(
  group: RestCounts & Pick<TitleSeason, "parts_available" | "parts_out_all" | "parts_total" | "parts_total_out">,
): string {
  const out = group.parts_out_all;
  const total = group.parts_total;
  // Not `parts_out_all`: that leaves out skipped specials even once they have aired.
  const aired = group.parts_total_out;
  if (out === 0) return group.parts_unreleased > 0 ? `${group.parts_unreleased} not out yet` : countOf(total, "episode");
  if (aired >= total) return countsWords({ ...restOf(group), available: group.parts_available, parts: out }, "episode");
  // "of 20 out" already says what is not out yet.
  const rest = restWords({ ...restOf(group), unreleased: 0 });
  return [`${group.parts_available} in library`, `${aired} of ${total} out`, ...rest].join(" · ");
}

/** A Part's word: Queued while its Download waits in the client's queue. */
export function partWord(state: PartState, download?: Pick<DownloadProgress, "state">): string {
  if (state === "downloading" && download?.state === "queued") return DOWNLOAD_STATE_LABEL.queued;
  return PART_STATE_LABEL[state];
}

/** An episode row's second column while it downloads: the client's percent once it has reported any. */
export function inClientWords(download: Pick<DownloadProgress, "progress">): string | null {
  return download.progress > 0 ? percent(download.progress) : null;
}

export function tone(state: PartState | WantState): string {
  switch (state) {
    case "available":
      return "done";
    case "searching":
    case "choosing":
    case "downloading":
    case "queued":
    case "processing":
      return "busy";
    case "needs_help":
    case "needs_pick":
    case "read_only":
      return "trouble";
    case "skipped":
      return "off";
    default:
      return "wait";
  }
}

// As `bowerbird_core::words` writes them in reasons, so a page and a reason agree.
const SOURCE_WORDS: Record<string, string> = {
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

const CODEC_WORDS: Record<string, string> = {
  xvid: "XviD",
  divx: "DivX",
  mpeg2: "MPEG-2",
  vc1: "VC-1",
  h264: "H.264",
  h265: "HEVC",
  h266: "VVC",
  av1: "AV1",
};

const HDR_WORDS: Record<string, string> = {
  hdr10: "HDR10",
  hdr10_plus: "HDR10+",
  dolby_vision: "Dolby Vision",
  hlg: "HLG",
};

const AUDIO_WORDS: Record<string, string> = {
  aac: "AAC",
  ac3: "AC-3",
  eac3: "E-AC-3",
  dts: "DTS",
  dts_hd: "DTS-HD",
  dts_x: "DTS:X",
  truehd: "TrueHD",
  flac: "FLAC",
  opus: "Opus",
  mp3: "MP3",
};

/** "Blu-ray 2160p remux, HEVC, HDR10, TrueHD, 65.8 GB": the one way a quality is written. */
export function qualityLabel(quality: Quality): string {
  // A scanned file's Quality comes from its name; only its resolution may come from its headers.
  const words = [
    leadWords(quality) ?? "Quality unknown",
    quality.codec && (CODEC_WORDS[quality.codec] ?? quality.codec),
    quality.hdr && (HDR_WORDS[quality.hdr] ?? quality.hdr),
    quality.audio && (AUDIO_WORDS[quality.audio] ?? quality.audio),
    quality.size != null ? sizeLabel(quality.size) : undefined,
  ].filter(Boolean);
  return words.join(", ");
}

const UNITS: [number, string][] = [
  [1e9, "GB"],
  [1e6, "MB"],
  [1e3, "KB"],
];

/** Decimal, as disks are sold: "65.8 GB" from 1 GB up, "658.2 MB" below. */
export function sizeLabel(bytes: number, unitOf: number = bytes): string {
  const unit = UNITS.find(([scale]) => unitOf >= scale);
  // A no-break space: a size never splits from its unit.
  return unit ? `${(bytes / unit[0]).toFixed(1)}\u00a0${unit[1]}` : `${bytes}\u00a0B`;
}

export function fileLabel(file: TitleFile): string {
  return qualityLabel({ ...file.quality, size: file.bytes });
}

/** "Proper" or "Repack" for a redone release; nothing for a first one. */
export function revisionWord(revision: Revision): string | undefined {
  if (revision.version <= 1) return undefined;
  return revision.repack ? "Repack" : "Proper";
}

/** "131 min". */
export const minutesLabel = (minutes: number) => `${minutes}\u00a0min`;

/** What the file's headers say, each absent until a scan or Verify read it. */
export function headerLabels(file: TitleFile): { runtime?: string; picture?: string; bitrate?: string } {
  const seconds = file.running_seconds;
  return {
    runtime: seconds ? minutesLabel(Math.round(seconds / 60)) : undefined,
    picture: file.width && file.height ? `${file.width}\u00d7${file.height}` : undefined,
    // Overall: the whole file's bytes over its length, audio and subtitles included.
    bitrate: seconds ? `${((file.bytes * 8) / seconds / 1e6).toFixed(1)}\u00a0Mb/s` : undefined,
  };
}

/** "MKV": the file's extension. */
export function containerLabel(path: string): string | undefined {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toUpperCase() : undefined;
}

/**
 * A held file as its Title's Profile judges it (`title_get`): Upgrade while a better one is searched
 * for, Top at the Profile's best, Never when it meets no Level, which is never replaced. None
 * without a Profile: the Profile select says never upgrade.
 */
export function upgradeWord(file: TitleFile, profiled: boolean): { word: string; tone: string } | undefined {
  if (!profiled) return undefined;
  if (file.wants_better) return { word: "Upgrade", tone: "wait" };
  if (file.level != null) return { word: "Top", tone: "done" };
  return { word: "Never", tone: "off" };
}

export const pad = (n: number) => String(n).padStart(2, "0");

export function episodeCode(season?: number | null, number?: number | null): string {
  if (season == null || number == null) return "";
  return `S${pad(season)}E${pad(number)}`;
}

export function seasonLabel(season?: number | null): string {
  if (season == null) return "";
  return season === 0 ? "Specials" : `Season ${season}`;
}

/** "Seasons 1–40, 42–51, Specials": runs of numbers, Specials last. */
export function seasonsLabel(seasons: number[]): string {
  const runs: { first: number; last: number }[] = [];
  for (const season of [...seasons].filter((s) => s !== 0).sort((a, b) => a - b)) {
    const run = runs[runs.length - 1];
    if (run && run.last + 1 === season) run.last = season;
    else runs.push({ first: season, last: season });
  }
  const numbered = runs.map((run) => (run.last > run.first ? `${run.first}–${run.last}` : `${run.first}`)).join(", ");
  const several = runs.length > 1 || runs.some((run) => run.last > run.first);
  return [numbered && `${several ? "Seasons" : "Season"} ${numbered}`, seasons.includes(0) && "Specials"]
    .filter(Boolean)
    .join(", ");
}

export const SHOW_STATUS_LABEL: Record<ShowStatus, string> = {
  continuing: "Continuing",
  ended: "Ended",
};

export function scopeLabel(scope: Scope, kind: Kind): string {
  if (!isShow(kind)) return "";
  const future = scope.future ? ", and new episodes" : "";
  if (scope.selection === "all") return `Every episode${future}`;
  const { seasons, parts } = scope.selection;
  const pieces = [
    ...seasons.map((s) => seasonLabel(s)),
    ...parts.map((p) => episodeCode(p.season, p.number)),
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

/** "11 Dec 2026, 14:05", local time. */
export function timeLabel(rfc3339: string): string {
  const date = new Date(rfc3339);
  if (Number.isNaN(date.getTime())) return rfc3339;
  return `${dateLabel(rfc3339)}, ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** "every 15 minutes", "every 1 day". */
export function whenLabel(when: When): string {
  return `every ${when.every} ${when.every === 1 ? when.unit.slice(0, -1) : when.unit}`;
}

/** "just now", "40 s ago", "5 min ago", "3 h ago"; older reads as `timeLabel`. */
export function agoLabel(rfc3339: string, now: number): string {
  const then = new Date(rfc3339).getTime();
  if (Number.isNaN(then)) return rfc3339;
  const seconds = Math.max(0, Math.floor((now - then) / 1000));
  if (seconds < 10) return "just now";
  if (seconds < 60) return `${seconds} s ago`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} h ago`;
  return timeLabel(rfc3339);
}

/** "17:33" today, else "13 Dec 16:31": a time soon, in a table cell. */
export function shortTimeLabel(rfc3339: string, now: number): string {
  const date = new Date(rfc3339);
  if (Number.isNaN(date.getTime())) return rfc3339;
  const clock = `${pad(date.getHours())}:${pad(date.getMinutes())}`;
  return date.toDateString() === new Date(now).toDateString()
    ? clock
    : `${date.getDate()} ${MONTHS[date.getMonth()]} ${clock}`;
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
  disc_folder: "Disc folder",
  extra_video: "Second video",
  no_episode: "No episode number",
  no_show_folder: "Outside a show folder",
  not_utf8: "Name not UTF-8",
  unreadable: "Unreadable",
  auto_adopt_off: "New, not taken in",
  removed: "Title removed",
};

/** "3 new, 120 known, 2 not recognised": what one Media path's scan found. */
export function scanWords(scan: { adopted: number; known: number; unmatched: number; gone: number }): string {
  const words = [`${scan.adopted} new`, `${scan.known} known`, `${scan.unmatched} not recognised`];
  if (scan.gone > 0) words.push(`${scan.gone} gone from disk`);
  return words.join(", ");
}

export const PLACEMENT_METHOD_WORDS: Record<PlacementMethod, string> = {
  block_share: "block share, no extra space",
  reflink: "reflink, no extra space",
  hardlink: "hard link, no extra space",
  copy: "copy, full size",
};

/** The vocabulary's names, plural. */
export const CONFIG_KIND_LABEL: Record<string, string> = {
  indexer: "Indexers",
  indexer_script: "Indexer scripts",
  profile: "Profiles",
  library: "Library",
  jellyfin_sink: "Jellyfin sinks",
  webhook_sink: "Webhook sinks",
};

/** One Config item of a kind: "the Jellyfin server jellyfin". */
const CONFIG_KIND_ONE: Record<string, string> = {
  indexer: "indexer",
  profile: "Profile",
  library: "Library",
  jellyfin_sink: "Jellyfin server",
  webhook_sink: "outgoing webhook",
};

export const configKindOne = (kind: string) => CONFIG_KIND_ONE[kind] ?? kind.replaceAll("_", " ");

/** An id equal to its kind (`library`) reads as the kind alone: "Library". */
export const configItemWords = (kind: string, id: string) => {
  const one = configKindOne(kind);
  return id === kind ? one : `${one} ${id}`;
};

export const CONFIG_ACTION_LABEL: Record<ConfigAction, string> = {
  create: "added",
  update: "changed",
  delete: "removed",
};

export const UNCHECKED_LABEL: Record<Unchecked, string> = {
  disc: "Disc image",
  container: "Unreadable format",
};

/** "12.5", "28": a GB-per-hour figure without a needless ".0". */
const gb = (n: number) => String(Number(n.toFixed(1)));

/**
 * "2160p 11 to 28 GB/h, target 16"; for a running time, sizes: "2160p 10 to 113 GB, target
 * 23 GB". "largest on offer" for a Level that takes the largest.
 */
export function levelWords(level: LevelSummary, minutes?: number | null): string {
  const resolution = level.resolution === "any" ? "" : `${level.resolution} `;
  const { largest, min_gb, max_gb, target_gb } = level.two_hours;
  if (largest) return `${resolution}largest on offer`;
  // The server's two hours' worth, defaults filled in, scaled.
  const scale = minutes ? minutes / 120 : 1 / 2;
  // A file's size reads whole from 10 GB.
  const at = (n: number) => (minutes && n * scale >= 10 ? Math.round(n * scale) : n * scale);
  const unit = minutes ? " GB" : "";
  const range = gbRange(min_gb == null ? null : at(min_gb), max_gb == null ? null : at(max_gb), unit || " GB/h");
  const target = target_gb == null ? "" : `, target ${gb(at(target_gb))}${unit}`;
  return `${resolution}${range}${target}`;
}

/** A Profile's Levels, best first, on one line; in GB for a film's `minutes` when known. */
export function profileWords(profile: ProfileSummary, minutes?: number | null): string {
  return profile.levels.map((level) => levelWords(level, minutes)).join(" · ");
}

/** "10 to 30 GB", "from 10 GB", "up to 30 GB", or "any size". */
export function gbRange(min: number | null, max: number | null, unit: string): string {
  if (min != null && max != null && min > 0) return `${gb(min)} to ${gb(max)}${unit}`;
  if (min != null && min > 0) return `from ${gb(min)}${unit}`;
  if (max != null) return `up to ${gb(max)}${unit}`;
  return "any size";
}

/** "30 minutes", "1 hour", "6 hours". */
export function hoursWords(hours: number): string {
  if (hours < 1) return `${Math.round(hours * 60)} minutes`;
  return `${hours} ${hours === 1 ? "hour" : "hours"}`;
}

/** A Warning's kind as its pill, beside the subject it names (Title, source, Indexer, Media path). */
export const WARNING_KIND_LABEL: Record<WarningKind, string> = {
  still_wanted: "Still wanted?",
  file_gone: "File gone",
  videos_beside: "Videos beside",
  scan_refused: "Scan refused",
  metadata_unavailable: "Not answering",
  parts_unlisted: "Unlisted",
  indexer_failing: "Failing",
  read_only: "Read-only",
  client_unavailable: "Not answering",
};

/** Who an Event Bowerbird caused itself is by (vocabulary.md, Caller). */
export const BOWERBIRD = "Bowerbird";

export type IndexerState = "off" | "sign_in_held" | "paused" | "failing" | "down" | "signed_in" | "ready";

export const INDEXER_STATE_WORDS: Record<IndexerState, string> = {
  off: "Off",
  sign_in_held: "Sign-in held",
  paused: "Paused",
  failing: "Failing",
  down: "Down",
  signed_in: "Signed in",
  ready: "Ready",
};

/**
 * Off when `indexer_list` lacks it (not saved, or Config ignores it); else the first that holds: a Sign-in hold,
 * the Rate limit refusing calls, the Feed's failing cause or failed last poll, a Site session.
 */
export function indexerState(listed: ListedIndexer | undefined, feed: Feed | undefined): IndexerState {
  if (!listed) return "off";
  if (listed.sign_in_hold) return "sign_in_held";
  if (listed.refused_until) return "paused";
  if (feed?.failing) return "failing";
  if (feed?.polled_at && feed.error) return "down";
  return listed.signed_in ? "signed_in" : "ready";
}

/** Bowerbird calls it: off, sign_in_held and paused it does not. */
export const indexerOn = (state: IndexerState) => !["off", "sign_in_held", "paused"].includes(state);

export const HOLD_WHY_WORDS: Record<HoldWhy, string> = {
  refused: "Refused",
  unanswered: "No answer",
};

export const METADATA_SOURCE_LABEL: Record<MetadataSourceName, string> = {
  tmdb: "TMDB",
  skyhook: "Skyhook",
  radarr_metadata: "Radarr's metadata service",
};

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
  return kind === "videos_beside" || kind === "parts_unlisted" ? "Keep them" : WARNING_ANSWER_LABEL.keep;
}

/** How a Job ended (vocabulary.md, Job outcome words). */
export const JOB_STATE_LABEL: Record<Exclude<JobState, "running">, string> = {
  succeeded: WANT_STATE_LABEL.available,
  failed: "Failed",
  cancelled: "Cancelled",
};

/** A Job's one word and its tone: a running one's Stage, an ended one's outcome. */
export function jobWord(
  job: Pick<JobSummary, "state" | "stage"> & Partial<Pick<JobSummary, "needs_help">>,
  queued: boolean,
): { word: string; tone: string } {
  if (job.state === "running") {
    if (queued) return { word: DOWNLOAD_STATE_LABEL.queued, tone: "wait" };
    return { word: STAGE_LABEL[job.stage], tone: "busy" };
  }
  if (job.state === "failed") {
    if (job.needs_help) return { word: WANT_STATE_LABEL.needs_help, tone: tone("needs_help") };
    return { word: JOB_STATE_LABEL.failed, tone: tone("missing") };
  }
  if (job.state === "succeeded") return { word: JOB_STATE_LABEL.succeeded, tone: "done" };
  return { word: JOB_STATE_LABEL[job.state], tone: "off" };
}

/** A running Job's word: its Stage in the Want's words. Placing is processing to a person. */
export const STAGE_LABEL: Record<Stage, string> = {
  search: "Searching",
  decide: "Choosing",
  fetch: "Downloading",
  process: "Processing",
  place: "Processing",
};

export const DOWNLOAD_STATE_LABEL: Record<DownloadState, string> = {
  queued: "Queued",
  downloading: "Downloading",
  paused: "Paused in the download client",
  failed: "Failed in the download client",
  completed: "Downloaded",
};

/**
 * A Title's one state, on its card and a show's page: trouble first, then a Download, then the
 * Want's state or what is held.
 */
export function titleState(
  summary: Pick<
    TitleSummary,
    "title" | "parts_out" | "parts_available" | "parts_unreleased" | "parts_needs_help" | "want_state" | "downloads" | "upgrading"
  >,
): { word: string; tone: string } {
  const { title, parts_out: out, parts_available: available, parts_unreleased: unreleased } = summary;
  const downloading = downloadsLabel(summary.downloads);
  if (out === 0 && unreleased === 0) {
    // A Want without Parts is not matched yet; the metadata source adds them.
    return summary.want_state != null ? { word: "Not matched", tone: "wait" } : { word: "Not wanted", tone: "off" };
  }
  if (summary.parts_needs_help > 0 && title.kind === "film") {
    return { word: PART_STATE_LABEL.needs_help, tone: tone("needs_help") };
  }
  if (downloading) return { word: downloading, tone: "busy" };
  if (title.kind !== "film" && summary.want_state) {
    return { word: WANT_STATE_LABEL[summary.want_state], tone: tone(summary.want_state) };
  }
  if (out === 0) return { word: PART_STATE_LABEL.unreleased, tone: tone("unreleased") };
  if (available >= out) {
    return summary.upgrading ? { word: UPGRADING, tone: "busy" } : { word: PART_STATE_LABEL.available, tone: tone("available") };
  }
  return { word: PART_STATE_LABEL.missing, tone: tone("missing") };
}

/** One word each, where the download client is already the context. */
export const DOWNLOAD_WORDS = {
  ...DOWNLOAD_STATE_LABEL,
  paused: "Paused",
  failed: "Failed",
  seeding: "Seeding",
} satisfies Record<DownloadState | "seeding", string>;

export const CLIENT_STATE_WORDS: Record<ClientState, string> = {
  ready: "Ready",
  down: "Down",
  off: "Off",
};

/** "45 s", "3 min", "1 h 05 min". */
export function durationLabel(seconds: number): string {
  if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${pad(minutes % 60)} min`;
}

export const percent = (fraction: number) => `${Math.floor(Math.min(1, Math.max(0, fraction)) * 100)}%`;

/**
 * A Download's bar, as the client reported it; each figure the client did not give is left out. `lead` is what a
 * person watches: percent, down speed, time left, or the state when not downloading, then the client's word.
 * `rest` follows muted.
 */
export function downloadWords(d: DownloadProgress): { lead: string[]; rest: string[] } {
  const downloading = d.state === "downloading";
  const lead = [
    downloading ? percent(d.progress) : DOWNLOAD_STATE_LABEL[d.state],
    downloading && d.bytes_per_second != null ? `↓ ${sizeLabel(d.bytes_per_second)}/s` : null,
    downloading && d.seconds_left != null ? `${durationLabel(d.seconds_left)} left` : null,
    d.message,
  ];
  const rest = [
    downloading && d.upload_bytes_per_second != null ? `↑ ${sizeLabel(d.upload_bytes_per_second)}/s` : null,
    downloading && d.seeders != null ? countOf(d.seeders, "seeder") : null,
    downloading && d.leechers != null ? countOf(d.leechers, "leecher") : null,
    d.bytes && d.bytes_done != null ? `${sizeLabel(d.bytes_done, d.bytes)} of ${sizeLabel(d.bytes)}` : d.bytes ? sizeLabel(d.bytes) : null,
  ];
  const given = (word: string | null): word is string => !!word;
  return { lead: lead.filter(given), rest: rest.filter(given) };
}

/** The Live read asks every 2 s (`live_progress::READ_EVERY`); older than this, the figures stopped moving. */
const STALE_AFTER_SECONDS = 5;

/** A stale report's age, to the second for its first minute, then as `agoLabel`; null while fresh. */
export function reportAgeLabel(rfc3339: string, now: number): string | null {
  const seconds = Math.floor((now - new Date(rfc3339).getTime()) / 1000);
  if (seconds <= STALE_AFTER_SECONDS) return null;
  return seconds < 60 ? `${seconds} s ago` : agoLabel(rfc3339, now);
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

/** "Downloading 61%", or "Queued" while every one waits in the client's queue. */
export function downloadsLabel(downloads: DownloadProgress[]): string | undefined {
  if (downloads.length === 0) return undefined;
  if (downloads.every((d) => d.state === "queued")) return DOWNLOAD_STATE_LABEL.queued;
  return `${DOWNLOAD_STATE_LABEL.downloading} ${percent(downloadsFraction(downloads))}`;
}

/** A Job's Step in words, never its name; `null` hides it. An unknown Step reads as its Stage. */
export function stepWords(step: string, stage: Stage): string | null {
  return STEP_WORDS[step] ?? STAGE_LABEL[stage];
}

const STEP_WORDS: Record<string, string> = {
  processor: "Unpacked",
  indexers: "Searching",
  profile: "Choosing",
  "media file": "Choosing",
  choose: "Choosing",
  "download client": "Download",
  refuse: "Refused",
  workspace: "Unpacking",
  verify: "Checked",
  matcher: "Recognised",
  "media path choice": "Media path",
  "placement script": "Media path",
  library: "Library",
  naming: "Named",
  guard: "Kept a file safe",
  placer: "Placed",
  "needs help": "Needs help",
  "by hand": "Asked for by hand",
  cancel: "Stopped",
  engine: "Stopped",
};

// #767: once the server sends these words and missedLead's and missedWords', the copies go.
/** Why Releases were ruled out, after their count: "3 fit no level"; the engine's `cause_words` says the same. */
export const RULED_OUT_WORDS: Record<RuledOut, string> = {
  parts: "for other episodes",
  refused: "refused before",
  rules: "turned down by a Rule",
  no_level: "fit no level",
  not_upgrade: "no better than the file held",
  one_missing: "season packs, 1 episode missing",
};

/** The fixed Rules every Release passes, by name; `cause_words` in the engine says the same. */
export const RULE_WORDS: Record<string, string> = {
  title_match: "another title",
  min_seeders: "too few seeders",
  reject_dub_only: "dubbed only",
  reject_hardcoded_subs: "hardcoded subtitles",
};

/** What set the picked Release above the next best. */
export const DECIDED_BY_WORDS: Record<Exclude<DecidedBy, "only">, string> = {
  parts: "more episodes",
  level: "higher level",
  on_target: "on target",
  distance: "closer to target",
  size: "larger",
  revision: "PROPER or REPACK",
  seeders: "more seeders",
  indexer: "indexer priority",
  tie: "tie, by release id",
};

/** "alpha", "alpha and beta", "alpha, beta and gamma". */
export function listWords(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

/** "Blu-ray 2160p remux": a Quality's source, resolution and modifier. */
export const qualityLead = (quality: Quality) => leadWords(quality) ?? "quality unknown";

function leadWords(quality: Quality): string | undefined {
  const lead = [
    quality.source && (SOURCE_WORDS[quality.source] ?? quality.source),
    quality.resolution,
    quality.modifier,
  ].filter(Boolean);
  return lead.length ? lead.join(" ") : undefined;
}

/**
 * Why the last look took nothing, as the engine's `missed_words` writes it: "No release fits
 * 4k-bluray · closest Blu-ray 2160p remux 32.9 GB/h, max 28.0 GB/h".
 */
/** Why a search found nothing, without the closest release or the unsearched Indexers. */
export function missedLead(missed: Missed): string {
  const { releases, asked, unsearched, causes, profile_id } = missed;
  const holding = causes.filter((cause) => cause.ruled_out !== "parts");
  if (asked === 0) return "No Indexer";
  if (releases === 0 && asked === unsearched.length) return `Not searched: ${unsearched.join(", ")}`;
  if (releases === 0) return "Nothing on offer";
  if (holding.length === 1 && holding[0]?.ruled_out === "one_missing") return "Only season packs, 1 episode missing";
  if (causes.length === 1 && causes[0]?.ruled_out === "no_level") return `No release fits ${profile_id}`;
  return causes
    .map((cause) => {
      const why = cause.ruled_out === "rules" && cause.rule ? RULE_WORDS[cause.rule] : undefined;
      return `${cause.releases} ${why ?? RULED_OUT_WORDS[cause.ruled_out]}`;
    })
    .join(", ");
}

/** Why a failed Job ended: a miss's lead, else its last step's reason. A miss's reason also names
 * the closest Release and the unsearched; its Steps show those. */
export function endedReason(step: StepResult): string {
  return step.detail?.name === "missed" ? missedLead(step.detail.missed) : step.reason;
}

export function missedWords(missed: Missed): string {
  const { releases, asked, unsearched, best } = missed;
  const noneAnswered = releases === 0 && asked === unsearched.length;
  let words = missedLead(missed);
  if (best) words += ` · closest ${qualityLead(best.quality)}${best.lacked ? ` ${best.lacked}` : ""}`;
  if (unsearched.length > 0 && !noneAnswered) words += ` · not searched: ${unsearched.join(", ")}`;
  return words;
}
