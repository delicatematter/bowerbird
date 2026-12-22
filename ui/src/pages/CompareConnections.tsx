// Settings > Connections: the Sonarr and Radarr Compare reads, one row each (#1806).
import { CONNECTION_COLUMNS, ColumnTable } from "../columns";
import { useState, type ReactNode } from "react";
import { ApiError, call, type OperationError } from "../api";
import { Empty, ErrorBox, Loading, announceChange, toOperationError } from "../common";
import { ADDRESS_PLACEHOLDER, SOURCES, connectionSave, type Source } from "../compare-connection";
import { BinButton } from "../bin";
import { useRefusal } from "../form-hold";
import { FieldError, FieldKey, HelpMark, useSecretList } from "../fields";
import { Dialog } from "../form";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { SecretBox } from "../secret-box";
import { AddressCell } from "../address-cell";
import { ReachedState, askRow, reachedAsked, useReachTest } from "../reach";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { REQUIRED } from "../words";
import { at } from "../tree";
import type { CompareTestOutput, Field, SecretListOutput, SettingsGetOutput, SettingsSaveOutput } from "../types";
import { fieldAt, useSettings } from "./SettingsBlocks";

/** A stored connection as `settings_get` and `secret_list` give it. */
type Stored = { source: Source; name: string; url: string; keyName: string | null; keySet: boolean; pinned: string | null };

function storedOf(settings: SettingsGetOutput, secrets: SecretListOutput): Stored[] {
  return SOURCES.flatMap(({ source, name }) => {
    const url = at(settings.values, `compare.${source}.url`);
    const key = at(settings.values, `compare.${source}.api_key`);
    const keyName = typeof key === "string" && key !== "" ? key : null;
    if ((typeof url !== "string" || url === "") && keyName === null) return [];
    const pinned = [`compare.${source}.url`, `compare.${source}.api_key`].map((k) => fieldAt(settings.fields, k)?.pinned).find(Boolean) ?? null;
    const keySet = keyName !== null && secrets.secrets.some((secret) => secret.name === keyName && secret.set);
    return [{ source, name, url: typeof url === "string" ? url : "", keyName, keySet, pinned }];
  });
}

