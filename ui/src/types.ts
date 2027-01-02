// Generated from the operations' JSON Schemas by `cargo test -p bowerbird ui_types`.
// Do not edit: change the Rust type and rerun the test.

/** What a script answered that Bowerbird does, and what it leaves out. */
export type Action = {
  action: "tag_add";
  tag: Tag;
} | {
  action: "tag_remove";
  tag: Tag;
} | {
  action: "tag_too_long";
  tag: Tag;
} | {
  action: "cleanup_mark";
} | {
  action: "webhook_send";
  request: WebhookRequest;
};

/** Each key has the name of the script function it stands for. */
export type Actions = {
  /**
   * Mark the film, show or season for cleanup.
   * 
   * Only at `title.enumerated` and `season.enumerated`.
   */
  cleanup_mark?: boolean;
  /** Tags to add. */
  tag_add?: Tag[];
  /** Facts to add as tags. */
  tag_add_facts?: TagFact[];
  /** Tags to remove. */
  tag_remove?: Tag[];
  /** Send the webhook. */
  webhook_send?: boolean;
};

/**
 * An adapter for a site's software or protocol, or for one site: a header of data and the
 * Rhai functions of the adapter protocol, in `config/adapters.yaml`. The header is
 * data so it can be checked before anything runs.
 */
export type Adapter = {
  /**
   * A language the site dubs beside the original audio.
   * 
   * A release whose name and category state only this language holds the original too.
   */
  added_dub?: Language | null;
  /** The site's own categories, each for films or shows. */
  categories: Record<string, Kind>;
  /**
   * At `10%` done, stopping a download counts as a hit and run.
   * 
   * The default for trackers that use this adapter: a share of the whole torrent, from which
   * Bowerbird never cancels a download for a better release. If empty, it always may.
   */
  hit_and_run_threshold?: Percent | null;
  /**
   * The only other hosts the adapter may reach.
   * 
   * It may contact these and the host of the tracker's `url`, and a link with a key goes
   * only there. Write each name in full, like `api.tracker.example`.
   */
  hosts: string[];
  /**
   * Secrets the site puts in its download links, like a passkey.
   * 
   * Each is written `name=value`. They are read from the site's answers and hidden like any
   * other secret.
   */
  link_access?: string[];
  /**
   * The site's name as pages show it, like `Example Tracker`.
   * 
   * An adapter with a name is offered under trackers. One without is not.
   */
  name?: string | null;
  /** Non-secret query values in links and pages, like `id`. */
  plain_params?: string[];
  /**
   * The default limit for trackers that use this adapter.
   * 
   * If empty, 10 requests a minute with at most 5 at once.
   */
  rate_limit?: RateLimit | null;
  /**
   * What the site can be searched for: films, shows or both.
   * 
   * If empty, it is never searched. A tracker is used for these kinds alone; `search_for` narrows them.
   */
  search: Kind[];
  /** The cookie a working sign-in sets, like `session`. */
  session_cookie?: string | null;
  /**
   * `[form]` when the site wants a user name and password.
   * 
   * Bowerbird then calls `login`. Name what it sends under `variables`.
   */
  sign_in: SignIn[];
  /**
   * The script itself, in Rhai.
   * 
   * `feed_request`, `search_request` and `login` build the requests to the site, and `parse`
   * reads its answers.
   */
  source: string;
  /**
   * The site's address, filled in for each new tracker.
   * 
   * It becomes the `url` of each new tracker that uses this adapter.
   */
  url?: string | null;
  /**
   * The values each tracker that uses this adapter fills in.
   * 
   * Its keys and passwords, and anything else that differs by site, such as a header's name.
   */
  variables: Variable[];
};

/** The adapter asked for. */
export type AdapterContractAdapter = {
  /** `adapter_check` on its fixtures. */
  check: ListedCheck;
  fixtures: FixtureName[];
  id: AdapterId;
  /** As an `adapter` config item: what settings_save takes. */
  item: Adapter;
  /** The first 20 of `check`'s problems. */
  problems: AdapterProblem[];
  /** The trackers naming it, on or off. */
  used_by: IndexerId[];
};

export type AdapterContractFailure = {
  name: string;
  /** What Bowerbird does on it. */
  reads: string;
  signature: string;
  /** What the adapter says by throwing it. */
  when: string;
};

export type AdapterContractFunction = {
  called: string;
  /** The JSON Schema of its one input. */
  input: unknown;
  name: string;
  /** The JSON Schema of what it returns. */
  output: unknown;
  required: string;
};

export type AdapterContractHostFunction = {
  meaning: string;
  name: string;
  signature: string;
};

/** Every adapter runs under these alike. */
export type AdapterContractLimits = {
  /**
   * The most feed pages one poll reads, while paging back to the newest release the
   * last poll saw. A first poll reads one.
   */
  feed_pages: number;
  /** Elements nested deeper are left out of `html`. */
  html_depth: number;
  /** A page that makes more elements fails `html`. */
  html_elements: number;
  /** A page nested deeper by its tags fails `html`. */
  html_nesting: number;
  /** Each call of an adapter function. */
  per_call: ScriptLimits;
  /**
   * A tracker's rate limit when neither it nor its adapter sets one. Every site
   * request, sign-in included, goes under the tracker's rate limit.
   */
  rate_limit: RateLimit;
  /** The most a regex may take compiled. */
  regex: Size;
  /** The longest regex. */
  regex_text: Size;
  /** The largest site response body; a larger one fails the request. */
  response_body: Size;
  /** The most pages one search reads, unless the tracker's `pages_per_search` says otherwise. */
  search_pages: number;
  /** The most a tracker's `pages_per_search` may be. */
  search_pages_max: number;
  /** The longest selector. */
  selector: Size;
  /**
   * Site requests one form sign-in may take; `login` is called once more to read the
   * last answer.
   */
  sign_in_requests: number;
  /** Form sign-ins a tracker starts in a UTC day. */
  sign_ins: Frequency;
};

/** A recorded response kept with an adapter, and what it should yield. */
export type AdapterFixture = {
  /** Absent for one that came with the adapter. */
  by?: CallerName | null;
  expect?: FixtureExpect | null;
  function: RequestFunction;
  /** RFC 3339, UTC. Absent for one that came with the adapter. */
  kept_at?: string | null;
  name: FixtureName;
  response: SiteResponse;
};

/** Its config item's name. */
export type AdapterId = string;

/**
 * An adapter for a site's software or protocol, or for one site: a header of data and the
 * Rhai functions of the adapter protocol, in `config/adapters.yaml`. The header is
 * data so it can be checked before anything runs.
 */
export type AdapterInput = {
  /**
   * A language the site dubs beside the original audio.
   * 
   * A release whose name and category state only this language holds the original too.
   */
  added_dub?: Language | null;
  /** The site's own categories, each for films or shows. */
  categories?: Record<string, Kind>;
  /**
   * At `10%` done, stopping a download counts as a hit and run.
   * 
   * The default for trackers that use this adapter: a share of the whole torrent, from which
   * Bowerbird never cancels a download for a better release. If empty, it always may.
   */
  hit_and_run_threshold?: Percent | null;
  /**
   * The only other hosts the adapter may reach.
   * 
   * It may contact these and the host of the tracker's `url`, and a link with a key goes
   * only there. Write each name in full, like `api.tracker.example`.
   */
  hosts?: string[];
  /**
   * Secrets the site puts in its download links, like a passkey.
   * 
   * Each is written `name=value`. They are read from the site's answers and hidden like any
   * other secret.
   */
  link_access?: string[];
  /**
   * The site's name as pages show it, like `Example Tracker`.
   * 
   * An adapter with a name is offered under trackers. One without is not.
   */
  name?: string | null;
  /** Non-secret query values in links and pages, like `id`. */
  plain_params?: string[];
  /**
   * The default limit for trackers that use this adapter.
   * 
   * If empty, 10 requests a minute with at most 5 at once.
   */
  rate_limit?: RateLimit | null;
  /**
   * What the site can be searched for: films, shows or both.
   * 
   * If empty, it is never searched. A tracker is used for these kinds alone; `search_for` narrows them.
   */
  search?: Kind[];
  /** The cookie a working sign-in sets, like `session`. */
  session_cookie?: string | null;
  /**
   * `[form]` when the site wants a user name and password.
   * 
   * Bowerbird then calls `login`. Name what it sends under `variables`.
   */
  sign_in?: SignIn[];
  /**
   * The script itself, in Rhai.
   * 
   * `feed_request`, `search_request` and `login` build the requests to the site, and `parse`
   * reads its answers.
   */
  source: string;
  /**
   * The site's address, filled in for each new tracker.
   * 
   * It becomes the `url` of each new tracker that uses this adapter.
   */
  url?: string | null;
  /**
   * The values each tracker that uses this adapter fills in.
   * 
   * Its keys and passwords, and anything else that differs by site, such as a header's name.
   */
  variables?: Variable[];
};

/** One thing wrong with an adapter. */
export type AdapterProblem = {
  /**
   * `source:41:17`, `source`, `header.hosts.0`, `fixture feed`, `request 0` or
   * `response 0`.
   */
  at: string;
  /** Its listings the contract check dropped, by reason. */
  dropped?: Record<string, number>;
  /** What a fixture or response should yield. */
  expected?: string | null;
  /** The first of them: its field, and why. */
  first_dropped?: ListingDrop | null;
  /** The fixture whose run found it. */
  fixture?: FixtureName | null;
  /** What it yielded. */
  got?: string | null;
  /** The likely fix. */
  hint?: string | null;
  kind: AdapterProblemKind;
  /** The source line `at` names, as written. */
  line?: string | null;
  message: string;
};

/**
 * What a problem is: a header field's, the source's as Rhai reports it, or what a
 * fixture or response yielded.
 */
export type AdapterProblemKind = "header" | "syntax" | "runtime" | "limit" | "missing_function" | "input" | "output" | "expect";

export type AddedChange = {
  kind: "file.move";
  media_path_id: MediaPathId;
  title_id: TitleId;
} | {
  kind: "title.set_profile";
  profile_id: ProfileId;
  title_id: TitleId;
} | {
  kind: "title.set_locked";
  locked: boolean;
  title_id: TitleId;
} | {
  /** The plan's, required to queue. */
  deletes_files?: boolean | null;
  kind: "title.remove";
  title_id: TitleId;
} | {
  kind: "file.replace";
  media_file_id: string;
} | {
  ignored: boolean;
  kind: "file.ignore";
  media_file_id: string;
} | {
  /** The plan's, required to queue. */
  deletes_files?: boolean | null;
  drop: FileAt[];
  keep: FileAt;
  kind: "file.keep";
} | {
  kind: "title.search";
  title_id: TitleId;
} | {
  kind: "title.search_missing";
  title_id: TitleId;
};

/** A file the scan recorded as a media file. */
export type Adopted = {
  media_file_id: MediaFileId;
  part_id: PartId;
  path: LibraryPath;
  /**
   * No title matched the name and year, so one was created: true on the first adopted
   * of a new title only.
   */
  title_created: boolean;
  title_id: TitleId;
  /** The title's name, which may differ from the file's when its ids matched a title. */
  title_name: string;
};

export type AllWord = "all";

/** Never stored. */
export type ApiKey = string;

/** A want's last search or match try. */
export type Attempt = {
  /** RFC 3339, UTC. */
  at: string;
  outcome: AttemptOutcome;
};

export type AttemptFile = {
  media_path_id: MediaPathId;
  path: LibraryPath;
};

/** What a search or match try came to, in one word. */
export type AttemptOutcome = "searching" | "choosing" | "taken" | "shadowed" | "none_fit" | "nothing_found_yet" | "canceled" | "failed" | "not_found" | "several" | "refused" | "unanswered";

/**
 * An audio format, as a release's name or a file's headers state it. Atmos rides
 * on TrueHD or E-AC-3 and is not told apart.
 */
export type Audio = "aac" | "ac3" | "eac3" | "dts_hd_ma" | "dts_hd_hra" | "dts_express" | "dts_x" | "truehd" | "flac" | "opus" | "vorbis" | "mp2" | "mp3" | "pcm" | "dts" | "dts_hd";

export type AudioTrack = {
  /**
   * Dolby Atmos: MP4's E-AC-3 configuration, or the first frame of E-AC-3 (its JOC flag)
   * or TrueHD (its 16-channel presentation).
   */
  atmos?: boolean | null;
  /** Channels with the LFE: 6 is 5.1. */
  channels?: number | null;
  codec?: Audio | null;
  /** The container's commentary flag, or the whole word `Commentary` in its name. */
  commentary?: boolean | null;
  default?: boolean | null;
  /** A BCP 47 tag, ISO 639-1 where the language has one: `en`, `pt-BR`, `yue`. */
  language?: string | null;
  name?: string | null;
};

/**
 * At its triggers, a script says what Bowerbird does. Its `conditions` and `actions` make the
 * script. Beside `code`, the code runs, and they are what it was made from.
 */
export type Automation = {
  /** What it does when they hold. */
  actions: Actions;
  /** Rhai with `fn run(event)`, which answers a list of actions. */
  code?: string | null;
  /**
   * What to test.
   * 
   * With none, it always holds.
   */
  conditions: Condition[];
  /** What it does, for people. */
  description?: string | null;
  /** If it runs. */
  enabled: boolean;
  /** If all conditions must hold, or any one. */
  match: Combine;
  /** What people call it. */
  name: string;
  /** The lowest runs first of those on one trigger. */
  priority: number;
  /** When it runs: at each of these. */
  triggers: Trigger[];
  /** Where `webhook_send()` goes. */
  webhook?: Webhook | null;
};

/**
 * Its config item's name.
 * Its config item's name.
 */
export type AutomationId = string;

/**
 * At its triggers, a script says what Bowerbird does. Its `conditions` and `actions` make the
 * script. Beside `code`, the code runs, and they are what it was made from.
 */
export type AutomationInput = {
  /** What it does when they hold. */
  actions?: Actions;
  /** Rhai with `fn run(event)`, which answers a list of actions. */
  code?: string | null;
  /**
   * What to test.
   * 
   * With none, it always holds.
   */
  conditions?: Condition[];
  /** What it does, for people. */
  description?: string | null;
  /** If it runs. */
  enabled?: boolean;
  /** If all conditions must hold, or any one. */
  match?: Combine;
  /** What people call it. */
  name: string;
  /** The lowest runs first of those on one trigger. */
  priority?: number;
  /** When it runs: at each of these. */
  triggers: Trigger[];
  /** Where `webhook_send()` goes. */
  webhook?: Webhook | null;
};

/**
 * At its triggers, a script says what Bowerbird does. Its `conditions` and `actions` make the
 * script. Beside `code`, the code runs, and they are what it was made from.
 */
export type AutomationRow = {
  /** What it does when they hold. */
  actions: Actions;
  /** Rhai with `fn run(event)`, which answers a list of actions. */
  code?: string | null;
  /**
   * What to test.
   * 
   * With none, it always holds.
   */
  conditions: Condition[];
  /** What it does, for people. */
  description?: string | null;
  /** If it runs. */
  enabled: boolean;
  id: AutomationId;
  /** `None` before its first run. */
  last_run: LastRun | null;
  /** If all conditions must hold, or any one. */
  match: Combine;
  /** What people call it. */
  name: string;
  /** The lowest runs first of those on one trigger. */
  priority: number;
  /** When it runs: at each of these. */
  triggers: Trigger[];
  /** Where `webhook_send()` goes. */
  webhook?: Webhook | null;
};

/**
 * The release that came closest, never one of another title: meeting the best level, else
 * of the highest resolution, then the largest.
 */
export type BestMissed = {
  /** A file the title holds came from this release, by what the import stored. */
  held?: boolean;
  /**
   * When it met no level, why, read after its quality, with the numbers for the title in
   * hand: `32.9GB/h, max 28GB/h`.
   */
  lacked: string | null;
  /** Size per part. */
  quality: Quality;
  /** In words, as its `rule chain` step says it. */
  reason: string;
  release_name: string;
  /** The rule, when `ruled_out` is `rules`. */
  rule: string | null;
  ruled_out: RuledOut;
};

/** The best release one season's last search saw, or a film's, and why it was not taken. */
export type BestSeen = {
  /** A file the title holds came from this release, by what the import stored. */
  held?: boolean;
  /** The trackers that offered it. Empty once retention pruned its job's judgments. */
  indexers: IndexerId[];
  job_id: JobId;
  /**
   * When it met no level, why, read after its quality, with the numbers for the title in
   * hand: `32.9GB/h, max 28GB/h`.
   */
  lacked: string | null;
  /** Size per part. */
  quality: Quality;
  /** In words, as its `rule chain` step says it. */
  reason: string;
  release_name: string;
  /** The rule, when `ruled_out` is `rules`. */
  rule: string | null;
  ruled_out: RuledOut;
  /** Null for a film. */
  season: number | null;
  /** Why it was not taken, in a word or two. */
  why: string;
};

export type BowerbirdCell = {
  /** Its latest choice's. */
  facts: Facts | null;
  /** Its shadow choices, oldest first. */
  lines: BowerbirdLine[];
  /** Why that choice has no score, as for theirs. One kept by its name alone has no size. */
  not_scored: string | null;
  /**
   * Why it did not choose their latest release; absent when it did, when they grabbed
   * nothing, and when it judged theirs beside its choice and ranked it lower.
   */
  nothing: BowerbirdNothing | null;
};

/**
 * One shadow choice of Bowerbird's, from its `title.shadow_matched`, or what Compare's own
 * search for their grab would have taken.
 */
export type BowerbirdLine = {
  /** RFC 3339. */
  at: string;
  /** The release's size; absent when the tracker did not say. */
  bytes: number | null;
  /**
   * Against each file held, from the job's `rule chain` step, the held level among its
   * facts; empty when none judged it or it replaces nothing.
   */
  compared: Comparison[];
  /** Its own facts, held against a file or not. */
  facts: Facts | null;
  /** The HDR its name reads to; absent when it reads none. */
  hdr: Hdr | null;
  indexer_id: IndexerId | null;
  /** Absent for a search's. */
  job_id: JobId | null;
  /**
   * Read off the comparison in `compared` that covers the part. Absent when a held file
   * has no such comparison, when the row's episodes differ in it, and for a search's.
   */
  kind: ChoiceKind | null;
  /** `Level 1, 2160p`; absent when no step of the job judged it. */
  level: string | null;
  /** What its name reads to: `WEB-DL 2160p`. */
  quality: string;
  release: string;
  /**
   * What set it above the next best; absent when a feed's release took an earlier choice's
   * place.
   */
  why: ChosenWhy | null;
};

/**
 * Why Bowerbird did not choose their latest release: the first that holds, read now, but
 * for the file held at their grab.
 */
export type BowerbirdNothing = {
  cause: "not_wanted";
} | {
  cause: "not_matched";
} | {
  cause: "not_listed";
} | {
  cause: "refused";
} | {
  /** The release the job took instead. */
  beaten_by: string | null;
  by: RuledOutBy;
  cause: "ruled_out";
  /**
   * When it was judged, RFC 3339. A feed's is judged now, by today's rules; one its
   * tracker was not used for, or naming an episode the source did not list, when the
   * feed showed it.
   */
  judged_at: string;
  /**
   * Why it lost: a job's rule, `release_explain`'s answer for a feed's, that its
   * tracker is not used for the title, or that the source did not list its episode.
   * Absent when a job accepted it, today's rules take it, or the title's profile is
   * gone.
   */
  reason: string | null;
} | {
  cause: "choosing";
  /** Absent for Compare's own search. */
  job_id: JobId | null;
} | {
  cause: "same_as_their_file";
  /** Absent for a feed's release and Compare's own search. */
  job_id: JobId | null;
} | {
  cause: "not_seen";
  /**
   * Trackers that failed in the last search for it: the one that lists their release
   * alone, when it is one of Bowerbird's.
   */
  failed: FailedTracker[];
  /** Absent with no grab of theirs, or no profile to judge by. */
  verdict: CompareVerdict | null;
};

/**
 * Where a new title goes by its kind and tags alone, its files and pick set aside: [`choose`]
 * for it step by step, as Move to's By rules reads it.
 */
export type ByRules = {
  /** The last media path that takes its kind, for what no tags take; null when none does. */
  default: PlacementStep | null;
  /**
   * The folder a new title gets in the media path that takes it; null when none takes it or
   * the title has no year.
   */
  folder: string | null;
  /** Where the title lands and by what; null when none takes it. */
  lands: Landing | null;
  /**
   * Each media path that takes the title's kind, top to bottom. The last is one of them only
   * by its tags.
   */
  steps: PlacementStep[];
};

export type CacheKind = "memory" | "file";

export type CacheUsage = {
  /** File caches only. */
  bytes?: number | null;
  /** Expired entries count until a read or the sweep removes them. */
  entries: number;
  /** Since the process started. */
  hits: number;
  kind: CacheKind;
  misses: number;
  name: string;
  ttl: Span;
};

/** A caller's name, and whether it is removed. */
export type CallerName = {
  name: string;
  removed: boolean;
};

/** A download that stops and leaves the client with its data. */
export type CanceledDownload = {
  /** To tell the person first: its tracker likely counts this a hit and run. */
  hit_and_run?: string | null;
  job_id: JobId;
  release_name: string | null;
  seasons: number[];
};

/** The state Settings > Advanced shows under the switch. */
export type CertificateState = {
  /** What is served meanwhile; only while `failed`. */
  effect?: string | null;
  /** The certificate in the files has ended, and `reason` says that. */
  ended: boolean;
  /** RFC 3339, UTC: when the certificate served now expires. */
  expires_at?: string | null;
  /** Why the files cannot be used; only while `failed`. */
  reason?: string | null;
  state: CertificateWord;
};

/** Where `server.custom_certificate` stands. */
export type CertificateWord = "off" | "active" | "failed";

export type Change = {
  id: ConfigItemId;
  /** The whole item. Null deletes it. */
  item?: unknown;
  kind: string;
  /** The profile's id until now: its titles move to `id`. */
  renamed_from?: ConfigItemId | null;
  /**
   * The item as you read it: only your edits are saved, and one of a part changed since is
   * refused. Without it, `item` replaces the whole.
   */
  was?: unknown;
};

/** A field a save changed, with its value before and after; null where it was or is unset. */
export type ChangedValue = {
  from: unknown;
  /** Dotted, whole: `media_paths`, `engine.languages`. */
  key: string;
  /** A secret field: `from` and `to` are null, and only the change is told. */
  secret?: boolean;
  to: unknown;
};

/** What a shadow choice does for one part: fill it, or replace the file it held. */
export type ChoiceKind = "missing" | "higher_level" | "same_level";

/** A job choosing for some of a want's parts: what it has seen and when it chooses. */
export type Choosing = {
  /** The best of them now. */
  best: string;
  /** RFC 3339, UTC. */
  choose_at: string;
  /** Every release kept so far, best first as the job ranks them. */
  collected: CollectedRelease[];
  job_id: JobId;
  /** The level it meets, 1 best. */
  level: number;
  on_target: boolean;
  /**
   * Releases kept so far, each better than what is held; one name offered by several
   * indexers counts once.
   */
  releases: number;
};

export type Chosen = {
  seasonless?: boolean;
  seasons: number[];
};

export type ChosenInput = {
  seasonless?: boolean;
  seasons?: number[];
};

/** The constant that decided a choice and how many releases were acceptable (BEHAVIORS 4.54). */
export type ChosenWhy = {
  /** Distinct names among the accepted, the chosen included. */
  acceptable: number;
  decided_by: DecidedBy;
};

/** Why Bowerbird deleted something approved for cleanup. */
export type CleanupReason = "low_space" | "no_room_for_download" | "no_room_to_place";

/** What `title_read` says of one mark or Keep. */
export type CleanupState = {
  /** Null until a person or the timer approves it. */
  approved_at: string | null;
  /** When the timer approves it; null once approved and while the timer is off. */
  approves_at: string | null;
  /** No automation marks it any more. */
  keep: boolean;
  /** RFC 3339, UTC. */
  marked_at: string | null;
  /** Null for the film or the whole show. */
  season: number | null;
};

/** The client's own id for a download, e.g. a torrent's info hash. */
export type ClientDownloadId = string;

/** Downloads in progress in another client than the one a save chooses. */
export type ClientLeft = {
  address: string;
  /** The client they are in, and its address, empty when unknown. */
  client: DownloadClientKind;
  /** Finished ones not in the library yet: they stay too. */
  finished: number;
  /** Those Bowerbird removes there, with their files. */
  removed: number;
  /** Those it cannot remove: they stay until a person removes them there. */
  stays: number;
};

export type ClientOffer = {
  from: ImportSource[];
  /** For `downloads.client`. */
  kind: DownloadClientKind;
  /** For that client's `url`, as the source reaches it. */
  url: string;
  username: string | null;
};

/** Where the download client stands. */
export type ClientState = "off" | "ready" | "down" | "refused" | "error";

/** What the download client answered a save that only tests it. */
export type ClientTest = {
  /** Why, when it is not `ready`. */
  error: string | null;
  state: ClientState;
};

/** A video codec, as a release's name or a file's headers state it. */
export type Codec = "divx" | "mpeg1" | "mpeg2" | "vc1" | "h264" | "h265" | "h266" | "av1" | "vp9" | "xvid" | "mpeg4_part2";

/** One release a choosing job has kept: one row per name, however many indexers offer it. */
export type CollectedRelease = {
  /** Every indexer that offered it. */
  indexers: IndexerId[];
  /** Distinct, from the releases of this name. */
  info_hashes: InfoHash[];
  /** The level it meets, 1 best. */
  level: number;
  name: string;
  on_target: boolean;
  /** RFC 3339, UTC: its publish time, else when it was first seen. */
  published_at: string;
  /** Size per part. */
  quality: Quality | null;
  /** Its size against the running time of the parts it holds. */
  rate: Rate | null;
};

/** [`RuleMatch`], all unless said. */
export type Combine = RuleMatch;

/** Each source, true when its connection is stored. */
export type CompareConnected = {
  radarr: boolean;
  sonarr: boolean;
};

/**
 * Films and shows in the window, before `outcome` leaves rows out. One with a differed row
 * counts as differed alone.
 */
export type CompareCounts = {
  differed: number;
  matched: number;
};

/** How the two sides' choices compare. */
export type CompareOutcome = "matched" | "differed";

export type CompareRead = {
  /** Not read for over two polls: it does not answer or refuses the key. */
  late: boolean;
  /** When its history last answered, RFC 3339; absent until it first does. */
  read_at: string | null;
  /** Its newest record kept, or when reading began, RFC 3339; absent until a poll reaches it. */
  read_to: string | null;
};

/** Each stored source's read of its history; null for one not stored. */
export type CompareReads = {
  radarr: CompareRead | null;
  sonarr: CompareRead | null;
};

export type CompareRow = {
  /** What Bowerbird did and why. */
  bowerbird: BowerbirdCell;
  /** The film's or first episode's ids; absent for a title Bowerbird has no such ids for. */
  ids: ComparedPart | null;
  /** Bowerbird's name for it; absent when it has no title. */
  name: string | null;
  outcome: CompareOutcome;
  /** The episodes it covers, `S02E01–E03, S02E05`; absent for a film. */
  parts: string | null;
  /** What Sonarr or Radarr did and why. */
  theirs: TheirCell;
  /** Bowerbird's title; absent when it has none with these ids. */
  title_id: TitleId | null;
  year: number | null;
  /**
   * The file held, by the judging that scored the sides; the mean over the row's episodes,
   * and absent unless each held one. No `full_season` points, as on both sides.
   */
  your_file: Facts | null;
};

/**
 * Bowerbird's verdict on their release, judged now as `release_explain` judges a name, with
 * the title's aliases and tags and the file held at their grab.
 */
export type CompareVerdict = {
  /** Against the file held at their grab; absent when none was held. */
  compared?: Comparison | null;
  /** `Level 1, 1080p, on target`. */
  level: string;
  verdict: "takes";
} | {
  /**
   * The rule's name, `level` when it meets no level, or `upgrade` when it is not
   * better than the file held at their grab.
   */
  by: string;
  /** Against the file held at their grab; absent when none was held. */
  compared?: Comparison | null;
  /** The level it meets; absent when it meets none. */
  level: string | null;
  reason: string;
  verdict: "turned_down";
} | {
  reason: string;
  verdict: "other_title";
} | {
  named: string;
  verdict: "other_part";
} | {
  verdict: "size_unknown";
};

/** The ids both sides hold for a film or an episode. */
export type ComparedPart = {
  kind: "film";
  tmdb_id: number;
} | {
  kind: "episode";
  number: number;
  season: number;
  tvdb_id: number;
};

/** A release held against a file it would replace. */
export type Comparison = {
  better: boolean;
  /** The row that decided; absent for `same_file`, `maybe_same_file`, `file_shared`, `picked` and `locked`. */
  decided: Fact | null;
  held: Facts;
  /**
   * The score increase `score_up` and `score_short` were judged by; absent on other
   * reasons.
   */
  min_increase?: number | null;
  /** The parts with this verdict and these held facts, `S03E07–E09`; absent for a film. */
  parts: string | null;
  /** Set through `new` or `with_reason` only, which keep `better` and `decided` in step. */
  reason: ComparisonReason;
  release: Facts;
};

/** Why a release betters, or does not better, the file it would replace (BEHAVIORS 2.3). */
export type ComparisonReason = "level_up" | "level_down" | "held_pre_release" | "held_no_level" | "held_incomplete" | "language_unlisted" | "score_up" | "score_short" | "same_file" | "maybe_same_file" | "file_shared" | "picked" | "locked";

/**
 * One test of one fact. Text is compared by its letters and digits, whatever the case or
 * accents.
 */
export type Condition = {
  /**
   * What to read of the title.
   * 
   * `studio` is a film's, `network` a show's. `list` is a list the title is or was on, by its
   * id.
   */
  fact: RuleFact;
  /**
   * How the fact is compared with the values.
   * 
   * `is`: a value is the fact. `is_not`: none is, also when the source does not say.
   * `contains`: a value is part of the fact, for text such as a genre or a studio. `from`
   * and `to`: at least and at most the one value, for a number. No test holds on a fact of
   * the `enumerated` triggers that is not known.
   */
  test: RuleTest;
  /**
   * What to compare it with: any one is enough.
   * 
   * A kind, show_type or status takes its word, a country its two-letter code, a language its
   * code or English name, `ongoing`, `wanted` and `new_episodes` `yes` or `no`.
   */
  values: string[];
};

export type ConfigAction = "create" | "update" | "delete";

/** One item changed by a save, with its new content (`None` once deleted). */
export type ConfigChange = {
  action: ConfigAction;
  /**
   * `Some` lists an update's changed fields, dotted (`access.api_key`); empty for a create or
   * delete.
   */
  changed: string[] | null;
  id: ConfigItemId;
  item: unknown;
  kind: string;
  /** What a deleted item was called, where its kind has a `name`. */
  name?: string | null;
  /** `changed` with each field's value before and after. */
  values: ChangedValue[];
};

/** A config item's id: lowercase letters, digits, `.`, `_`, `-`, starting with a letter or digit. */
export type ConfigItemId = string;

/** What a start of a newer Bowerbird brought to one config file. */
export type ConfigUpdate = {
  /** `profiles.yaml`. */
  file: string;
  /** The file's version before. */
  from: number;
  /** The fields it left as the person has them, each with its `update_conflict`. */
  held_back: HeldBack[];
  /** One line for each version in between. */
  notes: string[];
  /** And after. */
  to: number;
};

/** The films and shows on a list, by what following it does with them. */
export type Counts = {
  /** Removed or canceled in Bowerbird: not asked for again. */
  away: number;
  /** Kept from lists by the Radarr or Sonarr that setup read. */
  barred: number;
  /** In the library or wanted: each keeps its profile, scope and Locked. */
  known: number;
  total: number;
  /** With no TMDB, TheTVDB or IMDb id. */
  unidentified: number;
  wanted: number;
};

/** What of a release must be the very same to cross-seed it. */
export type CrossSeedMatch = "strict" | "partial";

/** A tracker's `cross_seeding`. */
export type CrossSeeding = {
  /**
   * Cross-seeds downloads from your other trackers to this one.
   * 
   * This tracker may count each one as a full download. Once a download is placed, a release
   * of this tracker with the very same files is added to the download client over them.
   */
  enabled: boolean;
  /**
   * `strict` takes only the very same files.
   * 
   * `partial` also takes a release with the same video and downloads its other files, into a
   * folder of its own that holds hard links to the videos. `security.max_partial_download`
   * limits what it downloads.
   */
  match?: CrossSeedMatch;
};

/**
 * A part with the day it is out by [`ReleaseDates::out_date`], so no page keeps a date
 * rule of its own.
 * 
 * [`ReleaseDates::out_date`]: bowerbird_core::plugin::ReleaseDates::out_date
 */
export type DatedPart = {
  /**
   * The episode's number across seasons as the metadata source gives it (TheTVDB);
   * absent where the source gives none, and the count stands in.
   */
  absolute: number | null;
  /** Searching, its job choosing among releases: its want counts it `choosing`. */
  choosing: boolean;
  id: PartId;
  /** An episode's name from the metadata source. */
  name: string | null;
  number: number | null;
  /** Out today (`part::is_out`): a held part is, whatever its dates. */
  out: boolean;
  /** `YYYY-MM-DD`, UTC; null with no date known. */
  out_date: string | null;
  /** Its release taken, its download not started: its want counts it `queued`. */
  queued: boolean;
  release_dates: ReleaseDates;
  /** From the metadata source; absent when it gives none. */
  running?: Span | null;
  /**
   * Shows numbered by season; `None` for a film, and for a show part a scan adopted by
   * air date or absolute number before any match.
   */
  season: number | null;
  state: PartState;
  title_id: TitleId;
  /**
   * TheTVDB's id of the episode, as of the last match or refresh; absent where the
   * source gives none. Episode orders name episodes by it.
   */
  tvdb_id?: number | null;
  /** Missing, and its last search found only unsure releases for it (`want::unsure`). */
  unsure: boolean;
};

/** The first rung of the ranking on which the chosen release beat the next best. */
export type DecidedBy = "only" | "level" | "score" | "size" | "revision" | "seeders" | "tie";

export type DirectOffer = {
  adapter: AdapterId;
  from: ImportSource[];
  /** A tracker reads it already. */
  here: boolean;
  name: string;
  /** The site's own address. */
  url: string;
};

/** How a site is read without Prowlarr: the adapter and what fills it in. */
export type DirectSite = {
  adapter: AdapterId;
  /**
   * The secrets settings_save can take from Prowlarr, by an adapter's name for each. A person
   * gives the rest.
   */
  keys?: string[];
  /** The site's own address. */
  url: string;
  /** For the tracker's `variables`. */
  variables?: Record<string, string>;
};

