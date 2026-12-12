// What a person reads: film, show, season, episode, never Title or Part.
import type {
  ConfigAction,
  DecidedBy,
  DownloadProgress,
  DownloadState,
  JobState,
  Kind,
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

/** How a Want reads at a glance, from its Parts. A fulfilled Want is gone, so none is complete. */
export type WantState = "pending" | "needs_pick" | "active" | "waiting" | "stuck";

export function wantState(want: Want): WantState {
  if (want.title.needs_pick) return "needs_pick";
  if (!want.matched) return "pending";
  if (want.progress.needs_help > 0) return "stuck";
  if (want.progress.missing + want.progress.in_progress > 0) return "active";
  return "waiting";
}

export const WANT_STATE_LABEL: Record<WantState, string> = {
  pending: "Not matched yet",
  needs_pick: "Needs a pick",
  active: "Getting",
  waiting: "Waiting for release",
  stuck: "Stuck",
};

export function tone(state: PartState | WantState): string {
  switch (state) {
    case "available":
      return "done";
    case "searching":
    case "downloading":
    case "processing":
    case "active":
      return "busy";
    case "needs_help":
    case "needs_pick":
    case "stuck":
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

/** "6 hours", "hour", "30 min": a setting in hours, read after "every". Not `durationLabel`: "every 6 h 00 min" reads badly. */
export function hoursLabel(hours: number): string {
  if (hours === 1) return "hour";
  if (hours < 1) return `${Math.round(hours * 60)} min`;
  return `${Number.isInteger(hours) ? hours : hours.toFixed(1)} hours`;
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

/** "searched 3 h ago · next search from 13 Dec 2026, 09:00"; nothing before a match. */
export function searchTimesLabel(want: Want, now: number): string | undefined {
  if (!want.matched) return undefined;
  const last = want.searched_at ? `searched ${agoLabel(want.searched_at, now)}` : "not searched yet";
  if (!want.comb_due_at) return last;
  const due = new Date(want.comb_due_at).getTime() <= now;
  return `${last} · ${due ? "next search due now" : `next search from ${timeLabel(want.comb_due_at)}`}`;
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

/** What placing a file in a place on disk does, by the first method that works there. */
export const PLACEMENT_METHOD_WORDS: Record<PlacementMethod, string> = {
  block_share: "is instant and takes no extra space: the file shares the download's blocks",
  reflink: "is instant and takes no extra space: the file shares the download's blocks",
  hardlink: "is instant and takes no extra space: the file is a second name for the download",
  copy: "makes a full copy: it takes as long as copying the file and as much space again",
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
  disc: "A disc image, which Bowerbird cannot read",
  container: "A format Bowerbird cannot read",
};

/**
 * A Profile in a sentence: the first of its `description`, which says what it takes and when it
 * stops replacing; without one, its levels' resolutions, best first.
 */
export function profileWords(profile: ProfileSummary): string {
  const first = profile.description?.match(/^.*?[.!?](?=\s|$)/)?.[0] ?? profile.description;
  if (first) return first;
  return profile.levels.map((level) => level.resolution).join(", then ");
}

/** "10 – 30 GB", "from 10 GB", "up to 30 GB", or "any size". */
export function gbRange(min: number | null, max: number | null, unit: string): string {
  if (min != null && max != null) return `${min} – ${max}${unit}`;
  if (min != null) return `from ${min}${unit}`;
  if (max != null) return `up to ${max}${unit}`;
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

/** "3 of 4 episodes in the library · 1 on its way · 4 more not out yet". */
export function progressWords(progress: WantProgress, kind: Kind): string {
  const { parts, available, in_progress, missing, needs_help, unreleased } = progress;
  if (parts === 0) return "Nothing known yet";
  const film = !isShow(kind);
  const out = parts - unreleased;
  const words = [
    film || out === 0 ? (available > 0 ? "In the library" : undefined) : inLibraryWords(available, out),
    in_progress > 0 ? (film ? "On its way" : `${in_progress} on the way`) : undefined,
    missing > 0 ? (film ? "Missing" : `${missing} missing`) : undefined,
    unreleased > 0 ? (film ? "Not out yet" : notOutWords(unreleased, out)) : undefined,
    needs_help > 0 ? (film ? "Needs help" : helpLabel(needs_help)) : undefined,
  ];
  return words.filter(Boolean).join(" · ");
}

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

export const STAGE_LABEL: Record<Stage, string> = {
  search: "Searching",
  decide: "Choosing a release",
  fetch: "Downloading",
  process: "Processing",
  place: "Putting it in the library",
  announce: "Announcing",
};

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

/**
 * What set the chosen Release above the next best acceptable one, read after "won on": only the
 * rung that decided, so a pick by level says nothing about seeders.
 */
export const DECIDED_BY_WORDS: Record<Exclude<DecidedBy, "only">, string> = {
  parts: "holding more of the wanted episodes",
  level: "its level",
  on_target: "being on target",
  distance: "being closer to the target",
  size: "being the larger, as close to the target",
  revision: "being a PROPER or REPACK",
  seeders: "seeders",
  indexer: "its indexer's priority",
  tie: "release id alone: nothing else set them apart",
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

/**
 * What the last look found, when it took nothing: "5 Releases, none meeting a level of 4k-bluray;
 * the best was Blu-ray 2160p remux, HEVC, 65.8 GB, 32.9 GB/h, over this Profile's 2160p max…".
 */
export function missedWords(missed: Missed): string {
  const { releases, causes, best, profile_id } = missed;
  const holding = causes.filter((cause) => cause.ruled_out !== "parts");
  let words: string;
  if (releases === 0) words = "Nothing on offer";
  else if (holding.length === 1 && holding[0]?.ruled_out === "one_missing")
    words =
      holding[0].releases === 1
        ? "The only Release is a full season, and one episode is missing"
        : "The only Releases are full seasons, and one episode is missing";
  else if (causes.length === 1 && causes[0]) {
    const only = causes[0];
    words =
      only.ruled_out === "no_level"
        ? `${releasesWords(releases)}, none meeting a level of ${profile_id}`
        : `${releasesWords(releases)}, ${releases === 1 ? "" : "all "}${causeWords(only, profile_id)}`;
  } else {
    const groups = causes.map((cause) => `${cause.releases} ${causeWords(cause, profile_id)}`);
    words = `${releasesWords(releases)}, none taken: ${groups.join(", ")}`;
  }
  if (best) words += `; the best was ${qualityLabel(best.quality)}`;
  if (best?.lacked) words += `, ${best.lacked}`;
  if (missed.unsearched.length > 0) words += `; could not search ${listWords(missed.unsearched)}`;
  return words;
}
