// Settings > Connections: the Sonarr and Radarr Compare reads, one row each.
import { CONNECTION_COLUMNS, ColumnTable } from "../columns";
import { useEffect, useState, type ReactNode } from "react";
import { Empty, ErrorBox, Loading, announceChange, failedRead } from "../common";
import { ADDRESS_PLACEHOLDER, SOURCES, connectionKeys, keptConnection, type Kept, type Source } from "../compare-connection";
import { BinButton } from "../bin";
import { ConnectionRow } from "../connection-row";
import { useRefusal } from "../form-hold";
import { DraftProvider, FieldError, FieldKey, HelpMark, RequiredMark, useDraft, useSecretList } from "../fields";
import { DraftDialog } from "../form";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { saveSettings } from "../settings-save";
import { askRow, reachedAsked, useReachTest } from "../reach";
import { ButtonPrimary } from "../button";
import { TableRow } from "../table-row";
import type { CompareTestOutput, Field, SecretListOutput, SettingsGetOutput } from "../types";
import { SettingRows, fieldAt, useSettings } from "./SettingsBlocks";

/** A stored connection as `settings_get` and `secret_list` give it. */
type Stored = Kept & { source: Source; name: string; pinned?: string };

function storedOf(settings: SettingsGetOutput, secrets: SecretListOutput): Stored[] {
  return SOURCES.flatMap(({ source, name }) => {
    const kept = keptConnection(settings.values, secrets.secrets, source);
    if (!kept) return [];
    const pinned = connectionKeys(source).map((key) => fieldAt(settings.fields, key)?.pinned).find(Boolean) ?? undefined;
    return [{ ...kept, source, name, pinned }];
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
  const loaded = settings.status === "ready" && secrets.status === "ready";
  const unread = failedRead(settings, secrets);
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
        add={loaded && missing.length > 0 && <ButtonPrimary onClick={() => setOpen({})}>Add compare connection</ButtonPrimary>}
      />
      {unread ? (
        <ErrorBox error={unread} />
      ) : !loaded ? (
        <Loading />
      ) : stored.length === 0 ? (
        <Empty title="No compare connections" />
      ) : (
        <ColumnTable columns={CONNECTION_COLUMNS} className="stack config-rows">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>Address</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {stored.map((connection) => (
              <ConnectionRow
                key={connection.source}
                id={connection.source}
                name={connection.name}
                url={connection.url}
                pinned={connection.pinned}
                connect={{ connect: askRow(test, (answer) => answer[connection.source]), known: reachedAsked(reached?.[connection.source], failed, testing) }}
                onEdit={() => setOpen({ source: connection.source })}
                bin={
                  <BinButton
                    what={`${connection.name} connection`}
                    onDelete={async () => {
                      await saveSettings({ reset: [`compare.${connection.source}`] });
                      changed();
                    }}
                  />
                }
              />
            ))}
          </tbody>
        </ColumnTable>
      )}
      {open && (
        <DraftProvider
          onSaved={() => {
            setOpen(undefined);
            changed();
          }}
        >
          <ConnectionDialog source={open.source} missing={missing.map(({ source }) => source)} onClose={() => setOpen(undefined)} />
        </DraftProvider>
      )}
    </>
  );
}

/** One key of a Sonarr or Radarr connection, by its raw name with its help mark. */
export function ConnectionField(props: { fields: Field[]; setting: string; leaf: string; typed: string; /** Edited over what is kept. */ changed?: boolean; /** Refused before any save. */ refusal?: string; /** The form cannot be saved without it. */ required?: boolean; error?: ReactNode; children: ReactNode }) {
  const field = fieldAt(props.fields, props.setting);
  const [shown, leave] = useRefusal(props.refusal, props.typed);
  const error = shown ?? props.error;
  return (
    <div className={`field${props.changed ? " changed" : ""}${error ? " invalid" : ""}`} data-key={props.setting} onBlur={leave}>
      <FieldKey name={props.leaf}>
        <RequiredMark when={props.required ?? false} />
        {field && <HelpMark field={field} name={props.leaf} />}
      </FieldKey>
      <div className="field-value">
        {props.children}
        {error && <FieldError>{error}</FieldError>}
      </div>
    </div>
  );
}

/** Add (no `source`) or change one connection. */
function ConnectionDialog(props: { source?: Source; missing: Source[]; onClose: () => void }) {
  const draft = useDraft();
  // As it was when the dialog opened: a save reads the list again before it closes. Add shows only while one is missing.
  const [choices] = useState(props.missing);
  const [source, setSource] = useState<Source>(props.source ?? choices[0]!);
  const adding = props.source === undefined;
  const name = SOURCES.find((s) => s.source === source)?.name ?? source;
  const keys = connectionKeys(source);
  useEffect(() => document.querySelector<HTMLElement>(`[data-key="${keys[0]}"] input`)?.focus(), []);
  // What is typed goes along to the other app.
  const pick = (next: Source) => {
    connectionKeys(next).forEach((to, index) => {
      const from = keys[index];
      const secret = draft.secrets[from];
      draft.setSetting(to, secret === undefined ? draft.settings[from] : to, undefined);
      draft.setSetting(from, undefined, undefined);
      draft.setSecret(to, secret);
      draft.setSecret(from, undefined);
    });
    setSource(next);
  };
  return (
    <DraftDialog label={adding ? "Add compare connection" : name} submit={adding ? "Add compare connection" : "Save"} onClose={props.onClose}>
      {adding && (
        <div className="field" data-key="app">
          <FieldKey plain name="App" htmlFor={choices.length > 1 ? "compare-connection-app" : undefined} />
          <div className="field-value">
            {choices.length > 1 ? (
              <select id="compare-connection-app" value={source} onChange={(event) => pick(event.target.value as Source)}>
                {choices.map((choice) => (
                  <option key={choice} value={choice}>
                    {SOURCES.find((s) => s.source === choice)?.name}
                  </option>
                ))}
              </select>
            ) : (
              name
            )}
          </div>
        </div>
      )}
      {/* Left empty, the key set stays, so neither can be none. */}
      <SettingRows page="connections" only={keys} needs={keys} own={(field) => ({ ...field, required: true, nullable: false, ...(field.shape === "text" && { example: ADDRESS_PLACEHOLDER[source] }) })} />
    </DraftDialog>
  );
}