/** Who set a warning aside, and when. Not an answer. */
export type Dismissal = {
  /** RFC 3339, UTC. */
  at: string;
  /** The caller, as `Caller` displays. */
  by: string;
};

/** The programs Bowerbird can hand a release to. */
export type DownloadClientKind = "qbittorrent" | "transmission" | "deluge" | "rtorrent";

export type DownloadFile = {
  bytes: number;
  /** Absolute, as Bowerbird sees it: the client maps its own paths if they differ. */
  path: string;
};

/**
 * Where a release is fetched from: a magnet or a torrent URL, as stored and shown.
 * Each of its indexer's secret values stands as a secret marker; only [`Access::fill`]
 * puts them back, in the indexer's fetch.
 */
export type DownloadLink = string;

/**
 * A running download as its client last reported it, without its files, with the parts
 * it is for: what a page shows without asking the client.
 */
export type DownloadProgress = {
  bytes: number | null;
  bytes_done: number | null;
  /** Since the client added it, across its restarts. */
  bytes_downloaded: number | null;
  /** Download speed. */
  bytes_per_second: number | null;
  /** Since the client added it, across its restarts. */
  bytes_uploaded: number | null;
  client_download_id: ClientDownloadId;
  /** Connected peers that lack some piece. */
  leechers: number | null;
  message: string | null;
  /** Every part the download is for. */
  part_ids: PartId[];
  /** 0.0 to 1.0. */
  progress: number;
  /** Share ratio: bytes uploaded over bytes downloaded. */
  ratio: number | null;
  /**
   * RFC 3339, UTC: when the client first gave these figures. Pages show them as of
   * then.
   */
  reported_at: string;
  /** The client's own word for the download's state, e.g. qBittorrent's `stalledDL`. */
  reported_state: string | null;
  /** `None` also when the client cannot tell, e.g. no peers. */
  seconds_left: number | null;
  /** Connected peers that have every piece. */
  seeders: number | null;
  /**
   * The day it is measured over for `downloads.stuck_after`. Absent while the client does
   * not say it downloads.
   */
  slow?: Slow | null;
  /** `queued` waits in the client's queue; the parts are `downloading` either way. */
  state: DownloadState;
  /** No part it is for is wanted any more: its job lets go of it at the worker's next round. */
  stopping: boolean;
  /** Downloading without progress for a while. */
  stuck: Stuck | null;
  /** The whole torrent, files the client leaves out included. */
  total_bytes: number | null;
  upload_bytes_per_second: number | null;
};

export type DownloadState = "queued" | "downloading" | "paused" | "completed" | "error";

/** A download in the client, with the job that holds it. */
export type DownloadSummary = {
  bytes: number | null;
  bytes_done: number | null;
  /** Since the client added it, across its restarts. */
  bytes_downloaded: number | null;
  /** Download speed. */
  bytes_per_second: number | null;
  /** Since the client added it, across its restarts. */
  bytes_uploaded: number | null;
  /** A cross-seed whose files the client still checks: it seeds once every piece is there. */
  checking: boolean;
  client_download_id: ClientDownloadId;
  /**
   * Added over the files of a download from another tracker. title_cancel_download takes its
   * `client_download_id` as `cross_seed`.
   */
  cross_seed: boolean;
  /** The tracker it came from, whose rule `remove_seeded` is. */
  indexer_id: IndexerId | null;
  /** The running or seeding job that added it; none when no job holds it any more. */
  job_id: JobId | null;
  /** Connected peers that lack some piece. */
  leechers: number | null;
  /** A short word where the client says more than `state`, e.g. `stalled`; pages show it as is. */
  message: string | null;
  /** Complete, and its running job places it: nothing cancels it now. */
  moving: boolean;
  /** The client's name for it, mostly the release's. */
  name: string;
  /**
   * 0.0 to 1.0 by contract, unchecked: clients can send NaN or more than 1, so the
   * engine clamps.
   */
  progress: number;
  /** Share ratio: bytes uploaded over bytes downloaded. */
  ratio: number | null;
  /**
   * Its release's name as its tracker listed it; `name` is the client's. Null when no job
   * holds it.
   */
  release_name: string | null;
  /** While it seeds for its job: its tracker's rule, which removes it. */
  remove_seeded: SeedingRule | null;
  /** The client's own word for the download's state, e.g. qBittorrent's `stalledDL`. */
  reported_state: string | null;
  /** `None` also when the client cannot tell, e.g. no peers. */
  seconds_left: number | null;
  /** Connected peers that have every piece. */
  seeders: number | null;
  /**
   * RFC 3339, UTC: when it began seeding for its job, placed from or let go of once
   * complete.
   */
  seeding_since: string | null;
  state: DownloadState;
  /**
   * Every running job holding it has no wanted part left: they let go of it at the worker's
   * next round.
   */
  stopping: boolean;
  /** As its running job's parts last stored it. */
  stuck: Stuck | null;
  title: Title | null;
  /** The whole torrent, files the client leaves out included. */
  total_bytes: number | null;
  upload_bytes_per_second: number | null;
};

/** Why the contract check dropped a listing. */
export type DropReason = "no_name" | "bad_name" | "no_link" | "bad_link" | "no_published_at" | "bad_published_at" | "bad_bytes" | "bad_peers" | "bad_info_url" | "bad_info_hash";

export type EditedMediaPath = {
  download_folder?: string | null;
  id: MediaPathId;
  path: string;
};

/** Trimmed and lowercased. Nothing is ever sent to it. */
export type Email = string;

/** A show's episodes numbered another way, joined to its parts by TheTVDB's episode id. */
export type EpisodeOrder = {
  episodes: OrderedEpisode[];
  order: EpisodeOrderName;
};

/** One of TheTVDB's episode orders besides the aired one, which numbers the parts. */
export type EpisodeOrderName = "dvd" | "absolute" | "alternate" | "regional" | "alternate_dvd" | "alternate_two";

export type ErrorKind = "invalid_input" | "not_found" | "unauthenticated" | "forbidden" | "conflict" | "unavailable" | "internal";

/** An `event_` id. */
export type EventId = string;

/** What the whole chain says about one release. */
export type ExplainedRelease = {
  /** The tracker category given for it; absent when none was. */
  category?: string | null;
  /** Every audio language it holds, and where each comes from; empty when none is stated. */
  languages: ReleaseLanguage[];
  /** The level it meets, 1 being best; absent when the profile refuses it. */
  level: number | null;
  name: string;
  on_target: boolean;
  parsed: ParsedRelease;
  /**
   * A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
   * unknown.
   */
  per_hour: string | null;
  /** Size per part included. */
  quality: Quality;
  /** 1-based. */
  rank: number;
  /**
   * One per rule, in chain order. Before them, for a title in the library, what rules the
   * release out whatever the rules say, such as `refused` or `left_out`.
   */
  rules: RuleDecision[];
  /** What ranks it inside its level; absent when it meets no level. */
  score: Score | null;
  /**
   * The release against the held file it would replace, the first it does not better;
   * absent without one. A release that is not better ranks with the refused, as `decide`
   * would refuse it.
   */
  upgrade?: Comparison | null;
  /**
   * `release_explain`'s is final: `reject` also when every rule accepts the release but it
   * meets no level or does not better the file it would replace.
   */
  verdict: Verdict;
  /** Why it won, or why it lost. */
  why: string;
};

/** Indexers search by these. */
export type ExternalIds = {
  /** With the `tt` prefix. */
  imdb_id: string | null;
  tmdb_id: number | null;
  /** For shows. */
  tvdb_id: number | null;
};

/** Indexers search by these. */
export type ExternalIdsInput = {
  /** With the `tt` prefix. */
  imdb_id?: string | null;
  tmdb_id?: number | null;
  /** For shows. */
  tvdb_id?: number | null;
};

/** One row of a comparison. */
export type Fact = "level" | "source" | "hdr" | "size" | "language" | "tracker" | "score";

/** The facts of the held file or the release, as the comparison read them. */
export type Facts = {
  /** Its name states another language too. */
  beside_another: boolean;
  /** As the profile measured it, a pack over every episode it holds; absent without a size. */
  bytes_per_hour: number | null;
  /** Held parts read as one: the largest of theirs, `bytes_per_hour` the smallest. */
  bytes_per_hour_up_to?: number | null;
  hdr: HdrSeen;
  /** Where its HDR was read; absent with no HDR; on a held file only for a disc image. */
  hdr_from?: HdrFrom | null;
  /** A held file that is incomplete; shown in the level row. */
  incomplete?: boolean;
  language: Language;
  /** 1 is best; absent for a file below every level. */
  level: number | null;
  /** Its own level's max, when a held file's size is over it. */
  over_max?: Rate | null;
  resolution: Resolution | null;
  /** Absent for a file below every level. */
  score?: Score | null;
  source: Source | null;
  /** Its own level's, shown beside its size; absent with no level or no target there. */
  target: Target | null;
  /** Absent when not known: an adopted file's, and `release_explain`'s. */
  tracker: IndexerId | null;
  /** Its name says upscaled; shown in the source row. */
  upscaled?: boolean;
};

/** The tracker a refusal is for alone. */
export type FailedLink = {
  indexer_id: IndexerId;
  /**
   * The link failed again after the tracker had handed over another: refused until
   * forgotten.
   */
  lasting?: boolean;
};

/** A tracker whose every search failed, and why. */
export type FailedTracker = {
  failed: SearchFailure;
  indexer_id: IndexerId;
};

/** A method skipped because the filesystem could not do it. */
export type Fallback = {
  error: string;
  method: PlacementMethod;
};

/** An indexer's feed in `feed_list`. */
export type Feed = {
  /**
   * Listings the last poll's contract check dropped, by reason; an adapter that drops
   * many is out of step with its site.
   */
  dropped: Record<string, number>;
  /** Why the last poll failed; null once a later call worked. */
  error: string | null;
  /** Why the indexer is failing, for any cause. */
  failing: string | null;
  /**
   * Whether the last poll that read the feed may have missed releases: it could not page back
   * to the newest one of the poll before, and moved on.
   */
  gap_open: boolean;
  /** RFC 3339, UTC. */
  gap_opened_at: string | null;
  /**
   * Whether the `new_releases` schedule follows it: without one, only an ask or a first search asks the
   * indexer.
   */
  has_feed: boolean;
  indexer_id: IndexerId;
  matched: number | null;
  /** RFC 3339, UTC. */
  polled_at: string | null;
  /**
   * RFC 3339, UTC: when the daily quota that refused the last poll resets; null when none
   * did. The feed waits for it, which is no failure.
   */
  quota_resets_at: string | null;
  /**
   * New releases the last poll read, and how many of those started a job; null when it
   * read nothing: it failed or waits.
   */
  seen: number | null;
  /**
   * RFC 3339, UTC: since when its feed polls and searches have gone unanswered; null
   * once one answers.
   */
  unanswered_since: string | null;
  /**
   * RFC 3339, UTC: when the pause or pace that held back the last poll ends; null when none
   * did. The feed waits for it, which is no failure.
   */
  waits_until: string | null;
  /** RFC 3339, UTC: when a feed poll, search or link last worked; null while none has. */
  worked_at: string | null;
};

export type FeedbackAdded = {
  feedback_id: FeedbackId;
};

/** A `feedback_` id: one report an agent sent about Bowerbird. */
export type FeedbackId = string;

/** One report, as it was sent. */
export type FeedbackSent = {
  /** The feature, page or tool it is about. */
  about?: string | null;
  doing?: string | null;
  expected?: string | null;
  feedback?: string | null;
  happened?: string | null;
  id: FeedbackId;
  kind?: Kind | null;
  /** RFC 3339, UTC. */
  sent_at: string;
  /** No answer said whether the relay stored it. The same report sent again settles it. */
  unconfirmed: boolean;
};

/**
 * One key of a settings section or a config kind, read from its JSON Schema, so a page
 * draws an input for it without naming the key.
 */
export type Field = {
  /** What a person reads for each of `choices`, in order; empty when the schema names none. */
  choice_names: string[];
  /** For `choice`. */
  choices: string[];
  /** The value when the key is left out; absent when it has none. */
  default: unknown;
  /**
   * The field's doc comment. Its first paragraph is the form's tooltip, one short line;
   * any later paragraphs, a blank line apart, are detail for agents.
   */
  description: string | null;
  /**
   * A value in the form it takes, which an empty input shows: the type's `example`, else
   * its shape's. Absent for a shape picked rather than typed, and for a number: a gray
   * number reads as a value that applies.
   */
  example: string | null;
  /** What it takes, in the words a refused value gets: "a whole number, at least 0". */
  expects: string;
  /** For `group`. */
  fields: Field[];
  /** For `list` and `map`. */
  item: Field | null;
  /**
   * The YAML key, dotted from the section (`tmdb.rate_limit.at_once`) or the
   * item (`rate_limit.at_once`). Empty for a list's or map's `item`. A last `*` stands for every
   * key no other field names, such as a tracker's `api_key`: its adapter names them.
   */
  key: string;
  maximum: number | null;
  /** A span's are in seconds, a size's in bytes. */
  minimum: number | null;
  /** Takes null: the key unset. */
  nullable: boolean;
  /** A regular expression a `text` value matches. */
  pattern: string | null;
  /** An item without it is refused. */
  required: boolean;
  /** Why a save that changes it restarts `serve`; absent when a save applies it at once. */
  restarts: string | null;
  shape: Shape;
};

/** A refusal a page acts on; its `message` holds the words. */
export type FieldCause = {
  code: "unset_secret";
} | {
  code: "unknown_key";
} | {
  code: "secret_not_sent";
} | {
  code: "overlaps";
  media_path_id: MediaPathId;
};

/** One the library holds or a video beside it. */
export type FileAt = {
  media_path_id: MediaPathId;
  path: LibraryPath;
};

/**
 * A downloaded video refused after download, held against the file it would replace:
 * both sides' facts and the row that decided.
 */
export type FileComparison = {
  decided: FileFact;
  /** Absent when nothing is held. */
  held: FileFacts | null;
  new: FileFacts;
};

/** One of two files for one film or episode, with what `file.keep` weighs it by. */
export type FileCopy = {
  bytes: number;
  /** None without a profile to read it under. */
  hdr: HdrSeen | null;
  /** The language it is heard in, as a comparison reads it. */
  language: Language | null;
  media_path_id: MediaPathId;
  /** Why its resolution is not known; none for a file no scan read since this was kept. */
  no_resolution: Unchecked | null;
  path: LibraryPath;
  resolution: Resolution | null;
  /** Its score under its title's profile, as a held file ranks against a release. */
  score: number | null;
  /** The title it is a file of; none for a video the library does not hold. */
  title_id: TitleId | null;
};

/** One row of a [`FileComparison`]. */
export type FileFact = "running" | "audio" | "resolution" | "size";

/** A video as its headers read: a downloaded one, or the held file it would replace. */
export type FileFacts = {
  /** Absent when its tracks were never read. */
  audio: AudioTrack[] | null;
  /** Its own bytes over its running time. */
  bytes_per_hour: number | null;
  resolution: Resolution | null;
  running_seconds: number | null;
};

/** Which metadata source serves films. */
export type FilmSource = "tmdb" | "relay";

/** One finding on one held file. */
export type Finding = {
  /** What the file's `file_incomplete` warning gives as its `cause`. */
  cause?: WarningCause | null;
  /** `duplicate`: this file, then the other title's files for the same film or episode. */
  files?: FileCopy[];
  /** `short` and `long`: the minutes the file runs. */
  found_minutes: number | null;
  /** A person set the file's findings aside; it no longer counts. */
  ignored: boolean;
  kind: FindingKind;
  /** `short` and `long`: the minutes listed for the parts it holds. */
  listed_minutes: number | null;
  /** The file's first row: what `file.replace` and `file.ignore` name. */
  media_file_id: MediaFileId;
  media_path_id: MediaPathId;
  /** `duplicate`: the other title's name and year. */
  other: string | null;
  path: LibraryPath;
  /** `unreadable` and `no_audio`: what was found, as `no audio track`. */
  reason: string | null;
};

/** What is wrong with a held file. */
export type FindingKind = "short" | "long" | "unreadable" | "no_audio" | "duplicate";

/** How a search's results fit the kind, name and year it asked for. */
export type Fit = {
  /** `yes`: the one. `no`: the closest one. `several`: those that fit alike. `none`: empty. */
  ids: ExternalIds[];
  sure: Sure;
};

/** Unset: no error, no failure thrown, and at most half a listing page's listings dropped. */
export type FixtureExpect = {
  failure: string;
} | {
  at_least: number;
};

export type FixtureName = string;

export type FixtureSource = {
  recent: {
    index: number;
    indexer_id: IndexerId;
  };
} | {
  response: RecordedResponse;
} | {
  fixture: {
    adapter: AdapterId;
    name: FixtureName;
  };
};

/** Where a folder of import_get's `unseen` is here. */
export type FolderAnswer = {
  folder: string;
  /** The same folder here: a media path, or a folder in one. Always given: null imports without its files. */
  path?: string | null;
  source: ImportSource;
};

/** What a folder here holds of an [`UnseenFolder`]'s files. */
export type FolderLooked = {
  /** In the same place in it, at another size. */
  files_differ: number;
  /** In the same place in it, at the size the source gives. */
  files_found: number;
  path: string;
  /** Why it is not taken as the same folder; null when it can be. */
  refused: string | null;
};

/** A metadata source's title, and whether Bowerbird has or had it. */
export type Found = {
  /**
   * Set for a title Bowerbird has or had; title_create would change that title, and brings
   * back a `removed` one.
   */
  known: Known | null;
  /**
   * A Search row unless the source searches whole: no parts and no overview. A film found
   * by id or looked up for `running` has its whole part. From a `local` search, a title's
   * own fields: no overview or original name.
   */
  title: TitleMetadata;
};

/** What the names on disk say a `not_imported` path is, as library_unmatched serves it. */
export type FoundOnDisk = {
  /** The absolute numbers episodes are named by. */
  absolute: number[];
  /** The air dates episodes are named by. */
  aired: string[];
  bytes: number;
  files: number;
  /** Read from the folder's name, or in or beside the file. */
  ids: ExternalIds;
  /** Film or show. */
  kind: Kind;
  name: string;
  /** Those of its files, highest first. */
  resolutions: Resolution[];
  /** By season, 0 the specials. Episodes named by air date or absolute number are not in it. */
  seasons: Record<string, SeasonOnDisk>;
  year: number | null;
};

export type FoundRelease = {
  /** Null for what is missing. */
  held: RankedRelease | null;
  /** `S03E07–E09`; null for a film. */
  parts: string | null;
  /** Why it betters the held file; null for what is missing. */
  reason: ComparisonReason | null;
  release: RankedRelease;
  /** With its year. */
  title: string;
  title_id: TitleId;
};

export type Frequency = string;

export type GivenSecret = string | InProwlarr;

/** What found their grabbed release: their `releaseSource`. */
export type GrabbedFrom = "feed" | "search" | "pick" | "push";

/** A state in which Bowerbird cannot do its work until a person fixes something. */
export type HardError = {
  /** The download client's state, as `download_list` reads it; only for `download_client`. */
  client?: ClientState | null;
  /** A person dismissed every one of `warning_ids`, so no list of warnings shows them. */
  dismissed: boolean;
  kind: HardErrorKind;
  /** The kinds with no default media path; empty unless `kind` is `media_path_defaults`. */
  missing: Kind[];
  /** Only for `trackers`. */
  trackers?: TrackersCause | null;
  /**
   * The open warnings that say why, dismissed ones too; empty when nothing is set or every
   * tracker on is Invalid.
   */
  warning_ids: WarningId[];
};

/** What a hard error says is broken. */
export type HardErrorKind = "download_client" | "media_paths" | "trackers" | "media_path_defaults";

/** Subtitles burned into the picture. */
export type HardcodedSubs = "generic" | {
  tagged: string;
};

/**
 * Two facts in one value: whether Dolby Vision is held, and the HDR base under it, if any.
 * `DolbyVision` holds no base.
 */
export type Hdr = "hdr10" | "hdr10_plus" | "dolby_vision" | "hlg" | "dolby_vision_hdr10" | "dolby_vision_hdr10_plus" | "dolby_vision_hlg";

/**
 * Where a release's HDR is read from: what its name states, or its 2160p disc source,
 * whose base is HDR10.
 */
export type HdrFrom = "name" | "source";

/** A side's HDR: none read is `sdr`; a held file not read for it yet is `unread`. */
export type HdrSeen = "sdr" | "unread" | Hdr;

/** A field an update left as the person has it. */
export type HeldBack = {
  /** The one an `update_conflict` is about. */
  field?: string | null;
  id: string;
  kind: string;
  /** Its `name`, or its id. */
  name: string;
  warning_id: WarningId;
};

export type HeldFile = {
  name: string;
  size_gb: number;
};

export type HeldQuality = {
  /** A remux or a full disc, by its name; else none. */
  modifier: Modifier | null;
  /** Why its resolution is not known; none for a file no scan read since this was kept. */
  no_resolution: Unchecked | null;
  /** Set for a cam and the like, which no profile takes. */
  pre_release: Source | null;
  resolution: Resolution | null;
};

/** Why a form sign-in is held. */
export type HoldWhy = "refused" | "unexpected";

/** Why a run had nothing to do. */
export type Idle = "no_feed" | "no_client";

/** What a run did, or has done so far. */
export type ImportCounts = {
  /** Films and shows brought in so far. */
  done: number;
  /** Under a media path that may not be mounted: held, so nothing is wanted for them. */
  files_absent: number;
  files_adopted: number;
  /** Already in the library. */
  files_known: number;
  /**
   * On another title, or other episodes, than the source names, as a scan guessed them:
   * moved there.
   */
  files_moved: number;
  /** Recorded by the source, not on disk. */
  files_not_found: number;
  /** Under no media path: counted, never moved. */
  files_outside: number;
  films: number;
  locked: number;
  shows: number;
  /** Films and shows left out, by reason. */
  skipped_by: Record<string, number>;
  tags_added: number;
  titles_added: number;
  wants_added: number;
};

export type ImportFound = {
  radarr: SourceFound | null;
  sonarr: SourceFound | null;
};

/**
 * The download client and trackers Radarr and Sonarr use. Nothing is saved, and none of them
 * asked, until a person saves them. Their password and key fields are not here.
 */
export type ImportOffers = {
  /** Radarr's where the two differ. */
  client: ClientOffer | null;
  /** Those of their other indexers that an adapter can read, each but for its keys. */
  direct: DirectOffer[];
  /** Those of their indexers that do not come in. */
  left_out: IndexerNotOffered[];
  /** The Prowlarr their indexers come through: once it is connected, each is a tracker. */
  prowlarr: ProwlarrOffer | null;
  /** Their other Torznab indexers. */
  trackers: TrackerOffer[];
};

/** A service an import reads. */
export type ImportSource = "radarr" | "sonarr";

export type InProwlarr = {
  api_key?: string | null;
  prowlarr: number;
  url?: string | null;
};

/** A tracker's config item name. */
export type IndexerId = string;

/** Why an indexer is not offered. */
export type IndexerLeftOut = "usenet" | "kind" | "address" | "off";

export type IndexerNotOffered = {
  from: ImportSource[];
  left_out: IndexerLeftOut;
  name: string;
};

/**
 * A torrent's v1 id: SHA-1 of its `info` dictionary, lowercase hex as qBittorrent
 * reports `hash`.
 */
export type InfoHash = string;

/** An item as its file has it. */
export type Item = {
  /** Non-empty when the running process ignores this item. */
  errors: ValidationError[];
  id: ConfigItemId;
  /**
   * Absent when its file holds nothing under `id`. Keys no field names are left out, and so
   * is the value of each field in `errors`.
   */
  item: unknown;
};

export type Job = {
  /**
   * RFC 3339, UTC: when it chooses among the releases it collects, set once something
   * better than what is held appeared. A running job in `search` or `decide` with this set
   * is choosing.
   */
  choose_at: string | null;
  client_download_id: ClientDownloadId | null;
  /** The download's latest progress while the job is running and the client has it. */
  download: DownloadProgress | null;
  id: JobId;
  /** Why it waits at `fetch`: its media path has no room for the release. */
  no_room?: string | null;
  /** The parts it searches for until `decide`, then the parts its release holds. */
  part_ids: PartId[];
  /** A person picked its release (Choose): nothing replaces it, and a refusal ends the job. */
  picked: boolean;
  /** The chosen release's id and name. */
  release_id: ReleaseId | null;
  release_name: string | null;
  /**
   * Searches it stands for. A search that fails with nothing chosen for the same parts
   * as this job did folds into it, so a part nothing finds keeps one job, not one a day.
   */
  searches: number;
  /**
   * RFC 3339, UTC: when its shadow choice was recorded, not fetched. A running job at
   * Fetch with this set waits.
   */
  shadowed_at: string | null;
  /** The stage it is in, or ended in. */
  stage: Stage;
  /** RFC 3339, UTC. A folded job's first search, and its last. */
  started_at: string;
  state: JobState;
  title_id: TitleId;
  updated_at: string;
  /**
   * The want it was started for; none for an upgrade of a title with no want. The want
   * may be gone since.
   */
  want_id: WantId | null;
};

/** Who canceled the download a job ended on. */
export type JobCanceled = {
  /** Absent when the caller is no longer known by name. */
  by: CallerName | null;
};

/** A `job_` id. */
export type JobId = string;

/** What a failed job came to; served only for failed jobs. Failed is only for the unexpected. */
export type JobOutcome = "nothing_found" | "none_fit" | "canceled" | "failed";

/** A refusal recorded by a job. */
export type JobRefusal = {
  /** No refusal of this job names the release now, so `decide` may take it again. */
  forgotten: boolean;
  reason: string;
  release_name: string;
};

export type JobState = "running" | "succeeded" | "failed" | "canceled";

/** A job with what it is for, so a list can name it without reading each title. */
export type JobSummary = {
  /** A job a person's Cancel and remove ended. It reads Canceled, then who canceled. */
  canceled: JobCanceled | null;
  /**
   * RFC 3339, UTC: when it chooses among the releases it collects, set once something
   * better than what is held appeared. A running job in `search` or `decide` with this set
   * is choosing.
   */
  choose_at: string | null;
  client_download_id: ClientDownloadId | null;
  /** The download's latest progress while the job is running and the client has it. */
  download: DownloadProgress | null;
  id: JobId;
  /** The chosen release's tracker. */
  indexer_id: IndexerId | null;
  /** Its newest step result but those of cross-seeds: what an ended job ended on, and why. */
  last_step: StepResult | null;
  /** Why it waits at `fetch`: its media path has no room for the release. */
  no_room?: string | null;
  /** What a failed job came to; null for any other. */
  outcome: JobOutcome | null;
  /** The parts it searches for until `decide`, then the parts its release holds. */
  part_ids: PartId[];
  /** Where its parts sit in a show, in order; empty for a film. */
  part_numbers: PartNumber[];
  /** A person picked its release (Choose): nothing replaces it, and a refusal ends the job. */
  picked: boolean;
  /** A succeeded job's files now; null for any other. */
  placed: Placed | null;
  /** Its refusals, oldest first, forgotten ones too. */
  refusals: JobRefusal[];
  /** The chosen release's id and name. */
  release_id: ReleaseId | null;
  release_name: string | null;
  /** The chosen release's quality, as its name says. */
  release_quality: Quality | null;
  /** The chosen release's whole size, when the tracker said. */
  release_size: Size | null;
  /** The files its placements replaced, as they were: what an upgrade took the place of. */
  replaced: ReplacedFile[];
  /**
   * Searches it stands for. A search that fails with nothing chosen for the same parts
   * as this job did folds into it, so a part nothing finds keeps one job, not one a day.
   */
  searches: number;
  /**
   * RFC 3339, UTC: when its shadow choice was recorded, not fetched. A running job at
   * Fetch with this set waits.
   */
  shadowed_at: string | null;
  /** The stage it is in, or ended in. */
  stage: Stage;
  /** RFC 3339, UTC. A folded job's first search, and its last. */
  started_at: string;
  state: JobState;
  /**
   * A canceled job whose parts another job took (its `step aside` step). It reads Taken
   * over, not Canceled.
   */
  taken_over: JobTakenOver | null;
  title: Title;
  title_id: TitleId;
  updated_at: string;
  /**
   * The want it was started for; none for an upgrade of a title with no want. The want
   * may be gone since.
   */
  want_id: WantId | null;
};

/** What took a canceled job's parts. */
export type JobTakenOver = {
  /** Who picked it; absent when no one did, or the caller is no longer known by name. */
  by: CallerName | null;
  /** The job that took them. */
  job_id: JobId;
  /** A person picked that job's release. */
  picked: boolean;
};

/** The public key as RFC 7517 writes it. */
export type Jwk = {
  alg: string;
  crv: string;
  kid: string;
  kty: string;
  use: string;
  x: string;
  y: string;
};

/** Why two titles for one film or show stay two (BEHAVIORS.md 8.17). */
export type KeptApart = "ids_differ" | "has_profile" | "locked" | "picked_media_path" | "removed" | "has_want" | "has_download" | "has_warning" | "both_hold" | "held_twice";

/** `film` or `show`. */
export type Kind = "film" | "show";

/** A config kind and every item in its file. */
export type KindItems = {
  /** In the config folder: `profiles.yaml`. */
  file: string;
  items: Item[];
  kind: string;
};

export type Known = {
  /** A canceled want's `ask_again`, as title_read serves it. */
  ask_again: Scope | null;
  /** Not held, and a file of it went from disk (Gone). */
  gone: boolean;
  /** In the library: a file of it is on disk. */
  held: boolean;
  /** Files of a removed title a scan found on disk. */
  kept: number;
  /** While that is `not_matched`, what its last look-up came to. */
  look_up: AttemptOutcome | null;
  /** Taken out of the library; title_create brings it back with its kept files. */
  removed: boolean;
  title_id: TitleId;
  /** Its want, while anything of it is still missing. */
  want_id: WantId | null;
  /** Its want's `state`, by [`WantState::of_title`]. */
  want_state: WantState | null;
};

/** The media path that takes a new title. */
export type Landing = {
  by: LandsBy;
  media_path_id: MediaPathId;
};

export type LandsBy = "tag" | "kind" | "default";

export type Language = "afrikaans" | "albanian" | "arabic" | "bengali" | "bulgarian" | "catalan" | "chinese" | "croatian" | "czech" | "danish" | "dutch" | "english" | "estonian" | "finnish" | "flemish" | "french" | "georgian" | "german" | "greek" | "hebrew" | "hindi" | "hungarian" | "icelandic" | "indonesian" | "irish" | "italian" | "japanese" | "kannada" | "korean" | "latvian" | "lithuanian" | "malayalam" | "marathi" | "mongolian" | "norwegian" | "persian" | "polish" | "portuguese" | "portuguese_br" | "romanian" | "romansh" | "russian" | "serbian" | "slovak" | "spanish" | "spanish_latino" | "swedish" | "tagalog" | "tamil" | "telugu" | "thai" | "turkish" | "ukrainian" | "urdu" | "vietnamese" | "original" | "not_english";

/** Where a release's audio language comes from. */
export type LanguageFrom = "name" | "category" | "tracker";

/**
 * A name a source tags with a language or a country: an alternative title, a translation or
 * the original title. `language` is `None` when the tag names no Language Bowerbird knows.
 */
export type LanguageName = {
  language?: Language | null;
  name: string;
};

/** When an automation last ran, and what its open warnings say. */
export type LastRun = {
  at: string;
  error?: string | null;
  /** Why its last webhook was not sent. It is tried again. */
  webhook_error?: string | null;
};

/** A media path's last scan, whether or not it changed anything. */
export type LastScan = {
  adopted: number;
  /** RFC 3339, UTC. */
  at: string;
  /** The films' and episodes' files it saw, however deep they lie, taken in or not. */
  files: number;
  gone: number;
  known: number;
  /** How long the scan took. */
  seconds: number;
  unmatched: number;
};

/** A secret's last read for use since start: in memory alone (secrets.md). */
export type LastUse = {
  at: string;
  /**
   * A config kind (`tracker`, `jellyfin_sink`) or a part of Bowerbird (`session`, `tmdb`,
   * `tvdb`, `qbittorrent`, `transmission`, `deluge`, `rtorrent`, `oidc`, `sonarr`,
   * `radarr`). `settings` appears in `used_by` alone; no read records it as a last use.
   */
  by: string;
  /** The item's dotted field, or the setting's key. */
  field?: string | null;
  /** The config item. */
  id?: ConfigItemId | null;
};

/** What becomes of the files `shadow_plan` lists. */
export type LeaveUpgrades = "queue" | "lock" | "skip";

/** One rung of a profile. Sizes are per hour of running time. */
export type Level = {
  /**
   * The largest file, per hour of running time.
   * 
   * If empty, double `target`, or no upper limit if that is empty too.
   */
  max?: Rate | null;
  /**
   * The smallest file, per hour of running time.
   * 
   * If empty, half of `target`, or no lower limit if that is empty too.
   */
  min?: Rate | null;
  /** Take a release with HDR before one without. */
  prefer_hdr?: boolean;
  /** Take only a release whose name says Remux or full disc. */
  remux_only?: boolean;
  /**
   * The resolution this level takes.
   * 
   * SD covers 480p, 576p and DVDs of unknown resolution. Any takes every resolution, unknown
   * included.
   */
  resolution: LevelResolution;
  /**
   * Size to aim for, per hour of running time.
   * 
   * The closer a release is, the better. If empty, the largest in range wins and a file in range
   * is kept.
   */
  target?: Rate | null;
};

/** One level's answer for one release, for `profile_check`. */
export type LevelCheck = {
  /** 1 is best. */
  level: number;
  met: boolean;
  on_target: boolean;
  remux_only: boolean;
  resolution: LevelResolution;
  /** In words, with the numbers for the running time given. */
  why: string;
};

/**
 * `sd` is 480p and 576p, and a DVD of unknown resolution; `any` is every resolution,
 * unknown included.
 */
export type LevelResolution = "2160p" | "1080p" | "720p" | "sd" | "any";

/** One rung of a profile. Sizes are per hour of running time. */
export type LevelSummary = {
  /**
   * The largest file, per hour of running time.
   * 
   * If empty, double `target`, or no upper limit if that is empty too.
   */
  max?: Rate | null;
  /**
   * The smallest file, per hour of running time.
   * 
   * If empty, half of `target`, or no lower limit if that is empty too.
   */
  min?: Rate | null;
  /** Take a release with HDR before one without. */
  prefer_hdr?: boolean;
  /** Take only a release whose name says Remux or full disc. */
  remux_only?: boolean;
  /**
   * The resolution this level takes.
   * 
   * SD covers 480p, 576p and DVDs of unknown resolution. Any takes every resolution, unknown
   * included.
   */
  resolution: LevelResolution;
  /**
   * Size to aim for, per hour of running time.
   * 
   * The closer a release is, the better. If empty, the largest in range wins and a file in range
   * is kept.
   */
  target?: Rate | null;
  two_hours: TwoHours;
};

