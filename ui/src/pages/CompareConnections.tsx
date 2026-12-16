// Settings > Connections: the Sonarr and Radarr Compare reads, one row each (#1806).
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "../api";
import { Empty, ErrorBox, Loading, announceChange, toOperationError } from "../common";
import { ADDRESS_PLACEHOLDER, KEY_PLACEHOLDER, SOURCES, connectionSave, type Source } from "../compare-connection";
import { Confirm, useConfirm } from "../confirm";
import { HelpMark, useSecretList } from "../fields";
import { AddButton, Dialog } from "../form";
import { Help } from "../help";
import { at } from "../tree";
import type { CompareTestOutput, Field, SecretListOutput, SettingsGetOutput, SettingsSaveOutput } from "../types";
import { CLIENT_STATE_WORDS, REACHED_WORDS, pillClass } from "../words";
import { useSettings } from "./SettingsBlocks";

/** A stored connection as `settings_get` and `secret_list` give it. */
type Stored = { source: Source; name: string; url: string; keyName: string | null; keySet: boolean; locked: string | null };

export function fieldAt(fields: Field[], key: string): Field | undefined {
  for (const field of fields) {
    if (field.key === key) return field;
    const below = fieldAt(field.fields, key);
    if (below) return below;
  }
  return undefined;
}

function storedOf(settings: SettingsGetOutput, secrets: SecretListOutput): Stored[] {
  return SOURCES.flatMap(({ source, name }) => {
    const url = at(settings.values, `compare.${source}.url`);
    const key = at(settings.values, `compare.${source}.api_key`);
    const keyName = typeof key === "string" && key !== "" ? key : null;
    if ((typeof url !== "string" || url === "") && keyName === null) return [];
    const locked = [`compare.${source}.url`, `compare.${source}.api_key`].map((k) => fieldAt(settings.fields, k)?.locked).find(Boolean) ?? null;
    const keySet = keyName !== null && secrets.secrets.some((secret) => secret.name === keyName && secret.set);
    return [{ source, name, url: typeof url === "string" ? url : "", keyName, keySet, locked }];
  });
}

export function CompareConnections() {
  const settings = useSettings();
  const secrets = useSecretList();
  const [reached, setReached] = useState<CompareTestOutput>();
  const [testing, setTesting] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  const [open, setOpen] = useState<{ source?: Source }>();
  // Only the newest test's answer shows: one started before a save would show the old state.
  const latest = useRef(0);
  const test = () => {
    const run = ++latest.current;
    setTesting(true);
    setFailed(undefined);
    call<CompareTestOutput>("compare_test")
      .then(
        (answer) => run === latest.current && setReached(answer),
        (error: unknown) => run === latest.current && setFailed(toOperationError(error)),
      )
      .finally(() => run === latest.current && setTesting(false));
  };
  // A state shows without a click: the test only reads.
  useEffect(test, []);
  const changed = () => {
    announceChange();
    test();
  };
  const loaded = [settings, secrets].find((load) => load.status !== "ready");
  const stored = settings.status === "ready" && secrets.status === "ready" ? storedOf(settings.value, secrets.value) : [];
  const missing = SOURCES.filter(({ source }) => !stored.some((s) => s.source === source));
  return (
    <>
      <div className="list-head">
        <h2 className="section-title">Compare connections</h2>
        {!loaded && missing.length > 0 && <AddButton thing="Compare connection" onClick={() => setOpen({})} />}
      </div>
      {loaded?.status === "failed" ? (
        <ErrorBox error={loaded.error} />
      ) : loaded ? (
        <Loading />
      ) : stored.length === 0 ? (
        <Empty title="No Compare connections" />
      ) : (
        <table className="list stack config-rows compare-connections">
          <tbody>
            {stored.map((connection) => (
              <ConnectionRow
                key={connection.source}
                connection={connection}
                reached={reached?.[connection.source]}
                testing={testing}
                onTest={test}
                onEdit={() => setOpen({ source: connection.source })}
                onRemoved={changed}
              />
            ))}
          </tbody>
        </table>
      )}
      {failed && <ErrorBox error={failed} />}
      {open && settings.status === "ready" && (
        <ConnectionDialog
          stored={stored.find((s) => s.source === open.source)}
          choices={missing.map(({ source }) => source)}
          fields={settings.value.fields}
          onDone={(saved) => {
            setOpen(undefined);
            if (saved) changed();
          }}
        />
      )}
    </>
  );
}