export function CompareConnections() {
  const settings = useSettings();
  const secrets = useSecretList();
  const { answer: reached, testing, failed, test } = useReachTest<CompareTestOutput>("compare_test");
  const [open, setOpen] = useState<{ source?: Source }>();
  const changed = () => {
    announceChange();
    void test();
  };
  const loaded = [settings, secrets].find((load) => load.status !== "ready");
  const stored = settings.status === "ready" && secrets.status === "ready" ? storedOf(settings.value, secrets.value) : [];
  const missing = SOURCES.filter(({ source }) => !stored.some((s) => s.source === source));
  return (
    <>
      <ListHead
        title={
          <>
            Compare connections <Help tip="connections.compare" about="Compare connections" />
          </>
        }
        add={!loaded && missing.length > 0 && <ButtonPrimary label="Add Compare connection" onClick={() => setOpen({})}>Add</ButtonPrimary>}
      />
      {loaded?.status === "failed" ? (
        <ErrorBox error={loaded.error} />
      ) : loaded ? (
        <Loading />
      ) : stored.length === 0 ? (
        <Empty title="No Compare connections" />
      ) : (
        <ColumnTable columns={CONNECTION_COLUMNS} className="stack config-rows compare-connections">
          <thead>
            <tr>
              <th>Name</th>
              <th>Address</th>
              <th>State</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {stored.map((connection) => (
              <ConnectionRow
                key={connection.source}
                connection={connection}
                reached={reached?.[connection.source]}
                testing={testing}
                failed={failed}
                onTest={test}
                onEdit={() => setOpen({ source: connection.source })}
                onRemoved={changed}
              />
            ))}
          </tbody>
        </ColumnTable>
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
  failed?: OperationError;
  onTest: ReturnType<typeof useReachTest<CompareTestOutput>>["test"];
  onEdit: () => void;
  onRemoved: () => void;
}) {
  const { connection, reached } = props;
  const { source, name } = connection;
  const remove = async () => {
    const saved = await call<SettingsSaveOutput>("settings_save", { reset: [`compare.${source}`] });
    if (saved.errors.length > 0) throw new ApiError({ kind: "invalid_input", message: saved.errors.map((error) => error.message).join("; ") });
    // The key goes with it, unless a hand edit has another setting name the same Secret.
    const list = await call<SecretListOutput>("secret_list", {});
    const secret = list.secrets.find((entry) => entry.name === connection.keyName);
    if (secret && secret.used_by.length === 0) await call("secret_remove", { name: secret.name });
    props.onRemoved();
  };
  return (
    <tr data-connection={source}>
      <td className="row-name">{name}</td>
      <AddressCell url={connection.url} />
      <td className="nowrap" data-label="State">
        <ReachedState reached={reached} testing={props.testing} failed={props.failed} />
      </td>
      <td className="row-actions">
        <ButtonSecondary label={`Test ${name}`} ask={askRow(props.onTest, (answer) => answer[source])} latest={reachedAsked(reached, props.failed)}>Test</ButtonSecondary>
        {connection.pinned ? (
          <span>
            Pinned <Help text={connection.pinned} about={`${name} pinned`} />
          </span>
        ) : (
          <>
            <button type="button" aria-label={`Edit ${name}`} onClick={props.onEdit}>
              Edit
            </button>
            <BinButton what={`${name} connection`} onDelete={remove} />
          </>
        )}
      </td>
    </tr>
  );
}

/** One key of a Sonarr or Radarr connection, by its raw name with its help mark. */
export function ConnectionField(props: { fields: Field[]; setting: string; leaf: string; typed: string; /** Refused before any save. */ refusal?: string; error?: ReactNode; /** An error that is no refusal of the value: the same one may be tried again. */ aside?: boolean; children: ReactNode }) {
  const field = fieldAt(props.fields, props.setting);
  const [shown, leave] = useRefusal(props.refusal, props.typed);
  const error = shown ?? props.error;
  return (
    <div className={`field${error ? " invalid" : ""}`} data-key={props.setting} onBlur={leave}>
      <FieldKey name={props.leaf}>{field && <HelpMark field={field} name={props.leaf} />}</FieldKey>
      <div className="field-value">
        {props.children}
        {error && <FieldError aside={shown === undefined && props.aside}>{error}</FieldError>}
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
  // A refusal is about the value it was given.
  const edited = (k: string) => setErrors((old) => old.filter((error) => error.field !== k));
  const row = (k: string, leaf: string, typed: string, given: boolean, input: ReactNode) => (
    <ConnectionField key={k} fields={props.fields} setting={k} leaf={leaf} typed={typed} refusal={given ? undefined : REQUIRED} error={errorOf(k)}>
      {input}
    </ConnectionField>
  );
  return (
    <Dialog
      label={adding ? "Add Compare connection" : name}
      className="compare-connection"
      submit={adding ? "Add" : "Save"}
      ready={dirty}
      busy={busy}
      dirty={dirty}
      actions={failed && <ErrorBox error={failed} />}
      onSubmit={save}
      onClose={() => props.onDone(false)}
    >
      {elsewhere.map((error, index) => (
        <FieldError key={index} aside>
          {error.message}
        </FieldError>
      ))}
      {adding && props.choices.length > 1 && (
        <div className="field" data-key="app">
          <FieldKey plain name="App" htmlFor="compare-connection-app" />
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
          <FieldKey plain name="App" />
          <div className="field-value">{name}</div>
        </div>
      )}
      {row(
        urlKey,
        "url",
        url,
        url.trim() !== "",
        <input
          type="text"
          className="text-long"
          inputMode="url"
          aria-label="url"
          autoFocus
          spellCheck={false}
          placeholder={ADDRESS_PLACEHOLDER[source]}
          value={url}
          onChange={(event) => {
            setUrl(event.target.value);
            edited(urlKey);
          }}
        />,
      )}
      {row(
        keyKey,
        "api_key",
        key,
        stored?.keyName != null || key !== "",
        <SecretBox
          label="api_key"
          stored={stored?.keySet ?? false}
          typed={key}
          onType={(text) => {
            setKey(text);
            edited(keyKey);
          }}
        />,
      )}
    </Dialog>
  );
}
