// What a person reads: film, show, season, episode, never Title or Part.
import type {
  JobState,
  Kind,
  MediaFile,
  PartState,
  ProfileSummary,
  Quality,
  Scope,
  Stage,
  WantState,
} from "./types";

export const KIND_LABEL: Record<Kind, string> = {
  film: "Film",
  series: "Show",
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

export const WANT_STATE_LABEL: Record<WantState, string> = {
  pending: "Not matched yet",
  active: "Getting",
  waiting: "Waiting for release",
  fulfilled: "Complete",
  stuck: "Stuck",
  paused: "Paused",
  cancelled: "Cancelled",
};

export function tone(state: PartState | WantState): string {
  switch (state) {
    case "available":
    case "fulfilled":
      return "done";
    case "searching":
    case "downloading":
    case "processing":
    case "active":
      return "busy";
    case "needs_help":
    case "stuck":
      return "trouble";
    case "skipped":
    case "cancelled":
    case "paused":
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
  return words.length ? words.join(" ") : "Unknown quality";
}

export function sizeLabel(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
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
  if (!isShow(kind)) return "The film";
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

export function dateLabel(rfc3339: string): string {
  const date = new Date(rfc3339);
  return Number.isNaN(date.getTime()) ? rfc3339 : date.toLocaleDateString();
}

export function timeLabel(rfc3339: string): string {
  const date = new Date(rfc3339);
  return Number.isNaN(date.getTime()) ? rfc3339 : date.toLocaleString();
}

/** A Profile bound or cutoff the way people say it: "1080p Blu-ray". */
function boundLabel(quality: Quality): string {
  const source = quality.source && (SOURCE_LABEL[quality.source] ?? quality.source);
  return [quality.resolution, source, quality.modifier].filter(Boolean).join(" ");
}

/** "720p to 1080p, upgrades until 1080p Blu-ray". */
export function profileWords(profile: ProfileSummary): string {
  const { minimum, maximum, upgrade } = profile;
  const low = minimum ? boundLabel(minimum) : "";
  const high = maximum ? boundLabel(maximum) : "";
  const bounds =
    low && high ? `${low} to ${high}` : low ? `${low} or better` : high ? `Up to ${high}` : "Any quality";
  const upgrades = !upgrade.allowed
    ? "keeps the first file it gets"
    : upgrade.cutoff
      ? `upgrades until ${boundLabel(upgrade.cutoff)}`
      : "upgrades to the best it allows";
  return `${bounds}, ${upgrades}`;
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
