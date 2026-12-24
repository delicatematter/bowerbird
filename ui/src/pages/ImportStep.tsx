// Setup's first step: what Radarr and Sonarr hold, and which Profile each of their quality profiles becomes.
import { useEffect, useRef, useState, type Dispatch, type FormEvent, type ReactNode, type SetStateAction } from "react";
import { call, type OperationError } from "../api";
import { ButtonSecondary } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, ErrorWords, fieldOf, Loading, Spinner, StatePill, toOperationError, useAction, useChoices, useLoad, withCode } from "../common";
import { ADDRESS_PLACEHOLDER, connectionTyped, connectionsSave, keptConnection, urlShown, type Source } from "../compare-connection";
import { useSecretList } from "../fields";
import { ImportReels } from "../film";
import { FormHold } from "../form-hold";
import { Help } from "../help";
import { restarted, type LiveMessage } from "../live";
import { enterStays } from "../modal";
import { inShadow } from "../nav";
import { importDone, importShare, modeAfterImport, readUntil } from "../onboarding";
import { ProfileSelect } from "../profile-select";
import { SecretBox } from "../secret-box";
import { atFields, saveSettings } from "../settings-save";
import { arrInput, connected, foundWith, goesOnInput, isEdited, onlyOf, shownFound, toConnect, type Arr } from "../setup-arr";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import type { ImportCheckOutput, ImportGetOutput, Mode, SaveFieldError, SettingsSaveInput, SourceFound } from "../types";
import { CONNECTED_LABEL, IMPORTED_LABEL, REQUIRED } from "../words";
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

const foundRows = (titles: string, found: SourceFound): Fact[] => [
  [titles, found.titles],
  ["Files", found.files],
  ["Monitored", found.wanted],
  ["Locked", found.locked, "import.locked"],
];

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

/** How long the import's end is seen before Media paths opens. */
const ENDED_MS = 2000;
/** How often a running import is asked whether it ended. */
const ASK_MS = 1000;

/**
 * Radarr and Sonarr, either or both. Connect counts what each holds; Next keeps their addresses and keys and brings
 * their Titles in. Their files follow once the Media paths step is saved.
 */
