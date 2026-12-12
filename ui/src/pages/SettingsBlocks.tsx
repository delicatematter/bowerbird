// What a Settings subpage shows of Config and settings.yaml: only the keys and Config kinds
// `settings-homes.json` gives it. Read-only: Config changes go through the API (#159 9.6).
import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, useLoad } from "../common";
import type { LiveMessage } from "../live";
import HOMES from "../settings-homes.json";
import type { ConfigListOutput, Item, KindItems, RootListOutput, RootStatus, SettingsEffectiveOutput } from "../types";
import { CONFIG_KIND_LABEL, PLACEMENT_METHOD_WORDS } from "../words";

export type SettingsPage = keyof typeof HOMES;

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/** The page whose prefix is the longest `key` falls under; the Rust test `settings_homes` holds every key to one. */
export function homeOf(key: string): SettingsPage | undefined {
  let best: { page: SettingsPage; length: number } | undefined;
  for (const [page, home] of Object.entries(HOMES) as [SettingsPage, { settings: string[] }][]) {
    for (const prefix of home.settings) {
      if ((key === prefix || key.startsWith(`${prefix}.`)) && prefix.length > (best?.length ?? -1)) {
        best = { page, length: prefix.length };
      }
    }
  }
  return best?.page;
}

/** Every setting homed on `page`, by section, with its value and where it came from. */
export function SettingValues({ page }: { page: SettingsPage }) {
  return HOMES[page].settings.length === 0 ? null : <Values page={page} />;
}

function Values({ page }: { page: SettingsPage }) {
  const loaded = useLoad(
    "settings_effective",
    () => call<SettingsEffectiveOutput>("settings_effective", {}),
    configApplied,
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { settings, origins } = loaded.value;
  const sections = Object.entries(settings)
    .map(([section, value]) => [section, leaves(section, value).filter(([key]) => homeOf(key) === page)] as const)
    .filter(([, keys]) => keys.length > 0);
  return (
    <>
      <h2 className="section-title">
        Settings <span className="muted">· settings.yaml, environment and flags; set by the operator</span>
      </h2>
      {sections.map(([section, keys]) => (
        <div key={section} className="panel">
          <div className="panel-head">
            <h2>{section}</h2>
          </div>
          <dl className="settings-list">
            {keys.map(([key, leaf]) => (
              <div key={key} data-setting={key}>
                <dt>
                  <code>{key.slice(section.length + 1) || section}</code>
                </dt>
                <dd>
                  <span className="setting-value">{valueWords(leaf)}</span>
                  <span className="muted setting-origin">{originOf(key, origins)}</span>
                </dd>
              </div>
            ))}
          </dl>
        </div>
      ))}
    </>
  );
}

/** The Config items of `page`'s kinds, as their files hold them. */
export function ConfigItems({ page }: { page: SettingsPage }) {
  return (
    <>
      {HOMES[page].config.map((kind) => (
        <ConfigKind key={kind} kind={kind} />
      ))}
    </>
  );
}

function ConfigKind({ kind }: { kind: string }) {
  const loaded = useLoad(`config_list:${kind}`, () => call<ConfigListOutput>("config_list", { kind }), configApplied);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  return (
    <>
      {loaded.value.kinds.map((items) => (
        <Kind key={items.kind} kind={items} />
      ))}
    </>
  );
}

function Kind({ kind }: { kind: KindItems }) {
  return (
    <>
      <h2 className="section-title">
        {CONFIG_KIND_LABEL[kind.kind] ?? kind.kind.replaceAll("_", " ")}{" "}
        <span className="muted">· config/{kind.folder}/</span>
      </h2>
      {kind.items.length === 0 ? (
        <Empty title="None set up" />
      ) : (
        kind.items.map((item) => <ItemPanel key={item.id} item={item} folder={kind.folder} />)
      )}
    </>
  );
}

function ItemPanel({ item, folder }: { item: Item; folder: string }) {
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>{item.id}</h2>
        <span className="muted">
          <code>
            {folder}/{item.id}.yaml
          </code>
          {item.errors.length > 0 && <span className="pill pill-trouble">ignored</span>}
        </span>
      </div>
      {item.errors.length > 0 && (
        <ul className="config-errors">
          {item.errors.map((error, index) => (
            <li key={index}>
              {error.field && <code>{error.field}</code>} {error.message}
            </li>
          ))}
        </ul>
      )}
      {item.text == null ? (
        <p className="muted">Not shown: the file holds a secret's value where its reference belongs.</p>
      ) : (
        <pre className="config-text">{item.text}</pre>
      )}
    </div>
  );
}

