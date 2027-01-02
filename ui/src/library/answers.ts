// What the library's Settings pages read in place of a server: `answerCalls` answers their calls from the samples here.
// settings-sample.json is a fresh bowerbird's `settings_get` and `config_schema` without descriptions and empty keys.
import { freeText } from "../free-text.ts";
import type {
  SessionState,
  AdapterContractAdapter,
  AdapterContractOutput,
  AdapterFixtureListOutput,
  AdapterListOutput,
  Automation,
  AutomationCheckOutput,
  AutomationListOutput,
  AutomationRow,
  CompareTestOutput,
  ConfigListOutput,
  Field,
  FeedListOutput,
  FeedbackListOutput,
  FolderListOutput,
  JellyfinTestOutput,
  MediaPathListOutput,
  MediaPathStatus,
  Profile,
  ProfileListOutput,
  ProfileSummary,
  RelayAboutOutput,
  Schedule,
  ScheduleListOutput,
  ScheduleName,
  ScheduleRun,
  SecretListOutput,
  SettingsGetOutput,
  SettingsSaveOutput,
  SystemInfoOutput,
  TitleListOutput,
  TokenListOutput,
  TrackerListOutput,
  User,
  UserListOutput,
  WarningDetail,
  WarningListOutput,
  WebhookKeyGetOutput,
} from "../types";
import { withAt } from "../tree";
import kept from "./settings-sample.json";

type Slim = Partial<Omit<Field, "fields" | "item">> & Pick<Field, "shape"> & { fields?: Slim[]; item?: Slim };

const whole = ({ fields = [], item, ...rest }: Slim): Field => ({
  choice_names: [],
  choices: [],
  default: null,
  description: null,
  example: null,
  expects: freeText(""),
  key: "",
  maximum: null,
  minimum: null,
  nullable: false,
  pattern: null,
  required: false,
  restarts: null,
  ...rest,
  fields: fields.map(whole),
  item: item ? whole(item) : null,
});

const slim = kept as unknown as { settings: Slim[]; kinds: Record<string, Slim[]>; values: Record<string, unknown> };
export const SETTINGS: Field[] = slim.settings.map(whole);
export const KINDS: Record<string, Field[]> = Object.fromEntries(Object.entries(slim.kinds).map(([kind, fields]) => [kind, fields.map(whole)]));
export const VALUES = slim.values;

const AGO = "2026-12-20T18:00:00Z";
const LATER = "2027-01-01T06:00:00Z";

export const USER: User = { id: "user_1", email: "keeper@example.com", display_name: "Keeper", password: true, added_at: AGO };

const LEVEL = { resolution: "1080p", min: "1GB/h", target: "3GB/h", max: "10GB/h" } as const;
const PROFILE: Profile = { levels: [LEVEL] };
export const PROFILES: ProfileListOutput = {
  new_want_profile_id: "1080p-compressed",
  profiles: [
    {
      id: "1080p-compressed",
      item: PROFILE,
      description: null,
      tolerance: "20%",
      levels: [{ ...LEVEL, two_hours: { min: "2GB", target: "6GB", max: "20GB", on_target_min: "4.8GB", on_target_max: "7.2GB" } }],
    } as ProfileSummary,
  ],
  remove_refused: {},
  shipped: {},
  titles: { "1080p-compressed": 6 },
};

const PATHS: (Pick<MediaPathStatus, "films" | "shows" | "tags"> & { id: string })[] = [
  { id: "standup", films: true, shows: false, tags: [["standup"]] },
  { id: "anime", films: false, shows: true, tags: [["anime"], ["animation"]] },
  { id: "movies", films: true, shows: false, tags: [] },
  { id: "series", films: false, shows: true, tags: [] },
];

const RATE = { calls: "10/m", at_once: 5 };

const FAMILY: Omit<AutomationRow, "id" | "last_run"> = { name: "Family films", enabled: true, priority: 1, triggers: ["title.identified", "title.metadata_refreshed"], match: "all", conditions: [{ fact: "genre", test: "is", values: ["Family"] }], actions: { tag_add: ["family"] } };
const LONG_SHOWS: Omit<AutomationRow, "id" | "last_run"> = { name: "Long shows", enabled: true, priority: 2, triggers: ["title.requested"], match: "all", conditions: [], actions: {}, code: "// Sends each new show\nfn run(it) { [webhook_send()] }\n", webhook: { url: "https://receiver.example/" } };

const ITEMS: Record<string, Record<string, unknown>> = {
  automation: { "family-films": FAMILY, "long-shows": LONG_SHOWS },
  library: {
    library: { media_paths: PATHS.map((one) => ({ path: `/media/${one.id}`, ...one })) },
  },
  tracker: { example: { adapter: "example", url: "https://tracker.example.com/", username: "tracker.example.username", password: "tracker.example.password", film_points: 200 } },
  jellyfin_sink: {
    den: { url: "http://jellyfin:8096", api_key: "jellyfin_sink.den.api_key" },
    attic: { url: "http://attic:8096", api_key: "jellyfin_sink.attic.api_key" },
  },
  adapter: {
    example: { name: "Example", url: "https://tracker.example.com/", rate_limit: RATE, search: ["film", "show"], sign_in: ["form"], source: "fn search_request(query) {\n    #{ url: query.url }\n}\n" },
  },
};