/** What is missing here, beside what Radarr and Sonarr hold. */
export type LibraryCompared = {
  /** Those with anything to count. */
  media_paths: MediaPathCompared[];
  /** Open wants not matched yet: `missing` counts theirs once they are. */
  not_matched: number;
  /**
   * Whether an import read all a Radarr or a Sonarr holds. Until then nothing here is
   * theirs.
   */
  read: boolean;
};

/** Relative to its media path, with `/` between components. */
export type LibraryPath = string;

export type LibrarySearchAction = "start" | "apply" | "cancel" | "dismiss";

export type LibrarySearchState = "none" | "offered" | "searching" | "searched";

/** A held file a known release would replace. */
export type LikelyReplacement = {
  held: ReplacementFile | null;
  /** `S03E07–E09`; null for a film. */
  parts: string | null;
  release: ReplacementFile;
  /** RFC 3339, UTC: the search the release is from. */
  searched_at: string;
  /** With its year. */
  title: string;
  title_id: string;
};

/** How much of `cleanup.delete_at_most` is used. */
export type LimitUsed = {
  /** `cleanup.delete_at_most`. */
  at_most: SizePer;
  /** Deleted in the last day or week, whichever `at_most` counts. */
  bytes: number;
};

/**
 * A list a person follows, defined in `config/lists.yaml`. Each film and show on it that
 * Bowerbird does not have becomes a wanted title.
 */
export type List = {
  /** The Client ID of your own Trakt app. */
  client_id?: SecretName | null;
  /** If the list is read. */
  enabled?: boolean;
  /**
   * Where the list is.
   * 
   * `plex_watchlist` takes `token`, `trakt` takes `client_id`, `user` and `list`, and
   * `address` takes `url`.
   */
  kind: ListSource;
  /**
   * The list's name in its Trakt address.
   * 
   * If empty, the user's watchlist is read.
   */
  list?: string | null;
  /** The profile a new title from it gets. */
  profile: ProfileId;
  /** Tags a new title from it gets. */
  tags?: Tag[];
  /** The `X-Plex-Token` of the account whose watchlist it is. */
  token?: SecretName | null;
  /**
   * The address of a JSON list whose entries hold ids.
   * 
   * A public MDBList list's address ends in `/json`.
   */
  url?: string | null;
  /** The Trakt user name the list belongs to. */
  user?: string | null;
};

export type ListAnswer = {
  /** Why it was not read. */
  error: string | null;
  /** The films and shows on it, when it answered. */
  titles: number | null;
};

/** A list's id: its config item's name. */
export type ListId = string;

/** Why one is not brought in. */
export type ListLeftOut = "kind" | "address";

/** Where a list is read. */
export type ListSource = "plex_watchlist" | "trakt" | "address";

/** What a new tracker using the adapter starts from. */
export type ListedAdapter = {
  /**
   * Who saved the config item: the caller of the newest `config.updated` that wrote it.
   * Absent for one placed at setup and not saved since, and once retention pruned that event.
   */
  by?: CallerName | null;
  /** `adapter_check` on its fixtures. */
  check: ListedCheck;
  /**
   * Bowerbird ships an adapter of this id, and this one is not the same: a person edited
   * it or removed a fixture it came with, or a later version changed what it ships.
   */
  differs_from_shipped: boolean;
  hit_and_run_threshold: Percent | null;
  id: AdapterId;
  name: string | null;
  /** What a new tracker using it is held to: the adapter's, else 10 a minute, 5 at once. */
  rate_limit: RateLimit;
  /** RFC 3339, UTC: when `by` saved it. */
  saved_at?: string | null;
  /**
   * What its sites can be searched for. Empty: they have no search, and only their newest
   * releases are read.
   */
  search: Kind[];
  sign_in: SignIn[];
  url: string | null;
  /** The trackers naming it, on or off. */
  used_by: IndexerId[];
  /** What a tracker using it is searched for while its `search_for` is empty. */
  used_for: Kind[];
  /**
   * What a tracker using it fills in: a secret one as `<name>`, any other as
   * `variables.<name>`.
   */
  variables: Variable[];
};

/** An adapter's check, counted. */
export type ListedCheck = {
  passes: boolean;
  /** Problems found. */
  total: number;
};

export type ListedRelease = {
  /** The one Best would take. */
  best: boolean;
  /**
   * Against each held file it would replace, parts that share a verdict as one. Absent
   * when it replaces none.
   */
  compared?: Comparison[];
  /**
   * A held file of a part asked for came from it. False when unknown, as for an adopted
   * file.
   */
  held: boolean;
  /**
   * The tracker of the copy a pick fetches; another tracker's copy of the same name is
   * the same release.
   */
  indexer_id: IndexerId;
  name: string;
  /** Its name gives a season and no single episodes: a season pack, or its extras. */
  pack: boolean;
  /**
   * A rate, `17.5GB/h`: `size` over the running time of the parts it holds, as the profile
   * judges it. Null without a size or a known running time.
   */
  per_hour: string | null;
  /**
   * A pick may overrule the profile and the rules on seeders, dubs and subtitles, but not a
   * disc image not placed, other episodes, a release refused before for a fault or a shared
   * file. Only a person's may take one read as another film or show, or as extras.
   */
  pickable: boolean;
  quality: Quality;
  /**
   * `ruled_out` in full, as the search's judged step says it: `meets no level of hd: …`.
   * Null when `ruled_out` is null, and for Running and Not wanted.
   */
  reason: string | null;
  /** The rule that rules it out, like `min_seeders`; null when no rule does. */
  rule: string | null;
  /**
   * Why the profile or a rule rules it out, in a word or two; null when nothing does.
   * `Blocked`: its download was canceled, or another picked over it, and a pick may still take it. `Unsure`: its
   * numbers read as several episodes, and a pick settles it for this one.
   */
  ruled_out: string | null;
  /**
   * Its points, ruled out or not. Against a held file, those that count against it: the
   * score `compared` gives, which leaves out `full_season`, and the tracker's when the
   * file's is not known.
   */
  score: number;
  seeders: number | null;
  /** Its whole size. */
  size: Size | null;
};

/** A title as `title_list` lists it. */
export type ListedTitle = {
  /** RFC 3339, UTC: when its newest file arrived; null when it holds none. */
  added_at: string | null;
  /** Bytes of its files on disk, a multi-episode file once. */
  bytes: number;
  /** Its running downloads, one each, by the first episode each covers. */
  downloads: DownloadProgress[];
  /** Library doctor's findings on its held files, by file. */
  findings: Finding[];
  /**
   * Of its files on disk: `unread` when one is, else `sdr` when one has none; null with
   * none on disk.
   */
  hdr: HdrSeen | null;
  /**
   * In the library: at least one of its files is on disk. A title wanted with nothing
   * held yet is only a want.
   */
  held: boolean;
  /**
   * While `want_state` is `not_matched`, what its last look-up came to; null while the first
   * is under way.
   */
  look_up: AttemptOutcome | null;
  /** The media path `media_paths` counts it under. */
  media_path_id: MediaPathId | null;
  /**
   * How many of its files a refused scan found missing from their path, until a scan
   * finds them moved or marks them gone.
   */
  not_found: number;
  /** Of `parts_out`, the ones `available`. */
  parts_available: number;
  /** Parts `missing`, and those a running job holds with a shadow choice. */
  parts_missing: number;
  /**
   * Parts out and not `skipped`, whether a want covers them or they are already in the
   * library.
   */
  parts_out: number;
  /**
   * What held parts count against, on the card and by [`PartCounts::complete`]: the parts
   * [`counted_out`]. Every episode out, `skipped` ones too, and a special only once wanted
   * or held; a show's seasons add up to its title's.
   */
  parts_out_all: number;
  /** Parts `processing`: fetched, their files being put in place. */
  parts_processing: number;
  /** Parts not out yet and not `skipped`; not in `parts_out`. */
  parts_unreleased: number;
  /**
   * Bytes per hour of its files on disk at the levels of its profile they meet, else at the
   * first, a show's averaged over its episodes; null when none of those has a `target`.
   */
  per_hour: number | null;
  /**
   * The lowest resolution of its files on disk; null when one of them has none read,
   * or none is on disk.
   */
  resolution: Resolution | null;
  /** Those levels' `target` in bytes per hour, averaged as `per_hour` is. */
  target: number | null;
  /** What those files would weigh at their targets, a multi-episode file once. */
  target_bytes: number | null;
  title: Title;
  /** `cut_short`, `empty` or `unreadable` when one of its files on disk is: not whole. */
  unchecked: Unchecked | null;
  /** A running job holds one of its `available` parts: an upgrade. */
  upgrading: boolean;
  /** Its want's `state`, by [`WantState::of_title`]. */
  want_state: WantState | null;
  /** The `wants_better` filter keeps it. */
  wants_better: boolean;
  /** The `warned` filter keeps it. */
  warned: boolean;
  /**
   * What a player last said was watched of it; null when never watched, or no player
   * syncs watch data.
   */
  watched: WatchData | null;
};

export type ListedTracker = {
  /**
   * Only for one reached through Prowlarr that an adapter can read without it. To do so, save
   * the tracker with these, its keys and no `prowlarr`.
   */
  direct?: DirectSite | null;
  id: IndexerId;
  /** What a page calls it: its own `name`, else its adapter's, else its id. */
  name: string;
  /** Only with a `rate_limit.daily`. */
  quota?: QuotaToday | null;
  /** Its own, else its adapter's, else 10 a minute, 5 at once. */
  rate_limit: RateLimit;
  /**
   * Its rate limit refuses every call until then: a pause after a 429 or a 503's
   * Retry-After, or the day's quota spent.
   */
  refused_until?: string | null;
  /** The rule Bowerbird follows: its own, else unmanaged. */
  remove_seeded: SeedingRule;
  /** No form sign-in is tried until `sign_in_hold_clear` or its access changes. */
  sign_in_hold?: SignInHold | null;
  /**
   * Made with its access as it is now: a form sign-in's site session or hold, else the
   * site's last answer to its key.
   */
  standing: Standing;
};

/** A want as `title_list_wanted` lists it. */
export type ListedWant = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * While canceled, the scope Ask again sets: the one it had before its cancel, or the
   * whole title when no record of that is kept.
   */
  ask_again?: Scope | null;
  /**
   * While nothing is held, the best release its last search saw and did not take: one for
   * a film, and for a show one per season of which nothing is held.
   */
  best_seen: BestSeen[];
  /** Jobs collecting releases better than what is held, to choose among at `choose_at`. */
  choosing: Choosing[];
  id: WantId;
  /** Its last search, or while it is not matched its last match try. */
  last_attempt: Attempt | null;
  /**
   * RFC 3339, UTC: when the worker's match of a pending want is due. Absent once matched
   * and while it needs a match.
   */
  match_at?: string | null;
  /** False until a metadata source matches the title; the parts come with the match. */
  matched: boolean;
  /**
   * For its missing parts whose last search took nothing, what that search saw, newest
   * first.
   */
  missed: Missed[];
  /** Why no job searches for it: null while one may. */
  not_searched: NotSearched | null;
  /**
   * `YYYY-MM-DD`, UTC: the day its first part not out yet is out. Absent when every part
   * is out or none not out yet is dated.
   */
  out_date?: string | null;
  /**
   * Parts whose release a person picked: no better one replaces their file until the
   * person asks again.
   */
  picked: PartId[];
  progress: WantProgress;
  /** The read-only media path it waits on, while its `state` is `read_only`. */
  read_only_media_path?: MediaPathId | null;
  /** Releases refused for its missing parts, each counted once. */
  refusals: number;
  /**
   * `YYYY-MM-DD`, UTC: the day its first part in scope is out, or was. Absent when none
   * is dated.
   */
  released?: string | null;
  scope: Scope;
  /**
   * RFC 3339, UTC: when the worker's next search for one of its parts starts, as the
   * pacing stands now. Absent while one runs and when nothing would search it.
   */
  search_at?: string | null;
  /** When a job last searched for any of its parts; RFC 3339, UTC. */
  searched_at?: string | null;
  /** One word for where it stands, the same in every answer and on every page. */
  state: WantState;
  /** Its title as `title_list` counts it, so a page draws it as the library does. */
  summary: TitleSummary;
  title: Title;
};

/**
 * One release as a site reports it. Read with unknown fields refused, so a misspelled
 * field fails the page instead of passing as absent. Every field is optional here: the
 * contract check, not serde, drops a listing that lacks a required one.
 */
export type Listing = {
  bytes: number | null;
  /** The site's category it is listed under, as the site names it, such as `film_hun`. */
  category: string | null;
  ids: ListingIds | null;
  /**
   * 40 hex digits: the v1 info hash, or the v2 one cut to 20 bytes. A fetched torrent
   * file whose hash differs refuses the release.
   */
  info_hash: string | null;
  info_url: string | null;
  /**
   * The audio language the site's category states, such as a dubbed-audio category's.
   * Leave it out when the category says nothing of the audio. A release holds it beside
   * the languages its name states. `not_english` for a category that says only that.
   */
  language: Language | null;
  leechers: number | null;
  /** A magnet or an http(s) URL. May hold secret markers, on the indexer's hosts alone. */
  link: string | null;
  name: string | null;
  /** RFC 3339. Required on a feed page: the cursor stops on it. */
  published_at: string | null;
  /** Absent is unknown, `0` is none; never defaulted. */
  seeders: number | null;
  /** The site's own torrent id; joins the release id (rule C). */
  site_id: SiteText | null;
};

/** The field that dropped a listing and its value, secrets as markers. */
export type ListingDrop = {
  field: string;
  reason: DropReason;
  /** Absent when the field was missing. */
  value: string | null;
};

/** `0` or `tt0` is absent. */
export type ListingIds = {
  imdb_id: SiteText | null;
  tmdb_id: number | null;
  tvdb_id: number | null;
};

/** What the contract made of one listing: the fields it gave, and why it was dropped. */
export type ListingReport = {
  dropped?: ListingDrop | null;
  name: string | null;
  /** The listing fields the adapter filled, e.g. `ids.imdb_id`. */
  read: string[];
};

/** An event as the event log holds it. What the bus carries and sinks send. */
export type LoggedEvent = {
  /** RFC 3339, UTC. */
  happened_at: string;
  id: EventId;
} & ({
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  name: "title.requested";
  want: Want;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "title.identified";
  want: Want;
} | {
  /** The name of the automation, when one did it. */
  automation?: string | null;
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  name: "title.scope_updated";
  skipped: PartChange[];
  unskipped: PartChange[];
  want: Want;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** The profiles and what the change did, e.g. `profile hd → 4k · searching 1 for better`. */
  change: string;
  name: "title.profile_updated";
  title: Title;
} | {
  /** The names of the automations that did it, e.g. `Daily, Anime`. */
  automation?: string | null;
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /**
   * `tagged <new> · untagged <gone> · not added <too long>: at most 40 characters`, each
   * only when some are.
   */
  change: string;
  name: "title.tags_updated";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** `renamed from <old> · new poster`, only what changed. Tags have `title.tags_updated`. */
  change: string;
  name: "title.metadata_refreshed";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** In words, e.g. `matched`, `needs a match`, `merged Dune (2021)`. */
  change: string;
  name: "title.match_updated";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** `media path <old> → <new>`. */
  change: string;
  name: "title.media_path_updated";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  name: "title.locked";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** What it did besides, e.g. `searching 4 for better`. */
  change: string | null;
  name: "title.unlocked";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** Which: `asked again`, `back in the library` or `reopened`. */
  change: string;
  name: "title.reopened";
  title: Title;
} | {
  name: "title.completed";
  parts: Part[];
  want: Want;
} | {
  /** The name of the automation, when one did it. */
  automation?: string | null;
  /** The caller, as `Caller` displays. */
  by: string;
  name: "title.request_canceled";
  want: Want;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  /** The files deleted, absolute; empty when none were. */
  files: string[];
  /** Its files were deleted from disk, as `storage.delete_files_of_removed_titles` permits. */
  files_deleted: boolean;
  /** Files the guard refused to delete, each with why; they stay on disk. */
  kept: string[];
  name: "title.removed";
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  /** The files taken out, relative to their media paths. */
  dropped: string[];
  /** The files deleted, absolute; empty when none were. */
  files: string[];
  /** They were deleted from disk; otherwise they stay and are ignored. */
  files_deleted: boolean;
  media_path_id: MediaPathId;
  name: "title.deduplicated";
  /** The kept file, relative to its media path. */
  path: string;
  /** The kept file's title. */
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  /** The files deleted, absolute. */
  files: string[];
  /** Files the guard refused to delete, each with why; they stay on disk. */
  kept: string[];
  name: "season.deleted";
  seasons: number[];
  title: Title;
} | {
  /** The name of the automation. */
  automation: string;
  /** `automation`. */
  by: string;
  name: "title.cleanup_marked";
  title: Title;
} | {
  /** The name of the automation. */
  automation: string;
  /** `automation`. */
  by: string;
  name: "season.cleanup_marked";
  season: number;
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  name: "title.cleanup_approved";
  title: Title;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  name: "season.cleanup_approved";
  season: number;
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "title.kept";
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "season.kept";
  season: number;
  title: Title;
} | {
  bytes: number;
  /** The files deleted, absolute. */
  files: string[];
  /** Files that stay on disk, each with why. */
  kept: string[];
  name: "title.cleaned_up";
  reason: CleanupReason;
  title: Title;
} | {
  bytes: number;
  /** The files deleted, absolute. */
  files: string[];
  /** Files that stay on disk, each with why. */
  kept: string[];
  name: "season.cleaned_up";
  reason: CleanupReason;
  season: number;
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  /** Copied to another file system, then the old files deleted; else one rename. */
  copied: boolean;
  /** 0 when it had none: only its media path changed. */
  files: number;
  from: MediaPathId;
  /**
   * The title's folder before and after the move, absolute; the media path's own when it
   * had no file.
   */
  from_folder: string;
  name: "title.moved";
  title: Title;
  to: MediaPathId;
  to_folder: string;
} | {
  name: "warning.raised";
  warning: Warning;
} | {
  answer: WarningAnswer;
  /** The caller, as `Caller` displays. */
  by: string;
  name: "warning.answered";
  warning: Warning;
} | {
  name: "warning.closed";
  /** The save that closed a `webhook_failed`; absent when a webhook was sent. */
  saved?: WebhookSave | null;
  warning: Warning;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "warning.dismissed";
  warning: Warning;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "warning.restored";
  warning: Warning;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  changes: ConfigChange[];
  /** Dotted keys as the save named them. */
  keys: string[];
  name: "config.updated";
  /** Set when a start of a newer Bowerbird brought its changes to a config file. */
  update?: ConfigUpdate | null;
  /** Each setting under `keys` with its value before and after. */
  values: ChangedValue[];
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "secret.saved";
  secret: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "secret.removed";
  secret: string;
} | {
  /** The user who allowed or made it, as `Caller` displays. */
  by: string;
  name: "token.added";
  /** What it may do. */
  scopes: TokenScope[];
  /** The token's name: the agent's, or as typed. */
  token: string;
  token_id: TokenId;
  /** The email of the user it signs in as. */
  user: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "token.removed";
  /** The token's name: the agent's. */
  token: string;
  token_id: TokenId;
  /** The email of the user it signed in as. */
  user: string;
} | {
  /** The scopes turned on. */
  added: TokenScope[];
  /** The person, as `Caller` displays. */
  by: string;
  name: "token.changed";
  /** The scopes turned off. */
  removed: TokenScope[];
  /** The token's name: the agent's, or as typed. */
  token: string;
  token_id: TokenId;
  /** The email of the user it signs in as. */
  user: string;
} | {
  /** The token, as `Caller` displays. */
  by: string;
  name: "token.refused";
  /** The operation it called. */
  operation: string;
  /** Every scope it lacks. */
  scopes: TokenScope[];
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "user.removed";
  user_id: UserId;
  /** What Activity called them: their display name, else their email. */
  user_name: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  name: "user.added";
  /** The user's email. */
  user: string;
  user_id: UserId;
  /** What Activity called them when added, as `user.removed`'s. */
  user_name: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  /** The new display name, when it changed. */
  display_name: string | null;
  name: "user.changed";
  /** The password changed. */
  password: boolean;
  /** The user's email. */
  user: string;
  user_id: UserId;
  /** What Activity called them before the change, as `user.removed`'s. */
  user_name: string;
} | {
  /** The caller who picked it, as `Caller` displays; none when `decide` chose it. */
  by: string | null;
  job_id: JobId;
  name: "title.matched";
  /** Every part the release holds that the job takes. */
  parts: Part[];
  release_id: ReleaseId;
  release_name: string;
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
  /** Why `decide` chose it, from the job's `chosen` step. None: a person's pick. */
  why?: ChosenWhy | null;
} | {
  indexer_id: IndexerId;
  job_id: JobId;
  /** `Level 1, 2160p`, from `decide`'s step; none when no step of the job judged it. */
  level_name: string | null;
  name: "title.shadow_matched";
  parts: Part[];
  /** Read from the name; `size` is bytes per part. */
  quality: Quality;
  release_id: ReleaseId;
  release_name: string;
  /** The name of the same job's earlier shadow choice, which this better one replaces. */
  replaces: string | null;
  /** The release's bytes, when the tracker said. */
  size: number | null;
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
} | {
  client_download_id: ClientDownloadId;
  job_id: JobId;
  name: "title.download_started";
  parts: Part[];
  release_id: ReleaseId;
  release_name: string;
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
} | {
  /** The files placed, absolute, as Bowerbird sees them. */
  files: string[];
  job_id: JobId;
  name: "title.placed";
  parts: Part[];
  release_id: ReleaseId;
  release_name: string;
  /** The library files an upgrade's placement replaced. */
  replaced: ReplacedFile[];
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
} | {
  /**
   * The caller who canceled its download, as `Caller` displays; none when Bowerbird
   * refused it.
   */
  by: string | null;
  cause: RefusalCause;
  job_id: JobId;
  name: "title.refused";
  parts: Part[];
  reason: string;
  release_id: ReleaseId;
  release_name: string;
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
} | {
  cause: RefusalCause;
  job_id: JobId;
  name: "title.download_replaced";
  parts: Part[];
  reason: string;
  release_id: ReleaseId;
  release_name: string;
  replacement: string;
  title: Title;
  /** The want the job is for; none for an upgrade of a title with no want. */
  want_id: WantId | null;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  cleared: number;
  name: "title.refusal_cleared";
  part: Part;
  title: Title;
} | {
  adopted: number;
  /** The caller of `library_scan`; `None` when Bowerbird scanned on its own. */
  by?: string | null;
  /** Media files found missing from disk and marked gone. */
  gone: number;
  /** Files already recorded by an earlier scan or placement. */
  known: number;
  media_path_id: MediaPathId;
  name: "media_path.scanned";
  /**
   * Files found replaced at their own path, as they were recorded; what is there now
   * counts in `adopted`.
   */
  replaced?: ReplacedFile[];
  /** Titles that got a newly adopted media file. */
  titles: number;
  unmatched: number;
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  /** What an import moved, e.g. `2 files moved here from Dune (1984)`. */
  change: string | null;
  /** The one file a person matched; none for an import's. */
  file: MatchedFile | null;
  name: "title.file_matched";
  title: Title;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  media_path_id: MediaPathId;
  name: "library.ignored";
  path: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  media_path_id: MediaPathId;
  name: "library.unignored";
  path: string;
} | {
  /** The caller, as `Caller` displays. */
  by: string;
  indexer_id: IndexerId;
  name: "tracker.auth_hold_cleared";
} | {
  /** The sink's config kind, e.g. `jellyfin_sink`. */
  kind: string;
  name: "sink.failed";
  reason: string;
  /** Not `id`, which is the event's own beside it in a [`crate::LoggedEvent`]. */
  sink_id: ConfigItemId;
} | {
  events: number;
  jobs: number;
  name: "history.pruned";
} | {
  /** The caller of `schedule_run`; none when it ran on time. */
  by: string | null;
  /** What started it, when neither its time nor a caller did. */
  cause: RunCause | null;
  failed: boolean;
  name: "schedule.ran";
  /** What the run did, or why it failed, in a few words. */
  outcome: string;
  run_id: ScheduleRunId;
  /** The schedule's name, e.g. `library_scan`. */
  schedule: ScheduleName;
  schedule_id: ScheduleId;
  /** RFC 3339, UTC. */
  started_at: string;
} | {
  by: string;
  enabled: boolean;
  name: "schedule.changed";
  /** RFC 3339, UTC; absent while off. */
  next_run_at: string | null;
  schedule: ScheduleName;
  schedule_id: ScheduleId;
  /** Each of `enabled` and `when` that changed. */
  values: ChangedValue[];
  when: Span;
} | {
  by: string;
  name: "onboarding.skipped";
} | {
  /** The caller, as `Caller` displays; none when Bowerbird did it. */
  by: string | null;
  files_adopted: number;
  files_outside: number;
  films: number;
  name: "import.finished";
  shows: number;
  tags_added: number;
  titles_added: number;
  /** Set Locked. */
  titles_set: number;
  wants_added: number;
});

export type MatchAttempt = {
  /** RFC 3339, UTC. */
  attempted_at: string;
  /** Tries in a row the metadata source answered; the wait before the next grows with it. */
  attempts: number;
  /** Best first. Pass one's id to title_update as match_ids. */
  candidates: TitleMetadata[];
  /** One of its files on disk; absent when it holds none. */
  file: AttemptFile | null;
  /** The ids looked up one by one, as `tmdb:693423`, when all found nothing. */
  ids_tried: string[];
  kind: Kind;
  /** The title as named. */
  name: string;
  /**
   * The metadata source answered and nothing fits its name and year; otherwise the
   * call failed, and the worker tries again soon.
   */
  not_found: boolean;
  reason: string;
  title_id: TitleId;
  /** The pending want; absent for a title a scan adopted, which has none. */
  want_id: WantId | null;
  year: number | null;
};

/** The file a `title.file_matched` names. */
export type MatchedFile = {
  media_path_id: MediaPathId;
  /** Relative to the media path. */
  path: string;
};

/** A `media_file_` id. */
export type MediaFileId = string;

/** Where a title's files go, and why. */
export type MediaPathChoice = {
  /**
   * Every media path whose tags the title has, in order. A person may pick any of them
   * at title_create.
   */
  matches: MediaPathId[];
  media_path_id: MediaPathId;
  /** The media path's absolute path. */
  path: string;
  reason: MediaPathReason;
  /** The tags that chose it; null unless `reason` is `rule`. */
  tags: Tag[] | null;
};

/** One media path's films and episodes. */
export type MediaPathCompared = {
  /** Of `theirs`, those with a file here. */
  found: number;
  /** Null for what no title here holds: its files lie under no media path. */
  media_path_id: MediaPathId | null;
  /** Wanted with no file here: what a search for the missing takes. */
  missing: number;
  /** Those Radarr or Sonarr has a file for. */
  theirs: number;
  /** The films and shows with any of `theirs` not `found`. */
  titles_not_found: number;
};

/** What the store holds in a media path. */
export type MediaPathHeld = {
  /** Those files' bytes. */
  bytes: number;
  /**
   * Live files in the media path, not a removed title's kept ones: the library lists
   * neither. Nor not found ones: a refused scan did not find them.
   */
  files: number;
  /** The films of `titles`. */
  films: number;
  /** The shows of `titles`. */
  shows: number;
  /** Held titles with a live file in the media path, found or not. */
  titles: number;
};

/** As media_path_list names it. */
export type MediaPathId = string;

/** A media path a person may pick for a title at title_create. */
export type MediaPathOffer = {
  media_path_id: MediaPathId;
  /** Its last probe found it read-only: title_create refuses it. */
  read_only: boolean;
};

/** A media path's last probe. */
export type MediaPathProbe = {
  /** Why the probe could not write in the media path. */
  error?: string | null;
  found?: StorageProbe | null;
  /**
   * A person answered `keep` to its `read_only` warning; a probe that can write there
   * clears it. Set by [`keep_read_only`].
   */
  kept?: boolean;
  media_path_id: MediaPathId;
  /** The path probed; a probe of another path says nothing about this one. */
  path: string;
  /** RFC 3339, UTC. */
  probed_at: string;
};

export type MediaPathReason = "already_there" | "picked" | "rule" | "default";

export type MediaPathStatus = {
  /**
   * Files are copied here from its download folder, so each takes its space twice. False also
   * until the copy check has an answer.
   */
  copies: boolean;
  /** The kinds it is the last to take: a title no other takes goes here. */
  default_for: Kind[];
  /** Where the download client saves its downloads, as config gives it; absent when none is its own. */
  download_folder?: string | null;
  /** Whether new films go here, as config gives it. */
  films: boolean;
  /**
   * Room left on its filesystem ([`crate::gauges::Space`]), read on each call. Absent when
   * the folder cannot be read or does not answer in 2 s.
   */
  free?: Size | null;
  /** What the store holds in it now, not what the last scan saw. */
  held: MediaPathHeld;
  /** The last scan of the path. Absent until scanned. */
  last_scan?: LastScan | null;
  media_path_id: MediaPathId;
  path: string;
  /**
   * What placing a file here can do, found by trying each method once with a small file
   * at startup and after a config change. Placement does not read it: it tries again for each
   * file. Absent until the worker of a running `serve` has probed this path.
   */
  probe?: MediaPathProbe | null;
  /** How far that scan is; absent while none runs. */
  progress?: ScanProgress | null;
  /** The probe found it read-only: nothing can be placed there. */
  read_only: boolean;
  /**
   * Why scans refuse the path: the latest scan's refusal, kept until a scan of it
   * succeeds; or, as the disk is now, an overlap with another media path or one of
   * Bowerbird's own folders, which placements refuse too.
   */
  refused?: ScanRefusal | null;
  /** What a save without it would refuse; empty when it can be removed. Not the scan's `refused`. */
  remove_refused: string[];
  /** A scan of it runs now; `last_scan` is the one before. */
  scanning: boolean;
  /** Whether new shows go here, as config gives it. */
  shows: boolean;
  /** Which of them go here, by their tags, as config gives them. */
  tags: Tag[][];
  /** Its filesystem's size; absent with `free`. */
  total?: Size | null;
};

/** A media path and how many titles `title_list` lists under it. */
export type MediaPathTitles = {
  media_path_id: MediaPathId;
  /** On the first page (`offset` 0) only. */
  titles: number | null;
};

/** An `Unmatched` with its media path, as library_unmatched lists it. */
export type MediaPathUnmatched = {
  /**
   * For an `extra_video`: the held file, then this one, to keep one of with `file.keep`.
   * Read when listed, never stored.
   */
  files?: FileCopy[];
  /**
   * For a `not_imported` path: what its names say it is, and what it holds. Read when
   * listed, never stored.
   */
  found?: FoundOnDisk | null;
  media_path_id: MediaPathId;
  path: LibraryPath;
  reason: Unmatchable;
  /**
   * With `running`: what its headers say, a film's pieces added up. None for a show, or
   * while a file is unread. Never stored.
   */
  running_seconds?: number | null;
  /** For a `removed` file, the title it was kept from. Read when listed, never stored. */
  title_id?: TitleId | null;
};

/** Which service a metadata source asks. */
export type MetadataSourceName = "tmdb" | "tvdb" | "relay";

/** Distinct releases ruled out for one reason. */
export type MissCause = {
  releases: number;
  /** The rule, when `ruled_out` is `rules`. */
  rule: string | null;
  ruled_out: RuledOut;
};

/**
 * What a `decide` that took nothing saw: the failed `choose` step's detail, and what
 * `title_read` and `title_list_wanted` answer for a want's missing parts.
 */
export type Missed = {
  /**
   * Indexers that answered this search, or whose releases were judged (by feed or
   * collected earlier). 0 with none unsearched is no indexer asked; `releases` 0 with
   * some answering is Nothing found.
   */
  asked: number;
  /** The best release that missed, absent when none held the parts. */
  best: BestMissed | null;
  /** Why none was taken, the cause of most releases first. */
  causes: MissCause[];
  job_id: JobId;
  /** Why none was taken, in a few words: `3 found, outside the profile, 1 with no seeders`. */
  lead: string;
  /** What the search came to: `failed` when no tracker answered. */
  outcome: JobOutcome | null;
  /** The parts the job looked for. */
  part_ids: PartId[];
  profile_id: ProfileId;
  /** Distinct releases judged: one two indexers offered counts once. */
  releases: number;
  /**
   * What each search asked and how many releases it brought, so an empty site reads
   * apart from a query it does not understand.
   */
  terms: SearchTerms[];
  /** Indexers that could not be searched, so `releases` may be short. */
  unsearched: IndexerId[];
  /** The parts every release that held them held only as unsure: their page says Unsure. */
  unsure: PartId[];
};

/** The run mode, not `CollectMode`. */
export type Mode = "active" | "shadow";

export type Modifier = "screener" | "regional" | "remux" | "disc" | "raw";

/** As the plan gave it. */
export type MoveFile = {
  bytes: number;
  method: MoveMethod;
  /** The same in both media paths. */
  path: LibraryPath;
  /**
   * Its download seeds and it is hard-linked: a copy costs its size until the
   * download leaves.
   */
  seeding: boolean;
};

/** How a file gets to the other media path. */
export type MoveMethod = "rename" | "copy";

export type MoveRefusal = {
  cause: MoveRefused;
  /** The values behind it, e.g. the space needed and free; empty when the cause says all. */
  reason: string;
};

/** Why Move to refuses. */
export type MoveRefused = "read_only" | "shadow" | "busy" | "absent" | "overlap" | "taken" | "no_room" | "other_kind" | "shared_folder" | "loose" | "split" | "changed";

/** Why one is not brought in. */
export type NameLeftOut = "no_title_year" | "no_episode" | "no_season" | "renaming_off" | "no_setting" | "spaces" | "other";

/** A site of a Prowlarr that a tracker can read without it. */
export type NamedDirectSite = {
  direct: DirectSite;
  name: string;
  /** Its number in Prowlarr. */
  prowlarr: number;
  /** For a new tracker's `search_for`. */
  search_for: PlacementRule[];
};

/**
 * Where the metadata source placed a title among the results sharing its kind, name and
 * year. A folder Bowerbird makes for any but the first carries the title's id.
 */
export type Namesakes = {
  /** How many share the name and year, this one included. */
  of: number;
  /** 1 for the source's first. */
  place: number;
};