function ConnectionRow(props: {
  connection: Stored;
  /** Undefined before the first test answers; null when no key is set. */
  reached?: CompareTestOutput[Source];
  testing: boolean;
  onTest: () => void;
  onEdit: () => void;
  onRemoved: () => void;
}) {
  const { connection, reached } = props;
  const { source, name } = connection;
  const confirm = useConfirm();
  const [removing, setRemoving] = useState(false);
  const [refused, setRefused] = useState<OperationError>();
  const remove = async () => {
    setRemoving(true);
    setRefused(undefined);
    try {
      const saved = await call<SettingsSaveOutput>("settings_save", { reset: [`compare.${source}`] });
      if (saved.errors.length > 0) throw new ApiError({ kind: "invalid_input", message: saved.errors.map((error) => error.message).join("; ") });
      // The key goes with it, unless a hand edit has another setting name the same Secret.
      const list = await call<SecretListOutput>("secret_list", {});
      const secret = list.secrets.find((entry) => entry.name === connection.keyName);
      if (secret && secret.used_by.length === 0) await call("secret_remove", { name: secret.name });
      confirm.done();
      props.onRemoved();
    } catch (error) {
      setRefused(toOperationError(error));
    } finally {
      setRemoving(false);
    }
  };
  const state =
    props.testing ? (
      <span className="pill pill-off">Testing</span>
    ) : reached === undefined ? null : reached === null ? (
      <span className="pill pill-off">{CLIENT_STATE_WORDS.off}</span>
    ) : (
      <span className={pillClass(reached === "ready" ? undefined : "trouble")}>{REACHED_WORDS[reached]}</span>
    );
  return (
    <tr data-connection={source}>
      <td className="row-name">{name}</td>
      <td data-label="Address">
        <code className="connection-address">{connection.url}</code>
      </td>
      <td className="nowrap">
        <code>api_key</code> <span className={connection.keySet ? "pill" : "pill pill-off"}>{connection.keySet ? "Set" : "Unset"}</span>
      </td>
      <td className="nowrap" data-label="State">
        {state}
      </td>
      <td className="row-actions">
        {confirm.asking ? (
          <Confirm as="span" back="Keep" busy={removing} onBack={confirm.back}>
            Remove {name}?{" "}
            <button type="button" className="danger" disabled={removing} onClick={remove}>
              Remove
            </button>
          </Confirm>
        ) : (
          <>
            <button type="button" aria-label={`Test ${name}`} disabled={props.testing} onClick={props.onTest}>
              Test
            </button>
            {connection.locked ? (
              <span className="field-mark">
                <span className="pill pill-off">locked</span>
                <Help text={connection.locked} about={`${name} locked`} />
              </span>
            ) : (
              <>
                <button type="button" aria-label={`Edit ${name}`} onClick={props.onEdit}>
                  Edit
                </button>
                <button ref={confirm.opener} type="button" aria-label={`Remove ${name}`} onClick={() => confirm.ask(true)}>
                  Remove
                </button>
              </>
            )}
          </>
        )}
        {refused && <ErrorBox error={refused} />}
      </td>
    </tr>
  );
}

/** One key of a Sonarr or Radarr connection, by its raw name with its help mark. */
export function ConnectionField(props: { fields: Field[]; setting: string; leaf: string; error?: ReactNode; children: ReactNode }) {
  const field = fieldAt(props.fields, props.setting);
  return (
    <div className={`field${props.error ? " invalid" : ""}`} data-key={props.setting}>
      <span className="field-key">
        <code>{props.leaf}</code>
        {field && <HelpMark field={field} name={props.leaf} />}
      </span>
      <div className="field-value">
        {props.children}
        {props.error && <span className="field-error">{props.error}</span>}
      </div>
    </div>
  );
}

