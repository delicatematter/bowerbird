// The operations' output shapes the pages read. Field names follow the JSON the registry
// serves (docs/architecture/vocabulary.md); only text a person reads says film, show, episode.

export type Kind = "film" | "series" | "daily_show" | "anime";

export type ExternalIds = { tmdb_id?: number | null; imdb_id?: string | null; tvdb_id?: number | null };

export type Title = {
  id: number;
  kind: Kind;
  name: string;
  year?: number | null;
  ids: ExternalIds;
  poster?: string | null;
};

export type PartState =
  | "unreleased"
  | "missing"
  | "searching"
  | "downloading"
  | "processing"
  | "available"
  | "needs_help"
  | "skipped";

export type ReleaseDates = {
  cinema?: string | null;
  digital?: string | null;
  physical?: string | null;
  air?: string | null;
};

export type Part = {
  id: number;
  title_id: number;
  state: PartState;
  season?: number | null;
  number?: number | null;
  release_dates: ReleaseDates;
};

export type PartGroup = { season?: number | null; parts: Part[] };

export type PartNumber = { season: number; number: number };

export type Selection = "all" | { seasons: number[]; parts: PartNumber[] };

export type Scope = { selection: Selection; future: boolean };

export type WantState =
  | "pending"
  | "active"
  | "waiting"
  | "fulfilled"
  | "stuck"
  | "paused"
  | "cancelled";

export type Want = {
  id: number;
  title: Title;
  scope: Scope;
  profile_id: string;
  library_id: string;
  state: WantState;
  added_at: string;
};

export type Quality = {
  source?: string | null;
  resolution?: string | null;
  modifier?: string | null;
};

export type MediaFile = {
  id: number;
  part_id: number;
  library_id: string;
  path: string;
  bytes: number;
  quality: Quality;
  revision: { version: number; repack: boolean };
};

export type TitleSummary = {
  title: Title;
  parts_wanted: number;
  parts_available: number;
  want_count: number;
};

export type TitleListOutput = { titles: TitleSummary[]; total: number };

export type TitleGetOutput = {
  title: Title;
  seasons: PartGroup[];
  media_files: MediaFile[];
  wants: Want[];
};

export type WantListOutput = { wants: Want[] };

export type ProfileSummary = {
  id: string;
  origin: "builtin" | "config";
  minimum?: Quality | null;
  maximum?: Quality | null;
  upgrade: { allowed: boolean; cutoff?: Quality | null };
};

export type ProfileListOutput = { profiles: ProfileSummary[] };

export type ConfigListOutput = { items: { id: string; errors: unknown[] }[] };

export type PartMetadata = {
  season?: number | null;
  number?: number | null;
  name?: string | null;
  release_dates: ReleaseDates;
};

export type TitleMetadata = {
  kind: Kind;
  name: string;
  year?: number | null;
  ids: ExternalIds;
  parts: PartMetadata[];
  poster?: string | null;
};

export type TitleSearchOutput = { titles: TitleMetadata[] };

export type TitleLookupOutput = { title: TitleMetadata };

export type PartChange = { part: Part; to: PartState };

export type WantRescopeOutput = {
  want: Want;
  unskipped: PartChange[];
  skipped: PartChange[];
  applied: boolean;
};

export type JobState = "running" | "succeeded" | "failed" | "shadowed" | "cancelled";

export type Stage = "search" | "decide" | "fetch" | "process" | "place" | "announce";

export type Job = {
  id: number;
  want_id: number;
  part_ids: number[];
  stage: Stage;
  state: JobState;
  shadow: boolean;
  release_name?: string | null;
  started_at: string;
  updated_at: string;
};

export type RuleDecision = { rule: string; verdict: "accept" | "reject"; score: number; reason: string };

export type StepResult = {
  stage: Stage;
  step: string;
  outcome: "ok" | "accepted" | "rejected" | "failed";
  reason: string;
  release_name?: string;
  detail?: unknown;
  happened_at: string;
};

export type JobListOutput = { jobs: Job[] };

export type JobGetOutput = { job: Job; steps: StepResult[] };

/** An Event as the log stores it: `name` is the tag, the rest its snapshot. */
export type LoggedEvent = { id: number; happened_at: string; name: string } & Record<string, unknown>;

export type EventListOutput = { events: LoggedEvent[] };
