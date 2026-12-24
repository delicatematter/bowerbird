// Setup's first step: what Radarr and Sonarr hold, and which Profile each of their quality profiles becomes.
import { useState, type Dispatch, type FormEvent, type ReactNode, type SetStateAction } from "react";
import { call, type OperationError } from "../api";
import { ButtonSecondary } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, ErrorWords, fieldOf, Loading, toOperationError, useAction, useChoices, useLoad, withCode } from "../common";
import { ADDRESS_PLACEHOLDER, connectionTyped, connectionsSave, keptConnection, urlShown, type Source } from "../compare-connection";
import { judged, useSecretList } from "../fields";
import { FormHold, SubmitButton, useHeld } from "../form-hold";
import { Help } from "../help";
import { restarted, type LiveMessage } from "../live";
import { enterStays } from "../modal";
import { inShadow } from "../nav";
import { imported, importWaits, modeAfterImport } from "../onboarding";
import { ProfileSelect } from "../profile-select";
import { SecretBox } from "../secret-box";
import { atFields, saveSettings } from "../settings-save";
import { arrInput, type Arr } from "../setup-arr";
import { TableRow } from "../table-row";
import type { ImportCheckOutput, ImportGetOutput, Mode, SaveFieldError, SettingsSaveInput, SourceFound } from "../types";
import { REQUIRED } from "../words";
import { ConnectionField } from "./CompareConnections";
import { fieldAt, useSettings } from "./SettingsBlocks";

export const ARR_SOURCES: { source: Source; name: string; titles: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films" },
  { source: "sonarr", name: "Sonarr", titles: "Shows" },
];

export const loadImport = () => call<ImportGetOutput>("import_get");

export const importRunChanged = (change: LiveMessage) =>
  (change.kind === "nudge" && change.nudge.name === "import") || (change.kind === "event" && change.event.name === "import_finished");

export type Fact = [label: string, value: number, tip?: string];

export function Facts({ rows }: { rows: Fact[] }) {
  return (
    <dl className="facts">
      {rows.map(([label, value, tip]) => (
        <div className="fact-group" key={label}>
          <dt>
            {label} {tip && <Help tip={tip} about={label} />}
          </dt>
          <dd>{value.toLocaleString("en-US")}</dd>
        </div>
      ))}
    </dl>
  );
}

function foundRows(titles: string, found: SourceFound): Fact[] {
  const rows: Fact[] = [
    [titles, found.titles],
    ["Files", found.files],
    ["Monitored", found.wanted],
    ["Locked", found.locked, "import.locked"],
  ];
  const lost: Fact[] = [
    ["Outside every Media path", found.outside],
    ["Not loaded", found.absent],
  ];
  return [...rows, ...lost.filter(([, count]) => count > 0)];
}

const PROFILE_COLUMNS: Columns = { name: "import-profiles", widths: [null, "72px", "232px"] };