export function ImportStep(props: {
  mode?: Mode;
  ended: boolean;
  /** Not gone on from yet: an import that runs is waited for, as after a reload. */
  follow: boolean;
  arr: Arr;
  onArr: Dispatch<SetStateAction<Arr>>;
  onNext: () => void;
  /** Goes on without either, after `before`. */
  skip: (before: () => Promise<unknown>) => ReactNode;
}) {
  const { mode, ended, arr, onArr, skip } = props;
  const choices = useChoices();
  const run = useLoad("import_get", loadImport, importRunChanged);
  const { given, found, profiles } = arr;
  const [asking, setAsking] = useState<ReadonlySet<Source>>(new Set());
  const [failed, setFailed] = useState<Partial<Record<Source, OperationError>>>({});
  // The last run's own error is about what it was given.
  const [edited, setEdited] = useState(false);
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const next = useStepNext(props.onNext);
  const settings = useSettings();
  const secrets = useSecretList();
  // An answer about values typed over since says nothing.
  const now = useRef(given);
  now.current = given;
  /** True once the import ended well: all of it is in, or it waits for what a later step gives. */
  const importEnds = async (): Promise<boolean> => {
    const state = await readUntil(loadImport, ({ running }) => !running, next.stands, () => new Promise((done) => setTimeout(done, ASK_MS)));
    return !!state && !state.error;
  };
  const running = run.status === "ready" && run.value.running;
  const following = props.follow && running && next.mark === undefined;
  useEffect(() => {
    if (following) next.press(importEnds, ENDED_MS);
  }, [following]);
  if (choices.status === "loading" || run.status === "loading" || settings.status === "loading" || secrets.status === "loading" || mode === undefined) return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  const keptOf = (source: Source) => (settings.status === "ready" && secrets.status === "ready" ? keptConnection(settings.value.values, secrets.value.secrets, source) : undefined);
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const shadow = inShadow(mode);
  const pinned = fieldAt(fields, "server.mode")?.pinned != null;
  const state = run.value;
  const kept = ARR_SOURCES.some(({ source }) => keptOf(source));
  const typed = ARR_SOURCES.some(({ source }) => isEdited(arr, source));
  const usual = choices.value.new_want_profile_id;
  const ran = edited ? undefined : (state.error ?? undefined);
  const errorOf = (source: Source) => failed[source] ?? ran;
  const errorAt = (source: Source, key: "url" | "api_key") => {
    const error = errorOf(source);
    const field = fieldOf(error);
    return error && field?.[0] === `${source}_${key}` ? <ErrorWords error={{ ...error, message: field[1] }} /> : undefined;
  };
  const refusedAt = (setting: string) => refused.find((e) => e.field === setting)?.message;
  const elsewhere = refused.filter((e) => !ARR_SOURCES.some(({ source }) => [`compare.${source}.url`, `compare.${source}.api_key`].includes(e.field)));
  // An error no field of its app shows.
  const loose = [...Object.values(failed), ...(ran ? [ran] : [])].filter((error) => !ARR_SOURCES.some(({ source }) => errorOf(source) === error && (errorAt(source, "url") || errorAt(source, "api_key"))));
  const apps = connected(arr);
  const tries = toConnect(arr);
  const busy = next.mark !== undefined || running;
  /** Asks each app by itself, so one that does not answer holds up nothing of the other. */
  const connect = async () => {
    setFailed({});
    setEdited(true);
    setAsking(new Set(tries));
    await Promise.all(
      tries.map(async (source) => {
        const sent = given[source];
        const same = () => now.current[source] === sent;
        await call<ImportCheckOutput>("import_check", arrInput(onlyOf(arr, [source]), usual)).then(
          (answer) => same() && onArr((was) => ({ ...was, found: foundWith(was.found, source, answer[source]) })),
          (error: unknown) => same() && setFailed((was) => ({ ...was, [source]: toOperationError(error) })),
        );
        setAsking((was) => new Set([...was].filter((one) => one !== source)));
      }),
    );
    return undefined;
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    const { typed, edited: changed } = connectionTyped(given[source], keptOf(source), !!arr.edited?.[`${source}.url`], key, value);
    onArr({
      ...arr,
      given: { ...given, [source]: typed },
      edited: { ...arr.edited, ...(changed ? { [`${source}.${key}`]: true } : { [`${source}.url`]: false, [`${source}.api_key`]: false }) },
      found: foundWith(found, source, null),
    });
    setFailed((was) => ({ ...was, [source]: undefined }));
    setEdited(true);
    setRefused((old) => old.filter((e) => e.field !== `compare.${source}.${key}`));
    save.clear();
  };
  const settle = async (saving: SettingsSaveInput) => {
    const saved = await saveSettings(saving).catch(atFields(setRefused));
    if (saved.restarting) await restarted(saved.restart_in ?? 0);
  };
  const apply = async (): Promise<boolean> => {
    // Kept from before: only a Profile picked since is left to keep.
    if (apps.length === 0) return save.run(() => call<ImportGetOutput>("import_run", { ...goesOnInput(arr), keep_only: true }));
    const from = onlyOf(arr, apps);
    const turned = modeAfterImport({ given: true, kept, shadow, pinned, ended });
    const connections = connectionsSave(from.given);
    setEdited(true);
    const started = await save.run(async () => {
      // Before the addresses: Shadow imports by itself from its next poll on.
      await call<ImportGetOutput>("import_run", { ...arrInput(from, usual), keep_only: true });
      if (connections) await settle({ ...connections, values: { ...connections.values, ...(turned && { "server.mode": turned }) } });
      onArr((was) => ({ ...was, edited: Object.fromEntries(Object.entries(was.edited ?? {}).filter(([key]) => !apps.some((app) => key.startsWith(app)))) }));
      await call<ImportGetOutput>("import_run", arrInput(from, usual)).catch(async (error: unknown) => {
        // Shadow's own import may have come first.
        if (!(await loadImport()).running) throw error;
      });
    });
    if (!started) return false;
    setEdited(false);
    return importEnds();
  };
  const without = async () => {
    if (!busy) onArr((was) => ({ ...was, found: undefined }));
    const turned = modeAfterImport({ given: false, kept: kept || importDone(state, false), shadow, pinned, ended });
    if (turned) await settle({ values: { "server.mode": turned } });
  };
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
            const held = shownFound(arr, state.found, source);
            const error = errorOf(source);
            // What Connect says of one app holds up nothing of the other.
            const aside = error !== undefined;
            // Until its lists are read, an import counts none; Connect counted them.
            const listing = busy && state.counts.films + state.counts.shows === 0 && apps.includes(source) && !!held?.titles;
            const share = listing ? { done: 0, of: held.titles } : busy ? importShare(source, state.counts) : undefined;
            return (
              <fieldset key={source} disabled={busy}>
                <legend>
                  {name}
                  <span className="app-mark">
                    {asking.has(source) ? (
                      <Spinner label={`Connecting ${name}`} />
                    ) : share ? (
                      <ImportReels {...share} />
                    ) : (
                      held && <StatePill state={{ word: state.found?.[source] && !isEdited(arr, source) && !state.error ? IMPORTED_LABEL : CONNECTED_LABEL }} />
                    )}
                  </span>
                </legend>
                <ConnectionField fields={fields} setting={`compare.${source}.url`} leaf="url" typed={url} changed={stored && url !== stored.url} error={errorAt(source, "url") ?? refusedAt(`compare.${source}.url`)} aside={aside}>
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
                  error={(keyless && stored?.keySet && REQUIRED) || errorAt(source, "api_key") || refusedAt(`compare.${source}.api_key`)}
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
        {[...new Set(loose)].map((error) => error && <ErrorBox key={error.message} error={error} />)}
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
        <StepButtons
          next={next}
          // What is typed is saved only once Connect read it.
          disabled={asking.size > 0 || (apps.length === 0 && (typed || !(kept || importDone(state, false))))}
          onNext={() => next.press(apply, apps.length > 0 ? ENDED_MS : undefined)}
          before={
            <ButtonSecondary disabled={tries.length === 0 || busy} ask={connect}>
              Connect
            </ButtonSecondary>
          }
          skip={skip(without)}
        />
      </FormHold>
    </form>
  );
}