/** Every value under `key` with its dotted key; lists stay one value. */
function leaves(key: string, value: unknown): [string, unknown][] {
  if (value !== null && typeof value === "object" && !Array.isArray(value) && secretWords(value) == null) {
    const entries = Object.entries(value);
    if (entries.length > 0) return entries.flatMap(([name, inner]) => leaves(`${key}.${name}`, inner));
  }
  return [[key, value]];
}

/** "secret in environment variable X": a secret arrives as its reference, never its value. */
function secretWords(value: unknown): string | null {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return null;
  const entries = Object.entries(value);
  if (entries.length !== 1 || typeof entries[0][1] !== "string") return null;
  const [kind, name] = entries[0];
  if (kind === "env") return `secret in environment variable ${name}`;
  if (kind === "file") return `secret in file ${name}`;
  return null;
}

function valueWords(value: unknown): string {
  if (value == null) return "not set";
  const secret = secretWords(value);
  if (secret) return secret;
  if (typeof value === "string") return value === "" ? "empty" : value;
  if (Array.isArray(value)) {
    if (value.length === 0) return "none";
    if (value.every((item) => typeof item !== "object" || item === null)) return value.join(", ");
  }
  if (typeof value === "object" && Object.keys(value).length === 0) return "none";
  return JSON.stringify(value);
}

/** The origin of `key` or of the nearest section above it that has one: a file, the environment or a flag. */
function originOf(key: string, origins: Record<string, string>): string {
  for (let at = key; at.length > 0; at = at.slice(0, Math.max(0, at.lastIndexOf(".")))) {
    if (origins[at]) return `from ${origins[at]}`;
    if (!at.includes(".")) break;
  }
  return "default";
}

/** Each place on disk, and how a file gets there: sharing blocks costs no space, a copy costs all of it. */
export function Roots() {
  const loaded = useLoad("root_list", () => call<RootListOutput>("root_list"), configApplied);
  return (
    <>
      <h2 className="section-title">Places on disk</h2>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        Object.entries(loaded.value.roots).map(([id, root]) => <RootPanel key={id} id={id} root={root} />)}
    </>
  );
}

function RootPanel({ id, root }: { id: string; root: RootStatus }) {
  const { probe, storage } = root;
  const fromConfig = storage.placement_methods != null || storage.filesystem != null;
  // Without Config or a probe the methods are only a default guess: say nothing about them.
  const known = fromConfig || probe?.found != null;
  const [first, ...rest] = root.effective_methods;
  return (
    <div className="panel">
      <div className="panel-head">
        <h2>{id}</h2>
        <code>{root.path}</code>
      </div>
      {known && first && (
        <p>
          Placing a file here {PLACEMENT_METHOD_WORDS[first]}.
          {first !== "copy" && rest.includes("copy") && " When it cannot, as from a download on another disk, it makes a full copy."}
        </p>
      )}
      {(fromConfig || probe?.found) && (
        <p className="muted">
          {probe?.found && (
            <>
              Filesystem {probe.found.filesystem}, checked <Ago at={probe.probed_at} />.{" "}
            </>
          )}
          {fromConfig && "As Config sets it."}
        </p>
      )}
      {probe?.error && (
        <p className="trouble">
          Could not try placing a file here (<Ago at={probe.probed_at} />): {probe.error}
        </p>
      )}
      {!probe && !fromConfig && <p className="muted">Not checked yet: Bowerbird tries placing a file here once it runs.</p>}
    </div>
  );
}
