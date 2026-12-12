// What a person reads: film, show, season, episode, never Title or Part.
import type {
  ConfigAction,
  DecidedBy,
  DownloadProgress,
  DownloadState,
  JobState,
  Kind,
  MediaFile,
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

const SOURCE_LABEL: Record<string, string> = {
  cam: "CAM",
  telesync: "TS",
  telecine: "TC",
  workprint: "Workprint",
  dvd: "DVD",
  tv: "TV",
  web_dl: "WEB-DL",
  web_rip: "WEBRip",
  blu_ray: "Blu-ray",
};

export function qualityLabel(quality: Quality): string {
  const words = [
    quality.source && (SOURCE_LABEL[quality.source] ?? quality.source),
    quality.resolution,
    quality.modifier,
  ].filter(Boolean);
  // A scanned file's Quality comes from its name; Bowerbird never probes the video.
  return words.length ? words.join(" ") : "Quality unknown: not in the file name";
}

/** Decimal units, as disks are sold: 65,800,000,000 bytes is "65.8 GB". */
export function sizeLabel(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${value.toFixed(unit >= 3 ? 1 : 0)} ${units[unit]}`;
}

export function fileLabel(file: MediaFile): string {
  return `${qualityLabel(file.quality)} · ${sizeLabel(file.bytes)}`;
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

/** "4K Blu-ray, then 4K web, then 1080p Blu-ray": the Tiers by name, best first. */
export function profileWords(profile: ProfileSummary): string {
  const tiers = profile.tiers.map((tier) => tier.name).join(", then ");
  return profile.cutoff ? `${tiers}; stops upgrading once good enough` : tiers;
}

/** "Its files are in media (/srv/media)", or "Goes to media (/srv/media): the Placement script chose it". */
export function placementWords(choice: RootChoice): string {
  const place = `${choice.root_id} (${choice.path})`;
  if (choice.already_there) {
    return `Its files are in ${place}, and new ones go there too.`;
  }
  return `Goes to ${place}: ${choice.reason}.`;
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
};

export const WARNING_ANSWER_LABEL: Record<WarningAnswer, string> = {
  keep: "Keep looking",
  cancel: "Stop looking",
  want: "Want it again",
  remove: "Remove",
};

/** `keep` means "keep looking" only for `still_wanted`; on `videos_beside` it leaves the files be. */
export function warningAnswerLabel(kind: WarningKind, answer: WarningAnswer): string {
  return kind === "videos_beside" && answer === "keep" ? "Keep them" : WARNING_ANSWER_LABEL[answer];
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
  cancel: "Stopped",
  engine: "Stopped",
};

/** Why Releases were ruled out, said of a group: "3 releases: in no Tier of the Profile". */
export const RULED_OUT_WORDS: Record<RuledOut, string> = {
  parts: "hold other episodes than these",
  refused: "given up on before",
  rules: "turned down",
  no_tier: "in no Tier of the Profile",
  not_upgrade: "no better than the file already there",
  rule_failed: "could not be judged",
};

/** The fixed Rules every Release passes, by name. */
export const RULE_WORDS: Record<string, string> = {
  title_match: "another title",
  min_seeders: "no seeders",
  reject_dub_only: "dubbed only",
  reject_hardcoded_subs: "hardcoded subtitles",
};

/** What set the chosen Release above the next best acceptable one: Decide's order, truthfully. */
export const DECIDED_BY_WORDS: Record<DecidedBy, string> = {
  only: "It was the only acceptable release.",
  parts: "It holds more of the wanted episodes than the others, and that comes first.",
  tier: "No other acceptable release reached as good a Tier.",
  revision: "Others reached the same Tier; this one is a PROPER or REPACK, which comes first.",
  seeders:
    "Others were equal on Tier and PROPER or REPACK; this one has more seeders, counted by tens, hundreds and thousands so a near-equal count decides nothing. A release whose indexer does not say counts above one with none and below one with a few.",
  indexer: "Others were equal on Tier, PROPER or REPACK and seeders; this one is from the indexer with the lower `priority` number (an indexer without one comes last).",
  size: "Others were equal on Tier, PROPER or REPACK, seeders and indexer; this one is the smaller file.",
  tie: "Others were equal on everything Bowerbird weighs: Tier, PROPER or REPACK, seeders, indexer and size. It takes the one with the lowest release id, so the same releases always give the same pick.",
};

/** "alpha", "alpha and beta", "alpha, beta and gamma". */
export function listWords(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

/** "40 seeders", or that the indexer did not say. */
export const seedersWords = (n: number | null) =>
  n == null ? "seeders not reported by its indexer" : `${n} ${n === 1 ? "seeder" : "seeders"}`;

/** "1 release", "3 releases". */
export const releasesWords = (n: number) => `${n} ${n === 1 ? "release" : "releases"}`;