/** Why something approved for cleanup stays while room is needed. */
export type NotDeleted = "shadow" | "over_limit" | "limit_reached" | "not_loaded" | "read_only" | "moving" | "changed" | "shared" | "refused" | "not_found";

/**
 * Why no job searches for a title, named as the [`WantState`] it shows as; Quota spent
 * shows beside its state.
 */
export type NotSearched = "no_tracker" | "not_matched" | "read_only" | "not_loaded" | "no_place" | "canceled" | "quota_spent" | "rate_limited" | "unanswered";

/** How the setup and sign-in pages draw the OIDC button. */
export type OidcButton = "absent" | "disabled" | "enabled";

/** A step of onboarding, before Complete, which ends it. */
export type OnboardingStep = "import" | "client" | "paths" | "scan" | "trackers";

/** The one error every surface renders. `hint` is the suggested fix, for agents. */
export type OperationError = {
  hint?: string | null;
  kind: ErrorKind;
  /**
   * The scopes the caller's token lacks, when that refused the call. It tells the
   * refusal from a `forbidden` another service gave.
   */
  lacks?: TokenScope[];
  message: string;
};

/** Where one episode sits in an episode order. */
export type OrderedEpisode = {
  number: number;
  season: number;
  tvdb_id: number;
};

/** Another site switched on in a Prowlarr. */
export type OtherSite = {
  /** Why it cannot be a tracker. Null for one that is read through Prowlarr alone. */
  left_out: SiteLeftOut | null;
  name: string;
  /** The name of the tracker that reads it, for `tracker`. */
  tracker?: string | null;
  url: string | null;
};

/** What the parser reads from a release name. */
export type ParsedRelease = {
  /** A part's place counting across all seasons, as anime names it. */
  absolute_numbers: number[];
  /** A daily show's part, `YYYY-MM-DD`. */
  air_date: string | null;
  /** As written, e.g. `Director's Cut`. */
  edition: string | null;
  /** The words between a show's numbering and its tags, read as the episode's name. */
  episode_name: string | null;
  /** A pack of extras (`S08.EXTRAS`, `S02.Featurettes`): it holds no part. */
  extras: boolean;
  group: string | null;
  hardcoded_subs: HardcodedSubs | null;
  /** Audio languages named in the release, in order of appearance. */
  languages: Language[];
  /** Numbers within the season, as `Part::number`. Empty for a season pack. */
  numbers: number[];
  quality: Quality;
  revision: Revision;
  /** The `2` of `S03 Part 2` or `S03 Vol.2`: some of the season's parts, not which. */
  season_part: number | null;
  /** Empty for a film. Several for a multi-season pack; `0` holds specials. */
  seasons: number[];
  /** It says `MULTi`, `DUAL` or the like: more than one audio track, listed or not. */
  several_tracks: boolean;
  /** The primary title first, then alternatives split on `AKA` or ` / `. */
  titles: string[];
  year: number | null;
};

export type Part = {
  /**
   * The episode's number across seasons as the metadata source gives it (TheTVDB);
   * absent where the source gives none, and the count stands in.
   */
  absolute: number | null;
  id: PartId;
  /** An episode's name from the metadata source. */
  name: string | null;
  number: number | null;
  release_dates: ReleaseDates;
  /**
   * Shows numbered by season; `None` for a film, and for a show part a scan adopted by
   * air date or absolute number before any match.
   */
  season: number | null;
  state: PartState;
  title_id: TitleId;
  /**
   * TheTVDB's id of the episode, as of the last match or refresh; absent where the
   * source gives none. Episode orders name episodes by it.
   */
  tvdb_id?: number | null;
};

/**
 * A part a scope change moves into or out of `skipped`: the part as it was, and its new
 * state.
 */
export type PartChange = {
  part: Part;
  to: PartState;
};

/** A `part_` id: one film or one episode. */
export type PartId = string;

export type PartMetadata = {
  /** The episode's number counted across seasons, when the source gives one (TheTVDB). */
  absolute?: number | null;
  name: string | null;
  number: number | null;
  release_dates: ReleaseDates;
  /** What a level's sizes per hour are measured against. */
  running_minutes: number | null;
  /** `None` for a film, as on `Part`. */
  season: number | null;
  /** TheTVDB's id of the episode, when the source gives one (TheTVDB). */
  tvdb_id?: number | null;
};

/** One episode. */
export type PartNumber = {
  number: number;
  season: number;
};

export type PartState = "unreleased" | "missing" | "searching" | "downloading" | "processing" | "available" | "skipped";

/** An `available` part a running job holds: an upgrade. */
export type PartUpgrade = {
  job_id: JobId;
  part_id: PartId;
};

/** A film, show or season that is marked and has files, or a season kept under a marked show. */
export type Pending = {
  /** RFC 3339, UTC: when its newest file came. */
  added_at: string;
  /** Null until a person or the timer approves it. */
  approved_at: string | null;
  /** When the timer approves it; null once approved and while the timer is off. */
  approves_at: string | null;
  /** Of its files, without those of a show's seasons that have a row of their own. */
  bytes: number;
  /** A kept season, which its show's mark leaves out. */
  keep: boolean;
  /** Null for what is kept. */
  marked_at: string | null;
  /** Room is needed, and why the last look did not delete it all the same. Null otherwise. */
  not_deleted: NotDeleted | null;
  /** Null for the film or the whole show. */
  season: number | null;
  title: Title;
  /**
   * What approving a whole show covers beyond this row. Null with no season that has a row of
   * its own.
   */
  whole_show: WholeShow | null;
};

export type Percent = string;

/** What became of the files a succeeded job placed. */
export type Placed = "held" | "replaced" | "gone";

/** How a file reaches its destination. */
export type PlacementMethod = "hardlink" | "block_share" | "reflink" | "copy" | "move";

/** A kind and the tags a title needs to match it. */
export type PlacementRule = {
  /** Film or show. */
  kind: Kind;
  /**
   * The title must have all these tags.
   * 
   * If none, every film, or every show.
   */
  tags?: Tag[];
};

/** One media path tried for a title, and what it found. */
export type PlacementStep = {
  media_path_id: MediaPathId;
  /** `takes`: those it matched. `lacks`: its tags the title lacks. */
  tags: Tag[];
  verdict: PlacementVerdict;
};

export type PlacementVerdict = "takes" | "lacks" | "not_reached";

/** One row of a score. */
export type Point = "full_season" | "upscaled" | "recorded_from_tv" | "hdr" | "dolby_vision" | "hdr10_plus" | "on_target" | "level" | "language" | "tracker";

/**
 * What we look for: levels, best first.
 * No id field: as a config item its id is the file name.
 */
export type Profile = {
  /**
   * A note for people, shown but never acted on.
   * 
   * It says what this profile prefers and when it stops upgrading.
   */
  description?: string | null;
  /**
   * The releases to take, best first.
   * 
   * Each level is a resolution and a size range. A release counts as the first level it fits.
   * One that fits none is never taken.
   */
  levels: Level[];
  /**
   * How far off target a file may be.
   * 
   * Measured from a level's `target`. A file further off wants better.
   */
  tolerance?: Percent | null;
};

/** Its config item's name. */
export type ProfileId = string;

/**
 * What we look for: levels, best first.
 * No id field: as a config item its id is the file name.
 */
export type ProfileInput = {
  /**
   * A note for people, shown but never acted on.
   * 
   * It says what this profile prefers and when it stops upgrading.
   */
  description?: string | null;
  /**
   * The releases to take, best first.
   * 
   * Each level is a resolution and a size range. A release counts as the first level it fits.
   * One that fits none is never taken.
   */
  levels?: Level[];
  /**
   * How far off target a file may be.
   * 
   * Measured from a level's `target`. A file further off wants better.
   */
  tolerance?: Percent | null;
};

/** A source profile and the profile its items take, as `import_check` shows it. */
export type ProfileMapped = {
  /** The source profile's name. */
  name: string;
  profile_id: ProfileId;
  /** Its films or shows. */
  titles: number;
};

export type ProfileSummary = {
  /** In words: what it takes first and when it stops replacing. */
  description: string | null;
  id: ProfileId;
  /** As its config item holds it. */
  item: Profile;
  /** Best first, as written, each with what it comes to for a two-hour film. */
  levels: LevelSummary[];
  /** With the default filled in. */
  tolerance: Percent;
};

export type ProwlarrOffer = {
  from: ImportSource[];
  /** For `prowlarr.url`. */
  url: string;
};

/**
 * What a release or a media file has, as a profile's levels read it. `None` where the name
 * or the file does not say.
 */
export type Quality = {
  audio: Audio | null;
  codec: Codec | null;
  hdr: Hdr | null;
  /** Where a release's or a disc image's `hdr` was read; absent with no HDR. */
  hdr_from?: HdrFrom | null;
  /** Named with an `i` height, as `1080i`. No level reads it. */
  interlaced: boolean;
  modifier: Modifier | null;
  resolution: Resolution | null;
  /**
   * Bytes per part: the film, or one episode of a pack (its size over the parts it
   * holds). A name never gives it; `decide` takes it from the release and the library from
   * the file. Levels read it per hour of running time.
   */
  size: number | null;
  source: Source | null;
  /** Full 3D, side-by-side or over-under. */
  three_d: boolean;
  /** Its name says upscaled, as `UPSCALED`. */
  upscaled?: boolean;
};

/** A daily quota as it stands today. */
export type QuotaToday = {
  /** Those of `left` that only its feed's polls may still take today; searches wait. */
  kept_for_feed: number;
  /** The rate limit's `daily` less `used` and `reserved`. */
  left: number;
  /**
   * Calls charged ahead at the last write before a crash and not known to be made;
   * they count against today's quota.
   */
  reserved: number;
  /** The next 00:00 UTC. */
  resets_at: string;
  /** Calls made today. */
  used: number;
};

export type RankedRelease = {
  /** The one `decide` takes. */
  best: boolean;
  /** The whole size; null when its tracker gave none. */
  bytes: number | null;
  /**
   * Why it is ruled out; `not_upgrade` is no worse than the rest, only no better than the
   * held file.
   */
  cause: RuledOut | null;
  /** A held file of the title came from it. */
  held: boolean;
  /** Null for a held file with no known release. */
  indexer_id: IndexerId | null;
  /** The level its size and resolution meet, 1 being best. */
  level: number | null;
  /** Its size and facts are the held file's, and its file list is not read yet: never taken. */
  maybe_held?: boolean;
  /** A held file with no known release is named by its file, or by the folder of several. */
  name: string;
  /** Bytes per hour of running time; null without a size or a running time. */
  per_hour: number | null;
  /** Size per part included. */
  quality: Quality;
  /** The rule that rules it out, like `min_seeders`; null when no rule does. */
  rule: string | null;
  /** Why it is ruled out, in a word or two. */
  ruled_out: string | null;
  /** Every row's, ruled out or not. One that meets no level has no `on_target` or HDR rows. */
  score: Score;
  /** Null when its tracker gave none. */
  seeders: number | null;
};

export type Rate = string;

/** How often one service may be called. A count of 0 counts as 1. */
export type RateLimit = {
  /**
   * How many calls may go at once after a quiet spell.
   * 
   * Then `calls` slows them down.
   */
  at_once: number;
  /**
   * How many calls on average, like 10/m.
   * 
   * Any more wait their turn.
   */
  calls: Frequency;
  /**
   * The most calls a day, like 1000/d, from midnight UTC.
   * 
   * Once they are used up, requests fail until the next day. If empty, there is no daily limit.
   */
  daily?: Frequency | null;
};

/**
 * What a test of a stored connection (a Radarr, a Sonarr, a Jellyfin server) found, in
 * `ClientState`'s words.
 */
export type Reached = "ready" | "down" | "refused" | "wrong_app" | "wrong_path";

/**
 * One site request and what came back, as the adapter wrote and saw them: markers, never
 * values.
 */
export type RecentResponse = {
  /** RFC 3339, UTC. */
  at: string;
  /** The body was cut at 256KB. */
  cut: boolean;
  /** `feed_request`, `search_request` or `login`; a look's is `feed_request`. */
  function: string;
  request: SiteRequest;
  response: SiteResponse;
};

/** The release an adopted file is taken to be: never what a job recorded. */
export type Recognized = {
  /** None when it was not inferred: Radarr or Sonarr grabbed the file as this release. */
  by?: RecognizedBy | null;
  /** None when Radarr or Sonarr grabbed it from a tracker that is not here. */
  indexer_id?: IndexerId | null;
  info_hash?: InfoHash | null;
  info_url?: string | null;
  /** As its tracker listed it. */
  release_name: string;
  site_id?: string | null;
};

/** What told that a file is a release's. */
export type RecognizedBy = "size" | "file_list";

export type RecordKind = "grabbed" | "imported" | "failed" | "deleted";

/** As `indexer_response` serves one or a fixture holds one. */
export type RecordedResponse = {
  function: RequestFunction;
  response: SiteResponseInput;
};

export type RefreshedTitle = {
  added: PartId[];
  /** Parts whose release dates changed; their states did not. */
  redated: PartId[];
  title_id: TitleId;
  /**
   * Parts held on disk the source does not list; their files stay, and a
   * `parts_unlisted` warning names them.
   */
  unlisted: PartId[];
};

export type Refusal = {
  /**
   * Blocked: who canceled its download, or picked another over it; `bowerbird` when stuck. Best skips it
   * for the whole title, and a pick may still take it.
   */
  blocked_by?: string | null;
  cause: RefusalCause;
  /** The download's id in the client, a torrent's info hash; absent when it never got one. */
  client_download_id: ClientDownloadId | null;
  /**
   * Its video against the held file, refused after download for a cause one of the
   * video's facts decides.
   */
  compared?: FileComparison | null;
  id: RefusalId;
  /** The job that refused it; its step results say more. */
  job_id: JobId;
  /**
   * Its link failed, on this tracker alone: another tracker's release of the name is not
   * refused.
   */
  link?: FailedLink | null;
  part_id: PartId;
  reason: string;
  /** RFC 3339, UTC. */
  refused_at: string;
  release_id: ReleaseId;
  release_name: string;
  /**
   * A season pack whose file list is unsure. Best skips it, and a pick may
   * still take it.
   */
  unsure?: boolean;
};

/**
 * Why a release was refused, as one word: what `bowerbird_refusals_total` counts by.
 * The refusal's reason says the rest.
 */
export type RefusalCause = "not_added" | "stalled" | "vanished" | "short" | "larger_than_listed" | "processor" | "verify" | "sample" | "below_claim" | "not_better" | "no_video" | "not_media" | "holds_program" | "wrong_video" | "wrong_language" | "other_length" | "no_audio" | "unchecked" | "wrong_torrent" | "not_started" | "other_title" | "canceled" | "unsure" | "ruled_out" | "bettered";

/** A `refusal_` id. */
export type RefusalId = string;

/** One offering as an indexer found it. */
export type Release = {
  /**
   * The language its tracker marks only as a dub added to the original, as some mark
   * Hungarian: a release stating that one alone holds the original too.
   */
  added_dub?: Language | null;
  bytes: number | null;
  /** The tracker category it was listed under, as the tracker names it, such as `film_hun`. */
  category?: string | null;
  /**
   * The audio language its category states, as one ending in `_hun` may. Held beside
   * those the name states.
   */
  category_language: Language | null;
  /** The same for every sighting: a hash of the indexer and the name. */
  id: ReleaseId;
  /** What the indexer says the release is; often empty. */
  ids: ExternalIds;
  indexer_id: IndexerId;
  /** Lowercase, when the indexer gives it. */
  info_hash: InfoHash | null;
  /** The indexer's page for it, for a person to look at. */
  info_url: string | null;
  link: DownloadLink;
  name: string;
  /** Seeders plus leechers. */
  peers: number | null;
  /** RFC 3339, UTC. */
  published_at: string | null;
  seeders: number | null;
  /** The tracker's own id for the torrent. */
  site_id?: string | null;
};

/** `YYYY-MM-DD`, `None` when not announced. */
export type ReleaseDates = {
  /** An episode's first broadcast or stream: rips appear that day. */
  air: string | null;
  cinema: string | null;
  digital: string | null;
  physical: string | null;
};

/** What a release's torrent holds, as read to tell whether it is a held file. */
export type ReleaseFiles = {
  /** Each path under the torrent's name. Empty for a magnet, or a torrent that did not read. */
  files: DownloadFile[];
  release_id: ReleaseId;
};

/** A `release_` id; the same wherever it is seen. */
export type ReleaseId = string;

export type ReleaseInput = {
  /** Its adapter's `added_dub`. */
  added_dub?: Language | null;
  bytes?: number | null;
  /** Its tracker category, as a `judged` step names it. */
  category?: string | null;
  /** The language its tracker's category states, beside those the name states. */
  category_language?: Language | null;
  /** The ids its tracker gave; they settle the title match as in a search. */
  ids?: ExternalIdsInput;
  name: string;
  /**
   * Without `title_id`, how many episodes its size is for. Absent: those the name lists, or 1,
   * so give it for a season pack.
   */
  part_count?: number | null;
  /** RFC 3339. Settles which episode order the name follows. */
  published_at?: string | null;
  seeders?: number | null;
};

/** An audio language a release holds, and where it comes from. */
export type ReleaseLanguage = {
  from: LanguageFrom;
  language: Language;
};

export type ReleaseValues = {
  /** Episodes it holds that are wanted; 1 for a film. */
  episodes: number;
  name: string;
  /** 0 when the tracker does not say. */
  size_gb: number;
  tracker: string;
};

export type RemoveWhen = "any" | "all";

/** A library file a placement replaced, as it was before. */
export type ReplacedFile = {
  bytes: number;
  media_path_id: MediaPathId;
  path: LibraryPath;
  quality: Quality;
};

/** One side of a [`LikelyReplacement`]. */
export type ReplacementFile = {
  bytes: number | null;
  name: string;
  score: number;
};

export type RequestAsked = {
  /** The `next` that `parse` gave, for a page after the first. */
  next?: unknown;
  /** What `search_request` is to look for; leave out for `feed_request`. */
  query?: SearchQuery | null;
};

/** The adapter function whose site request it answered. */
export type RequestFunction = "feed_request" | "search_request" | "capabilities_request" | "login";

/** Heights below 576 (360, 480, 540) count as 480p. */
export type Resolution = "480p" | "576p" | "720p" | "1080p" | "2160p";

/** Version 1 is the first release; each PROPER, REPACK or `v2` tag raises it. */
export type Revision = {
  /** The group re-released its own release (REPACK, RERIP), rather than another group fixing it. */
  repack: boolean;
  version: number;
};

/** One root folder of a source, as `import_check` shows it. */
export type RootFolderFound = {
  /**
   * The media path it matches: its titles are picked for it. None: its kind and
   * tags choose.
   */
  media_path_id: MediaPathId | null;
  /** As the source gave it. */
  path: string;
  /** Its films or shows. */
  titles: number;
};

/** One rule's verdict on one release, with a reason a person can read later. */
export type RuleDecision = {
  reason: string;
  rule: string;
  verdict: Verdict;
};

export type RuleFact = "kind" | "genre" | "keyword" | "genre_or_keyword" | "studio" | "network" | "original_language" | "country" | "show_type" | "status" | "year" | "rating" | "votes" | "list" | "tag" | "episodes_unplayed" | "size_gb" | "ongoing" | "wanted" | "new_episodes" | "episodes_in_library" | "episodes_total" | "episodes_played" | "days_since_played" | "days_since_added";

/** What a source's rule tests that conditions cannot. */
export type RuleLeftOut = "quality_profile" | "root_folder" | "monitored" | "runtime" | "other";

export type RuleMatch = "all" | "any";

export type RuleTest = "is" | "is_not" | "contains" | "from" | "to";

/** Why `decide` rejected a release. */
export type RuledOut = "parts" | "left_out" | "refused" | "rules" | "no_level" | "not_upgrade" | "one_missing" | "narrower" | "unsure";

/** Where their release was ruled out. */
export type RuledOutBy = {
  job_id: JobId;
  kind: "job";
} | {
  indexer_id: IndexerId;
  kind: "feed";
  /** When the feed showed it, RFC 3339. */
  seen_at: string;
} | {
  kind: "search";
};

/** What started a run that neither its time nor a caller started. */
export type RunCause = "watch_sync_on" | "watch_sync_off" | "prowlarr_saved" | "list_saved";

/**
 * The running time a size is measured against: a film's, or the sum of the episodes a
 * release holds.
 */
export type Running = {
  /**
   * The metadata source did not give it for at least one part, so a usual length
   * stands in.
   */
  assumed: boolean;
  /** Whole minutes, like `2h10m`. */
  length: Span;
};

/** What an automation would do at one event. Nothing was done. */
export type SampleOutcome = {
  /** Empty when it would change, send and leave out nothing. */
  actions: Action[];
  detail: string;
  error?: ScriptError | null;
  kind: Kind;
  name: string;
  /** Its event is of what is held, and no player lists it: no condition on plays holds. */
  plays_unknown: boolean;
  /** The one the event is about; null for the film or the whole show. */
  season: number | null;
  trigger: Trigger;
  year: number | null;
};

/** Why one value was refused: a setting, a config item's field or a secret. */
export type SaveFieldError = {
  cause?: FieldCause | null;
  /** Dotted path, or a secret's name; empty for the whole item. */
  field: string;
  id: ConfigItemId | null;
  /** Set for a config item. */
  kind: string | null;
  message: string;
  /** An adapter refused for its check: `adapter_check`'s problems. */
  problems?: unknown[];
};

/** What the title looks for once saved. */
export type SaveLooks = {
  /** Held ones it takes a better file for. */
  better: number;
  /** The seasons those are of; empty for a film. */
  better_seasons: number[];
  /** Films or episodes missing. */
  missing: number;
  /** Why nothing would search or take a release for them; null while something may. */
  not_searched: NotSearched | null;
  /** What it takes for those: `better` where they differ; null with none. */
  seeks: Seeks | null;
};

export type SaveMove = {
  bytes: number;
  files: number;
  from: MediaPathId;
  /** The title's folder before and after, absolute. */
  from_folder: string;
  method: MoveMethod;
  to: MediaPathId;
  to_folder: string;
};

/** Which change of a save a refusal is about. */
export type SavePart = "match" | "tags" | "wanted" | "delete" | "keep" | "profile" | "locked" | "move" | "release";

export type SaveRefusal = {
  cause: SaveRefused;
  part: SavePart;
  /** The values behind it, or `cause` again when it says all. */
  reason: string;
};

/** Move to's constants where one fits, else the error's kind. */
export type SaveRefused = MoveRefused | ErrorKind;

/** What is searched for: the seasons, or a film. */
export type SaveSearch = {
  /** Empty for a film. */
  seasons: number[];
  /** The trackers it waits for first; null when it starts at once. */
  waits: NotSearched | null;
};

/** How far a running scan is. */
export type ScanProgress = {
  /** How many of `files` it is done with. Absent until every folder is listed. */
  done?: number | null;
  /** The video files found so far; all of them once `done` is there. */
  files: number;
};

/** Why a scan refused a media path, changing nothing in it. */
export type ScanRefusal = {
  /** RFC 3339, UTC. */
  at: string;
  /** What to do about it. */
  hint: string;
  reason: string;
} & ({
  cause: "none_found";
  /** Media files recorded there. */
  recorded: number;
} | {
  cause: "missing";
} | {
  cause: "unreadable";
} | {
  cause: "overlap";
} | {
  cause: "failed";
});

/** A schedule as the operations answer it. */
export type Schedule = {
  description: string;
  enabled: boolean;
  /** Always on at its own `when`: `schedule_set` cannot change it. */
  fixed: boolean;
  /** On exactly while its feature is set up: `schedule_set` cannot switch it. */
  follows: boolean;
  id: ScheduleId;
  name: ScheduleName;
  /** RFC 3339, UTC. Absent while off, unless a run asked for by hand waits until then. */
  next_run_at: string | null;
  /** RFC 3339, UTC: when the run going on now started. Absent when none is. */
  running_since: string | null;
  /** The last few, newest first; the first may still be running. */
  runs: ScheduleRun[];
  when: Span;
};

/** A `schedule_` id. */
export type ScheduleId = string;

export type ScheduleName = "new_releases" | "search_again" | "stuck_downloads" | "library_scan" | "metadata_refresh" | "pruning" | "watch_sync" | "prowlarr_sync" | "list_sync" | "enumerate";

/** A schedule as a caller names it: by its name, as a person would, or by its id. */
export type ScheduleRef = ScheduleName | ScheduleId;

export type ScheduleRun = {
  /** The caller of `schedule_run`; absent when it ran on time. */
  by: string | null;
  /** What started it, when neither its time nor a caller did. */
  cause: RunCause | null;
  failed: boolean;
  /** RFC 3339, UTC; absent while it runs. */
  finished_at: string | null;
  id: ScheduleRunId;
  /** Why it had nothing to do; `outcome` holds its words. */
  idle?: Idle | null;
  /** What it did, or why it failed, in a few words; absent while it runs. */
  outcome: string | null;
  /**
   * RFC 3339, UTC: when the first tracker's spent daily quota that kept it waiting resets;
   * absent when none did. Waiting is no failure.
   */
  quota_resets_at: string | null;
  schedule_id: ScheduleId;
  /** RFC 3339, UTC. */
  started_at: string;
  /** RFC 3339, UTC: it did nothing before this, and runs then. */
  waits_until?: string | null;
};

/** A `schedule_run_` id: one run of a schedule. */
export type ScheduleRunId = string;

/** Which parts of a title a want covers; those outside are `skipped`. */
export type Scope = {
  /**
   * Whether parts announced later join; a chosen season's always do. False for a
   * film.
   */
  future: boolean;
  selection: Selection;
  /**
   * Whether season 0 (specials) joins `all` and `future`; off by default. A chosen
   * season 0 or special counts either way. Only a show has it.
   */
  specials?: boolean;
};

/** Which parts of a title a want covers; those outside are `skipped`. */
export type ScopeInput = {
  /**
   * Whether parts announced later join; a chosen season's always do. False for a
   * film.
   */
  future?: boolean;
  selection?: Selection;
  /**
   * Whether season 0 (specials) joins `all` and `future`; off by default. A chosen
   * season 0 or special counts either way. Only a show has it.
   */
  specials?: boolean;
};

/** A release's or a held file's score: the sum of its parts. A row that adds 0 is left out. */
export type Score = {
  parts: ScorePart[];
  total: number;
};

/** One row that applied, and what it added. */
export type ScorePart = {
  /** Which language a `language` row is for. */
  language?: Language | null;
  point: Point;
  points: number;
};

/** A script failure, located in the source where Rhai knows the spot. */
export type ScriptError = {
  /** 1-based. */
  column?: number | null;
  /** The likely fix, for an agent. */
  hint?: string | null;
  kind: ScriptErrorKind;
  /** 1-based. */
  line?: number | null;
  message: string;
};

export type ScriptErrorKind = "syntax" | "runtime" | "limit" | "missing_function" | "input" | "output";

/** Limits every script runs under. */
export type ScriptLimits = {
  /** Array elements in one value, nested arrays included. */
  max_array_size: number;
  /** Nested function calls, so recursion cannot exhaust the native stack. */
  max_call_depth: number;
  /** Nesting of expressions and statements at compile time. */
  max_expression_depth: number;
  /** Map entries in one value, nested maps included. */
  max_map_size: number;
  /**
   * Rhai operations per call; the main guard against runaway loops, and the only bound on
   * a map grown by `map[key] = value` until it is returned or assigned.
   */
  max_operations: number;
  /** Of one string value, nested strings included. */
  max_string_size: Size;
  /**
   * Wall-clock time per call. Checked between operations, so it cannot cut short a host
   * function that blocks.
   */
  max_wall_time: Span;
};

export type SearchFailed = {
  error: OperationError;
  /** The trackers that failed; empty when the search could not run. */
  indexer_ids: IndexerId[];
  /** What each search asked, and how many releases it brought or why it failed. */
  terms: SearchTerms[];
};

/** Why a tracker's search failed. */
export type SearchFailure = "quota_spent" | "failed" | "refused" | "unanswered" | "rate_limited" | "unreadable";

/**
 * What the search stage asks every indexer. A protocol uses the ids when its indexer
 * supports them and falls back to the name.
 */
export type SearchQuery = {
  /** An anime part's number counting across seasons. */
  absolute?: number | null;
  /** A daily show's part, `YYYY-MM-DD`, searched instead of its season and number. */
  air_date?: string | null;
  ids: ExternalIdsInput;
  kind: Kind;
  name: string;
  number?: number | null;
  /** Leave out for a film. */
  season?: number | null;
  year?: number | null;
};

/** One search of one tracker. A tracker failed when each of its searches did. */
export type SearchTerms = {
  /** Absent when it was answered. */
  failed?: SearchFailure | null;
  indexer_id: IndexerId;
  /** The releases it brought. */
  releases: number;
  /**
   * The words or filter the search sent: `Made Up Show S01E07`. Null when its adapter names
   * none.
   */
  terms: string | null;
};

export type SeasonDeletion = {
  bytes: number;
  files: number;
  /** The folder that holds its files, absolute. */
  folder: string;
  season: number;
};

export type SeasonOnDisk = {
  bytes: number;
  episodes: number;
  /** Their numbers. */
  numbers: number[];
  /** Those of its files, highest first. */
  resolutions: Resolution[];
};

/** One season, as an automation's code reads it. */
export type SeasonValues = {
  /** Whole days since its newest file came; `null` with no file. */
  days_since_added: number | null;
  /** Whole days; `null` when no play has a date. */
  days_since_played: number | null;
  /** 1 for a film held. */
  episodes_in_library: number | null;
  /** Held ones; 1 for a film played. `null` unless a player lists it. */
  episodes_played: number | null;
  /** Every one listed, specials and those not out yet included; 1 for a film. */
  episodes_total: number | null;
  /** Held ones; 1 for a film not played. `null` unless a player lists it. */
  episodes_unplayed: number | null;
  number: number;
  /** More episodes of it may still come: the show has not ended, and no later season is listed. */
  ongoing: boolean;
  size_gb: number | null;
  /** Any of it is. */
  wanted: boolean | null;
};

/** A season and the year its first episode aired. */
export type SeasonYear = {
  number: number;
  year: number | null;
};

export type SecretEntry = {
  /** Its last read for use since start, and what read it. Absent: none since start. */
  last_use?: LastUse | null;
  name: SecretName;
  /** Unset: a setting names it and it has no value. */
  set: boolean;
  used_by: SecretUse[];
};

export type SecretName = string;

/** What names a secret, or what read it to use it. */
export type SecretUse = {
  /**
   * A config kind (`tracker`, `jellyfin_sink`) or a part of Bowerbird (`session`, `tmdb`,
   * `tvdb`, `qbittorrent`, `transmission`, `deluge`, `rtorrent`, `oidc`, `sonarr`,
   * `radarr`). `settings` appears in `used_by` alone; no read records it as a last use.
   */
  by: string;
  /** The item's dotted field, or the setting's key. */
  field?: string | null;
  /** The config item. */
  id?: ConfigItemId | null;
};

export type SeedingRule = {
  /**
   * Remove finished downloads at this `ratio` or `seed_time`.
   * 
   * Off, unmanaged: Bowerbird removes none, and the client's own limits apply. On or off, the
   * client seeds them.
   */
  enabled: boolean;
  /** Removed once its upload ratio reaches this. */
  ratio?: number | null;
  /** Remove when any condition is met, or only when all are. */
  remove_when?: RemoveWhen;
  /** Removed once it has seeded this long. */
  seed_time?: Span | null;
};

/** What a held file's want looks for in its place. */
export type Seeks = "better" | "smaller" | "larger";

/**
 * `"all"`, or `{"seasons": [2, 3], "seasonless": true}`: whole seasons, never single episodes.
 * An empty choice with `future` on is "future only".
 */
export type Selection = AllWord | Chosen;

export type ServedUpstream = {
  /** The text to show. */
  attribution: string;
  link: string;
  /** `tmdb` or `tvdb`. */
  name: string;
  terms: string;
};

/** What a field holds, and so which input edits it. */
export type Shape = "text" | "integer" | "number" | "switch" | "span" | "size" | "rate" | "size_per" | "percent" | "frequency" | "choice" | "secret" | "profile" | "media_path" | "list" | "map" | "group" | "any";

export type ShippedAdapter = {
  id: AdapterId;
  name: string | null;
  /** Of its YAML. */
  size: Size;
};

/** Which metadata source serves shows. */
export type ShowSource = "tmdb" | "tvdb" | "relay";

/** Whether a show may still announce episodes. */
export type ShowStatus = "continuing" | "ended";

/**
 * What sort of show the source says a show is. Tags only:
 * a miniseries is placed and numbered like any show.
 */
export type ShowType = "scripted" | "miniseries" | "talk_show" | "news" | "reality" | "documentary";

/**
 * How an adapter's site knows who is asking, besides a key its requests carry as a
 * marker.
 */
export type SignIn = "form";

/** A sign-in hold: why no form sign-in is tried, and since when. */
export type SignInHold = {
  /** The error each feed poll and search fails with meanwhile. */
  message: string;
  since: string;
  why: HoldWhy;
};

export type SignInMethod = "password" | "oidc" | "proxy";

/** A sink `serve` runs, and how its sending goes. */
export type SinkStatus = {
  /** The last event it is done with. */
  cursor: EventId | null;
  /** RFC 3339, UTC. */
  failed_at: string | null;
  /** Why it cannot send; none while it can. It tries again with growing waits. */
  failing: string | null;
  id: ConfigItemId;
  /** The sink's config kind, e.g. `jellyfin_sink`. */
  kind: string;
  /** RFC 3339, UTC: the last send that worked. */
  sent_at: string | null;
};

/** Why a site switched on in Prowlarr is no tracker here. */
export type SiteLeftOut = "usenet" | "categories" | "tracker";

export type SiteMethod = "GET" | "POST";

/** A site switched on in Prowlarr that is no tracker here. */
export type SiteNotUsed = {
  left_out: SiteLeftOut;
  name: string;
  /**
   * The name of the tracker that reads it, for `tracker`. Absent where no adapter is known for
   * the site: which one it is cannot be told until the next reading of Prowlarr.
   */
  tracker?: string | null;
};

/**
 * What an adapter asks Bowerbird to send. Secret markers stand wherever a value goes;
 * Bowerbird fills them as the request leaves.
 */
export type SiteRequest = {
  /** At most one of `body`, `json` and `form`. */
  body: string | null;
  form: Record<string, string> | null;
  /** Not `host`, `content-length`, `transfer-encoding` or `connection`. */
  headers: Record<string, string>;
  json: unknown;
  method: SiteMethod;
  /** Appended to `url`'s query, each value encoded. */
  query: Record<string, string>;
  /** Handed back on the site response, e.g. the offset `parse` pages from. */
  state: unknown;
  /**
   * `search_request`'s search terms, the words or filter the search sends. Never
   * sent: a search that finds nothing shows them.
   */
  terms: string | null;
  url: string;
};