/** Add (no `stored`) or change one connection. The key is typed, never shown: left empty, the one set stays. */
function ConnectionDialog(props: { stored?: Stored; choices: Source[]; fields: Field[]; onDone: (saved: boolean) => void }) {
  const { stored } = props;
  const adding = stored === undefined;
  // Add shows only while a source is missing, so `choices` is never empty here.
  const [source, setSource] = useState<Source>(stored?.source ?? props.choices[0]!);
  const [url, setUrl] = useState(stored?.url ?? "");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<{ field: string; message: string }[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const name = SOURCES.find((s) => s.source === source)?.name ?? source;
  const urlKey = `compare.${source}.url`;
  const keyKey = `compare.${source}.api_key`;
  const errorOf = (k: string) => errors.find((error) => error.field === k)?.message;
  const elsewhere = errors.filter((error) => error.field !== urlKey && error.field !== keyKey);
  const dirty = url !== (stored?.url ?? "") || key !== "";
  const save = () => {
    setBusy(true);
    setFailed(undefined);
    return call<SettingsSaveOutput>("settings_save", connectionSave(source, url, key, stored?.keyName))
      .then(
        (saved) => {
          setErrors(saved.errors);
          if (saved.errors.length > 0) return false;
          props.onDone(true);
          return { name };
        },
        (error: unknown) => {
          setFailed(toOperationError(error));
          return false as const;
        },
      )
      .finally(() => setBusy(false));
  };
  const row = (k: string, leaf: string, input: ReactNode) => (
    <ConnectionField fields={props.fields} setting={k} leaf={leaf} error={errorOf(k)}>
      {input}
    </ConnectionField>
  );
  return (
    <Dialog
      label={adding ? "Add Compare connection" : name}
      className="compare-connection"
      submit={adding ? "Add" : "Save"}
      ready={url.trim() !== "" && dirty && (stored?.keyName != null || key !== "")}
      busy={busy}
      dirty={dirty}
      actions={failed && <ErrorBox error={failed} />}
      onSubmit={save}
      onClose={() => props.onDone(false)}
    >
      {elsewhere.map((error, index) => (
        <p key={index} className="field-error">
          {error.message}
        </p>
      ))}
      {adding && props.choices.length > 1 && (
        <div className="field" data-key="app">
          <label className="field-key" htmlFor="compare-connection-app">
            App
          </label>
          <div className="field-value">
            <select id="compare-connection-app" value={source} onChange={(event) => setSource(event.target.value as Source)}>
              {props.choices.map((choice) => (
                <option key={choice} value={choice}>
                  {SOURCES.find((s) => s.source === choice)?.name}
                </option>
              ))}
            </select>
          </div>
        </div>
      )}
      {adding && props.choices.length === 1 && (
        <div className="field" data-key="app">
          <span className="field-key">App</span>
          <div className="field-value">{name}</div>
        </div>
      )}
      {row(
        urlKey,
        "url",
        <input
          type="text"
          inputMode="url"
          aria-label="url"
          autoFocus
          spellCheck={false}
          placeholder={ADDRESS_PLACEHOLDER[source]}
          value={url}
          onChange={(event) => setUrl(event.target.value)}
        />,
      )}
      {row(
        keyKey,
        "api_key",
        <>
          {stored && <span className={stored.keySet ? "pill" : "pill pill-off"}>{stored.keySet ? "Set" : "Unset"}</span>}
          <input
            type="password"
            autoComplete="new-password"
            aria-label="api_key"
            spellCheck={false}
            placeholder={KEY_PLACEHOLDER}
            value={key}
            onChange={(event) => setKey(event.target.value)}
          />
        </>,
      )}
    </Dialog>
  );
}