const mediaPath = ({ id, ...takes }: (typeof PATHS)[number]): MediaPathStatus => ({
  media_path_id: id,
  path: `/media/${id}`,
  ...takes,
  default_for: id === "movies" ? ["film"] : id === "series" ? ["show"] : [],
  held: id === "series" ? { bytes: 0, files: 412, titles: 44, films: 0, shows: 44 } : { bytes: 0, files: 90, titles: 90, films: 90, shows: 0 },
  read_only: false,
  remove_refused: [], copies: false,
  scanning: false,
});

const run = (outcome: string, more?: Partial<ScheduleRun>): ScheduleRun => ({
  id: "schedule_run_1",
  schedule_id: "schedule_1",
  by: null,
  cause: null,
  failed: false,
  finished_at: AGO,
  outcome: freeText(outcome),
  started_at: AGO,
  ...more,
});

const schedule = (name: ScheduleName, when: string, last: ScheduleRun | undefined, more?: Partial<Schedule>): Schedule => ({
  id: `schedule_${name}`,
  name,
  when,
  description: freeText(""),
  enabled: true,
  follows: false,
  fixed: name === "metadata_refresh",
  next_run_at: LATER,
  running_since: null,
  runs: last ? [last] : [],
  ...more,
});

const SCHEDULES: Schedule[] = [
  schedule("new_releases", "15m", run("2 new")),
  schedule("metadata_refresh", "1h", run("the site answered 503", { failed: true })),
  schedule("library_scan", "6h", run("0 new"), { running_since: AGO }),
  schedule("enumerate", "4h", run("3 titles marked")),
  schedule("pruning", "1d", undefined, { enabled: false, next_run_at: null }),
];

const warning = (kind: WarningDetail["kind"], more: Partial<WarningDetail>): WarningDetail => ({
  id: `warning_${kind}`,
  kind,
  answers: [],
  message: freeText(""),
  parts: [],
  paths: [],
  raised_at: AGO,
  reason: null,
  title_want: null,
  want_id: null,
  ...more,
});

export const WARNINGS: WarningDetail[] = [
  warning("scan_refused", { media_path_id: "standup", reason: freeText("/library/standup does not exist"), cause: "not_loaded" }),
  warning("client_unavailable", { client: "off", reason: freeText("no download client configured") }),
];

const CHECK = { passes: true, total: 4 };