/**
 * Every secret value the indexer holds reads as its marker, but `username` in the one a
 * script gets.
 */
export type SiteResponse = {
  /** Empty for a 3xx. */
  body: string;
  /** Names lowercased. A `set-cookie` reads `<set-cookie>`. */
  headers: Record<string, string>;
  /** RFC 3339, UTC: what `ago` counts back from. `null` in one kept before Bowerbird noted it. */
  received_at: string | null;
  state: unknown;
  status: number;
  /** The one asked, as the adapter wrote it, `query` included. */
  url: string;
};

/**
 * Every secret value the indexer holds reads as its marker, but `username` in the one a
 * script gets.
 */
export type SiteResponseInput = {
  /** Empty for a 3xx. */
  body: string;
  /** Names lowercased. A `set-cookie` reads `<set-cookie>`. */
  headers: Record<string, string>;
  /** RFC 3339, UTC: what `ago` counts back from. `null` in one kept before Bowerbird noted it. */
  received_at?: string | null;
  state?: unknown;
  status: number;
  /** The one asked, as the adapter wrote it, `query` included. */
  url: string;
};

/** Text a site may also send as a number, such as an id. */
export type SiteText = string | number;

export type Size = string;

export type SizePer = string;

/** Why a run left a film or show out. */
export type SkipReason = "no_ids" | "removed" | "files_elsewhere" | "unmonitored" | "nothing_wanted" | "ended" | "locked";

/** A film or show a run left out. */
export type SkippedItem = {
  kind: Kind;
  name: string;
  reason: SkipReason;
  year: number | null;
};

/** How long a download gains less than `downloads.least_daily_progress`. */
export type Slow = {
  /** How far it was then: bytes, or millionths of a download whose client gives no bytes. */
  day_done: number;
  /** RFC 3339, UTC: when the day measured now began. */
  day_from: string;
  /** RFC 3339, UTC: when it last gained that much. */
  since: string;
};

export type Source = "cam" | "telesync" | "telecine" | "workprint" | "dvd" | "tv" | "web_dl" | "web_rip" | "blu_ray";

/** One of a source's rules, and why it stays there when no conditions can say it. */
export type SourceAutomation = {
  /** Without conditions while `left_out` is set. */
  automation: Automation;
  left_out?: RuleLeftOut | null;
};

/** What one source holds. */
export type SourceFound = {
  /**
   * The rules it gives its tags by, as `automation` items to save: none is brought in by
   * itself.
   */
  automations: SourceAutomation[];
  files: number;
  /** The lists it adds titles from: import_run brings in those it is told to. */
  lists: SourceList[];
  /** Holding a file and not monitored: comes in locked. */
  locked: number;
  /**
   * Its names for folders and files, as formats to save under `naming`: none is brought in by
   * itself.
   */
  names: SourceName[];
  /** Its quality profiles in use, each with the profile its items take. */
  profiles: ProfileMapped[];
  /** Its root folders by path. */
  root_folders: RootFolderFound[];
  /** Films or shows. */
  titles: number;
  /** Monitored: gets its one want. */
  wanted: number;
};

/** One of a source's lists, and what becomes of it here. */
export type SourceList = {
  /** A list here reads the same already. */
  here: boolean;
  /** Its kind here; none for one left out. */
  kind: ListSource | null;
  left_out: ListLeftOut | null;
  name: string;
  /** It comes in off, and is read once it has a Trakt Client ID. */
  needs_key: boolean;
  /** It comes in off: the source does not add from it by itself, or takes only part of a show. */
  off: boolean;
  /** The root folder it adds titles to there. Not brought in. */
  root_folder: string | null;
  /** Its kind as the source names it. */
  their_kind: string;
};

/** One of a source's name settings, and what becomes of it here. */
export type SourceName = {
  /** What Bowerbird writes, where no setting changes it. */
  fixed?: string | null;
  /**
   * The value for the setting `naming.<name>`, or the `format` of the rule in `naming.rules`
   * for shows tagged `daily` or `anime`; null while `left_out` is set.
   */
  format: string | null;
  left_out?: NameLeftOut | null;
  name: SourceNameKind;
  /**
   * The ids in `theirs` in whose place `format` writes another service's: TMDB's for a film,
   * TheTVDB's for a show.
   */
  other_ids: string[];
  /** As the source has it. */
  theirs: string;
  /** The values in `theirs` that `format` does without, as Bowerbird has no value for them. */
  without: string[];
};

/** What one of a source's name settings is about. */
export type SourceNameKind = "film_folder" | "film_file" | "show_folder" | "season_folder" | "specials_folder" | "episode_file" | "daily_episode_file" | "anime_episode_file" | "colon" | "forbidden_character" | "several_episodes";

export type Span = string;

export type Stage = "search" | "decide" | "fetch" | "process" | "place";

/** What Bowerbird holds of a tracker's access as it is now, without calling the site. */
export type Standing = "none" | "signed_in" | "working" | "refused" | "sign_in_held";

/** How many wants are in one state. */
export type StateCount = {
  state: WantState;
  wants: number;
};

/**
 * The facts of a `search` or `decide` step, so a reader can group releases and say why one
 * was chosen without parsing `reason`.
 */
export type StepDetail = {
  /** Why the search failed; absent when it did not. */
  failed?: SearchFailure | null;
  feed: boolean;
  indexer_ids: IndexerId[];
  name: "searched";
  releases: number;
  /** The search terms the search sent. */
  terms?: string | null;
} | {
  /**
   * The tracker category it was listed under, as the tracker names it; absent when it
   * gave none.
   */
  category?: string | null;
  /** Against each held file it would replace, parts that share a verdict as one. */
  compared?: Comparison[];
  /** Its facts, held against a file or not; absent when it meets no level. */
  facts?: Facts | null;
  indexer_id: IndexerId;
  /** The level it meets, 1 being best; absent when it meets none. */
  level: number | null;
  /** `Level 1, 2160p`. */
  level_name: string | null;
  name: "judged";
  on_target: boolean;
  /**
   * How many parts `size` is each one's of, so the two multiplied are the whole release:
   * more than one is a season pack or multi-episode file.
   */
  parts: number;
  /**
   * A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
   * unknown.
   */
  per_hour: string | null;
  /** 2 and up for a PROPER or REPACK. */
  revision: number;
  /** Absent when accepted. */
  ruled_out: RuledOut | null;
  /**
   * Why it was ruled out, in words: `with no seeders and in other languages`; absent when
   * accepted.
   */
  ruled_out_words: string | null;
  /** Every rule's decision, rejects included. */
  rules: RuleDecision[];
  /**
   * `per_hour` is over a running time assumed, the metadata source giving none; false
   * without a `per_hour`.
   */
  running_assumed: boolean;
  /** Absent when the indexer did not say. */
  seeders: number | null;
  /** Bytes per part; absent when the indexer did not say. */
  size: number | null;
  /**
   * Why it meets no level, in the few words of the release list: `Too big for its
   * level`; absent when it meets one.
   */
  unmet?: string | null;
} | {
  /** Distinct names among the accepted, the chosen included. */
  acceptable: number;
  decided_by: DecidedBy;
  /** Distinct names among `found`: a release two indexers offered counts once. */
  distinct: number;
  /** Every release judged, each indexer's sighting counted. */
  found: number;
  /** Its level takes the largest in range (`Level::takes_largest`: no target): say so, not closeness to a target. */
  largest: boolean;
  /** 1 is best. */
  level: number;
  level_name: string;
  /** Levels in the profile. */
  levels: number;
  name: "chosen";
  /** The next best's; absent when it was the only one. */
  next_score?: Score | null;
  on_target: boolean;
  score: Score;
} | {
  /** The best of them so far, and the level it meets. */
  best: string;
  /** RFC 3339, UTC. */
  choose_at: string;
  level_name: string;
  name: "choosing";
  /** Distinct releases that meet a level and are better, collected so far. */
  releases: number;
} | {
  missed: Missed;
  name: "missed";
} | {
  by: string;
  name: "canceled";
} | {
  compared: FileComparison;
  name: "file_compared";
} | {
  by?: string | null;
  job_id: JobId;
  name: "taken_over";
} | {
  error: string;
  name: "not_placed";
} | {
  indexer_id: IndexerId;
  name: "cross_seeded";
} | {
  name: "quota_spent";
  resets_at: string;
} | {
  name: "rate_limited";
  until: string;
};

export type StepOutcome = "ok" | "accepted" | "rejected" | "failed";

/** The recorded outcome and reason of one step. */
export type StepResult = {
  detail?: StepDetail | null;
  /** The kind of the error a plugin answered, when the step failed on one. */
  error_kind?: ErrorKind | null;
  /** RFC 3339, UTC. */
  happened_at: string;
  outcome: StepOutcome;
  /** For a person: never prefixed with an error kind, which is `error_kind`. */
  reason: string;
  /** The release the step was about, when it was about one. */
  release_name?: string | null;
  stage: Stage;
  /** Which plugin ran, e.g. `indexer alpha`, `rule chain`, `placer`. */
  step: string;
};

/** What a probe of a directory found. */
export type StorageProbe = {
  /** Why Move to cannot put a file here; placing a download still works. */
  cannot_move?: string | null;
  /**
   * Who owns it and whom Bowerbird runs as, when that is why it is `read_only`: not a
   * read-only mount.
   */
  denied?: string | null;
  /** What did not, and why. */
  fell_back: Fallback[];
  /** e.g. `zfs` or `ext4`, from `statfs`; `unknown` off Linux. */
  filesystem: string;
  /** What worked, in the order a placement tries them. */
  methods: PlacementMethod[];
  /** Mounted read-only, or not writable by this process: nothing can be placed here. */
  read_only: boolean;
};

/**
 * A download the client says is downloading that has made no progress, or less than
 * `downloads.least_daily_progress` for `downloads.stuck_after`, since `since`.
 * Time queued or paused in the client does not count.
 */
export type Stuck = {
  kind: StuckKind;
  /** Why, in the download client's words, such as its tracker's error. */
  reason: string | null;
  /** RFC 3339, UTC. */
  since: string;
};

export type StuckKind = "not_started" | "stalled";

export type SubtitleFormat = "srt" | "webvtt" | "pgs" | "vobsub" | "dvb" | "teletext" | "ass" | "timed_text";

export type SubtitleTrack = {
  /** As [`AudioTrack::commentary`]. */
  commentary?: boolean | null;
  default?: boolean | null;
  /** The container's forced flag, or the whole word `Forced` in its name. */
  forced?: boolean | null;
  format?: SubtitleFormat | null;
  /** The container's hearing-impaired flag, or `SDH` or `hearing impaired` in its name. */
  hearing_impaired?: boolean | null;
  /** As [`AudioTrack::language`]. */
  language?: string | null;
  name?: string | null;
};

export type Sure = "yes" | "no" | "several" | "none";

/** Lowercase letters and digits, joined with `-`: `science-fiction`. */
export type Tag = string;

/** A fact an action can add as tags. */
export type TagFact = "kind" | "genre" | "keyword" | "studio" | "network" | "country" | "show_type" | "original_language" | "decade";

/** Where a title's tag comes from. An automation changes none of a person's. */
export type TagOrigin = "automation" | "added" | "removed";

/** A level's target and the tolerance around it that counts as on target. */
export type Target = {
  rate: Rate;
  tolerance: Percent;
};

/** A task as `task_list` serves it. */
export type Task = {
  /** Bowerbird's own upkeep: no page shows it. */
  background: boolean;
  change: TaskChange;
  ended_at: string | null;
  /** A move's file. */
  file: LibraryPath | null;
  id: TaskId;
  /** When its handler last worked on it. */
  last_alive_at: string | null;
  /** Of a queued `title.lookup`: what its last run came to, which it waits out. */
  look_up: AttemptOutcome | null;
  /** Its title's name, or the id of its media path or automation. */
  name: string;
  /** RFC 3339, UTC: it starts no sooner. */
  not_before: string | null;
  queued_at: string;
  /** Why it failed, or what a done one kept. */
  reason: string | null;
  /** `task_run` asked: it starts before the rest. */
  run_now: boolean;
  /** Running, and waiting until no search of its title runs. */
  searching: boolean;
  state: TaskState;
  /** Queued until its trackers take a search again. */
  waits: TaskWait | null;
};

/** One change of a `task_add`, in the order given. */
export type TaskAdded = {
  /** A removal's or a keep's: whether it deletes files. Queuing it takes this back. */
  deletes_files: boolean | null;
  /** To tell the person first: a tracker likely counts a download this stops a hit and run. */
  hit_and_run?: string[];
  /** Why it was refused, as its single-title operation says it. */
  refused: string | null;
  /** A profile change's searches, as its plan counts them now. */
  searches: number | null;
  /** Its tasks, one per file for a move; empty when refused. */
  task_ids: TaskId[];
};

export type TaskChange = {
  kind: "file.move";
  media_path_id: MediaPathId;
  title_id: TitleId;
} | {
  kind: "title.set_profile";
  profile_id: ProfileId;
  title_id: TitleId;
} | {
  kind: "title.set_locked";
  locked: boolean;
  title_id: TitleId;
} | {
  /** The plan's, required to queue. */
  deletes_files?: boolean | null;
  kind: "title.remove";
  title_id: TitleId;
} | {
  kind: "title.clean_up";
  title_id: TitleId;
} | {
  kind: "season.clean_up";
  season: number;
  title_id: TitleId;
} | {
  kind: "file.replace";
  media_file_id: string;
} | {
  ignored: boolean;
  kind: "file.ignore";
  media_file_id: string;
} | {
  /** The plan's, required to queue. */
  deletes_files?: boolean | null;
  drop: FileAt[];
  keep: FileAt;
  kind: "file.keep";
} | {
  kind: "title.lookup";
  title_id: TitleId;
} | {
  kind: "title.refresh";
  title_id: TitleId;
} | {
  kind: "title.search";
  title_id: TitleId;
} | {
  kind: "title.search_missing";
  title_id: TitleId;
} | {
  kind: "title.preview";
  title_id: TitleId;
} | {
  confirm_gone?: boolean;
  kind: "media_path.scan";
  media_path_id: MediaPathId;
} | {
  automation_id: AutomationId;
  /** As it was when this was queued: the task outlives its automation. */
  automation_name: string;
  kind: "webhook.send";
  webhook_id: WebhookId;
};

/** A `task_` id. */
export type TaskId = string;

/** The tasks that run and those just ended. A queued one is not counted. */
export type TaskProgress = {
  ended: number;
  /** With `ended`. */
  total: number;
};

export type TaskState = "queued" | "running" | "done" | "failed" | "canceled";

/** Why a queued task waits, and until when. */
export type TaskWait = {
  /** RFC 3339, UTC. */
  until: string;
  why: NotSearched;
};

/** The queued tasks. */
export type TasksWaiting = {
  /** They are of these kinds, first by name. */
  kinds: string[];
  /** When the last one starts; null when each may start now. */
  last: string | null;
  /** How many titles they are of. */
  titles: number;
  /** Those of no title, such as webhooks and scans, the most first. */
  untitled: UntitledTasks[];
};

export type TestedResponse = {
  function: RequestFunction;
  /**
   * The contract check's word on each listing of the page: the fields read, and for a
   * dropped one the reason, field and value.
   */
  listings?: ListingReport[];
  /** What the adapter said as it threw the failure. */
  message?: string | null;
  yields: Yield;
};

export type TheirCell = {
  /** Their latest grab's as Bowerbird judges it; absent when it meets no level. */
  facts: Facts | null;
  /** Their records, oldest first. */
  lines: TheirLine[];
  /** Why that grab has no score, as `ruled_out` says it; absent with one, and with no profile. */
  not_scored: string | null;
  /** Why they chose nothing; only when Bowerbird chose and they grabbed nothing. */
  nothing: TheirNothing | null;
};

/** One record of their history. */
export type TheirLine = {
  /** RFC 3339. */
  at: string;
  /** A grab's release size, or the file imported or deleted. */
  bytes: number | null;
  event: RecordKind;
  /** What found a grab's release; absent when they did not say. */
  grabbed_from: GrabbedFrom | null;
  /** The HDR its name reads to, by Bowerbird's parser; absent when it reads none. */
  hdr: Hdr | null;
  /** Their indexer's name. */
  indexer: string | null;
  /**
   * What its name numbers, `S03E01`, a pack `S03`, `episode 149` or an air date; absent
   * for a film and a name that numbers nothing.
   */
  named: string | null;
  /** Its name's season and episode cover none of the row's episodes. */
  named_differs: boolean;
  /** Their quality's name, e.g. `WEBDL-1080p`. */
  quality: string | null;
  release: string;
  /** The custom format score their history gives a grab or an import. */
  score: number | null;
  /**
   * Compare's search for this grab saw their release on Bowerbird's trackers; absent
   * when it did not search, or no tracker answered.
   */
  seen: boolean | null;
  source: ImportSource;
};

/**
 * Why their side chose nothing where Bowerbird chose: no grab in their history, and
 * what Compare knows of their file.
 */
export type TheirNothing = "met" | "not_met" | "no_file" | "not_read" | "not_connected";

/** One per entry of `ui/src/themes.json`, in its order. */
export type Theme = "screening_room" | "classic" | "art_deco_palace" | "amber_terminal" | "reel_cans";

export type Title = {
  /**
   * Other names the metadata source knows it by: the original title and alternative
   * titles. A release under any of them is the title's.
   */
  aliases?: string[];
  /** The source's first genre, as it words it; as of the last match or refresh. */
  genre?: string | null;
  id: TitleId;
  /** Empty until a metadata source matches the title. */
  ids: ExternalIds;
  kind: Kind;
  /**
   * The aliases and translations the source tags with a language or country; see
   * [`Title::names_counted`]. A stored title gains them at its next refresh.
   */
  language_names?: LanguageName[];
  /**
   * Locked: no upgrades. A held file is not replaced, and what is missing is still searched
   * for.
   */
  locked: boolean;
  name: string;
  /** Set when a search placed it at its match; absent when it was only looked up by id. */
  namesakes?: Namesakes | null;
  /**
   * Several of the metadata source's titles fit its name and the source's first does not
   * settle it: nothing matches it on its own until someone picks one.
   */
  needs_pick: boolean;
  /**
   * The language it was made in, as of the last match or refresh; absent when the source does
   * not say, or names one Bowerbird does not know.
   */
  original_language?: Language | null;
  /** An image URL from the metadata source. */
  poster?: string | null;
  /**
   * The earlier year a film was first shown in at a festival, when its source knows no other
   * film of its name with that year. As of the last match or refresh.
   */
  premiere_year?: number | null;
  /**
   * What it is looked for and upgraded with. A want sets it and it stays after the want
   * is gone; `None` for a title only adopted from disk, whose files nothing replaces.
   */
  profile_id: ProfileId | null;
  /** As of the last match or refresh; absent when the source gives none. */
  rating?: number | null;
  /** Taken out of the library: hidden from lists, and a scan does not take its files in. */
  removed: boolean;
  /** See ShowType; as of the last match or refresh. */
  show_type?: ShowType | null;
  /** A show's, as of the last match or refresh; absent when the source does not say. */
  status?: ShowStatus | null;
  /** What automations and people added, without what people removed. */
  tags: Tag[];
  year: number | null;
};

/**
 * What the source says a title is, as it words it. Automations read it; search ranks by
 * `votes`.
 */
export type TitleFacts = {
  /** ISO 3166-1, e.g. `US`. */
  countries: string[];
  /** In the source's order: the first is the title's genre. */
  genres: string[];
  /** Finer than genres: `stand-up comedy`, `based on novel`. */
  keywords: string[];
  /** How many languages the source names it in. Search reads it where `votes` is absent. */
  name_languages: number | null;
  /** ISO 639-1, e.g. `en`. */
  original_language: string | null;
  /**
   * A film's, when its first festival screening was in an earlier year than its own: some
   * releases are named by it.
   */
  premiere_year?: number | null;
  /** The metadata source's users' score out of 10, to a tenth. */
  rating: number | null;
  /** A show's; see ShowType. */
  show_type: ShowType | null;
  /** A film's production companies, a show's networks. */
  studios: string[];
  /** How many people rated it at the source: how well known it is. Search ranks by it. */
  votes: number | null;
};

/** A live media file, judged under its title's profile as a search judges it. */
export type TitleFile = {
  /** RFC 3339, UTC: when it arrived; an upgrade has the time of the file it replaced. */
  added_at: string;
  bytes: number;
  /** For a `cut_short` file: the size its container says the whole file is. */
  declared_bytes?: number | null;
  /** RFC 3339, UTC: when its job, or Radarr or Sonarr, sent its release to the download client. */
  grabbed_at?: string | null;
  /**
   * Its HDR is not known: no read of its headers has worked, and its name states none.
   * `quality.hdr` is then null without meaning SDR.
   */
  hdr_unread: boolean;
  height?: number | null;
  id: MediaFileId;
  /** The tracker of that release: an upgrade ranks it as a release is ranked. */
  indexer_id?: IndexerId | null;
  /** That release's info hash; none when neither the tracker nor the client stated it. */
  info_hash?: InfoHash | null;
  /** The tracker's page for that release, never its download link. */
  info_url?: string | null;
  /**
   * The level of the title's profile its part's file meets, 1 the best; null without a
   * profile, or when it meets none.
   */
  level: number | null;
  /**
   * The minutes its size is measured over: its container's, else the metadata source's, else a
   * usual length; of every part the file holds.
   */
  measured_minutes: number;
  media_path_id: MediaPathId;
  /**
   * A refused scan found it missing from its path, and no scan has since found it moved
   * or marked it gone. No warning, search or part state reads it.
   */
  not_found?: boolean;
  part_id: PartId;
  path: LibraryPath;
  /** 1, 2, ... for a film stored in several files (cd1, cd2): together they are its file. */
  piece: number | null;
  quality: Quality;
  /** The release a file with no `release_name` was recognized as. */
  recognized?: Recognized | null;
  /** The release a job placed it from; none for an adopted file or one placed before. */
  release_name?: string | null;
  revision: Revision;
  running_seconds?: number | null;
  /** What it looks for in its place; null unless `wants_better`. */
  seeks: Seeks | null;
  /** The tracker's own id for that torrent. */
  site_id?: string | null;
  /** The name inside the torrent file, where it is not `release_name`. */
  torrent_name?: string | null;
  /**
   * What its headers state of each track, as the last read of them that worked found;
   * none until then.
   */
  tracks?: Tracks | null;
  /**
   * Why Bowerbird did not read its container: one it does not read, or a scan could not
   * read this file. A placed one had only its size held to the profile's levels; an
   * adopted one, like every adopted file, was not checked.
   */
  unchecked: Unchecked | null;
  /** Why it is below every level of the profile, when it is. */
  unmet: string | null;
  /**
   * Its want's profile still looks for better than it: an open want's for any upgrade,
   * a done one's only for a higher level, from a feed.
   */
  wants_better: boolean;
  /** The first video track's picture size. */
  width?: number | null;
};

/** What Bowerbird keeps in mind about a title for later. */
export type TitleFlag = "search_again";

/** A `title_` id. */
export type TitleId = string;

/** What a metadata source knows about a title. */
export type TitleMetadata = {
  /** See `Title::aliases` in bowerbird-core. */
  aliases?: string[];
  facts: TitleFacts;
  ids: ExternalIds;
  kind: Kind;
  /** See `Title::language_names` in bowerbird-core. */
  language_names?: LanguageName[];
  name: string;
  /** A show's other episode orders; empty when the source gives none. */
  orders?: EpisodeOrder[];
  /** The name in its original language and script, when it differs from `name`. */
  original_name?: string | null;
  /** The source's synopsis of the title. A search row has none. */
  overview?: string | null;
  /** A film has exactly one; a show one per episode; a search row none. */
  parts: PartMetadata[];
  /** An image URL. */
  poster?: string | null;
  /** A show's; `None` for a film or when the source does not say. */
  status: ShowStatus | null;
  year: number | null;
};

export type TitleNotSearched = {
  reason: string;
  /** When trackers did not answer: what each was asked, and why it failed. */
  terms: SearchTerms[];
  title: string;
  title_id: TitleId;
};

/** One season as `title_read` serves it: its counts and bytes, and its parts when asked. */
export type TitleSeason = {
  /** Still airing: taking it out of the want also stops new episodes. */
  airing: boolean;
  /** Bytes of its live files, a multi-episode file once. */
  bytes: number;
  /** The earliest `out_date` of its parts; null with none known. */
  first_out_date: string | null;
  /** The latest `out_date` of its parts; null with none known. */
  last_out_date: string | null;
  /** Every part, `skipped` ones too; absent unless the season was asked for. */
  parts?: DatedPart[] | null;
  /** Of `parts_out`, the ones `available`. */
  parts_available: number;
  /** Parts `missing`, and those a running job holds with a shadow choice. */
  parts_missing: number;
  /**
   * Parts out and not `skipped`, whether a want covers them or they are already in the
   * library.
   */
  parts_out: number;
  /**
   * What held parts count against, on the card and by [`PartCounts::complete`]: the parts
   * [`counted_out`]. Every episode out, `skipped` ones too, and a special only once wanted
   * or held; a show's seasons add up to its title's.
   */
  parts_out_all: number;
  /** Parts `processing`: fetched, their files being put in place. */
  parts_processing: number;
  /** Its parts, `skipped` ones too. */
  parts_total: number;
  /** Parts not out yet and not `skipped`; not in `parts_out`. */
  parts_unreleased: number;
  /** Its parts the want covers: with `wanted` false, those announced later that joined. */
  parts_wanted: number;
  season: number | null;
  /**
   * Its want covers it whole, chosen or joined as announced later: title_update's `seasons_wanted` and `seasons_unwanted` change it. A
   * film's one is its want being on.
   */
  wanted: boolean;
};

/** The order `title_list` gives titles in. */
export type TitleSort = "name" | "year" | "added" | "size" | "released" | "watched";

/** A title with counts of its parts and wants, as `title_list` and `title_read` give it. */
export type TitleSummary = {
  /** Bytes of its files on disk, a multi-episode file once. */
  bytes: number;
  /** Its running downloads, one each, by the first episode each covers. */
  downloads: DownloadProgress[];
  /**
   * In the library: at least one of its files is on disk. A title wanted with nothing
   * held yet is only a want.
   */
  held: boolean;
  /**
   * While `want_state` is `not_matched`, what its last look-up came to; null while the first
   * is under way.
   */
  look_up: AttemptOutcome | null;
  /**
   * How many of its files a refused scan found missing from their path, until a scan
   * finds them moved or marks them gone.
   */
  not_found: number;
  /** Of `parts_out`, the ones `available`. */
  parts_available: number;
  /** Parts `missing`, and those a running job holds with a shadow choice. */
  parts_missing: number;
  /**
   * Parts out and not `skipped`, whether a want covers them or they are already in the
   * library.
   */
  parts_out: number;
  /**
   * What held parts count against, on the card and by [`PartCounts::complete`]: the parts
   * [`counted_out`]. Every episode out, `skipped` ones too, and a special only once wanted
   * or held; a show's seasons add up to its title's.
   */
  parts_out_all: number;
  /** Parts `processing`: fetched, their files being put in place. */
  parts_processing: number;
  /** Parts not out yet and not `skipped`; not in `parts_out`. */
  parts_unreleased: number;
  /**
   * The lowest resolution of its files on disk; null when one of them has none read,
   * or none is on disk.
   */
  resolution: Resolution | null;
  title: Title;
  /** `cut_short`, `empty` or `unreadable` when one of its files on disk is: not whole. */
  unchecked: Unchecked | null;
  /** A running job holds one of its `available` parts: an upgrade. */
  upgrading: boolean;
  /** Its want's `state`, by [`WantState::of_title`]. */
  want_state: WantState | null;
  /**
   * What a player last said was watched of it; null when never watched, or no player
   * syncs watch data.
   */
  watched: WatchData | null;
};

export type TitleTag = {
  origin: TagOrigin;
  /** Whether the title has it: not one a person took away. */
  shown: boolean;
  tag: Tag;
};

/**
 * A title's tasks in the newest run; canceled ones left out, and a failed one queued again.
 * While `next` is set, `tasks` and `done` count its kind alone, and none that ended before
 * those still open were queued: a row says `Move 1 / 3` beside a search put off for days.
 */
export type TitleTasks = {
  done: number;
  failed: number;
  /**
   * The change of its running task, else of the first queued one, those put off last, so a
   * row names what waits: `Unlock`.
   */
  next: TaskChange | null;
  /** The last failed one's reason. */
  reason: string | null;
  tasks: number;
  title_id: TitleId;
};

/**
 * What an automation's code reads of a title. A fact the source does not give is an empty
 * text or list; before a source was asked it is `null`, and only `kind`, `year`, `list`,
 * `tags` and `name` can hold.
 */
export type TitleValues = {
  /** Two-letter codes. */
  country: string[] | null;
  /** Whole days since its newest file came; `null` with no file. */
  days_since_added: number | null;
  /** Whole days; `null` when no play has a date. */
  days_since_played: number | null;
  decade: string;
  /** 1 for a film held. */
  episodes_in_library: number | null;
  /** Held ones; 1 for a film played. `null` unless a player lists it. */
  episodes_played: number | null;
  /** Every one listed, specials and those not out yet included; 1 for a film. */
  episodes_total: number | null;
  /** Held ones; 1 for a film not played. `null` unless a player lists it. */
  episodes_unplayed: number | null;
  /** Its files in the library. */
  files: HeldFile[];
  genre: string[] | null;
  keyword: string[] | null;
  kind: string;
  /** The ids of the lists it is or was on. */
  list: string[];
  name: string;
  network: string[] | null;
  /** A show's: episodes announced later are wanted. `null` but at the `enumerated` triggers. */
  new_episodes: boolean | null;
  /** Its English name. */
  original_language: string | null;
  rating: unknown;
  seasons: SeasonYear[];
  show_type: string | null;
  size_gb: number | null;
  status: string | null;
  studio: string[] | null;
  tags: string[];
  votes: unknown;
  /** Any of it is. */
  wanted: boolean | null;
  year: unknown;
};

/** A token as the list shows it. */
export type Token = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * RFC 3339, UTC. MCP login runs again after it. None for one that lasts until it is
   * removed.
   */
  expires_at: string | null;
  id: TokenId;
  /** The agent's name, from its client metadata; as typed for one a person made. */
  name: string;
  /** What it may do. */
  scopes: TokenScope[];
  /** The user it signs in as, who allowed it. */
  user: Email;
};

/** A `token_` id. */
export type TokenId = string;

/** One thing a token is allowed: a token has at least one, and none brings another. */
export type TokenScope = "read" | "request" | "manage" | "delete" | "metrics";

/** A tracker, defined in `config/trackers.yaml`. Its own keys are flat; the page groups them. */
export type Tracker = {
  /**
   * The adapter that talks to this site.
   * 
   * One of those under adapters.
   */
  adapter: AdapterId;
  /**
   * Check this site's newest releases regularly.
   * 
   * It takes any that are wanted. When off, nothing asks this site by itself: only a search
   * you or an agent start, and the first search for something new.
   */
  check_new_releases?: boolean;
  /** Cross-seed downloads from your other trackers to this one. */
  cross_seeding?: CrossSeeding;
  /**
   * Use this site.
   * 
   * When off, Bowerbird never calls it: no search, no feed, no sign-in. Its settings and
   * secrets stay.
   */
  enabled?: boolean;
  /** Points added to the score of its releases of films. */
  film_points?: number;
  /**
   * At `10%` done, stopping a download counts as a hit and run.
   * 
   * A share of the whole torrent. From there on Bowerbird never cancels it for a better
   * release: it marks the title `search_again` and searches once it is done. If empty, what
   * its adapter sets, or else a download may always be canceled.
   */
  hit_and_run_threshold?: Percent | null;
  /**
   * The site's name.
   * 
   * Every page calls the tracker by it. A new one needs it; one saved without goes by its
   * adapter's name.
   */
  name?: string | null;
  /** The most pages of results to read per search. */
  pages_per_search?: number;
  /**
   * The site's number in Prowlarr, if it is reached through one.
   * 
   * Bowerbird sets it, and keeps this tracker's `name`, `url`, `adapter`, `variables` and
   * `api_key` as Prowlarr has them. Once Prowlarr has no such site, the tracker goes.
   */
  prowlarr?: number | null;
  /**
   * The name in Prowlarr of the RSS feed this tracker reads.
   * 
   * Bowerbird sets it, so Prowlarr does not bring the same feed in again once this tracker has
   * another name.
   */
  prowlarr_feed?: string | null;
  /**
   * An HTTP proxy every call to this site goes through.
   * 
   * As `http://host:port`. If none, Bowerbird reaches the site directly.
   */
  proxy?: string | null;
  /**
   * How often to call this site.
   * 
   * If empty, the limit its adapter sets, or else 10 requests a minute with at most 5 at once.
   */
  rate_limit?: RateLimit | null;
  /**
   * When Bowerbird removes finished downloads from the client.
   * 
   * The library file stays. If empty, unmanaged: Bowerbird removes none.
   */
  remove_seeded?: SeedingRule | null;
  /**
   * The films and shows it is searched for.
   * 
   * Its feed's releases count only for these too. Narrows the kinds its adapter searches; if
   * empty, every one of them.
   */
  search_for?: PlacementRule[];
  /** Points added to the score of its releases of shows. */
  show_points?: number;
  /**
   * The site's address.
   * 
   * Bowerbird may always reach this host, as well as the hosts its adapter lists.
   */
  url: string;
  /**
   * The values its adapter asks for that are no secret.
   * 
   * By name, as the adapter's `variables` lists them.
   */
  variables?: Record<string, string>;
};

export type TrackerOffer = {
  from: ImportSource[];
  /** The source has a key for it, which it never gives. */
  has_key: boolean;
  /** A tracker reads it already. */
  here: boolean;
  name: string;
  path: string;
  /** For a tracker on the `torznab` adapter, with `path` its variable of that name. */
  url: string;
};

export type TrackerPoints = {
  film_points?: number;
  show_points?: number;
};

/** Why nothing can be searched. */
export type TrackersCause = "none_on" | "none_working";

/**
 * What a file's headers state of its tracks. Every fact is `None` when they do not state
 * it; nothing comes from the file's name.
 */
export type Tracks = {
  audio?: AudioTrack[];
  subtitles?: SubtitleTrack[];
  /** The first video track, the one `picture` and `color` describe. */
  video?: VideoTrack | null;
};

/** A step an automation runs at. */
export type Trigger = "title.requested" | "title.identified" | "title.metadata_refreshed" | "title.matched" | "title.download_started" | "title.download_stalled" | "title.placed" | "title.enumerated" | "season.enumerated";

