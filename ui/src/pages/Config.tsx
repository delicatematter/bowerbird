import { call } from "../api";
import { Ago, Empty, ErrorBox, Loading, useLoad } from "../common";
import type { ConfigListOutput, Item, KindItems, RootListOutput, RootStatus, SettingsEffectiveOutput } from "../types";
import { CONFIG_KIND_LABEL, PLACEMENT_METHOD_WORDS } from "../words";

/** Read-only: Config changes go through the API (INVARIANTS.md 19). */
export function Config() {
  const loaded = useLoad(
    "config",
    () =>
      Promise.all([
        call<ConfigListOutput>("config_list", {}),
        call<SettingsEffectiveOutput>("settings_effective", {}),
      ]),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const [{ kinds }, effective] = loaded.value;

  return (
    <section>
      <div className="page-head">
        <h1>Config</h1>
      </div>
      <p className="muted">
        What Bowerbird runs with. Agents change it through Bowerbird's API, which checks each change and writes the
        files shown here.
      </p>
      <Roots />
      {kinds.map((kind) => (
        <Kind key={kind.kind} kind={kind} />
      ))}
      <h2 className="section-title">
        Settings <span className="muted">· settings.yaml, environment and flags; set by the operator</span>
      </h2>
      {Object.entries(effective.settings).map(([section, value]) => (
        <div key={section} className="panel">
          <div className="panel-head">
            <h2>{section}</h2>
          </div>
          <pre className="config-text">{JSON.stringify(value, null, 2)}</pre>
          <Origins section={section} origins={effective.origins} />
        </div>
      ))}
    </section>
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

/** Where each of the section's values that is not a default came from. */
function Origins({ section, origins }: { section: string; origins: Record<string, string> }) {
  const own = Object.entries(origins).filter(([key]) => key.startsWith(`${section}.`));
  if (own.length === 0) return null;
  return (
    <p className="muted config-origins">
      {own.map(([key, origin]) => (
        <span key={key}>
          <code>{key}</code> from {origin}{" "}
        </span>
      ))}
    </p>
  );
}

/** Each place on disk, and how a file gets there: sharing blocks costs no space, a copy costs all of it. */
function Roots() {
  const loaded = useLoad(
    "root_list",
    () => call<RootListOutput>("root_list"),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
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
