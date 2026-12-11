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