/**
 * A level's rates as sizes for a two-hour film; absent for no limit or no target (a level
 * that takes the largest in range has no target). Exact to the byte, not `Size::measured`:
 * a page halves them back into the rates as saved.
 */
export type TwoHours = {
  max: Size | null;
  min: Size | null;
  on_target_max: Size | null;
  /** The on-target range around `target`. */
  on_target_min: Size | null;
  target: Size | null;
};

/**
 * Why Bowerbird did not read a media file's container: one it does not read, or a file
 * named as one it reads that it could not (a [`ReadFailure`]).
 */
export type Unchecked = "disc" | "container" | "cannot_open" | "unreadable" | "empty" | "cut_short";

export type Unmatchable = "no_title" | "no_year" | "no_video" | "titles_below" | "disc_folder" | "extra_video" | "no_episode" | "no_show_folder" | "not_utf8" | "unreadable" | "leads_outside" | "not_imported" | "unscanned" | "removed";

/** A title with files that one of its profile's target quality and size would replace. */
export type UnmetTitle = {
  /** What those files weigh. */
  bytes: number;
  kind: Kind;
  name: string;
  profile_id: ProfileId;
  /** Those files', each once, worst first. */
  qualities: HeldQuality[];
  /** False when one of those files is not of the target quality; else only their size differs. */
  quality_met: boolean;
  /** What they would weigh at the target; absent when the profile states no target. */
  target_bytes: number | null;
  target_remux_only: boolean;
  target_resolution: LevelResolution;
  title_id: TitleId;
  year: number | null;
};

/** A folder of Radarr's or Sonarr's none of whose files are found here. */
export type UnseenFolder = {
  files: number;
  /** As the source gave it. */
  folder: string;
  source: ImportSource;
  /** The same folder here, once enough of its files prove it; null when none do. */
  suggested: FolderLooked | null;
  /** Films or shows with a file in it. */
  titles: number;
};

/** The queued tasks of one kind that are of no title. */
export type UntitledTasks = {
  kind: string;
  tasks: number;
};

export type UpgradeThreshold = {
  films: number;
  shows: number;
};

export type User = {
  /** RFC 3339, UTC. */
  added_at: string;
  /** What the UI calls them. Unset until they choose one at their first sign-in. */
  display_name: string | null;
  email: Email;
  id: UserId;
  /** Whether the user can sign in with a password. */
  password: boolean;
};

/** A `user_` id. */
export type UserId = string;

export type ValidationError = {
  cause?: FieldCause | null;
  /** Dotted path inside the item; empty for the item as a whole. */
  field: string;
  /**
   * What the field takes, with its bound, as its form says it: "an absolute path, like
   * /media/films", "at least one media path". Never "must": a page shows it beside the
   * form's own refusals.
   */
  message: string;
};

/** A value each tracker using the adapter fills in. */
export type Variable = {
  /**
   * The only values it takes.
   * 
   * A tracker's page offers them in a list. Never for a secret one.
   */
  choices?: string[];
  /**
   * The value when a tracker sets none.
   * 
   * Never for a secret one.
   */
  default?: string | null;
  /**
   * A value of the right form.
   * 
   * A tracker's empty field shows it, and `adapter_check` runs with it. Needed when a plain
   * variable has no `default` or `choices` and is not optional.
   */
  example?: string | null;
  /**
   * The site tells it, so no tracker's page asks for it.
   * 
   * `capabilities_request` asks the site, and `parse` gives the value under `found`. Until the
   * site answers, the tracker's own value holds, else `default`, which it needs.
   */
  found?: boolean;
  /** One line of help. */
  help?: string | null;
  /** What a tracker's page calls it. */
  label: string;
  /**
   * Its key in the script and on the tracker.
   * 
   * Lowercase letters, digits and `_`. The script reads `feed.variables.<name>`. A tracker sets a
   * secret one as `<name>`, any other as `variables.<name>`.
   */
  name: string;
  /**
   * A tracker may leave it out.
   * 
   * The script then gets `()`.
   */
  optional?: boolean;
  /**
   * A key or password, kept as a secret.
   * 
   * The script gets a marker, never the value.
   */
  secret?: boolean;
};

/** One `reject` drops the release. */
export type Verdict = "accept" | "reject";

export type VideoTrack = {
  /** Bits per luma sample. */
  bit_depth?: number | null;
  codec?: Codec | null;
  /** Frames in 1000 seconds: 23976 is 23.976 a second. Only a constant rate is stated. */
  frame_rate?: number | null;
};

/** Its profile is its title's `profile_id`, which stays with the title if the want is canceled. */
export type Want = {
  /** RFC 3339, UTC. */
  added_at: string;
  id: WantId;
  /** False until a metadata source matches the title; the parts come with the match. */
  matched: boolean;
  progress: WantProgress;
  scope: Scope;
  /** One word for where it stands, the same in every answer and on every page. */
  state: WantState;
  title: Title;
};

/**
 * A want with what only `title_list_wanted` and `title_read` read: its last search and what its
 * jobs saw.
 */
export type WantDetail = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * While canceled, the scope Ask again sets: the one it had before its cancel, or the
   * whole title when no record of that is kept.
   */
  ask_again?: Scope | null;
  /**
   * While nothing is held, the best release its last search saw and did not take: one for
   * a film, and for a show one per season of which nothing is held.
   */
  best_seen: BestSeen[];
  /** Jobs collecting releases better than what is held, to choose among at `choose_at`. */
  choosing: Choosing[];
  id: WantId;
  /** Its last search, or while it is not matched its last match try. */
  last_attempt: Attempt | null;
  /**
   * RFC 3339, UTC: when the worker's match of a pending want is due. Absent once matched
   * and while it needs a match.
   */
  match_at?: string | null;
  /** False until a metadata source matches the title; the parts come with the match. */
  matched: boolean;
  /**
   * For its missing parts whose last search took nothing, what that search saw, newest
   * first.
   */
  missed: Missed[];
  /** Why no job searches for it: null while one may. */
  not_searched: NotSearched | null;
  /**
   * `YYYY-MM-DD`, UTC: the day its first part not out yet is out. Absent when every part
   * is out or none not out yet is dated.
   */
  out_date?: string | null;
  /**
   * Parts whose release a person picked: no better one replaces their file until the
   * person asks again.
   */
  picked: PartId[];
  progress: WantProgress;
  /** The read-only media path it waits on, while its `state` is `read_only`. */
  read_only_media_path?: MediaPathId | null;
  /** Releases refused for its missing parts, each counted once. */
  refusals: number;
  /**
   * `YYYY-MM-DD`, UTC: the day its first part in scope is out, or was. Absent when none
   * is dated.
   */
  released?: string | null;
  scope: Scope;
  /**
   * RFC 3339, UTC: when the worker's next search for one of its parts starts, as the
   * pacing stands now. Absent while one runs and when nothing would search it.
   */
  search_at?: string | null;
  /** When a job last searched for any of its parts; RFC 3339, UTC. */
  searched_at?: string | null;
  /** One word for where it stands, the same in every answer and on every page. */
  state: WantState;
  title: Title;
};

/** A `want_` id. */
export type WantId = string;

/** Where a want stands: its parts in scope, each counted once under its [`WantState`] word. */
export type WantProgress = {
  available: number;
  /** Searching or missing, its job choosing among releases at its `choose_at`. */
  choosing: number;
  /** Downloading, its download not stuck, paused or in error. */
  downloading: number;
  /** Downloading, its download stopped by the client on its own error. */
  error: number;
  /** Out, and nothing running for it. */
  missing: number;
  /** Downloading, its download stuck with no byte yet. */
  not_started: number;
  /**
   * Of `wants_better`, those of a fulfilled want whose file is off its level's target: they keep
   * it from Done.
   */
  off_target: number;
  /** Parts in scope. */
  parts: number;
  /** Downloading, its download paused in the client. */
  paused: number;
  processing: number;
  /**
   * Its release taken, its download not started: not sent yet, or waiting in the client's
   * queue.
   */
  queued: number;
  searching: number;
  /** Downloading, its download stuck with no new byte. */
  stalled: number;
  unreleased: number;
  /**
   * Of `available`, those whose file the profile wants better: below its top level, off
   * its target, a cam, or below every level.
   */
  wants_better: number;
  /** Of its held files that want better, the first reason in [`WantsBetterReason`]'s order. */
  wants_better_reason?: WantsBetterReason | null;
};

/** The order `title_list_wanted` gives wants in. Ties go by `state`. */
export type WantSort = "state" | "name" | "added" | "released" | "attempted" | "next";

/** A want's state is the first of these that holds; canceled is read before every other. */
export type WantState = "needs_pick" | "not_merged" | "not_matched" | "error" | "client_down" | "no_tracker" | "not_loaded" | "read_only" | "no_place" | "stalled" | "not_started" | "paused" | "downloading" | "queued" | "processing" | "choosing" | "searching" | "missing" | "unreleased" | "may_return" | "off_target" | "available" | "canceled";

/**
 * Why a held file wants better, in the order a want with several reads them: level
 * first, as a release is judged (2.3), then target.
 */
export type WantsBetterReason = "below_top_level" | "off_target";

/**
 * Something a person should look at and decide on. Not a state of a want: it stays open
 * until answered, while everything else carries on.
 */
export type Warning = {
  /** What `warning_answer` takes for this kind. */
  answers: WarningAnswer[];
  /**
   * What a `scan_refused` or a `file_incomplete` found, where the kind says too little;
   * `reason` holds its words.
   */
  cause?: WarningCause | null;
  /** Where the download client stands, for a `client_unavailable`. */
  client?: ClientState | null;
  /** Left out of the warnings count, still open; raising it again clears this. */
  dismissed?: Dismissal | null;
  id: WarningId;
  /** The tracker an `indexer_failing` or `tracker_unavailable` is about. */
  indexer_id?: IndexerId | null;
  /** The config item an `update_conflict` or `item_off` is about. */
  item?: WarningItem | null;
  /** A `not_merged`'s reason constant; `reason` holds its words. */
  kept_apart?: KeptApart | null;
  kind: WarningKind;
  /** The media path a `scan_refused`, `read_only`, `save_path_overlap` or `media_path_full` is about. */
  media_path_id?: MediaPathId | null;
  /**
   * The whole warning in one phrase of values, for agents and logs; pages show the
   * fields. Never an instruction.
   */
  message: string;
  /** The metadata source a `metadata_unavailable` is about. */
  metadata_source?: MetadataSourceName | null;
  /** The parts it is about; empty for the whole title. */
  parts: Part[];
  /**
   * The files it is about, relative to their media path: a `file_gone`'s gone ones, a
   * `videos_beside`'s other videos, a `file_incomplete`'s file, in its download when
   * `release_name` is set, a `file_longer`'s file, a `not_imported`'s films and shows, a
   * `parts_unlisted`'s files on disk now.
   */
  paths: string[];
  /** RFC 3339, UTC. */
  raised_at: string;
  /**
   * Why, for a `scan_refused`, `metadata_unavailable`, `indexer_failing`,
   * `tracker_unavailable`, `client_unavailable` or `not_merged`; a `file_incomplete`'s
   * or `file_longer`'s expected and found; a `no_match`'s ids tried; a `media_path_full`'s file;
   * an `update_conflict`'s release and its note; what an `item_off` fails.
   */
  reason: string | null;
  /** The release a `file_incomplete` refused; absent for a file a scan found. */
  release_id?: ReleaseId | null;
  release_name?: string | null;
  /**
   * The title it asks about; absent for a warning about a media path, a metadata source, an
   * indexer or the download client.
   */
  title?: Title | null;
  /**
   * The titles a `no_media_path` holds back; the other title
   * a `not_merged` names.
   */
  titles?: Title[];
  /** The want it asks about, if any; answering may change it. */
  want_id: WantId | null;
  /** The Bowerbird a `newer_file` is from, where that is known. */
  written_by?: string | null;
};

export type WarningAnswer = "keep" | "cancel" | "want" | "remove" | "yours" | "ours";

/** What was found in a media path or a file. */
export type WarningCause = "empty" | "unpack_failed" | "cannot_open" | "not_loaded" | "shorter" | "cut_short" | "unreadable";

/** A warning as `warning_list` and `warning_get` answer it; events carry the warning alone. */
export type WarningDetail = {
  /** What `warning_answer` takes for this kind. */
  answers: WarningAnswer[];
  /**
   * What a `scan_refused` or a `file_incomplete` found, where the kind says too little;
   * `reason` holds its words.
   */
  cause?: WarningCause | null;
  /** Where the download client stands, for a `client_unavailable`. */
  client?: ClientState | null;
  /** Left out of the warnings count, still open; raising it again clears this. */
  dismissed?: Dismissal | null;
  id: WarningId;
  /** The tracker an `indexer_failing` or `tracker_unavailable` is about. */
  indexer_id?: IndexerId | null;
  /** The config item an `update_conflict` or `item_off` is about. */
  item?: WarningItem | null;
  /** A `not_merged`'s reason constant; `reason` holds its words. */
  kept_apart?: KeptApart | null;
  kind: WarningKind;
  /** The media path a `scan_refused`, `read_only`, `save_path_overlap` or `media_path_full` is about. */
  media_path_id?: MediaPathId | null;
  /**
   * The whole warning in one phrase of values, for agents and logs; pages show the
   * fields. Never an instruction.
   */
  message: string;
  /** The metadata source a `metadata_unavailable` is about. */
  metadata_source?: MetadataSourceName | null;
  /** And as this Bowerbird ships it. */
  ours?: unknown;
  /** The parts it is about; empty for the whole title. */
  parts: Part[];
  /**
   * The files it is about, relative to their media path: a `file_gone`'s gone ones, a
   * `videos_beside`'s other videos, a `file_incomplete`'s file, in its download when
   * `release_name` is set, a `file_longer`'s file, a `not_imported`'s films and shows, a
   * `parts_unlisted`'s files on disk now.
   */
  paths: string[];
  /** RFC 3339, UTC. */
  raised_at: string;
  /**
   * Why, for a `scan_refused`, `metadata_unavailable`, `indexer_failing`,
   * `tracker_unavailable`, `client_unavailable` or `not_merged`; a `file_incomplete`'s
   * or `file_longer`'s expected and found; a `no_match`'s ids tried; a `media_path_full`'s file;
   * an `update_conflict`'s release and its note; what an `item_off` fails.
   */
  reason: string | null;
  /** The release a `file_incomplete` refused; absent for a file a scan found. */
  release_id?: ReleaseId | null;
  release_name?: string | null;
  /**
   * The title it asks about; absent for a warning about a media path, a metadata source, an
   * indexer or the download client.
   */
  title?: Title | null;
  /**
   * A `file_gone`'s or `file_incomplete`'s title's open want: answering `want` on a
   * `file_gone` puts the gone parts back under it instead of adding one.
   */
  title_want: Want | null;
  /**
   * The titles a `no_media_path` holds back; the other title
   * a `not_merged` names.
   */
  titles?: Title[];
  /** The want it asks about, if any; answering may change it. */
  want_id: WantId | null;
  /** The Bowerbird a `newer_file` is from, where that is known. */
  written_by?: string | null;
  /** An `update_conflict`'s field as your file has it; null where it is not set. */
  yours?: unknown;
};

/** A `warning_` id. */
export type WarningId = string;

/** The config item a warning is about. */
export type WarningItem = {
  /** The one an `update_conflict` is about. */
  field?: string | null;
  id: string;
  kind: string;
  /** Its `name`, or its id. */
  name: string;
};

export type WarningKind = "still_wanted" | "file_gone" | "videos_beside" | "scan_refused" | "metadata_unavailable" | "parts_unlisted" | "indexer_failing" | "read_only" | "client_unavailable" | "no_media_path" | "file_incomplete" | "not_merged" | "tracker_unavailable" | "history_unreadable" | "relay_too_old" | "save_path_overlap" | "password_sign_in" | "provider_allows_no_one" | "setting_needed" | "certificate_failed" | "certificate_ending" | "automation_failed" | "webhook_failed" | "no_match" | "file_longer" | "media_path_full" | "not_imported" | "files_copied" | "update_conflict" | "item_off" | "newer_file";

/** A title's plays, as pages read them. */
export type WatchData = {
  /**
   * RFC 3339, UTC: the latest play by any user; null when it was marked played with no
   * play.
   */
  at: string | null;
  /** Its held parts played: 1 for a watched film; for a show, of its `parts_available`. */
  parts: number;
};

/**
 * Where an automation's `webhook_send()` goes. A field of the item and not an argument of the
 * function: a secret stays with the address it was given for, and code can be anything.
 */
export type Webhook = {
  /**
   * More headers to send, each value a secret.
   * 
   * Names compare without case.
   */
  headers?: Record<string, SecretName>;
  /** Where it is sent. */
  url: string;
};

/** The JSON a receiver gets, of the same shape at every trigger. */
export type WebhookBody = {
  /** When the step was reached. */
  at: string;
  /** Its name. */
  automation: string;
  /** The same if the request is ever sent twice. */
  id: WebhookId;
  /** `null` before a release is chosen. */
  release: ReleaseValues | null;
  /** `null` but at `season.enumerated`. */
  season: SeasonValues | null;
  /** As the script read it. */
  title: TitleValues;
  trigger: Trigger;
};

/** A `webhook_` id: one request an automation sends. */
export type WebhookId = string;

/** One request an automation asked for. */
export type WebhookRequest = {
  body: WebhookBody;
  /** Those the script set. */
  headers: Record<string, string>;
};

/** A save that ended an automation's failed webhook. */
export type WebhookSave = {
  change: WebhookSaveChange;
  /** Its waiting webhooks the save dropped. */
  not_sent: number;
};

export type WebhookSaveChange = "turned_off" | "url_removed" | "deleted" | "saved";

/** A marked show together with its seasons that have a row of their own. */
export type WholeShow = {
  /** Of every file its approval covers: all but those of the kept seasons. */
  bytes: number;
  /** The kept seasons, which its approval leaves out. */
  kept: number[];
  /** The seasons with a row of their own that its approval covers too. */
  seasons: number[];
};

/** An item a save wrote, or would with `plan`. */
export type Written = {
  action: ConfigAction;
  /** An adapter's hosts this save added: trackers using it may now send their keys there. */
  hosts_added?: string[];
  id: ConfigItemId;
  kind: string;
  /**
   * An adapter saved though `adapter_check` fails, as it answers them: no tracker that is
   * on uses it.
   */
  problems?: unknown[];
  /**
   * A profile's running downloads its edited levels rule out: each is replaced once another
   * that fits is found.
   */
  ruled_out?: number;
  /** Each field an update changed. Empty for a create and a delete. */
  values?: ChangedValue[];
};

/** What the adapter made of one site response. */
export type Yield = {
  dropped: Record<string, number>;
  /** What the site told of its `found` variables. */
  found?: Record<string, string>;
  listings: Listing[];
  next: unknown;
} | {
  failure: string;
} | {
  request: unknown;
} | {
  error: ScriptError;
};

export type AdapterCheckOutput = {
  /**
   * The fixtures it ran on: none for an unsaved adapter without `id`, or once a header or
   * source problem kept them from running.
   */
  fixtures_run: number;
  passes: boolean;
  /**
   * The first 20, in the order found: header, source, each fixture by name, each
   * request, each response.
   */
  problems: AdapterProblem[];
  /** What the adapter built for each of `requests`, in order. */
  requests?: TestedResponse[];
  /**
   * What the adapter made of each of `responses`, in order: a listing page with each
   * listing's report, the typed failure, login's next site request, or the adapter's
   * `error`. Empty when a header or source problem kept them from running.
   */
  responses?: TestedResponse[];
  /** Problems found. */
  total: number;
};

export type AdapterContractOutput = {
  adapter?: AdapterContractAdapter | null;
  /**
   * What an adapter throws to say why a page or sign-in failed, e.g.
   * `throw changed("no torrent table")`.
   */
  failures?: AdapterContractFailure[];
  /** The functions an adapter defines, each taking one input. */
  functions?: AdapterContractFunction[];
  /** How to add an adapter: `docs/adapters.md` as this build ships it. */
  guide?: string;
  /**
   * The JSON Schema of an `adapter` config item: the header, and the Rhai
   * `source` defining the functions.
   */
  header?: unknown;
  /**
   * Everything an adapter can call besides Rhai's own functions. None reads a file, the
   * network, the clock or a secret.
   */
  host_functions?: AdapterContractHostFunction[];
  limits?: AdapterContractLimits;
  /** What any other error makes the tracker read. */
  other_errors?: string;
  /**
   * The adapters Bowerbird ships. Each was placed in config once, a person's own to edit and
   * remove from then on, so `adapter_list` says which are there.
   */
  shipped?: ShippedAdapter[];
  /** The adapter `shipped` asked for, as an `adapter` config item. */
  shipped_item?: Adapter | null;
  /** The guide, then the contract as JSON. With `adapter`, its YAML, fixtures and problems. */
  text?: string | null;
};

export type AdapterFixtureKeepOutput = {
  /** Absent for one that came with the adapter. */
  by?: CallerName | null;
  /**
   * `kept` or `replaced`; null when that name already held the same fixture, which then
   * keeps its `kept_at`.
   */
  change: string | null;
  expect?: FixtureExpect | null;
  function: RequestFunction;
  /** RFC 3339, UTC. Absent for one that came with the adapter. */
  kept_at?: string | null;
  name: FixtureName;
  response: SiteResponse;
};

export type AdapterFixtureListOutput = {
  /** By name. */
  fixtures: AdapterFixture[];
};

export type AdapterFixtureRemoveOutput = {
  removed: FixtureName;
};

export type AdapterListOutput = {
  /** By id. */
  adapters: ListedAdapter[];
  /**
   * Those Bowerbird ships that config has none of, because a person removed them.
   * `adapter_contract` with `shipped` gives one to save again.
   */
  not_in_config: ShippedAdapter[];
};

export type AutomationCheckOutput = {
  /** What runs: `code`, or what `conditions` and `actions` make. */
  code: string;
  /** Why it cannot run at all. */
  error: ScriptError | null;
  /** The test events of each trigger, then `title_ids` at each: what it would do. */
  events: SampleOutcome[];
  /** What a script can call. */
  functions: string[];
};

export type AutomationListOutput = {
  /** In the order they run. */
  automations: AutomationRow[];
};

export type CacheClearOutput = {
  cleared: string[];
};

export type CacheStatsOutput = {
  caches: CacheUsage[];
};

export type CleanupApproveOutput = {
  /** `approved`; null when it was already. */
  change: string | null;
};

export type CleanupListOutput = {
  items: Pending[];
  /**
   * What `limit_reached` and `over_limit` were held against. Null until something approved is
   * looked at.
   */
  limit: LimitUsed | null;
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
  /** How many films and shows have something not approved yet, across every page. */
  waiting: number;
};

