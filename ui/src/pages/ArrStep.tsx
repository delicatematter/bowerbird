// Setup's first step: what they hold, and which Profile each of theirs becomes.
import { useState, type Dispatch, type FormEvent, type ReactNode, type SetStateAction } from "react";
import { call, type OperationError } from "../api";
import { ButtonSecondary } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, ErrorWords, fieldOf, Loading, PathName, toOperationError, useAction, useChoices, useLoad, useMediaPaths, withCode } from "../common";
import { ADDRESS_PLACEHOLDER, START_IN_SHADOW, connectionTyped, connectionsSave, keptConnection, urlShown, type Source } from "../compare-connection";
import { judged, useSecretList } from "../fields";
import { FormHold, SubmitButton, useHeld } from "../form-hold";
import { GoActive } from "../go-active";
import { Help } from "../help";
import { restarted, type LiveMessage } from "../live";
import { enterStays } from "../modal";
import { inShadow } from "../nav";
import { imported } from "../onboarding";
import { ListHead } from "../page-head";
import { ProfileSelect } from "../profile-select";
import { SecretBox } from "../secret-box";
import { atFields, saveSettings } from "../settings-save";
import { arrInput, foldersPlaced, type Arr } from "../setup-arr";
import { TableRow } from "../table-row";
import type { ImportCheckOutput, ImportCounts, ImportGetOutput, Mode, SaveFieldError, SettingsSaveInput, SkipReason, SourceFound } from "../types";
import { REQUIRED } from "../words";
import { ConnectionField } from "./CompareConnections";
import { fieldAt, useSettings } from "./SettingsBlocks";
import { UnseenFolders } from "./UnseenFolders";

export const ARR_SOURCES: { source: Source; name: string; titles: string }[] = [
  { source: "radarr", name: "Radarr", titles: "Films" },
  { source: "sonarr", name: "Sonarr", titles: "Shows" },
];

export const loadImport = () => call<ImportGetOutput>("import_get");

export const importRunChanged = (change: LiveMessage) =>
  (change.kind === "nudge" && change.nudge.name === "import") || (change.kind === "event" && change.event.name === "import_finished");

type Fact = [label: string, value: number, tip?: string];

function Facts({ rows }: { rows: Fact[] }) {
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
    ["Not mounted", found.absent],
  ];
  return [...rows, ...lost.filter(([, count]) => count > 0)];
}

const SKIP_LABEL: Record<SkipReason, string> = {
  no_ids: "Skipped, no ids",
  removed: "Skipped, removed here",
  files_elsewhere: "Skipped, files elsewhere",
  unmonitored: "Skipped, unmonitored",
  nothing_wanted: "Skipped, nothing wanted",
  ended: "Skipped, ended",
  locked: "Skipped, Locked",
};

function resultRows(counts: ImportCounts): Fact[] {
  const skipped = Object.entries(counts.skipped_by) as [SkipReason, number][];
  const rows: Fact[] = [
    ["Titles added", counts.titles_added],
    ["Wants added", counts.wants_added],
    ["Locked", counts.locked],
    ["Files adopted", counts.files_adopted],
    ["Files known", counts.files_known],
    ["Files moved", counts.files_moved],
    ["Outside every Media path", counts.files_outside],
    ["Not on disk", counts.files_not_found],
    ["Not mounted", counts.files_absent],
    ["Tags added", counts.tags_added],
    ...skipped.map(([reason, n]): Fact => [SKIP_LABEL[reason], n]),
  ];
  return rows.filter(([label, value]) => value > 0 || label === "Files adopted" || label === "Wants added");
}