const ANSWERS: Record<string, (input: { kind?: string; path?: string; files?: boolean; draft?: Automation }) => unknown> = {
  adapter_contract: (): AdapterContractOutput => ({
    adapter: {
      id: "example",
      check: CHECK,
      problems: [],
      item: ITEMS.adapter?.example,
    } as unknown as AdapterContractAdapter,
  }),
  adapter_fixture_list: (): AdapterFixtureListOutput => ({ fixtures: [] }),
  adapter_list: (): AdapterListOutput => ({
    adapters: [
      {
        id: "example",
        name: "Example",
        differs_from_shipped: false,
        check: CHECK,
        hit_and_run_threshold: null,
        rate_limit: RATE,
        sign_in: ["form"],
        url: "https://tracker.example.com/",
        used_by: ["example"],
        used_for: ["film", "show"],
        search: ["film", "show"],
        variables: [
          { name: "username", label: "Username", secret: true },
          { name: "password", label: "Password", secret: true },
        ],
      },
    ],
    not_in_config: [],
  }),
  compare_test: (): CompareTestOutput => ({ sonarr: "ready", radarr: null }),
  automation_check: ({ draft }): AutomationCheckOutput => ({
    code: draft?.code ?? 'fn run(it) {\n    [tag_add("family")]\n}\n',
    error: null,
    events: [
      { trigger: "title.identified", kind: "film", name: "Metropolis", year: 1927, season: null, detail: freeText("Drama"), plays_unknown: false, actions: [] },
      { trigger: "title.metadata_refreshed", kind: "show", name: "Copper Street", year: 2012, season: null, detail: freeText("Family"), plays_unknown: false, actions: [{ action: "tag_add", tag: "family" }] },
    ],
    functions: [],
  }),
  webhook_key_get: (): WebhookKeyGetOutput => ({ kid: "k3Jx0Qmvb7sR1tYpLw9eNzUd5oFhCg2aViT8yKqXjMs", pem: "", jwk: { alg: "ES384", crv: "P-384", kid: "k3Jx0Qmvb7sR1tYpLw9eNzUd5oFhCg2aViT8yKqXjMs", kty: "EC", use: "sig", x: "", y: "" } }),
  automation_list: (): AutomationListOutput => ({ automations: [{ id: "family-films", ...FAMILY, last_run: { at: AGO } }, { id: "long-shows", ...LONG_SHOWS, last_run: null }] }),
  config_list: ({ kind }): ConfigListOutput => ({
    kinds: [{ kind: kind ?? "", file: `${kind}.yaml`, items: Object.entries(ITEMS[kind ?? ""] ?? {}).map(([id, item]) => ({ id, item, errors: [] })) }],
  }),
  config_schema: () => ({ fields: KINDS }),
  feed_list: (): FeedListOutput => ({ feeds: [] }),
  feedback_list: (): FeedbackListOutput => ({
    items: [
      { id: "feedback_sample1", sent_at: AGO, unconfirmed: true, about: "Search", kind: "show", happened: "It started nothing and gave no reason", expected: "A reason" },
      { id: "feedback_sample2", sent_at: AGO, unconfirmed: false, feedback: "A tool that lists what comes out this week" },
    ],
    next_offset: null,
    total: 2,
  }),
  folder_list: ({ path, files }): FolderListOutput => ({ path: path ?? "/", items: files ? ["films", "shows", "fullchain.pem", "privkey.pem"] : ["films", "shows"], folders: files ? 2 : undefined, next_offset: null, total: files ? 4 : 2 }),
  jellyfin_test: (): JellyfinTestOutput => ({ sinks: { den: "ready", attic: "down" } }),
  media_path_list: (): MediaPathListOutput => ({ held: { bytes: 0, files: 0, titles: 0, films: 0, shows: 0 }, media_paths: PATHS.map(mediaPath), tags: ["standup"] }),
  profile_list: () => PROFILES,
  relay_about: (): RelayAboutOutput => ({ upstreams: [] }),
  schedule_list: (): ScheduleListOutput => ({ schedules: SCHEDULES }),
  secret_list: (): SecretListOutput => ({
    secrets: ["qbittorrent.password", "auth.oidc.client_secret", "compare.sonarr.api_key", "tracker.example.username", "tracker.example.password"].map((name) => ({ name, set: true, used_by: [{ by: "settings", field: name }] })),
  }),
  settings_get: (): SettingsGetOutput => ({ fields: SETTINGS, restarting: false, values }),
  system_info: (): SystemInfoOutput => ({
    scopes: ["read", "request", "manage", "delete", "metrics"],
    certificate: { state: "active", ended: false, expires_at: "2027-03-01T00:00:00Z" },
    runs_as: freeText("1000:1000"),
    container: true,
    commit: "0123456789abcdef",
    films_source: "relay",
    shows_source: "relay",
    hard_errors: [],
    install_id: "0123456789abcdef0123456789abcdef",
    mode: "shadow",
    started_at: AGO,
    version: "0.3.0",
  }),
  title_list: (): TitleListOutput => ({ all: 0, items: [], media_paths: [], next_offset: null, total: 0 }),
  token_list: (): TokenListOutput => ({ mcp_url: "https://bowerbird.example.com/mcp", tokens: [{ id: "token_1", name: "Agent", user: USER.email, added_at: AGO, expires_at: LATER, scopes: ["read", "request"] }] }),
  tracker_list: (): TrackerListOutput => ({
    trackers: [{ id: "example", name: "Example", rate_limit: RATE, remove_seeded: { enabled: false }, standing: "working" }],
    left_out: [],
  }),
  user_list: (): UserListOutput => ({ users: [USER] }),
  warning_list: (): WarningListOutput => ({ items: WARNINGS, next_offset: null, total: WARNINGS.length }),
};

let values = VALUES;

/** A settings save is kept until the page reloads; a Config item's is not. */
function saved(input: { values?: Record<string, unknown> }): SettingsSaveOutput {
  values = Object.entries(input.values ?? {}).reduce((all, [key, value]) => withAt(all, key, value) as Record<string, unknown>, values);
  return { change: null, config: [], errors: [], restarting: false, secrets: [], settings: [] };
}

const OPERATION = /^\/api\/v1\/operations\/(\w+)$/;

/** Answers every call of the page from the samples; one with no sample is refused in its error box. */
export function answerCalls() {
  const real = window.fetch;
  window.fetch = async (to, init) => {
    if (to === "/auth/session") return Response.json({ oidc: null, oidc_button: "absent", password_sign_in: true, proxy: null, proxy_address: null, proxy_refused: null, setup: false, signed_in_by: "password", user: USER } satisfies SessionState);
    const name = typeof to === "string" ? OPERATION.exec(to)?.[1] : undefined;
    if (name === undefined) return real(to, init);
    const input = JSON.parse(typeof init?.body === "string" ? init.body : "{}") as Record<string, never>;
    if (name === "settings_save") return Response.json(saved(input));
    const answer = ANSWERS[name];
    return answer ? Response.json(answer(input)) : Response.json({ error: { kind: "unavailable", message: `No sample for ${name}` } }, { status: 503 });
  };
}