export type CompareListOutput = {
  connected: CompareConnected;
  counts: CompareCounts;
  items: CompareRow[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  reads: CompareReads;
  /** Across every page. */
  total: number;
  /** Points apart from which two scores differ. */
  upgrade_threshold: UpgradeThreshold;
  /** Warnings not dismissed now. */
  warnings: number;
};

export type CompareTestOutput = {
  radarr: Reached | null;
  sonarr: Reached | null;
};

export type ConfigListOutput = {
  kinds: KindItems[];
};

export type ConfigSchemaOutput = {
  /** The same as fields, one per top-level key, by kind. */
  fields: Record<string, Field[]>;
  /** JSON Schema (draft 2020-12) of one item, by kind. */
  kinds: Record<string, unknown>;
};

export type DownloadFolderListOutput = {
  /**
   * Where the download client saves with no `download_folder`. Null, as each, with no client
   * and for a folder no path mapping gives Bowerbird.
   */
  default: string | null;
  /** Where the downloads of the Radarr last imported go: its category's folder. */
  radarr: string | null;
  /** As `radarr`, for Sonarr. */
  sonarr: string | null;
};

export type DownloadListOutput = {
  client: ClientState;
  /** Why the client is `down`, `refused` or `off` with a url set. */
  error: string | null;
  /** Empty unless `ready`. By name. */
  items: DownloadSummary[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
};

export type EventListOutput = {
  /**
   * The name of each user and token an event's `by` holds: a user's display name, else
   * their email; a token's name, `removed` once it is revoked or expired. A removed user,
   * and their tokens, keep their names, `removed`.
   */
  callers: Record<string, CallerName>;
  items: LoggedEvent[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** RFC 3339, UTC: when the oldest event a list can show was logged. Absent when none. */
  oldest_at: string | null;
  /** Across every page. */
  total: number;
};

export type FeedListOutput = {
  /** One per tracker in config, by id. */
  feeds: Feed[];
};

export type FeedbackAddOutput = {
  /** Null when the same report was sent before: it is not sent again. */
  change: FeedbackAdded | null;
};

export type FeedbackListOutput = {
  items: FeedbackSent[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
};

export type FolderListOutput = {
  /** Why the folder there cannot be listed, such as no permission; `items` is then empty. */
  error?: string | null;
  /** With `files`: how many of all the names are folders'. They come first. */
  folders?: number | null;
  items: string[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** The folder listed. */
  path: string;
  /** Across every page. */
  total: number;
};

export type ImportCheckOutput = {
  radarr: SourceFound | null;
  sonarr: SourceFound | null;
};

export type ImportFolderCheckOutput = {
  /** In the same place in it, at another size. */
  files_differ: number;
  /** In the same place in it, at the size the source gives. */
  files_found: number;
  path: string;
  /** Why it is not taken as the same folder; null when it can be. */
  refused: string | null;
};

export type ImportGetOutput = {
  /**
   * `import_get` alone: what each media path misses, and what is found of Radarr's and Sonarr's.
   * Null while one runs.
   */
  compared: LibraryCompared | null;
  /** So far while running; zero before the first run. */
  counts: ImportCounts;
  /** Why the run stopped short, its message led by the input field to fix. */
  error: OperationError | null;
  finished_at: string | null;
  /** `import_get` alone: what setup's last run read of each, with the profiles kept since. */
  found: ImportFound | null;
  /**
   * `import_get` in setup alone: the download client and trackers Radarr and Sonarr use, to
   * offer to the person.
   */
  offers: ImportOffers | null;
  /** The first files under no media path, as their source gave them. */
  outside: string[];
  running: boolean;
  /** The first films and shows left out, and why; `counts.skipped_by` has the totals. */
  skipped: SkippedItem[];
  started_at: string | null;
  /**
   * In setup alone: the folders none of whose files are found. The run waits, and nothing is
   * brought in, until import_rescan has an answer for each.
   */
  unseen: UnseenFolder[];
  /**
   * In setup alone: what a run read while the library had no media path. Its titles are in;
   * import_run with no address brings in their files and wants once there is one.
   */
  waits_for_path: boolean;
};

export type ImportRescanOutput = {
  /**
   * `import_get` alone: what each media path misses, and what is found of Radarr's and Sonarr's.
   * Null while one runs.
   */
  compared: LibraryCompared | null;
  /** So far while running; zero before the first run. */
  counts: ImportCounts;
  /** Why the run stopped short, its message led by the input field to fix. */
  error: OperationError | null;
  finished_at: string | null;
  /** `import_get` alone: what setup's last run read of each, with the profiles kept since. */
  found: ImportFound | null;
  /**
   * `import_get` in setup alone: the download client and trackers Radarr and Sonarr use, to
   * offer to the person.
   */
  offers: ImportOffers | null;
  /** The first files under no media path, as their source gave them. */
  outside: string[];
  running: boolean;
  /** The first films and shows left out, and why; `counts.skipped_by` has the totals. */
  skipped: SkippedItem[];
  started_at: string | null;
  /**
   * In setup alone: the folders none of whose files are found. The run waits, and nothing is
   * brought in, until import_rescan has an answer for each.
   */
  unseen: UnseenFolder[];
  /**
   * In setup alone: what a run read while the library had no media path. Its titles are in;
   * import_run with no address brings in their files and wants once there is one.
   */
  waits_for_path: boolean;
};

export type ImportRunOutput = {
  /**
   * `import_get` alone: what each media path misses, and what is found of Radarr's and Sonarr's.
   * Null while one runs.
   */
  compared: LibraryCompared | null;
  /** So far while running; zero before the first run. */
  counts: ImportCounts;
  /** Why the run stopped short, its message led by the input field to fix. */
  error: OperationError | null;
  finished_at: string | null;
  /** `import_get` alone: what setup's last run read of each, with the profiles kept since. */
  found: ImportFound | null;
  /**
   * `import_get` in setup alone: the download client and trackers Radarr and Sonarr use, to
   * offer to the person.
   */
  offers: ImportOffers | null;
  /** The first files under no media path, as their source gave them. */
  outside: string[];
  running: boolean;
  /** The first films and shows left out, and why; `counts.skipped_by` has the totals. */
  skipped: SkippedItem[];
  started_at: string | null;
  /**
   * In setup alone: the folders none of whose files are found. The run waits, and nothing is
   * brought in, until import_rescan has an answer for each.
   */
  unseen: UnseenFolder[];
  /**
   * In setup alone: what a run read while the library had no media path. Its titles are in;
   * import_run with no address brings in their files and wants once there is one.
   */
  waits_for_path: boolean;
};

export type IndexerResponseOutput = {
  /** Newest first: the last few since start. */
  responses: RecentResponse[];
};

export type IndexerTestOutput = {
  /** Listings the pages gave that the contract check dropped, by reason. */
  dropped: Record<string, number>;
  /**
   * Why `adapter` or `tracker` would not save, or which saved secret was not sent; when
   * any, nothing ran.
   */
  errors?: ValidationError[];
  /**
   * The listings in site order: the fields each gave, and for a dropped one the reason,
   * field and value.
   */
  listings: ListingReport[];
  releases: Release[];
};

export type InstallRotateOutput = {
  /** The new install id. */
  install_id: string;
};

export type JellyfinTestOutput = {
  sinks: Record<string, Reached | null>;
};

export type JobGetOutput = {
  /** The releases its parts' files on disk came from, where known. */
  held: string[];
  job: Job;
  /** What a failed job came to; null for any other. */
  outcome: JobOutcome | null;
  /** Its refusals, oldest first, forgotten ones too. */
  refusals: JobRefusal[];
  /** Every step, in order: what each plugin did and why. */
  steps: StepResult[];
};

export type JobListOutput = {
  items: JobSummary[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
};

export type LibraryAdoptOutput = {
  /**
   * One per part a file holds. A file whose film or episode has another file already is
   * not in it: library_unmatched lists it `extra_video`.
   */
  adopted: Adopted[];
  title: Title;
};

export type LibraryIgnoreOutput = {
  /**
   * `ignored` or `ignore taken back`; null when it already was as asked: nothing is
   * written or logged.
   */
  change: string | null;
  /** Whether scans pass the path by now, itself or under an ignored folder. */
  ignored: boolean;
  media_path_id: MediaPathId;
  path: LibraryPath;
};

export type LibraryScanOutput = {
  /** The media paths it scans. */
  media_paths: MediaPathId[];
  /** RFC 3339, UTC. */
  started_at: string;
};

export type LibrarySearchOutput = {
  /** With `start`, the titles queued; with `apply`, the jobs started. */
  started: number;
};

export type LibrarySearchGetOutput = {
  /** Titles with something missing that was found. */
  added: number;
  /** What Apply downloads. */
  bytes: number;
  /**
   * What the saves since the last search changed: `scoring.hdr`, `engine.languages`,
   * `profile.hd`, `tracker.example`.
   */
  changed: string[];
  /** RFC 3339, UTC: the last such save. */
  changed_at: string | null;
  found: FoundRelease[];
  not_searched: TitleNotSearched[];
  /** Titles with a held file something better was found for. */
  replacements: number;
  /** Those done. */
  searched: number;
  started_at: string | null;
  state: LibrarySearchState;
  /** The titles it searches. */
  titles: number;
  /** When the first of them takes a search again; null while it searches. */
  waits: TaskWait | null;
  /** The trackers its queued searches wait for. */
  waits_for: IndexerId[];
};

export type LibraryUnmatchedOutput = {
  /** What library_ignore set aside, by media path of the library, whatever the filters. */
  ignored: Record<string, LibraryPath[]>;
  items: MediaPathUnmatched[];
  /**
   * Each media path's count of the rows `reasons` (or its default) lists, whatever
   * `media_path_id`; one with none is absent.
   */
  media_paths: Record<string, number>;
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /**
   * Each reason's count within `media_path_id`, whatever `reasons`; one with none is
   * absent.
   */
  reasons: Record<string, number>;
  /** Across every page. */
  total: number;
  /** Within `media_path_id`, those that wait on a person: what the default `reasons` lists. */
  waiting: number;
};

export type ListPreviewOutput = {
  /** None with `errors`. */
  counts: Counts | null;
  /** Why `list` would not save; when any, it was not read. */
  errors?: ValidationError[];
};

export type ListTestOutput = {
  lists: Record<string, ListAnswer>;
};

export type MatchAttemptListOutput = {
  /** Of `adopted_waiting`, the ones whose name fits several titles. */
  adopted_needs_pick: number;
  /**
   * Titles a scan adopted that have no metadata yet; the worker matches them oldest
   * first, at most 100 metadata source calls a minute.
   */
  adopted_waiting: number;
  items: MatchAttempt[];
  /**
   * Titles in the library with metadata and no want: a scan's matched since, and one a
   * canceled want left. Not a count of adopted titles matched: once matched, a scan's
   * title and a want's look alike.
   */
  library_matched: number;
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
  /** Wants not matched and not canceled. */
  wants_waiting: number;
};

export type MediaPathCheckOutput = {
  /** Files would be copied here from `download_folder`, so each takes its space twice. */
  copies: boolean;
  /** Why there is no folder, or why the probe could not write there. */
  error?: string | null;
  /** A folder is there. */
  folder: boolean;
  /**
   * What placing a file there can do, as `media_path_list` shows a media path's probe.
   * Absent with no folder, and in shadow, which does not probe.
   */
  found?: StorageProbe | null;
  /**
   * What a media path there would overlap, as its field takes it: another media path, one of
   * Bowerbird's own folders or a folder downloads are saved in. Nothing is probed there. Of a
   * download folder, the media path it would overlap.
   */
  overlaps?: string | null;
};

export type MediaPathListOutput = {
  /** What the store holds in all the media paths together: a title in two counts once. */
  held: MediaPathHeld;
  /** In config's order: a new title goes to the first whose tags take it. */
  media_paths: MediaPathStatus[];
  /** Every tag some title shows: what a media path's `tags` may name. */
  tags: Tag[];
};

export type MetadataLookupOutput = {
  known: Known | null;
  /**
   * Where its files would go, why, and every media path whose
   * tags take it. Null without a library, or when no media path takes it.
   */
  media_path_choice: MediaPathChoice | null;
  /**
   * The media paths title_create may be given for it, in the order offered, each read-only
   * or not. Empty without a library.
   */
  media_paths: MediaPathOffer[];
  /**
   * One per `title.parts`, in order: out today (`part::is_out`). Choose lists only
   * what is out.
   */
  out: boolean[];
  /**
   * One per `title.parts`, in order: the day it is out (`part::out_day`), `YYYY-MM-DD`,
   * UTC; null with no date known.
   */
  out_dates: Array<string | null>;
  /**
   * Its tags: the stored title's when Bowerbird has it, else what automations make
   * of it, with the input's `tags` and without its `tags_removed`.
   */
  tags: Tag[];
  title: TitleMetadata;
};

export type MetadataSearchOutput = {
  /**
   * Which of them a title of this name and year on disk is. Null for a `local` search, an id,
   * or no `kind`.
   */
  fit: Fit | null;
  /**
   * Best match first: the name's fit, then the asked year, then a title Bowerbird has,
   * then the better known (the source's vote count; none counts as zero). Results that
   * do not fit the name are left out when any does. The same question gets the same
   * order.
   */
  titles: Found[];
};

export type NewWantProfileSetOutput = {
  /** E.g. `New want profile 2160p-compressed → 1080p-compressed`; null when it already was. */
  change: string | null;
  /** The caller's new want profile now. */
  new_want_profile_id: ProfileId;
};

export type OnboardingGetOutput = {
  /** Media paths the library has in config. */
  media_paths: number;
  /** Why no title can be looked up yet, such as a missing key; none when one can. */
  metadata: string | null;
  /** The steps gone on from, done or skipped. */
  passed: OnboardingStep[];
  skipped: boolean;
  /** Tracker items in config that load, on or off. */
  trackers: number;
  /** Not ended with onboarding_skip: the web UI opens nothing else. */
  unfinished: boolean;
};

export type OnboardingSkipOutput = {
  /** `skipped`, or `passed` for a step; null when it was already. */
  change: string | null;
  /** Media paths the library has in config. */
  media_paths: number;
  /** Why no title can be looked up yet, such as a missing key; none when one can. */
  metadata: string | null;
  /** The steps gone on from, done or skipped. */
  passed: OnboardingStep[];
  skipped: boolean;
  /** Tracker items in config that load, on or off. */
  trackers: number;
  /** Not ended with onboarding_skip: the web UI opens nothing else. */
  unfinished: boolean;
};

export type PlexTestOutput = {
  servers: Record<string, Reached | null>;
};

export type ProfileCheckOutput = {
  /** When it meets no level, why. */
  lacked: string | null;
  /**
   * False when its language was not judged: no `title_id` or `own_languages`, and the
   * name or category names a language or `engine.languages` lacks `original`. Also false
   * for a check of a `quality`, which no rule reads.
   */
  language_judged: boolean;
  /** The level it meets, 1 being best; absent when the profile would refuse it. */
  level: number | null;
  /** Every level, best first. */
  levels: LevelCheck[];
  on_target: boolean;
  /**
   * A rate, `17.5GB/h`, to the places its level's ends have; absent when the size is
   * unknown.
   */
  per_hour: string | null;
  /** What the levels were given, size per part. */
  quality: Quality;
  /**
   * The reason sentence of the first rule that reads only `release_name` and turns it
   * down, as a search's `rule chain` step gives it: its language, burned-in subtitles
   * or 3D.
   */
  rule_reason: string | null;
  running: Running;
  /** About the profile, not this quality: a level that a level before it makes unreachable. */
  warnings: string[];
};

export type ProfileListOutput = {
  /** The caller's new want profile: what title_create uses when given none. */
  new_want_profile_id: ProfileId;
  /** By id. */
  profiles: ProfileSummary[];
  /** What settings_save would refuse removing a config profile for; one it takes is absent. */
  remove_refused: Record<string, string[]>;
  /** What a new install starts with, to add a profile from. Not in use unless in `profiles`. */
  shipped: Record<string, Profile>;
  /** Titles (not removed) per profile; a profile no title has is absent. */
  titles: Record<string, number>;
};

export type ProwlarrTestOutput = {
  /** The sites it would add as trackers that one can also read without it. Empty unless `ready`. */
  direct: NamedDirectSite[];
  /** The others it would add, and those it leaves out. */
  others: OtherSite[];
  /** Null for none stored, or one whose key secret is unset. */
  prowlarr: Reached | null;
};

export type RelayAboutOutput = {
  upstreams: ServedUpstream[];
};

export type ReleaseExplainOutput = {
  profile_id: ProfileId;
  /** Best first: the takeable as `decide` ranks them, with no tracker's number, then the rest. */
  releases: ExplainedRelease[];
};

export type ReleaseParseOutput = {
  /** A part's place counting across all seasons, as anime names it. */
  absolute_numbers: number[];
  /** A daily show's part, `YYYY-MM-DD`. */
  air_date: string | null;
  /** As written, e.g. `Director's Cut`. */
  edition: string | null;
  /** The words between a show's numbering and its tags, read as the episode's name. */
  episode_name: string | null;
  /** A pack of extras (`S08.EXTRAS`, `S02.Featurettes`): it holds no part. */
  extras: boolean;
  group: string | null;
  hardcoded_subs: HardcodedSubs | null;
  /** Audio languages named in the release, in order of appearance. */
  languages: Language[];
  /** Numbers within the season, as `Part::number`. Empty for a season pack. */
  numbers: number[];
  quality: Quality;
  revision: Revision;
  /** The `2` of `S03 Part 2` or `S03 Vol.2`: some of the season's parts, not which. */
  season_part: number | null;
  /** Empty for a film. Several for a multi-season pack; `0` holds specials. */
  seasons: number[];
  /** It says `MULTi`, `DUAL` or the like: more than one audio track, listed or not. */
  several_tracks: boolean;
  /** The primary title first, then alternatives split on `AKA` or ` / `. */
  titles: string[];
  year: number | null;
};

export type ReleaseRankOutput = {
  /**
   * The pick under what is tried is another release than `saved_best`, one of the same
   * name from another tracker included.
   */
  differs: boolean;
  /** The profile it is ranked under. */
  profile_id: ProfileId;
  /**
   * One row per release name, as `decide` ranks them under what is tried: the one it takes,
   * the rest it accepts, those only no better than the held file, then those ruled out.
   */
  releases: RankedRelease[];
  /** The release the saved settings take; null when they take none. */
  saved_best: string | null;
  /** The tuner's last search of the title failed, and none ran since. */
  search_failed: SearchFailed | null;
  /** RFC 3339, UTC: when the search ran; null when the title was never searched. */
  searched_at: string | null;
  /**
   * A job's or the tuner's search of the title runs now; a `tuner_search` nudge tells
   * when the tuner's ends.
   */
  searching: boolean;
};

export type ScheduleListOutput = {
  schedules: Schedule[];
};

export type ScheduleRunOutput = {
  /** The caller of `schedule_run`; absent when it ran on time. */
  by: string | null;
  /** What started it, when neither its time nor a caller did. */
  cause: RunCause | null;
  failed: boolean;
  /** RFC 3339, UTC; absent while it runs. */
  finished_at: string | null;
  id: ScheduleRunId;
  /** Why it had nothing to do; `outcome` holds its words. */
  idle?: Idle | null;
  /** What it did, or why it failed, in a few words; absent while it runs. */
  outcome: string | null;
  /**
   * RFC 3339, UTC: when the first tracker's spent daily quota that kept it waiting resets;
   * absent when none did. Waiting is no failure.
   */
  quota_resets_at: string | null;
  schedule_id: ScheduleId;
  /** RFC 3339, UTC. */
  started_at: string;
  /** RFC 3339, UTC: it did nothing before this, and runs then. */
  waits_until?: string | null;
};

export type ScheduleSetOutput = {
  /**
   * What changed, e.g. `on · every 2h`; null when it already had the `enabled` and
   * `when` given: nothing is logged.
   */
  change: string | null;
  description: string;
  enabled: boolean;
  /** Always on at its own `when`: `schedule_set` cannot change it. */
  fixed: boolean;
  /** On exactly while its feature is set up: `schedule_set` cannot switch it. */
  follows: boolean;
  id: ScheduleId;
  name: ScheduleName;
  /** RFC 3339, UTC. Absent while off, unless a run asked for by hand waits until then. */
  next_run_at: string | null;
  /** RFC 3339, UTC: when the run going on now started. Absent when none is. */
  running_since: string | null;
  /** The last few, newest first; the first may still be running. */
  runs: ScheduleRun[];
  when: Span;
};

export type SecretListOutput = {
  secrets: SecretEntry[];
};

export type SecretRemoveOutput = null;

export type SettingsGetOutput = {
  /**
   * One `group` per section: each key's shape, default, choices or range, description,
   * and `restarts` with why when a save that changes it restarts `serve`.
   */
  fields: Field[];
  /**
   * A save changed a key whose field has `restarts`, and `serve` is restarting to apply
   * it.
   */
  restarting: boolean;
  /** Every section as the next start reads it, before paths resolve. */
  values: Record<string, unknown>;
};

export type SettingsSaveOutput = {
  /**
   * What it saved, e.g. `2 settings · 1 config item · 1 secret`; null when it saved
   * nothing.
   */
  change: string | null;
  /** With `test_client`; absent when a value was refused, since nothing was asked then. */
  client?: ClientTest | null;
  /** The config items written: they apply at once. An item saved as it was is left out. */
  config: Written[];
  /** Nothing was written while any are here. */
  errors: SaveFieldError[];
  /**
   * With `plan`: downloads in progress in another client than the one the save chooses, or at
   * another address. Each is queued again in the chosen one.
   */
  left_behind?: ClientLeft[];
  /**
   * Searches for what is missing that start once the feed of a tracker it saves is read for the
   * first time, one a minute.
   */
  missing_searches?: number;
  /** It was a plan, so nothing was written; absent for a save. */
  plan?: boolean;
  /**
   * With `plan`, an estimate from each title's last search, however old: the held files a
   * release of it would now replace. No tracker is asked.
   */
  replacements?: LikelyReplacement[];
  /** Seconds until that restart begins; absent when `restarting` is false. */
  restart_in?: number | null;
  /** `serve` is restarting to apply the save, never with `plan`; a new `system_info.started_at` says when done. */
  restarting: boolean;
  /** Running downloads its profiles rule out, each replaced once another that fits is found. */
  ruled_out?: number;
  /** Titles the save judges anew: with `search` each is searched, else `library_search` may. */
  searches?: number;
  /** The secrets whose value changed. */
  secrets: SecretName[];
  /** The secrets deleted: the save left nothing naming them. */
  secrets_removed?: SecretName[];
  /**
   * The settings keys whose value in settings.yaml changed: one it already held, or a
   * reset of one it lacks, is left out.
   */
  settings: string[];
  /** With `plan`, those of `searches` never searched. */
  unknown?: number;
  /** `settings` with their values before and after. */
  values?: ChangedValue[];
};

export type ShadowLeaveOutput = {
  /** `2 titles, 1 choice dropped`; null when nothing changed. */
  change: string | null;
  /** Titles queued or Locked. */
  titles: number;
};

export type ShadowPlanOutput = {
  /** Titles that miss something with a shadow choice: active downloads it. */
  missing_titles: number;
  /** Titles that hold a file. */
  titles: number;
  /** By name. */
  unmet: UnmetTitle[];
};

export type SignInHoldClearOutput = {
  /** The error each feed poll and search fails with meanwhile. */
  message: string;
  since: string;
  why: HoldWhy;
};

export type SinkListOutput = {
  sinks: SinkStatus[];
};

export type SystemInfoOutput = {
  /** The state of `server.custom_certificate`, as Settings shows it. */
  certificate: CertificateState;
  /**
   * Git commit this binary was built from, or `unknown` when the build was not given
   * `BOWERBIRD_COMMIT`.
   */
  commit: string;
  /** It runs from Bowerbird's own container image, so a folder on the host needs a mount. */
  container: boolean;
  /** The metadata source films are asked now. */
  films_source: MetadataSourceName;
  /**
   * What keeps Bowerbird from its work until a person fixes it; empty when nothing does.
   * While onboarding is unfinished, only those with a warning behind them.
   */
  hard_errors: HardError[];
  /** This install's random id, sent to a relay with every call and to nothing else. */
  install_id: string;
  /** The mode this process started in; a saved change applies at the restart it causes. */
  mode: Mode;
  /** The user and group ids this process runs as: `1000:1000`. */
  runs_as: string;
  /** What the caller may do: a token's scopes. A person's session has all. */
  scopes: TokenScope[];
  /** The metadata source shows are asked now. */
  shows_source: MetadataSourceName;
  /**
   * RFC 3339, UTC: when this process started. `version`, `commit` and `mode` stay the
   * same over a restart; this does not.
   */
  started_at: string;
  version: string;
};

export type TaskAddOutput = {
  items: TaskAdded[];
};

export type TaskCancelOutput = {
  /** How many. */
  canceled: number;
};

export type TaskListOutput = {
  canceled: number;
  done: number;
  failed: number;
  items: Task[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Null while nothing runs. */
  progress: TaskProgress | null;
  queued: number;
  /** Every running one, also when not on this page. */
  running: Task[];
  /** With `titles`; else empty. */
  titles: TitleTasks[];
  /** Across every page. */
  total: number;
  /** With `waiting`, while a task is queued. */
  waiting: TasksWaiting | null;
};

export type TaskRunOutput = {
  /** Null when it was asked to run before. */
  change: string | null;
  task_id: TaskId;
};

export type TitleCancelOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /** `canceled`; null when it was already, and for a plan. */
  change: string | null;
  /** To tell the person first: a tracker likely counts a download this stops a hit and run. */
  hit_and_run: string[];
  id: WantId;
  /** False until a metadata source matches the title; the parts come with the match. */
  matched: boolean;
  progress: WantProgress;
  scope: Scope;
  /** One word for where it stands, the same in every answer and on every page. */
  state: WantState;
  title: Title;
};

export type TitleCancelDownloadOutput = {
  /** `cancel asked`; null when it was asked already, and for a plan. */
  change: string | null;
  /** To tell the person first: its tracker likely counts this a hit and run. */
  hit_and_run: string | null;
  job: Job;
};

export type TitleClearRefusalsOutput = {
  /**
   * What changed, e.g. `2 refusals forgotten`; null when there was none: nothing is logged
   * or searched.
   */
  change: string | null;
  cleared: number;
  /** The jobs started. */
  jobs: Job[];
  /** Why it searched nothing. */
  not_searched: NotSearched | null;
};

export type TitleCreateOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * For a want it had, what changed as its events say it, e.g. `profile hd → 2160p-compressed
   * · searching`; null when nothing did, and then nothing is logged.
   */
  change: string | null;
  /**
   * The title had this want already: the call widened it and changed only what it named
   * that differed.
   */
  existed: boolean;
  id: WantId;
  /** RFC 3339, UTC: when the worker's match is due, while it is not matched. */
  match_at?: string | null;
  /** False until a metadata source matches the title; the parts come with the match. */
  matched: boolean;
  /** Why no job will search for it, as title_read says. */
  not_searched: NotSearched | null;
  /**
   * With `release_name`: true when that release is taken, false when there was nothing
   * to pick and Bowerbird chooses (Best).
   */
  picked?: boolean | null;
  progress: WantProgress;
  scope: Scope;
  /** One word for where it stands, the same in every answer and on every page. */
  state: WantState;
  title: Title;
};

export type TitleDeleteOutput = {
  /** False for a plan. */
  applied: boolean;
  /**
   * `removed`, with `n files deleted` when it deleted any; for a plan, what saving would
   * log. Null for a title removed already: nothing is logged.
   */
  change: string | null;
  /**
   * Whether removing deletes those files: unless `storage.delete_files_of_removed_titles` is off.
   * Otherwise they stay on disk.
   */
  deletes_files: boolean;
  /** Its files on disk. */
  files: number;
  /** With deleting, its files not on disk; with apply, after a scan looked for them. */
  files_not_found: LibraryPath[];
  /** To tell the person first: a tracker likely counts a download this stops a hit and run. */
  hit_and_run: string[];
  /**
   * Files the guard would not delete, each with why: shared with another title, a
   * symlink, outside its media path. They stay on disk for a person to clear.
   */
  kept: string[];
  title: Title;
};

export type TitleExplainPlacementOutput = {
  /**
   * Where a new title of its kind and tags goes: each media path that takes its kind,
   * top to bottom, then the default.
   */
  by_rules: ByRules;
  /** Null when no media path takes the title. */
  choice: MediaPathChoice | null;
  title: Title;
};

export type TitleListOutput = {
  /**
   * What `total` is with `media_path_id` left out, titles under no media path included;
   * first page only.
   */
  all: number | null;
  items: ListedTitle[];
  /**
   * Every media path in order, with how many titles the filter lists under it with
   * `media_path_id` left out.
   */
  media_paths: MediaPathTitles[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
};

export type TitleListRefusalsOutput = {
  /** Newest first. */
  refusals: Refusal[];
  /** The `client_download_id`s of those still seeding out in the client. */
  seeding: ClientDownloadId[];
};

export type TitleListReleasesOutput = {
  /** With `progress`, the trackers still asked: `releases` holds what the others brought. */
  asking: IndexerId[];
  /** What is held of what was asked for, as one row scored as the rest. Null when nothing is. */
  held_file: RankedRelease | null;
  /**
   * To tell the person before a pick replaces it: its tracker likely counts that a hit and
   * run.
   */
  hit_and_run: string | null;
  /**
   * False when nothing asked for is out yet: no tracker was asked, and there is nothing
   * to pick.
   */
  out: boolean;
  /**
   * One row per release name, best first: the one Best would take, the rest it
   * accepts, then those ruled out.
   */
  releases: ListedRelease[];
  /** The release a running download holds everything asked for with: a pick replaces it. */
  running_release: string | null;
  /** What each search asked, and how many releases it brought or why it failed. */
  terms: SearchTerms[];
  /** Trackers whose search failed: what they have is not listed. */
  unsearched: IndexerId[];
};

export type TitleListTagsOutput = {
  /** By tag, those taken away too, each with where it came from. */
  tags: TitleTag[];
};

export type TitleListWantedOutput = {
  /**
   * Every want whose name contains `name`, whatever `states` keeps: one row per state
   * some want is in, in `state` order.
   */
  by_state: StateCount[];
  items: ListedWant[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** How many of the wants `by_state` counts are open, whatever `states` is. */
  open: number;
  /** Across every page. */
  total: number;
};

export type TitleMoveOutput = {
  /** False for a plan; true once its tasks are queued, or with no file, once `to` is picked. */
  applied: boolean;
  /** The media path its kind and tags pick for it now; null when none takes it. */
  by_rules: MediaPathId | null;
  /** Another filesystem or mount: each file is copied, checked, then deleted from `from`. */
  copies: boolean;
  /** The old folder, absolute, removed once its last file left; null when it has no file. */
  deletes_folder: string | null;
  /** Every file still in the folder at `from` with a UTF-8 name. */
  files: MoveFile[];
  /**
   * The title's folder, the same name in both. Null when it has no file: nothing moves, and
   * its next file goes to `to`.
   */
  folder: LibraryPath | null;
  /** `to`'s free space; null when it could not be read. */
  free_bytes: number | null;
  /** Where its files are, or with none, where its next would go. */
  from: MediaPathId;
  /** What a copy needs at `to`; 0 for a rename. */
  needs_bytes: number;
  /**
   * The media paths it may move to, in config's order; `from` and those only for the other
   * kind are left out.
   */
  offered: MediaPathId[];
  /** Empty when it may move. */
  refused: MoveRefusal[];
  /** One task per file; empty for a plan. */
  task_ids: TaskId[];
  title: Title;
  to: MediaPathId;
};

export type TitleReadOutput = {
  /** Bytes of its files on disk, a multi-episode file once. */
  bytes: number;
  /** What of it is marked for cleanup, approved or kept. */
  cleanup?: CleanupState[];
  /** Its running downloads, one each, by the first episode each covers. */
  downloads: DownloadProgress[];
  /** Its open `file_gone` warnings: the parts whose file went, until someone answers. */
  file_gone: Warning[];
  /**
   * Its open `file_incomplete` warnings: the parts whose file never finished, until a
   * new one is placed.
   */
  file_incomplete?: Warning[];
  /** The file lists read of its releases' torrents, when asked for. */
  file_lists?: ReleaseFiles[];
  /** Its open `file_longer` warnings: the films that run half again their listed time. */
  file_longer?: Warning[];
  /**
   * `search_again`: what it wants had to wait for a download to finish or for its media path
   * to be loaded. The schedule of that name searches for it once it can be.
   */
  flags?: TitleFlag[];
  /**
   * In the library: at least one of its files is on disk. A title wanted with nothing
   * held yet is only a want.
   */
  held: boolean;
  /** Its running jobs, last changed first, an upgrade's among them. */
  jobs: Job[];
  /**
   * While `want_state` is `not_matched`, what its last look-up came to; null while the first
   * is under way.
   */
  look_up: AttemptOutcome | null;
  /** Live media files of the parts served, by part. */
  media_files: TitleFile[];
  /**
   * How many of its files a refused scan found missing from their path, until a scan
   * finds them moved or marks them gone.
   */
  not_found: number;
  /** A show's other episode orders, each episode by its `tvdb_id`. */
  orders?: EpisodeOrder[];
  /** Of `parts_out`, the ones `available`. */
  parts_available: number;
  /** Parts `missing`, and those a running job holds with a shadow choice. */
  parts_missing: number;
  /**
   * Parts out and not `skipped`, whether a want covers them or they are already in the
   * library.
   */
  parts_out: number;
  /**
   * What held parts count against, on the card and by [`PartCounts::complete`]: the parts
   * [`counted_out`]. Every episode out, `skipped` ones too, and a special only once wanted
   * or held; a show's seasons add up to its title's.
   */
  parts_out_all: number;
  /** Parts `processing`: fetched, their files being put in place. */
  parts_processing: number;
  /** Parts not out yet and not `skipped`; not in `parts_out`. */
  parts_unreleased: number;
  /**
   * The lowest resolution of its files on disk; null when one of them has none read,
   * or none is on disk.
   */
  resolution: Resolution | null;
  /**
   * Its seasons, newest last: every one, or those asked for. A film's one has no season
   * and always its part.
   */
  seasons: TitleSeason[];
  /**
   * Another media path whose tags it has: a move to offer. Null when its
   * files are there, or where a person put them.
   */
  suggested_media_path_id: MediaPathId | null;
  title: Title;
  /** `cut_short`, `empty` or `unreadable` when one of its files on disk is: not whole. */
  unchecked: Unchecked | null;
  /** Each served part a running job upgrades, with that job: `upgrading`'s rule, per part. */
  upgrades: PartUpgrade[];
  /** A running job holds one of its `available` parts: an upgrade. */
  upgrading: boolean;
  /**
   * Its want, done and canceled too: its scope, progress, and in `missed` why the last search
   * of a missing film or episode took nothing.
   */
  want: WantDetail | null;
  /** Its want's `state`, by [`WantState::of_title`]. */
  want_state: WantState | null;
  /**
   * What a player last said was watched of it; null when never watched, or no player
   * syncs watch data.
   */
  watched: WatchData | null;
};

export type TitleRefreshOutput = {
  /** The title asked for; empty without `title_id`. */
  refreshed: RefreshedTitle[];
  /** Without `title_id`: the shows queued, one `title.refresh` task each. */
  refreshing: number;
};

export type TitleSearchOutput = {
  /** The jobs started; none for a plan. */
  jobs: Job[];
  /** Why it searched nothing, or for a plan would: no job started. */
  not_searched: NotSearched | null;
  /** The parts searched, or for a plan those it would search. */
  part_ids: PartId[];
};

export type TitleSetPickOutput = {
  /** The job that takes it; none when `not_searched` says why. */
  jobs: Job[];
  /** Why it took nothing. */
  not_searched: NotSearched | null;
  /** The parts it takes. */
  part_ids: PartId[];
  /** The episodes the pick widened the title's want by, in order. */
  widened: PartNumber[];
};

export type TitleSetProfileOutput = {
  /**
   * What its events say, e.g. `profile none → hd ·
   * not searched: no tracker`; null when the call changed nothing.
   */
  change: string | null;
  /**
   * The jobs a new profile judged again or started, for missing parts and held files, as
   * they stand after.
   */
  jobs: Job[];
  /** Why a new profile searched nothing; null when it searched or the profile stayed. */
  not_searched: NotSearched | null;
  /** It started a search. A job only judged again is not one. */
  searching: boolean;
  title: Title;
  /** The want a profile gave a title that had none, over the parts it holds. */
  want_added: WantId | null;
};

export type TitleUpdateOutput = {
  /** False for a plan. */
  applied: boolean;
  canceled: CanceledDownload[];
  /** What changed, in words; null for a plan, and when nothing did. */
  change: string | null;
  deleted: SeasonDeletion[];
  /** The jobs started; empty for a plan. */
  jobs: Job[];
  /** Files of `seasons_deleted` that stay, each with why. */
  kept: string[];
  /** A plan's; null once saved, when `title_read` says it. */
  looks: SaveLooks | null;
  move: SaveMove | null;
  /** Whether new episodes are wanted once saved; null when that stays. */
  new_episodes: boolean | null;
  /** Once saved: why what it asked for was not searched. */
  not_searched: NotSearched | null;
  /** A plan's: any one refuses the whole save. */
  refused: SaveRefusal[];
  /** The releases taken. */
  release_names: string[];
  /**
   * Running downloads the new profile rules out. Each goes on until another release that
   * fits is found, then leaves the client with its data.
   */
  ruled_out: CanceledDownload[];
  /** Null when nothing is searched for. */
  search: SaveSearch | null;
  /** Another media path whose tags it has once saved: a move to offer. Null when the save changes no tag or moves it. */
  suggested_media_path_id: MediaPathId | null;
  /**
   * As saved, or for a plan as it would be. A new match can join it into the title that is
   * that entry already: `id` is then that one's.
   */
  title: Title;
};

export type TokenAddOutput = {
  token: Token;
  /**
   * The token to send as `Authorization: Bearer`. Answered this once; Bowerbird keeps no
   * copy.
   */
  value: string;
};

export type TokenListOutput = {
  /** The MCP address an agent connects to; none without `server.public_url`. */
  mcp_url: string | null;
  tokens: Token[];
};

export type TokenRemoveOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * RFC 3339, UTC. MCP login runs again after it. None for one that lasts until it is
   * removed.
   */
  expires_at: string | null;
  id: TokenId;
  /** The agent's name, from its client metadata; as typed for one a person made. */
  name: string;
  /** What it may do. */
  scopes: TokenScope[];
  /** The user it signs in as, who allowed it. */
  user: Email;
};

export type TokenSetOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * The scopes that changed, e.g. `delete on · request off`; null when the token already
   * had these: nothing is logged.
   */
  change: string | null;
  /**
   * RFC 3339, UTC. MCP login runs again after it. None for one that lasts until it is
   * removed.
   */
  expires_at: string | null;
  id: TokenId;
  /** The agent's name, from its client metadata; as typed for one a person made. */
  name: string;
  /** What it may do. */
  scopes: TokenScope[];
  /** The user it signs in as, who allowed it. */
  user: Email;
};

export type TrackerListOutput = {
  /** The sites switched on in the connected Prowlarr that are no trackers, and why. */
  left_out: SiteNotUsed[];
  trackers: ListedTracker[];
};

export type UserAddOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /** What the UI calls them. Unset until they choose one at their first sign-in. */
  display_name: string | null;
  email: Email;
  id: UserId;
  /** Whether the user can sign in with a password. */
  password: boolean;
};

export type UserListOutput = {
  users: User[];
};

export type UserRemoveOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /** What the UI calls them. Unset until they choose one at their first sign-in. */
  display_name: string | null;
  email: Email;
  id: UserId;
  /** Whether the user can sign in with a password. */
  password: boolean;
};

export type UserSetOutput = {
  /** RFC 3339, UTC. */
  added_at: string;
  /**
   * What changed, e.g. `display name Ann → Anna · password`; null when the user already
   * was as asked: nothing is logged.
   */
  change: string | null;
  /** What the UI calls them. Unset until they choose one at their first sign-in. */
  display_name: string | null;
  email: Email;
  id: UserId;
  /** Whether the user can sign in with a password. */
  password: boolean;
};

export type WarningAnswerOutput = {
  /** `want`: the jobs started for its parts. */
  jobs: Job[];
  /** `want` that searched nothing: why. */
  not_searched: NotSearched | null;
  /**
   * `remove` on a `file_gone` took the title out of the library; false when other files of
   * it on disk kept it there.
   */
  title_removed: boolean;
  /**
   * The want the answer left its parts under: `want` on a `file_gone` (a new want, or the
   * title's one widened), `keep` on a `still_wanted`. Null otherwise.
   */
  want_id: WantId | null;
  /** As it was before the answer closed it. */
  warning: Warning;
};

export type WarningDismissOutput = {
  /** `3 dismissed` or `1 restored`; null when none changed: nothing is logged. */
  change: string | null;
  /** Those that changed. */
  warnings: Warning[];
};

export type WarningGetOutput = {
  /** What `warning_answer` takes for this kind. */
  answers: WarningAnswer[];
  /**
   * What a `scan_refused` or a `file_incomplete` found, where the kind says too little;
   * `reason` holds its words.
   */
  cause?: WarningCause | null;
  /** Where the download client stands, for a `client_unavailable`. */
  client?: ClientState | null;
  /** Left out of the warnings count, still open; raising it again clears this. */
  dismissed?: Dismissal | null;
  id: WarningId;
  /** The tracker an `indexer_failing` or `tracker_unavailable` is about. */
  indexer_id?: IndexerId | null;
  /** The config item an `update_conflict` or `item_off` is about. */
  item?: WarningItem | null;
  /** A `not_merged`'s reason constant; `reason` holds its words. */
  kept_apart?: KeptApart | null;
  kind: WarningKind;
  /** The media path a `scan_refused`, `read_only`, `save_path_overlap` or `media_path_full` is about. */
  media_path_id?: MediaPathId | null;
  /**
   * The whole warning in one phrase of values, for agents and logs; pages show the
   * fields. Never an instruction.
   */
  message: string;
  /** The metadata source a `metadata_unavailable` is about. */
  metadata_source?: MetadataSourceName | null;
  /** And as this Bowerbird ships it. */
  ours?: unknown;
  /** The parts it is about; empty for the whole title. */
  parts: Part[];
  /**
   * The files it is about, relative to their media path: a `file_gone`'s gone ones, a
   * `videos_beside`'s other videos, a `file_incomplete`'s file, in its download when
   * `release_name` is set, a `file_longer`'s file, a `not_imported`'s films and shows, a
   * `parts_unlisted`'s files on disk now.
   */
  paths: string[];
  /** RFC 3339, UTC. */
  raised_at: string;
  /**
   * Why, for a `scan_refused`, `metadata_unavailable`, `indexer_failing`,
   * `tracker_unavailable`, `client_unavailable` or `not_merged`; a `file_incomplete`'s
   * or `file_longer`'s expected and found; a `no_match`'s ids tried; a `media_path_full`'s file;
   * an `update_conflict`'s release and its note; what an `item_off` fails.
   */
  reason: string | null;
  /** The release a `file_incomplete` refused; absent for a file a scan found. */
  release_id?: ReleaseId | null;
  release_name?: string | null;
  /**
   * The title it asks about; absent for a warning about a media path, a metadata source, an
   * indexer or the download client.
   */
  title?: Title | null;
  /**
   * A `file_gone`'s or `file_incomplete`'s title's open want: answering `want` on a
   * `file_gone` puts the gone parts back under it instead of adding one.
   */
  title_want: Want | null;
  /**
   * The titles a `no_media_path` holds back; the other title
   * a `not_merged` names.
   */
  titles?: Title[];
  /** The want it asks about, if any; answering may change it. */
  want_id: WantId | null;
  /** The Bowerbird a `newer_file` is from, where that is known. */
  written_by?: string | null;
  /** An `update_conflict`'s field as your file has it; null where it is not set. */
  yours?: unknown;
};

export type WarningListOutput = {
  items: WarningDetail[];
  /** The `offset` of the next page; null on the last. */
  next_offset: number | null;
  /** Across every page. */
  total: number;
};

export type WebhookKeyGetOutput = {
  jwk: Jwk;
  /** Its RFC 7638 thumbprint. Each signature names it. */
  kid: string;
  pem: string;
};

export type WebhookKeyRotateOutput = {
  jwk: Jwk;
  /** Its RFC 7638 thumbprint. Each signature names it. */
  kid: string;
  pem: string;
};

export type AdapterCheckInput = {
  /**
   * An unsaved adapter, header and `source`. With `id`, it runs on that adapter's
   * fixtures.
   */
  adapter?: AdapterInput | null;
  /** A saved adapter. */
  id?: AdapterId | null;
  /**
   * Site requests to build and check, sending none: at the adapter's `url`, each variable at
   * its default or example.
   */
  requests?: RequestAsked[];
  /**
   * More site responses to run it on: entries of `indexer_response`, or fixtures.
   * Each should yield as a fixture with no `expect`.
   */
  responses?: RecordedResponse[];
};

export type AdapterContractInput = {
  /**
   * Answer this adapter instead of the contract: its config item, fixtures, check and
   * trackers.
   */
  adapter?: AdapterId | null;
  /** Answer this one of the contract's `shipped` instead. */
  shipped?: AdapterId | null;
  /** Answer only `text`: the contract, or `adapter`, as one Markdown document. */
  text?: boolean;
};

export type AdapterFixtureKeepInput = {
  adapter: AdapterId;
  expect?: FixtureExpect | null;
  /** Where the response comes from. */
  from: FixtureSource;
  /** Keeping a name again replaces that fixture. */
  name: FixtureName;
};

export type AdapterFixtureListInput = {
  adapter: AdapterId;
};

export type AdapterFixtureRemoveInput = {
  adapter: AdapterId;
  /** As `adapter_fixture_list` names it. */
  name: FixtureName;
};

export type AdapterListInput = Record<string, never>;

export type AutomationCheckInput = {
  draft: AutomationInput;
  /** Titles to test too. */
  title_ids?: TitleId[];
};

export type AutomationListInput = Record<string, never>;

export type CacheClearInput = {
  /** As `cache_stats` names it. Omit for every cache. */
  name?: string | null;
};

export type CacheStatsInput = Record<string, never>;

export type CleanupApproveInput = {
  /** The row's; none for a film or a whole show. */
  season?: number | null;
  /** From cleanup_list. */
  title_id: TitleId;
};

export type CleanupListInput = {
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
};

export type CompareListInput = {
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
  /**
   * `differed`: only rows with that outcome. `matched`: only those of films and shows with no
   * differed row.
   */
  outcome?: CompareOutcome | null;
  /** UTC, like `2026-12-07T00:00:00Z`. Default: 7 days ago. */
  since?: string | null;
};

export type CompareTestInput = Record<string, never>;

export type ConfigListInput = {
  /** Omit for every kind. */
  kind?: string | null;
};

export type ConfigSchemaInput = {
  /** Omit for every kind. */
  kind?: string | null;
};

export type DownloadFolderListInput = Record<string, never>;

export type DownloadListInput = {
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
};

export type EventListInput = {
  /** Only events logged after this one, oldest first. */
  after?: EventId | null;
  /**
   * Only events logged before this one. To page back, pass the last event of a page:
   * unlike `offset`, new events do not shift it.
   */
  before?: EventId | null;
  /** The page's size. */
  limit?: number;
  /** Only events with one of these names, e.g. `["title.requested"]`. */
  names?: string[];
  /** The previous page's `next_offset`. */
  offset?: number;
  /** From the oldest event kept. */
  oldest_first?: boolean;
  /** Only events about this title: its wants, jobs, warnings, tags and changes. */
  title_id?: TitleId | null;
};

export type FeedListInput = Record<string, never>;

export type FeedbackAddInput = {
  /** The feature or tool. */
  about?: string | null;
  /** What was being done. */
  doing?: string | null;
  /** What should have happened. */
  expected?: string | null;
  /** Anything else. */
  feedback?: string | null;
  /** What went wrong. */
  happened?: string | null;
  /** Films or shows. */
  kind?: Kind | null;
};

export type FeedbackListInput = {
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
};

export type FolderListInput = {
  /** Name the files in it too, to pick one. */
  files?: boolean;
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** As Bowerbird sees it; `/` is the top. */
  path: string;
};

export type ImportCheckInput = {
  /** Only keep the folders and profiles named and bring in the lists named. */
  keep_only?: boolean;
  /** The profile of an item whose own is none or not here. Default: 2160p-compressed. */
  profile_id?: ProfileId | null;
  /** Settings > General > API Key. */
  radarr_api_key?: ApiKey | null;
  /** The lists import_run brings in, by name; with no address, the saved Radarr's. */
  radarr_lists?: string[];
  /**
   * Radarr's quality profile, by name, to the profile its films take. Kept: one not named
   * takes the last given, else what its name says.
   */
  radarr_profiles?: Record<string, ProfileId>;
  /**
   * Radarr's root folder to the media path that is the same folder here. Kept: one not named
   * takes the last given, else the media path at its own path.
   */
  radarr_root_folders?: Record<string, MediaPathId>;
  /** E.g. `http://radarr:7878`. */
  radarr_url?: string | null;
  /** Settings > General > API Key. */
  sonarr_api_key?: ApiKey | null;
  /** The same list in both becomes one. */
  sonarr_lists?: string[];
  /** As `radarr_profiles`. */
  sonarr_profiles?: Record<string, ProfileId>;
  /** As `radarr_root_folders`. */
  sonarr_root_folders?: Record<string, MediaPathId>;
  /** E.g. `http://sonarr:8989`. */
  sonarr_url?: string | null;
};

export type ImportFolderCheckInput = {
  /** One of import_get's `unseen`. */
  folder: string;
  /** The folder here that may be the same. */
  path: string;
  source: ImportSource;
};

export type ImportGetInput = {
  /** Unsaved, counted as saved. */
  trackers?: unknown[];
};

export type ImportRescanInput = {
  /** Those to answer; one not named is looked for again as it is. */
  folders?: FolderAnswer[];
};

export type ImportRunInput = {
  /** Only keep the folders and profiles named and bring in the lists named. */
  keep_only?: boolean;
  /** The profile of an item whose own is none or not here. Default: 2160p-compressed. */
  profile_id?: ProfileId | null;
  /** Settings > General > API Key. */
  radarr_api_key?: ApiKey | null;
  /** The lists import_run brings in, by name; with no address, the saved Radarr's. */
  radarr_lists?: string[];
  /**
   * Radarr's quality profile, by name, to the profile its films take. Kept: one not named
   * takes the last given, else what its name says.
   */
  radarr_profiles?: Record<string, ProfileId>;
  /**
   * Radarr's root folder to the media path that is the same folder here. Kept: one not named
   * takes the last given, else the media path at its own path.
   */
  radarr_root_folders?: Record<string, MediaPathId>;
  /** E.g. `http://radarr:7878`. */
  radarr_url?: string | null;
  /** Settings > General > API Key. */
  sonarr_api_key?: ApiKey | null;
  /** The same list in both becomes one. */
  sonarr_lists?: string[];
  /** As `radarr_profiles`. */
  sonarr_profiles?: Record<string, ProfileId>;
  /** As `radarr_root_folders`. */
  sonarr_root_folders?: Record<string, MediaPathId>;
  /** E.g. `http://sonarr:8989`. */
  sonarr_url?: string | null;
};

export type IndexerResponseInput = {
  /** Only this answer, 0 the newest. */
  index?: number | null;
  indexer_id: IndexerId;
  /** At most this many characters of each body; 0 for the status and headers alone. */
  length?: number | null;
  /** Leave out this many characters at the start of each body. */
  offset?: number;
};

export type IndexerTestInput = {
  /** Unsaved: the header and `source`. */
  adapter?: AdapterInput | null;
  /**
   * Hands the adapter no categories, not those of the query's kind: finds where a
   * site files a title its kind's search misses.
   */
  every_category?: boolean;
  /** Read the first feed page instead of searching. */
  feed?: boolean;
  /** Saved, or the unsaved `tracker`. */
  indexer_id: IndexerId;
  /**
   * Get this page instead, a path below the tracker's `url` (`""` the front page), for
   * indexer_response to show. Nothing parses it. A `tracker` whose `adapter` does not exist
   * is asked as a stranger.
   */
  look?: string | null;
  /** What a live search looks for. */
  query?: SearchQuery | null;
  /** For this call alone, by the secret's name in `tracker`. */
  secrets?: Record<string, GivenSecret>;
  /** Unsaved, for `indexer_id`. */
  tracker?: Tracker | null;
};

export type InstallRotateInput = Record<string, never>;

export type JellyfinTestInput = Record<string, never>;

export type JobGetInput = {
  job_id: JobId;
};

export type JobListInput = {
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Only jobs in this state. */
  state?: JobState | null;
  title_id?: TitleId | null;
  want_id?: WantId | null;
};

export type LibraryAdoptInput = {
  /** The episode a file holds. Default: what its name says. */
  episode?: PartNumber | null;
  /** The title with these ids is the one, whatever its name. */
  ids?: ExternalIdsInput;
  kind: Kind;
  media_path_id: MediaPathId;
  /** The film's or show's name. */
  name: string;
  /** Whether seasons announced later are wanted. Default: true for a show. */
  new_episodes?: boolean | null;
  /**
   * A video file, or the folder of a `not_imported` show, relative to the media path as
   * library_unmatched lists it.
   */
  path: LibraryPath;
  /** What it is looked for and upgraded with. A title already asked for keeps its own. */
  profile_id: ProfileId;
  /**
   * Seasons of a show to want whole, 0 the specials. Default: each one with a file here. They
   * join those of the show's other folders imported before; a want a person set keeps its own.
   */
  seasons?: number[] | null;
  /** Required for a film. */
  year?: number | null;
};

export type LibraryIgnoreInput = {
  media_path_id: MediaPathId;
  /** Relative to the media path; a folder covers everything in it. */
  path: LibraryPath;
  /** Take back a path ignored before, as library_unmatched's `ignored` lists it. */
  undo?: boolean;
};

export type LibraryScanInput = {
  /** Mark a media path's files gone when none of them is there. Check it is mounted first. */
  confirm_gone?: boolean;
  /** Default: every media path. */
  media_path_id?: MediaPathId | null;
  /** Only one no scan has ended in yet; none is no error. */
  unscanned?: boolean;
};

export type LibrarySearchInput = {
  /** `apply` downloads, for a person only; `dismiss` drops the offer. */
  action: LibrarySearchAction;
};

export type LibrarySearchGetInput = {
  /** Answer `found` and `not_searched` too. */
  rows?: boolean;
};

export type LibraryUnmatchedInput = {
  /** The page's size. */
  limit?: number;
  /** Only this media path's. */
  media_path_id?: MediaPathId | null;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Default: every reason that waits on a person, so not `removed`. */
  reasons?: Unmatchable[];
  /** Read each film's running time off its file. */
  running?: boolean;
  /** Only this path and those inside it. */
  under?: LibraryPath | null;
};

export type ListPreviewInput = {
  list: List;
  list_id: ListId;
  /** By the secret's name in `list`; never saved. */
  secrets?: Record<string, string>;
};

export type ListTestInput = Record<string, never>;

export type MatchAttemptListInput = {
  /** The page's size. */
  limit?: number;
  /** Only titles with a file on disk whose name fits several titles. */
  needs_pick?: boolean;
  /**
   * Only titles with a file on disk that the metadata source found nothing for, not
   * those it failed to answer for.
   */
  not_found?: boolean;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Only this title's attempt. */
  title_id?: TitleId | null;
};

export type MediaPathCheckInput = {
  /** The media path's own `download_folder`. */
  download_folder?: string | null;
  /** `path` is a `download_folder`. */
  downloads?: boolean;
  /** The media path being moved to `path`. */
  media_path_id?: MediaPathId | null;
  /** Every media path as an edit not saved yet has it. Absent: those saved. */
  media_paths?: EditedMediaPath[] | null;
  /** As Bowerbird sees it. */
  path: string;
};

export type MediaPathListInput = Record<string, never>;

export type MetadataLookupInput = {
  /** The same three ids as one object; one also given on its own wins. */
  ids?: ExternalIdsInput;
  /** With the `tt` prefix. */
  imdb_id?: string | null;
  kind: Kind;
  /** title_create's `tags`: answers as if it had them. */
  tags?: Tag[];
  /** title_create's `tags_removed`: answers as if it had none of them. */
  tags_removed?: Tag[];
  /** From metadata_search. */
  tmdb_id?: number | null;
  /** TheTVDB's. */
  tvdb_id?: number | null;
};

export type MetadataSearchInput = {
  /** Default: both, ranked together. */
  kind?: Kind | null;
  /**
   * Ask only what Bowerbird already knows, at once: its titles and the source's
   * answers to recent searches.
   */
  local?: boolean;
  /**
   * All or part of it. Or one id, answered with that title alone: `tt…`, `tmdb:…` (a
   * film), `tvdb:…`, or an IMDb, TMDB or TheTVDB link.
   */
  name: string;
  /**
   * Look up the running time of each film in the first 8 results that lacks one: one
   * lookup each.
   */
  running?: boolean;
  /** Narrows the matches. */
  year?: number | null;
};

export type NewWantProfileSetInput = {
  profile_id: ProfileId;
};

export type OnboardingGetInput = Record<string, never>;

export type OnboardingSkipInput = {
  /** Only record that this step was gone on from; onboarding goes on. */
  step?: OnboardingStep | null;
};

export type PlexTestInput = Record<string, never>;

export type ProfileCheckInput = {
  /** Its adapter's `added_dub`. */
  added_dub?: Language | null;
  /** The release's whole size. */
  bytes?: number | null;
  /** The language its tracker's category states, beside those the name states. */
  category_language?: Language | null;
  /** An unsaved profile. */
  draft?: ProfileInput | null;
  /** How to read `release_name`; `film` when absent. */
  kind?: Kind | null;
  /** The film's or show's own languages. */
  own_languages?: Language[] | null;
  /** How many films or episodes the release holds; 1 when absent. */
  part_count?: number | null;
  /** One `profile_list` lists. Give this or `draft`. */
  profile_id?: ProfileId | null;
  /**
   * Shaped as the answer's `quality`; `release_name` is then ignored. Its `size` is
   * per part.
   */
  quality?: Record<string, unknown> | null;
  /** A release or file name. Give this or `quality`. */
  release_name?: string | null;
  /**
   * The running time of all it holds, like `2h10m`. Absent: `2h` a film, `45m` an
   * episode.
   */
  running?: Span | null;
  /** Instead of `kind` and `own_languages`. */
  title_id?: TitleId | null;
};

export type ProfileListInput = Record<string, never>;

export type ProwlarrTestInput = {
  /** For `url`. */
  api_key?: string | null;
  /** Of `trackers`. */
  secrets?: Record<string, string>;
  /** Unsaved, counted as saved. */
  trackers?: unknown[];
  /** In place of the stored one. */
  url?: string | null;
};

export type RelayAboutInput = Record<string, never>;

export type ReleaseExplainInput = {
  /** When no `title_id`; `film` when absent. */
  kind?: Kind | null;
  /** When no `title_id`. */
  name?: string | null;
  /** The size of `on_disk_name`. */
  on_disk?: Size | null;
  /**
   * Without `title_id`, the name of a file on disk, e.g. `Alien (1979)
   * [WEBDL-720p].mkv`.
   */
  on_disk_name?: string | null;
  /**
   * When no `title_id`, e.g. `[korean]`: a release in one is `original`, not a dub. Absent: a
   * stated language is judged against none.
   */
  own_languages?: Language[];
  /** One `profile_list` lists, such as `2160p-compressed`. */
  profile_id: ProfileId;
  /** Size and seeders are optional. */
  releases: ReleaseInput[];
  /**
   * Without `title_id`, the running time of the film or of one episode, like
   * `2h10m`. Absent: `2h` a film, `45m` an episode.
   */
  running?: Span | null;
  /** Instead of `name`, `year`, `kind` and `own_languages`. */
  title_id?: TitleId | null;
  /** When no `title_id`: a release name must match it. */
  year?: number | null;
};

export type ReleaseParseInput = {
  /**
   * `film` when absent. `show` reads seasons, numbers, absolute numbers and air
   * dates.
   */
  kind?: Kind | null;
  /** A release or file name, not a path. */
  release_name: string;
};

export type ReleaseRankInput = {
  /** As settings_get describes them; a key left out reads as saved. */
  engine?: Record<string, unknown>;
  /** Whole, as config_schema describes them. */
  profiles?: Record<string, unknown>;
  /** As `engine`. */
  scoring?: Record<string, unknown>;
  /**
   * Search every tracker as title_list_releases does, unless the title has a search under
   * 12 hours old. Starts no job.
   */
  search?: boolean;
  title_id: TitleId;
  /** Points to try, by tracker. */
  trackers?: Record<string, TrackerPoints>;
};

export type ScheduleListInput = Record<string, never>;

export type ScheduleRunInput = {
  /** Its name, e.g. `library_scan`, or its id. */
  schedule_id: ScheduleRef;
};

export type ScheduleSetInput = {
  /** Off, only schedule_run runs it. */
  enabled?: boolean | null;
  /** Its name, e.g. `library_scan`, or its id. */
  schedule_id: ScheduleRef;
  /** `1m` to `365d`, like `6h`. */
  when?: Span | null;
};

export type SecretListInput = Record<string, never>;

export type SecretRemoveInput = {
  /** As secret_list names it. */
  name: SecretName;
};

export type SettingsGetInput = Record<string, never>;

export type SettingsSaveInput = {
  /** Config items to create, replace or delete. */
  config?: Change[];
  /** Check only: answers `errors`, or what the save would change, delete and start. */
  plan?: boolean;
  /** Dotted keys to return to their default. */
  reset?: string[];
  /** Start what the plan counts, its searches and replacements: only a person may. */
  search?: boolean;
  /**
   * By name, e.g. `tracker.alpha.api_key`. Trailing line endings are dropped; never shown
   * again. Bowerbird's own are never set. `{"prowlarr": 4}`, only for a person: the key of
   * site 4 in Prowlarr.
   */
  secrets?: Record<string, GivenSecret>;
  /**
   * Ask the download client with these values and answer `client`. Implies `plan`: nothing
   * is saved.
   */
  test_client?: boolean;
  /**
   * Dotted key to its new value, e.g. `{"pruning.keep_jobs": "30d"}`. A secret's
   * field takes its name. A key no field names is refused.
   */
  values?: Record<string, unknown>;
  /**
   * Dotted key of `values` or `reset` to its value as you read it, before your edits. One
   * changed since is refused. Without it, the save replaces what is there.
   */
  was?: Record<string, unknown>;
};

export type ShadowLeaveInput = {
  upgrades: LeaveUpgrades;
};

export type ShadowPlanInput = {
  /** Only this title. */
  title_id?: TitleId | null;
};

export type SignInHoldClearInput = {
  indexer_id: IndexerId;
};

export type SinkListInput = Record<string, never>;

export type SystemInfoInput = Record<string, never>;

export type TaskAddInput = {
  /** Run in this order. */
  changes: AddedChange[];
  /** Say what each change would do, queue nothing. */
  plan?: boolean;
  /** Start the searches the plan counts: only a person may. */
  search?: boolean;
};

export type TaskCancelInput = {
  /** Every queued one but `background` ones. */
  all?: boolean;
  task_id?: TaskId | null;
};

export type TaskListInput = {
  /** Only the ended ones, last ended first. */
  ended?: boolean;
  /** Only those running and just ended, as `progress` counts. */
  in_progress?: boolean;
  /** The page's size. */
  limit?: number;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Also each title's counts. */
  titles?: boolean;
  /** Only the queued ones, first to start first, and `waiting`. */
  waiting?: boolean;
  /** Leave out the `background` ones. */
  without_background?: boolean;
};

export type TaskRunInput = {
  task_id: TaskId;
};

export type TitleCancelInput = {
  /** Say what canceling would do, change nothing. */
  plan?: boolean;
  title_id: TitleId;
};

export type TitleCancelDownloadInput = {
  /** A cross-seed's `client_download_id`: cancel it alone. */
  cross_seed?: string | null;
  /** As download_list gives it. */
  job_id: JobId;
  /** Say what canceling would do, change nothing. */
  plan?: boolean;
};

export type TitleClearRefusalsInput = {
  /** As title_list_refusals gives them. Default: every one of the title. */
  refusal_ids?: RefusalId[];
  title_id: TitleId;
};

export type TitleCreateInput = {
  /**
   * When known: indexers search by them. A film already stored with the same id is reused
   * whatever its name.
   */
  ids?: ExternalIdsInput;
  kind: Kind;
  /**
   * Usually one of metadata_lookup's `media_paths`. Default: the first with a placement
   * rule the title matches. Files already in a media path stay there.
   */
  media_path_id?: MediaPathId | null;
  /** As you would search for it, e.g. "Dune". */
  name: string;
  /** Default: the caller's new want profile; a want keeps its own. */
  profile_id?: ProfileId | null;
  /**
   * The release to take, by its name in title_list_releases. Needs `ids`. Taken even when the
   * profile rules it out, and its file is kept as your choice. Absent: Best.
   */
  release_name?: string | null;
  /**
   * Which parts to get. Default: all, and parts announced later too; a title's want
   * keeps its own unless canceled. A film takes only "all". One that asks for
   * nothing is refused.
   */
  scope?: ScopeInput | null;
  /**
   * Tags to add, each refused over 40 characters. A show tagged `daily` is searched by
   * air date, one tagged `anime` by its absolute number too.
   */
  tags?: Tag[];
  /** Tags to take off, those automations add too: its match does not bring them back. */
  tags_removed?: Tag[];
  /** Tells remakes apart. */
  year?: number | null;
};

export type TitleDeleteInput = {
  /** The plan's, required to apply: refused when deleting changed since. */
  deletes_files?: boolean | null;
  /** Say what removing would do, change nothing. */
  plan?: boolean;
  title_id: TitleId;
};

export type TitleExplainPlacementInput = {
  title_id: TitleId;
};

export type TitleListInput = {
  /** Only titles with a file on disk below this resolution, or of unknown resolution. */
  below_resolution?: Resolution | null;
  /**
   * true: only titles holding every part of `parts_out_all`, wanted or not; false:
   * only those holding fewer.
   */
  complete?: boolean | null;
  /** false: `media_paths` and `all` count nothing. */
  counts?: boolean;
  /** true: only titles with a file on disk; false: only those with none; null: both. */
  held?: boolean | null;
  /** Default: both. */
  kinds?: Kind[];
  /** The page's size. */
  limit?: number;
  /** true: only locked titles. */
  locked?: boolean;
  /** One with no year is left out. */
  max_year?: number | null;
  /** Only titles whose files go to this media path, as title_explain_placement says. */
  media_path_id?: MediaPathId | null;
  /** One with no rating is left out. */
  min_rating?: number | null;
  /**
   * Only titles whose every file on disk is at least this resolution; unknown is
   * below every one.
   */
  min_resolution?: Resolution | null;
  /** One with no year is left out. */
  min_year?: number | null;
  /** Only titles whose name contains this, case and punctuation aside. */
  name?: string | null;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Only titles upgraded with this profile. */
  profile_id?: ProfileId | null;
  /** true: only titles with a file on disk of unknown resolution. */
  resolution_unknown?: boolean;
  /** Orders the whole list before paging. */
  sort?: TitleSort;
  /** Only titles with every one of these. */
  tags?: Tag[];
  /** true: only titles never `watched`. */
  unwatched?: boolean;
  /** true: only titles whose want has a `wants_better_reason`. */
  wants_better?: boolean;
  /** true: only titles with an open warning, dismissed or not. */
  warned?: boolean;
};

export type TitleListRefusalsInput = {
  title_id: TitleId;
};

export type TitleListReleasesInput = {
  /** One episode of `season`. */
  episode?: number | null;
  /**
   * Ask again after that nudge: the answers as they stand. Any other ask searches the
   * trackers whose search failed once more.
   */
  follow?: boolean;
  ids?: ExternalIdsInput;
  /** For one not added. */
  kind?: Kind | null;
  /** The profile it would be added with. */
  profile_id?: ProfileId | null;
  /**
   * Answer at once and search on: a `release_list` nudge tells to ask again while `asking`
   * names a tracker.
   */
  progress?: boolean;
  /** Required for a show: it is listed one season, or one episode, at a time. */
  season?: number | null;
  /** For one not added. `daily` searches by air date. */
  tags?: Tag[];
  /** For one not added: what automations would add, taken off. */
  tags_removed?: Tag[];
  /** A title in the library, with or without a want. */
  title_id?: TitleId | null;
};

export type TitleListTagsInput = {
  title_id: TitleId;
};

export type TitleListWantedInput = {
  /** The page's size. */
  limit?: number;
  /** Only wants with a film or episode out and missing, whatever their state says first. */
  missing?: boolean;
  /** Only wants whose title's name contains this, case and punctuation aside. */
  name?: string | null;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Orders the whole list before paging; ties go by `state`. */
  sort?: WantSort;
  /** Default: the open ones, neither fulfilled (`off_target` too) nor canceled. */
  states?: WantState[] | null;
};

export type TitleMoveInput = {
  /** The plan's `files`, required to apply: refused when they differ now. */
  files?: MoveFile[] | null;
  /** Required to apply; a plan without one plans for the rules' pick. */
  media_path_id?: MediaPathId | null;
  /** Say what moving would do, change nothing. */
  plan?: boolean;
  title_id: TitleId;
};

export type TitleReadInput = {
  /** Serve `file_lists`. */
  file_lists?: boolean;
  /**
   * Serve the parts and media files of every season with a part held or wanted: one
   * not `skipped`.
   */
  held_or_wanted?: boolean;
  /** Serve these seasons' parts and media files. */
  seasons?: number[];
  /** This or `want_id`. */
  title_id?: TitleId | null;
  /** The title of a want, as a job, a warning or an event names it. */
  want_id?: WantId | null;
};

export type TitleRefreshInput = {
  /** Default: every matched show whose want may still grow. */
  title_id?: TitleId | null;
};

export type TitleSearchInput = {
  /** Say which parts it would search, start nothing. */
  plan?: boolean;
  /** Search only this season of a show, and want it. */
  season?: number | null;
  /** With or without a want. */
  title_id: TitleId;
};

export type TitleSetPickInput = {
  /** The release's name, as title_list_releases or a job's steps list it. */
  release_name: string;
  /** With or without a want. */
  title_id: TitleId;
};

export type TitleSetProfileInput = {
  profile_id: ProfileId;
  title_id: TitleId;
};

export type TitleUpdateInput = {
  /**
   * Keep the film or show marked for cleanup: its marks end, no automation marks it again, and
   * it is wanted, a show by the seasons that have files. For good: false is refused.
   */
  keep?: boolean | null;
  /**
   * True: only file.replace replaces a held file, and no scan changes the profile; missing
   * parts are still fetched. False searches for better files, and an import then leaves it as
   * set.
   */
  locked?: boolean | null;
  /**
   * The entry to match it to, by one id from metadata_search or match_attempt_list. Its files
   * stay on the parts of the same season and number.
   */
  match_ids?: ExternalIdsInput | null;
  /** Move its files there. With none, its next file goes there. */
  media_path_id?: MediaPathId | null;
  /** Whether seasons announced later are wanted. */
  new_episodes?: boolean | null;
  /** Say what saving would do, change nothing. Asks no tracker. */
  plan?: boolean;
  profile_id?: ProfileId | null;
  /** Releases to take, as title_set_pick does: one each for different episodes. */
  release_names?: string[];
  /** Of the seasons not wanted once saved: delete their files. */
  seasons_deleted?: number[];
  /** Seasons marked for cleanup to keep: each is wanted, and never marked again. */
  seasons_kept?: number[];
  /** Seasons to want no more. Their files stay. One still airing stops new episodes too. */
  seasons_unwanted?: number[];
  /** Seasons to want whole; those named in no list stay as they are. */
  seasons_wanted?: number[];
  /**
   * They stay through every refresh, and can change which media path new files go to.
   * Refused over 40 characters.
   */
  tags_added?: Tag[];
  /** No automation brings them back. */
  tags_removed?: Tag[];
  title_id: TitleId;
  /** A film's want: on or off. */
  wanted?: boolean | null;
};

export type TokenAddInput = {
  /**
   * How long it lasts, like `90d`. When left out: `metrics` alone never ends, any other
   * lasts `auth.token_lifetime`.
   */
  lifetime?: Span | null;
  /** What the list and Activity call it. */
  name: string;
  /** What it may do, at least one. */
  scopes: TokenScope[];
};

export type TokenListInput = Record<string, never>;

export type TokenRemoveInput = {
  token_id: TokenId;
};

export type TokenSetInput = {
  /** Everything it may do from now on, at least one. */
  scopes: TokenScope[];
  token_id: TokenId;
  /**
   * The scopes as you read them: only what differs from these changes, so a change made
   * since stays.
   */
  was?: TokenScope[] | null;
};

export type TrackerListInput = Record<string, never>;

export type UserAddInput = {
  /** Asked for at their first sign-in when left out. */
  display_name?: string | null;
  email: Email;
  /** Without one the user signs in through the sign-in provider only. */
  password?: string | null;
};

export type UserListInput = Record<string, never>;

export type UserRemoveInput = {
  email: Email;
};

export type UserSetInput = {
  /** The caller's password now. A new `password` needs it, unless they have none yet. */
  current_password?: string | null;
  /** The name the web UI shows. */
  display_name?: string | null;
  /** Default: the caller. */
  email?: Email | null;
  /** The caller's own. Ends their sessions and revokes their tokens. */
  password?: string | null;
};

export type WarningAnswerInput = {
  /** One of the warning's `answers`. */
  answer: WarningAnswer;
  /**
   * For `want`: the profile to look with. Default: the title's, else the caller's
   * new want profile.
   */
  profile_id?: ProfileId | null;
  warning_id: WarningId;
};

export type WarningDismissInput = {
  /** Restore dismissed ones instead. */
  undo?: boolean;
  /** From warning_list. Omit for every open warning. */
  warning_id?: WarningId | null;
};

export type WarningGetInput = {
  /** From warning_list. */
  warning_id: WarningId;
};

export type WarningListInput = {
  /** true: only dismissed ones; false: only those not dismissed. Default: both. */
  dismissed?: boolean | null;
  /** The page's size. */
  limit?: number;
  /** Instead of oldest first. */
  newest_first?: boolean;
  /** The previous page's `next_offset`. */
  offset?: number;
  /** Only those about this want or its title. */
  want_id?: WantId | null;
};

export type WebhookKeyGetInput = Record<string, never>;

export type WebhookKeyRotateInput = Record<string, never>;

/** What the UI needs before it can show anything. */
export type SessionState = {
  /** The OIDC provider's name, when OIDC sign-in is on. */
  oidc: string | null;
  /**
   * The OIDC button on the setup and sign-in pages: absent until setup is finished, while a
   * password signs in.
   */
  oidc_button: OidcButton;
  /** A password signs in, and may be set (`auth.password.enabled`). */
  password_sign_in: boolean;
  /** The proxy `auth.provider` names, which signs people in without this page. */
  proxy: string | null;
  /** Where that proxy serves Bowerbird, when the settings say so. */
  proxy_address: string | null;
  /** Why the proxy's sign-in does not sign in here. */
  proxy_refused: string | null;
  /** No user exists: only setup, or the provider's first sign-in, works. */
  setup: boolean;
  /**
   * How they signed in. Only someone the provider signed in turns password sign-in off, and
   * only a session made with a password leaves the provider.
   */
  signed_in_by: SignInMethod | null;
  /** Who the bearer session, or without a bearer the proxy, signs in as. */
  user: User | null;
};

/** The UI keeps `session` in local storage and sends it as `Authorization: Bearer`. */
export type SignedIn = {
  session: string;
};

/** Where the browser goes next: the proxy's own sign-out, for someone who came through it. */
export type SignedOut = {
  next: string | null;
};

/** Where to send the browser, and what its page keeps until the provider sends it back. */
export type OidcStarted = {
  pending: string;
  url: string;
};

/** What the consent screen names. */
export type Agent = {
  /** The host serving its metadata document: who vouches for the name. */
  host: string;
  name: string;
  /** Where the code goes; the spec requires showing it. */
  redirect_host: string;
};

export type Consented = {
  /** Where the browser goes next: back to the agent. */
  redirect: string;
};

/**
 * Something changed that is not worth an event: a hint for what a live page re-reads.
 * Never logged, so lost when nobody listens.
 */
export type Nudge = {
  download: DownloadProgress;
  name: "download";
} | {
  downloads: DownloadProgress[];
  name: "downloads";
} | {
  job_id: JobId;
  name: "job";
} | {
  indexer_id: IndexerId;
  name: "feed";
} | {
  name: "title";
  title_id: TitleId;
} | {
  media_path_id: MediaPathId;
  name: "scan";
  running: boolean;
} | {
  name: "copy_check";
} | {
  done: number | null;
  files: number;
  media_path_id: MediaPathId;
  name: "scan_progress";
} | {
  name: "import";
  running: boolean;
} | {
  name: "compare";
} | {
  id: ConfigItemId;
  kind: string;
  name: "sink";
} | {
  name: "schedule";
  running: boolean;
  schedule_id: ScheduleId;
} | {
  name: "restarting";
  seconds: number;
} | {
  name: "new_want_profile";
} | {
  name: "feedback";
} | {
  name: "task";
} | {
  name: "cleanup";
} | {
  name: "tuner_search";
  title_id: TitleId;
} | {
  name: "release_list";
} | {
  name: "certificate";
};

/** What a step result is about, where its name holds no id. */
export type JobStep = "cancel" | "collected" | "cross-seed" | "download client" | "engine" | "file list" | "indexers" | "library" | "matcher" | "media file" | "media path choice" | "naming" | "pick" | "placer" | "processor" | "profile" | "room" | "store" | "tracker" | "verify" | "choose" | "collect" | "finish first" | "guard" | "quota" | "rate limit" | "refuse" | "replace" | "rule chain" | "shadow" | "step aside" | "wait for seasons";

/** Why a call got no answer: one word, never a library's chain. */
export type NoAnswer = "timed_out" | "tls_failed" | "dns_failed" | "failed" | "connection_closed" | "refused";

/**
 * Which source serves each; by default the project's relay, which needs no key, so a fresh
 * instance can look titles up. Switching keeps every title: a refresh reads its episodes
 * again from the new source by number (docs/architecture/metadata.md).
 */
export type MetadataSettings = {
  /**
   * Where to look up films.
   * 
   * `relay` needs no key and falls back to `tmdb.api_key` while no relay answers. TMDB
   * needs `tmdb.api_key`.
   */
  films: FilmSource;
  /**
   * Where to ask when a source is set to `relay`.
   * 
   * The project's relay by default; your own relay's works the same. Empty, `relay` cannot
   * be used.
   */
  relay_url: string;
  /**
   * Where to look up shows.
   * 
   * `relay` needs no key and falls back to `tvdb.api_key` while no relay answers. TMDB
   * needs `tmdb.api_key`, TheTVDB `tvdb.api_key`.
   */
  shows: ShowSource;
};

export type TvdbSettings = {
  /**
   * Your TheTVDB API key, from your TheTVDB account.
   * 
   * Shows are read with it when `metadata.shows` is `tvdb`, or `relay` while no relay
   * answers.
   */
  api_key: SecretName | null;
  /** Your TheTVDB subscriber PIN, if your key needs one. */
  pin: SecretName | null;
};

export type AppearanceSettings = {
  /** The colors every page is drawn in. */
  theme: Theme;
};

/** The operations that change nothing. */
export const READ_OPERATIONS: readonly string[] = [
  "adapter_check",
  "adapter_contract",
  "adapter_fixture_list",
  "adapter_list",
  "automation_check",
  "automation_list",
  "cache_stats",
  "cleanup_list",
  "compare_list",
  "compare_test",
  "config_list",
  "config_schema",
  "download_folder_list",
  "download_list",
  "event_list",
  "feed_list",
  "feedback_list",
  "folder_list",
  "import_check",
  "import_folder_check",
  "import_get",
  "indexer_response",
  "jellyfin_test",
  "job_get",
  "job_list",
  "library_search_get",
  "library_unmatched",
  "list_preview",
  "list_test",
  "match_attempt_list",
  "media_path_check",
  "media_path_list",
  "metadata_lookup",
  "metadata_search",
  "onboarding_get",
  "plex_test",
  "profile_check",
  "profile_list",
  "prowlarr_test",
  "relay_about",
  "release_explain",
  "release_parse",
  "release_rank",
  "schedule_list",
  "secret_list",
  "settings_get",
  "shadow_plan",
  "sink_list",
  "system_info",
  "task_list",
  "title_explain_placement",
  "title_list",
  "title_list_refusals",
  "title_list_releases",
  "title_list_tags",
  "title_list_wanted",
  "title_read",
  "token_list",
  "tracker_list",
  "user_list",
  "warning_get",
  "warning_list",
  "webhook_key_get",
];

/** How the name of each search of a tracker starts. */
export const INDEXER_STEP = "indexer ";