/** How far the import is, or what the last one did; nothing before the first. A restart forgets its counts. */
export function ImportRan({ state }: { state: ImportGetOutput }) {
  const forgotten = state.finished_at === null && !state.running;
  if (forgotten && !imported(state)) return null;
  return (
    <section aria-label="Import">
      <h2>
        {state.running ? "Importing" : state.error ? "Stopped" : "Imported"}{" "}
        {!forgotten && (
          <span className="count">
            {state.counts.done} of {state.counts.films + state.counts.shows}
          </span>
        )}
      </h2>
      {!forgotten && <Facts rows={resultRows(state.counts)} />}
      {state.outside.length > 0 && (
        <details>
          <summary>Outside every Media path</summary>
          <ul>
            {state.outside.map((path) => (
              <li key={path}>
                <code>{path}</code>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

function HeldButton({ primary, disabled, ask, children }: { primary: boolean; disabled: boolean; ask: () => Promise<undefined>; children: string }) {
  const held = useHeld();
  return primary ? (
    <SubmitButton disabled={disabled} onClick={() => void ask()}>
      {children}
    </SubmitButton>
  ) : (
    <ButtonSecondary disabled={disabled || held} ask={ask}>
      {children}
    </ButtonSecondary>
  );
}

/** Next saves the addresses in Shadow, so it waits on them then. */
function HeldNext({ disabled, held: saves, onClick }: { disabled: boolean; held: boolean; onClick: () => void }) {
  const held = useHeld() && saves;
  return (
    <button type="button" disabled={disabled || held} onClick={onClick}>
      Next
    </button>
  );
}

const PROFILE_COLUMNS: Columns = { name: "import-profiles", widths: [null, "140px", "100px", "260px"], narrow: [null, "90px", "80px", "260px"] };

/**
 * Radarr and Sonarr, either or both. Check counts what they hold. With a Media path, Import brings it in here; with
 * none yet, Next goes on and the Media paths step imports. The key stays in this page, and is kept only in Shadow.
 */
export function ArrStep({ mode, arr, onArr, onNext, skip }: { mode?: Mode; arr: Arr; onArr: Dispatch<SetStateAction<Arr>>; onNext: () => void; skip: ReactNode }) {
  const choices = useChoices();
  const run = useLoad("import_get", loadImport, importRunChanged);
  const media_paths = useMediaPaths();
  const { given, found, folders, profiles } = arr;
  const [busy, setBusy] = useState<"check" | "import">();
  const [error, setError] = useState<OperationError>();
  // The last run's own error is about what it was given.
  const [edited, setEdited] = useState(false);
  // From the click until this process's mode is read again after the restart.
  const [turning, setTurning] = useState(false);
  const [going, setGoing] = useState(false);
  const shadow = turning || (mode !== undefined && inShadow(mode));
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const settings = useSettings();
  const secrets = useSecretList();
  const keptOf = (source: Source) => (settings.status === "ready" && secrets.status === "ready" ? keptConnection(settings.value.values, secrets.value.secrets, source) : undefined);
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const modeField = fieldAt(fields, "server.mode");
  if (choices.status === "loading" || run.status === "loading" || media_paths.status === "loading" || settings.status === "loading" || secrets.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (media_paths.status === "failed") return <ErrorBox error={media_paths.error} />;
  const state = run.value;
  const mediaPathIds = media_paths.value.media_paths.map((media_path) => media_path.media_path_id);
  const pathless = mediaPathIds.length === 0;
  const input = () => arrInput(arr, choices.value.new_want_profile_id);
  const touched = () => {
    setError(undefined);
    setEdited(true);
  };
  const map = (source: Source, folder: string, mediaPathId: string) => {
    const next = { ...folders[source] };
    if (mediaPathId) next[folder] = mediaPathId;
    else delete next[folder];
    onArr({ ...arr, folders: { ...folders, [source]: next } });
    touched();
  };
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
    setBusy("check");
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
      .finally(() => setBusy(undefined));
  };
  const bringIn = () => {
    setBusy("import");
    setError(undefined);
    setEdited(false);
    call<ImportGetOutput>("import_run", input())
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(undefined));
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    const { typed, edited: changed } = connectionTyped(given[source], keptOf(source), !!arr.edited?.[`${source}.url`], key, value);
    onArr({ ...arr, given: { ...given, [source]: typed }, edited: { ...arr.edited, ...(changed ? { [`${source}.${key}`]: true } : { [`${source}.url`]: false, [`${source}.api_key`]: false }) }, found: undefined });
    touched();
    setRefused((old) => old.filter((e) => e.field !== `compare.${source}.${key}`));
    save.clear();
  };
  const ran = state.finished_at !== null || state.running || state.unseen.length > 0 || imported(state);
  const kept = !found && ARR_SOURCES.some(({ source }) => keptOf(source));
  const settle = async (saving: SettingsSaveInput) => {
    const saved = await saveSettings(saving).catch(atFields(setRefused));
    if (saved.restarting) await restarted(saved.restart_in ?? 0);
    return true;
  };
  // At once, not at Next: the import and every later step then run in the mode chosen.
  const turn = (on: boolean) => {
    if (!on) return setGoing(true);
    setTurning(true);
    void save.run(() => settle(START_IN_SHADOW), setTurning).then((worked) => worked || setTurning(false));
  };
  // Shadow reads the addresses from now on, so one that does not answer is shown here, not saved.
  const next = () => {
    const saving = shadow ? connectionsSave(given) : undefined;
    if (!saving) return onNext();
    void save.run(
      async () => {
        if (!found) {
          setError(undefined);
          try {
            const answer = await call<ImportCheckOutput>("import_check", input());
            onArr((now) => ({ ...now, found: answer }));
          } catch (e) {
            setError(toOperationError(e));
            return false;
          }
        }
        // Before the addresses: Shadow imports by itself from its next poll on.
        await call<ImportGetOutput>("import_run", { ...input(), keep_only: true });
        await settle(saving);
        onArr((now) => ({ ...now, edited: undefined }));
        return true;
      },
      (done) => done && onNext(),
    );
  };
  const waits = busy !== undefined || state.running || save.pending;
  const theirProfiles = ARR_SOURCES.flatMap(({ source, name }) => (found?.[source]?.profiles ?? []).map((theirs) => ({ ...theirs, source, app: name })));
  const theirFolders = pathless ? [] : ARR_SOURCES.flatMap(({ source, name }) => (found?.[source]?.root_folders ?? []).map((folder) => ({ ...folder, source, app: name })));
  return (
    <>
      <form className="import-step" onKeyDown={enterStays} onSubmit={(event: FormEvent) => event.preventDefault()}>
        <FormHold>
          <p>
            Welcome to Bowerbird. In Shadow Mode, it picks Releases but acts on none of them. The Compare page shows where its picks differ from those of Radarr and Sonarr. Turn on Start in Shadow to try it first.
          </p>
          <div className="import-sources">
            {ARR_SOURCES.map(({ source, name, titles }) => {
              const stored = keptOf(source);
              const keyless = given[source].url.trim() !== "" && given[source].api_key === "";
              const url = urlShown(given[source], stored, !!arr.edited?.[`${source}.url`]);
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
                  {found?.[source] && <Facts rows={foundRows(titles, found[source])} />}
                </fieldset>
              );
            })}
          </div>
          {shown && !besideAny && <ErrorBox error={shown} />}
          {theirProfiles.length > 0 && (
            <div>
              <ListHead title="Profiles" />
              <ColumnTable columns={PROFILE_COLUMNS} className="stack import-table">
                <thead>
                  <TableRow rowStyle="head">
                    <th>In Radarr and Sonarr</th>
                    <th>From</th>
                    <th className="num">Titles</th>
                    <th>Profile</th>
                  </TableRow>
                </thead>
                <tbody>
                  {theirProfiles.map(({ source, app, name, titles, profile_id }) => (
                    <TableRow rowStyle="plain" key={source + name}>
                      <td>{name}</td>
                      <td data-label="From">{app}</td>
                      <td className="num" data-label="Titles">
                        {titles.toLocaleString("en-US")}
                      </td>
                      <td data-label="Profile">
                        <ProfileSelect
                          brief
                          label={`Profile for ${name} of ${app}`}
                          value={profiles[source][name] ?? profile_id}
                          onChange={(id) => {
                            onArr({ ...arr, profiles: { ...profiles, [source]: { ...profiles[source], [name]: id } } });
                            touched();
                          }}
                        />
                      </td>
                    </TableRow>
                  ))}
                </tbody>
              </ColumnTable>
            </div>
          )}
          {theirFolders.length > 0 && (
            <div>
              <ListHead title="Root folders" />
              <ColumnTable columns={PROFILE_COLUMNS} className="stack import-table">
                <thead>
                  <TableRow rowStyle="head">
                    <th>In Radarr and Sonarr</th>
                    <th>From</th>
                    <th className="num">Titles</th>
                    <th>Media path</th>
                  </TableRow>
                </thead>
                <tbody>
                  {theirFolders.map(({ source, app, path, titles, media_path_id }) => (
                    <TableRow rowStyle="plain" key={source + path}>
                      <td>
                        <PathName path={path} />
                      </td>
                      <td data-label="From">{app}</td>
                      <td className="num" data-label="Titles">
                        {titles.toLocaleString("en-US")}
                      </td>
                      <td data-label="Media path">
                        <select aria-label={`Media path for ${path}`} value={folders[source][path] ?? media_path_id ?? ""} onChange={(e) => map(source, path, e.target.value)}>
                          {media_path_id === null && <option value="">None</option>}
                          {mediaPathIds.map((id) => (
                            <option key={id} value={id}>
                              {id}
                            </option>
                          ))}
                        </select>
                      </td>
                    </TableRow>
                  ))}
                </tbody>
              </ColumnTable>
            </div>
          )}
          <label className="check">
            <Checkbox type="switch" on={shadow} label="Start in Shadow" disabled={mode === undefined || modeField?.pinned != null || busy !== undefined || state.running} busy={save.pending} onChange={turn} /> Start in Shadow
          </label>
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
          <ImportRan state={state} />
          <UnseenFolders
            unseen={state.unseen}
            onPlaced={(placed) => onArr((now) => ({ ...now, folders: foldersPlaced(now.folders, placed, media_paths.value.media_paths.map((one) => ({ id: one.media_path_id, path: one.path }))) }))}
          />
          <p className="actions">
            {found && (
              <SubmitButton disabled={waits} onClick={pathless ? next : bringIn}>
                {pathless ? "Next" : "Import"}
              </SubmitButton>
            )}{" "}
            <HeldButton primary={!found} disabled={none || waits} ask={check}>
              {found ? "Check again" : "Check"}
            </HeldButton>{" "}
            {(pathless ? kept : ran || shadow) ? <HeldNext disabled={state.running || state.unseen.length > 0 || save.pending} held={shadow} onClick={next} /> : skip}
          </p>
        </FormHold>
      </form>
      {going && <GoActive onClose={() => setGoing(false)} onSwitched={() => setTurning(false)} />}
    </>
  );
}
