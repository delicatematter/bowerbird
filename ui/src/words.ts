// What a person reads: film, show, season, episode, never Title or Part.
import type {
  When,
  ConfigAction,
  DecidedBy,
  DownloadProgress,
  DownloadState,
  JobState,
  Kind,
  LevelSummary,
  MediaFile,
  MetadataSourceName,
  Missed,
  Part,
  PartState,
  PlacementMethod,
  ProfileSummary,
  Quality,
  RootChoice,
  RuledOut,
  Scope,
  PartNumber,
  Stage,
  Unchecked,
  Unmatchable,
  Want,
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
  choosing: "Choosing",
  searching: "Searching",
  missing: "Missing",
  unreleased: "Not out yet",
  available: "In library",
};

/** A show's Parts by state, the same words in lower case: "23 in library · 2 downloading". */
const COUNTED: [keyof WantProgress, string][] = [
  ["available", "in library"],
  ["needs_help", "needs help"],
  ["downloading", "downloading"],
  ["queued", "queued"],
  ["processing", "processing"],
  ["choosing", "choosing"],
  ["searching", "searching"],
  ["missing", "missing"],
  ["unreleased", "not out yet"],
];

export function countsWords(progress: WantProgress): string {
  return COUNTED.filter(([field]) => progress[field] > 0)
    .map(([field, word]) => `${progress[field]} ${word}`)
    .join(" · ");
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
  const lead = [
    quality.source && (SOURCE_WORDS[quality.source] ?? quality.source),
    quality.resolution,
    quality.modifier,
  ].filter(Boolean);
  // A scanned file's Quality comes from its name; Bowerbird never probes the video.
  const words = [
    lead.length ? lead.join(" ") : "Quality unknown",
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
  return unit ? `${(bytes / unit[0]).toFixed(1)} ${unit[1]}` : `${bytes} B`;
}

export function fileLabel(file: MediaFile): string {
  return qualityLabel({ ...file.quality, size: file.bytes });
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

/** "every 15 min", "every 6 h", "daily 03:00", "sunday 03:00". */
export function whenLabel(when: When): string {
  if ("every" in when) {
    const minutes = when.every.minutes;
    if (minutes < 1) return `every ${Math.round(minutes * 60)} s`;
    return minutes % 60 === 0 ? `every ${minutes / 60} h` : `every ${minutes} min`;
  }
  if ("daily" in when) return `daily ${when.daily.at}`;
  return `${when.weekly.day} ${when.weekly.at}`;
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

/** What happens next and when: "chooses 17:33 · 5 seen", "next search 13 Dec 16:31". */
export function nextWords(want: Want, now: number): string | undefined {
  const choosing = want.collecting[0];
  if (choosing) return `chooses ${shortTimeLabel(choosing.choose_at, now)} · ${choosing.releases} seen`;
  if (!want.matched || !want.comb_due_at) return undefined;
  if (new Date(want.comb_due_at).getTime() <= now) return "next search now";
  return `next search ${shortTimeLabel(want.comb_due_at, now)}`;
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

export const UNMATCHABLE_LABEL: Record<Unmatchable, string> = {
  no_title: "No title in the name, nor inside the file or an .nfo beside it",
  no_year: "No year in the name, nor inside the file or an .nfo; remakes share names",
  no_video: "No video file in the folder",
  disc_folder: "A disc folder (BDMV or VIDEO_TS), not a video file",
  extra_video: "A second video file; the larger one is the film",
  no_episode: "No season and episode, air date or absolute number in the name",
  no_show_folder: "An episode outside a show folder",
  not_utf8: "The name is not UTF-8",
  unreadable: "Bowerbird may not read the folder",
  auto_import_off: "New, and taking in new files is switched off",
  removed: "Its title was removed from the library",
};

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
  auto_import_off: "New, not taken in",
  removed: "Title removed",
};

/** "3 new, 120 known, 2 not recognised": what one Root's scan found. */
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

/** Config kinds as a person calls them. */
export const CONFIG_KIND_LABEL: Record<string, string> = {
  indexer: "Indexers",
  profile: "Profiles",
  library: "Library",
  jellyfin_sink: "Jellyfin servers told about new files",
  webhook: "Webhooks that start something",
  webhook_sink: "Webhooks told about what happens",
};

/** One Config item of a kind: "the Jellyfin server jellyfin". */
const CONFIG_KIND_ONE: Record<string, string> = {
  indexer: "indexer",
  profile: "Profile",
  library: "Library",
  jellyfin_sink: "Jellyfin server",
  webhook: "webhook",
  webhook_sink: "outgoing webhook",
};

export const configItemWords = (kind: string, id: string) =>
  `${CONFIG_KIND_ONE[kind] ?? kind.replaceAll("_", " ")} ${id}`;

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

/** "2160p 11 to 28 GB/h, target 16", or "largest on offer" for a Level that takes the largest. */
export function levelWords(level: LevelSummary): string {
  const resolution = level.resolution === "any" ? "" : `${level.resolution} `;
  const { largest, min_gb, max_gb, target_gb } = level.two_hours;
  if (largest) return `${resolution}largest on offer`;
  // Two hours' worth, halved: the numbers with any default filled in.
  const range = gbRange(min_gb == null ? null : min_gb / 2, max_gb == null ? null : max_gb / 2, " GB/h");
  const target = target_gb == null ? "" : `, target ${gb(target_gb / 2)}`;
  return `${resolution}${range}${target}`;
}

/** A Profile's Levels, best first, on one line. */
export function profileWords(profile: ProfileSummary): string {
  return profile.levels.map(levelWords).join(" · ");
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

/** "Its files are in media (/srv/media)", or "Goes to media (/srv/media), the default: …". */
export function placementWords(choice: RootChoice): string {
  const place = `${choice.root_id} (${choice.path})`;
  if (choice.already_there) {
    return `Its files are in ${place}, and new ones go there too.`;
  }
  return `Goes to ${place}, ${choice.reason}.`;
}

/**
 * "23 episodes, all in the library" or "3 of 4 episodes in the library": "of" counts those out,
 * so what is not out yet follows apart, as `notOutWords`.
 */
export function inLibraryWords(available: number, out: number): string {
  const episodes = out === 1 ? "episode" : "episodes";
  if (available >= out) return out === 1 ? "1 episode, in the library" : `${out} ${episodes}, all in the library`;
  return `${available} of ${out} ${episodes} in the library`;
}

/** "4 more not out yet" after those out, or "4 not out yet" when none is. */
export const notOutWords = (unreleased: number, out: number) =>
  `${unreleased} ${out > 0 ? "more " : ""}not out yet`;

export const WARNING_KIND_LABEL: Record<WarningKind, string> = {
  still_wanted: "Still wanted?",
  file_gone: "File gone",
  videos_beside: "Other videos beside",
  scan_refused: "Scan refused",
  metadata_unavailable: "Metadata source not answering",
  parts_unlisted: "Episodes no longer listed",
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

/** `keep` means "keep looking" only for `still_wanted`; on `videos_beside` and `parts_unlisted` it leaves the files be. */
export function warningAnswerLabel(kind: WarningKind, answer: WarningAnswer): string {
  return (kind === "videos_beside" || kind === "parts_unlisted") && answer === "keep" ? "Keep them" : WARNING_ANSWER_LABEL[answer];
}

export const JOB_STATE_LABEL: Record<JobState, string> = {
  running: "Working",
  succeeded: "Done",
  failed: "Failed",
  shadowed: "Shadow run",
  cancelled: "Cancelled",
};

export function jobTone(state: JobState): string {
  switch (state) {
    case "succeeded":
      return "done";
    case "running":
      return "busy";
    case "failed":
      return "trouble";
    case "shadowed":
      return "wait";
    default:
      return "off";
  }
}

/** A running Job's word: its Stage in the Want's words. Placing and announcing are processing to a person. */
export const STAGE_LABEL: Record<Stage, string> = {
  search: "Searching",
  decide: "Choosing",
  fetch: "Downloading",
  process: "Processing",
  place: "Processing",
  announce: "Processing",
};

/** A Job in one word: its Stage while running, else how it ended. */
export const jobWord = (state: JobState, stage: Stage) =>
  state === "running" ? STAGE_LABEL[stage] : JOB_STATE_LABEL[state];

export const DOWNLOAD_STATE_LABEL: Record<DownloadState, string> = {
  queued: "Queued",
  downloading: "Downloading",
  paused: "Paused in the download client",
  failed: "Failed in the download client",
  completed: "Downloaded",
};

/** "45 s", "3 min", "1 h 05 min". */
export function durationLabel(seconds: number): string {
  if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${pad(minutes % 60)} min`;
}

export const percent = (fraction: number) => `${Math.floor(Math.min(1, Math.max(0, fraction)) * 100)}%`;

/** How far several Downloads are together, weighted by size when the client gives every size. */
export function downloadsFraction(downloads: DownloadProgress[]): number {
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
  if (step === "event log") return null;
  if (step.startsWith("processor ")) return step === "processor unpack" ? "Unpacked" : "Processed";
  return STEP_WORDS[step] ?? STAGE_LABEL[stage];
}

/** A Step whose reason is a whole sentence: no label before it. */
export const SAYS_ITSELF = new Set(["placement script"]);

const STEP_WORDS: Record<string, string> = {
  indexers: "Searching",
  profile: "Choosing",
  "media file": "Choosing",
  choose: "Choosing",
  "download client": "Download",
  refuse: "Gave up",
  workspace: "Unpacking",
  verify: "Checked",
  matcher: "Recognised",
  "placement script": "Where it goes",
  library: "Library",
  naming: "Named",
  guard: "Kept a file safe",
  placer: "Placed",
  "needs help": "Needs help",
  "by hand": "Asked for by hand",
  cancel: "Stopped",
  engine: "Stopped",
};

/** Why Releases were ruled out, said of a group: "3 Releases: meeting no level of the Profile". */
export const RULED_OUT_WORDS: Record<RuledOut, string> = {
  parts: "for other episodes",
  refused: "given up on before",
  rules: "turned down by a Rule",
  no_level: "meeting no level of the Profile",
  not_upgrade: "no better than the file already there",
  rule_failed: "could not be judged",
  one_missing: "for a season with one episode missing",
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

/** "40 seeders", or that the indexer did not say. */
export const seedersWords = (n: number | null) =>
  n == null ? "seeders not reported by its indexer" : `${n} ${n === 1 ? "seeder" : "seeders"}`;

/** "1 Release", "3 Releases"; the engine's `releases_words` says the same. */
export const releasesWords = (n: number) => `${n} ${n === 1 ? "Release" : "Releases"}`;

/** Why one group of Releases was ruled out: its Rule's words when a Rule turned it down. */
export function causeWords(cause: { ruled_out: RuledOut; rule: string | null }, profileId: string): string {
  if (cause.ruled_out === "no_level") return `meeting no level of ${profileId}`;
  if (cause.ruled_out === "rules") return (cause.rule && RULE_WORDS[cause.rule]) || RULED_OUT_WORDS.rules;
  return RULED_OUT_WORDS[cause.ruled_out];
}

/** "Blu-ray 2160p remux": a Quality's source, resolution and modifier. */
export function qualityLead(quality: Quality): string {
  const lead = [
    quality.source && (SOURCE_WORDS[quality.source] ?? quality.source),
    quality.resolution,
    quality.modifier,
  ].filter(Boolean);
  return lead.length ? lead.join(" ") : "quality unknown";
}

/** A group of Releases ruled out, after its count; the engine's `cause_words` says the same. */
const MISS_WORDS: Record<RuledOut, string> = {
  parts: "for other episodes",
  refused: "given up on before",
  rules: "turned down by a Rule",
  no_level: "fit no level",
  not_upgrade: "no better than the file held",
  rule_failed: "not judged",
  one_missing: "season packs, 1 episode missing",
};

/**
 * Why the last look took nothing, as the engine's `missed_words` writes it: "No release fits
 * 4k-bluray · closest Blu-ray 2160p remux 32.9 GB/h, max 28.0 GB/h".
 */
export function missedWords(missed: Missed): string {
  const { releases, causes, best, profile_id } = missed;
  const holding = causes.filter((cause) => cause.ruled_out !== "parts");
  let words: string;
  if (releases === 0) words = "Nothing on offer";
  else if (holding.length === 1 && holding[0]?.ruled_out === "one_missing") words = "Only season packs, 1 episode missing";
  else if (causes.length === 1 && causes[0]?.ruled_out === "no_level") words = `No release fits ${profile_id}`;
  else
    words = causes
      .map((cause) => {
        const why = cause.ruled_out === "rules" && cause.rule ? RULE_WORDS[cause.rule] : undefined;
        return `${cause.releases} ${why ?? MISS_WORDS[cause.ruled_out]}`;
      })
      .join(", ");
  if (best) words += ` · closest ${qualityLead(best.quality)}${best.lacked ? ` ${best.lacked}` : ""}`;
  if (missed.unsearched.length > 0) words += ` · not searched: ${missed.unsearched.join(", ")}`;
  return words;
}

/** Why a Part needs help, as the engine says it: "3 failed: encrypted archive · 1 not tried". */
export function failedWords(refusals: { reason: string }[], untried: number): string {
  const [latest] = refusals;
  if (!latest) return "";
  const same = refusals.every((refusal) => refusal.reason === latest.reason);
  const words = `${refusals.length} failed${same ? ":" : ", last:"} ${latest.reason}`;
  return untried > 0 ? `${words} · ${untried} not tried` : words;
}