/** An app's quality profiles, each with the Profile its films or shows get. */
function TheirProfiles(props: { app: string; titles: string; found: SourceFound; picked: Record<string, string>; onPick: (name: string, id: string) => void }) {
  const { app, titles, found, picked, onPick } = props;
  return (
    <ColumnTable columns={PROFILE_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>In {app}</th>
          <th className="num">{titles}</th>
          <th>Profile</th>
        </TableRow>
      </thead>
      <tbody>
        {found.profiles.map((theirs) => (
          <TableRow rowStyle="plain" key={theirs.name}>
            <td>{theirs.name}</td>
            <td className="num" data-label={titles}>{theirs.titles.toLocaleString("en-US")}</td>
            <td data-label="Profile">
              <ProfileSelect alone label={`Profile for ${theirs.name} of ${app}`} value={picked[theirs.name] ?? theirs.profile_id} onChange={(id) => onPick(theirs.name, id)} />
            </td>
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** Check is the one button to press until it has an answer; then it is there to ask again. */
function CheckButton({ again, disabled, ask }: { again: boolean; disabled: boolean; ask: () => Promise<undefined> }) {
  const held = useHeld();
  return again ? (
    <ButtonSecondary disabled={disabled || held} ask={ask}>
      Check again
    </ButtonSecondary>
  ) : (
    <SubmitButton disabled={disabled} onClick={() => void ask()}>
      Check
    </SubmitButton>
  );
}

/**
 * Radarr and Sonarr, either or both. Check counts what they hold; Next keeps their addresses and keys for Shadow and
 * goes on. The Media paths step, saved, brings their films and shows in.
 */
export function ImportStep(props: {
  mode?: Mode;
  ended: boolean;
  arr: Arr;
  onArr: Dispatch<SetStateAction<Arr>>;
  onNext: () => void;
  /** Goes on without either, after `before`. */
  skip: (before: () => Promise<unknown>) => ReactNode;
}) {
  const { mode, ended, arr, onArr, onNext, skip } = props;
  const choices = useChoices();
  const run = useLoad("import_get", loadImport, importRunChanged);
  const { given, found, profiles } = arr;
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<OperationError>();
  // The last run's own error is about what it was given.
  const [edited, setEdited] = useState(false);
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const settings = useSettings();
  const secrets = useSecretList();
  if (choices.status === "loading" || run.status === "loading" || settings.status === "loading" || secrets.status === "loading" || mode === undefined) return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  const keptOf = (source: Source) => (settings.status === "ready" && secrets.status === "ready" ? keptConnection(settings.value.values, secrets.value.secrets, source) : undefined);
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const shadow = inShadow(mode);
  const pinned = fieldAt(fields, "server.mode")?.pinned != null;
  const state = run.value;
  const kept = ARR_SOURCES.some(({ source }) => keptOf(source));
  const typed = ARR_SOURCES.some(({ source }) => arr.edited?.[`${source}.url`] || arr.edited?.[`${source}.api_key`]);
  const input = () => arrInput(arr, choices.value.new_want_profile_id);
  const shown = error ?? (edited ? undefined : state.error) ?? undefined;
  const field = fieldOf(shown);
  const errorAt = (key: string) => (shown && field?.[0] === key ? <ErrorWords error={{ ...shown, message: field[1] }} /> : undefined);
  const refusedAt = (setting: string) => refused.find((e) => e.field === setting)?.message;
  // One that did not answer may be asked again as it is.
  const aside = shown !== undefined && !judged(shown);
  const elsewhere = refused.filter((e) => !ARR_SOURCES.some(({ source }) => [`compare.${source}.url`, `compare.${source}.api_key`].includes(e.field)));
  const besideAny = field !== undefined && ARR_SOURCES.some(({ source }) => [`${source}_url`, `${source}_api_key`].includes(field[0]));
  const none = !ARR_SOURCES.some(({ source }) => given[source].url.trim());
  // No mark: what it found, or the error, shows above, and a mark in this line would move the next button.
  const check = () => {
    setChecking(true);
    setError(undefined);
    return call<ImportCheckOutput>("import_check", input())
      .then(
        (answer) => {
          onArr((now) => ({ ...now, found: answer }));
          return undefined;
        },
        (e: unknown) => {
          setError(toOperationError(e));
          return undefined;
        },
      )
      .finally(() => setChecking(false));
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    const { typed, edited: changed } = connectionTyped(given[source], keptOf(source), !!arr.edited?.[`${source}.url`], key, value);
    onArr({ ...arr, given: { ...given, [source]: typed }, edited: { ...arr.edited, ...(changed ? { [`${source}.${key}`]: true } : { [`${source}.url`]: false, [`${source}.api_key`]: false }) }, found: undefined });
    setError(undefined);
    setEdited(true);
    setRefused((old) => old.filter((e) => e.field !== `compare.${source}.${key}`));
    save.clear();
  };
  const settle = async (saving: SettingsSaveInput) => {
    const saved = await saveSettings(saving).catch(atFields(setRefused));
    if (saved.restarting) await restarted(saved.restart_in ?? 0);
  };
  // Only Shadow reads the addresses again, so only then are they kept.
  const next = () => {
    if (!found) return onNext();
    const turned = modeAfterImport({ given: true, kept, shadow, pinned, ended });
    const connections = shadow || kept || turned ? connectionsSave(given) : undefined;
    void save.run(async () => {
      // Before the addresses: Shadow imports by itself from its next poll on.
      await call<ImportGetOutput>("import_run", { ...input(), keep_only: true });
      if (connections) await settle({ ...connections, values: { ...connections.values, ...(turned && { "server.mode": turned }) } });
      onArr((now) => ({ ...now, edited: undefined }));
    }, onNext);
  };
  const without = async () => {
    const turned = modeAfterImport({ given: false, kept, shadow, pinned, ended });
    if (turned) await settle({ values: { "server.mode": turned } });
  };
  const waits = checking || state.running || save.pending;
  return (
    <form className="import-step" onKeyDown={enterStays} onSubmit={(event: FormEvent) => event.preventDefault()}>
      <FormHold>
        {!ended && (
          <p>
            Welcome to Bowerbird. Give it Radarr, Sonarr or both, and it brings in their films and shows. It changes nothing in them.
            {shadow && " You start in Shadow Mode: Bowerbird picks Releases and downloads nothing until you turn it off in the last step."}
          </p>
        )}
        <div className="import-sources">
          {ARR_SOURCES.map(({ source, name, titles }) => {
            const stored = keptOf(source);
            const keyless = given[source].url.trim() !== "" && given[source].api_key === "";
            const url = urlShown(given[source], stored, !!arr.edited?.[`${source}.url`]);
            const held = found?.[source];
            return (
              <fieldset key={source}>
                <legend>{name}</legend>
                <ConnectionField fields={fields} setting={`compare.${source}.url`} leaf="url" typed={url} changed={stored && url !== stored.url} error={errorAt(`${source}_url`) ?? refusedAt(`compare.${source}.url`)} aside={aside}>
                  <input
                    type="text"
                    className="text-long"
                    inputMode="url"
                    aria-label={`${name} url`}
                    autoFocus={source === "radarr"}
                    spellCheck={false}
                    placeholder={ADDRESS_PLACEHOLDER[source]}
                    value={url}
                    onChange={(e) => edit(source, "url", e.target.value)}
                  />
                </ConnectionField>
                <ConnectionField
                  fields={fields}
                  setting={`compare.${source}.api_key`}
                  leaf="api_key"
                  typed={given[source].api_key}
                  changed={stored && arr.edited?.[`${source}.api_key`] && given[source].api_key !== ""}
                  refusal={keyless ? REQUIRED : undefined}
                  // A key goes only to the address it was saved for (BEHAVIORS 9.7): settings_save refuses the kept one at
                  // another, and the import never reads it. So it is asked for before this field is left.
                  error={(keyless && stored?.keySet && REQUIRED) || errorAt(`${source}_api_key`) || refusedAt(`compare.${source}.api_key`)}
                  aside={aside}
                >
                  <SecretBox label={`${name} api_key`} stored={stored?.keySet ?? false} typed={given[source].api_key} onType={(text) => edit(source, "api_key", text)} />
                </ConnectionField>
                {held && <Facts rows={foundRows(titles, held)} />}
                {held && held.profiles.length > 0 && (
                  <TheirProfiles
                    app={name}
                    titles={titles}
                    found={held}
                    picked={profiles[source]}
                    onPick={(theirs, id) => onArr({ ...arr, profiles: { ...profiles, [source]: { ...profiles[source], [theirs]: id } } })}
                  />
                )}
              </fieldset>
            );
          })}
        </div>
        {shown && !besideAny && <ErrorBox error={shown} />}
        {elsewhere.length > 0 && (
          <ErrorBox>
            {elsewhere.map((e) => (
              <p key={e.field + e.message}>
                <code>{e.field}</code> {withCode(e.message)}
              </p>
            ))}
          </ErrorBox>
        )}
        {save.error && refused.length === 0 && <ErrorBox error={save.error} />}
        <p className="actions">
          {found && (
            <SubmitButton disabled={waits} onClick={next}>
              Next
            </SubmitButton>
          )}{" "}
          <CheckButton again={!!found} disabled={none || waits} ask={check} />{" "}
          {!found &&
            (kept || importWaits(state) || imported(state) || state.running ? (
              // What is typed is saved only once Check read it.
              <button type="button" disabled={waits || typed} onClick={onNext}>
                Next
              </button>
            ) : (
              skip(without)
            ))}
        </p>
      </FormHold>
    </form>
  );
}
