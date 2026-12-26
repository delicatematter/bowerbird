// Setup's first step: what Radarr and Sonarr hold, and which Profile each of their quality profiles becomes.
import { useEffect, useRef, useState, type Dispatch, type FormEvent, type ReactNode, type SetStateAction } from "react";
import { call, type OperationError } from "../api";
import { AskingButton, type Asked } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, fieldOf, Loading, StatePill, toOperationError, useAction, useChoices, useLoad, withCode } from "../common";
import { ADDRESS_PLACEHOLDER, connectionTyped, connectionsSave, keptConnection, urlShown, type Source } from "../compare-connection";
import { ConnectAnswer } from "../connect-button";
import { useSecretList } from "../fields";
import { Help } from "../help";
import { restarted, type LiveMessage } from "../live";
import { enterStays } from "../modal";
import { inShadow } from "../nav";
import { canTickName, namesSave, nameTicked, sourceExample, usedInstead } from "../naming";
import { importDone, importGiven, importShare, modeAfterImport, readUntil } from "../onboarding";
import { ProfileSelect } from "../profile-select";
import { Progress } from "../progress";
import { doneOf } from "../scan-progress";
import { reachedAsked } from "../reach";
import { SecretBox } from "../secret-box";
import { atFields, saveSettings } from "../settings-save";
import { arrInput, connected, connectionLacks, foundWith, goesOnInput, isAsked, isEdited, isFilled, onlyOf, ruleSetsSave, ruleTicked, shownFound, typedOver, type Arr } from "../setup-arr";
import { RuleIf, RuleThen } from "../tag-rule-words";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import type { CompareTestOutput, ImportCheckOutput, ImportGetOutput, Mode, SaveFieldError, SettingsSaveInput, SourceFound, SourceList, SourceName, SourceTagRule } from "../types";
import { canTick, listsInput, listTicked, takesMore } from "../lists";
import { choiceWords, IMPORTED_LABEL, LIST_NEEDS_KEY, LIST_TAKES_TOO, listAdvice, listLeftOut, NAME_LEFT_OUT, REQUIRED, RULE_LEFT_OUT, SOURCE_NAME } from "../words";
import { ConnectionField } from "./CompareConnections";
import { fieldAt, useSettings } from "./SettingsBlocks";
import { useRuleSets } from "./TagRules";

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
  ["Monitored", found.wanted],
  ["Locked", found.locked, "import.locked"],
  ...((found.lists ?? []).length > 0 ? [["Lists", found.lists.length] satisfies Fact] : []),
  ...((found.tag_rules ?? []).length > 0 ? [["Tag rules", found.tag_rules.length] satisfies Fact] : []),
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

const RULE_COLUMNS: Columns = { name: "import-rules", widths: ["20%", null, "26%", "72px"] };

/** An app's rules that give tags, each with a tick; that each is about its own films or shows goes unsaid. One Bowerbird cannot say has why in place of what it tests. */
function TheirRules(props: { app: string; found: SourceFound; ticked: (rule: SourceTagRule) => boolean; onTick: (name: string, on: boolean) => void }) {
  return (
    <ColumnTable columns={RULE_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Tag rule</th>
          <th>If</th>
          <th>Then add</th>
          <th>Import</th>
        </TableRow>
      </thead>
      <tbody>
        {props.found.tag_rules.map((one) => (
          <TableRow rowStyle={one.left_out ? "off" : "plain"} key={one.rule.name}>
            <td>{one.rule.name}</td>
            <td data-label="If">{one.left_out ? <span className="tag type-small tone-bad">{RULE_LEFT_OUT[one.left_out]}</span> : <RuleIf rule={{ ...one.rule, conditions: one.rule.conditions.filter(({ fact }) => fact !== "kind") }} />}</td>
            <td data-label="Then add">
              <RuleThen rule={one.rule} adds />
            </td>
            <td data-label="Import">
              {!one.left_out && <Checkbox type="inside-table-row" on={props.ticked(one)} label={`Import ${one.rule.name} of ${props.app}`} onChange={(on) => props.onTick(one.rule.name, on)} />}
            </td>
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

const LIST_COLUMNS: Columns = { name: "import-lists", widths: ["40%", null, "72px"] };

/** An app's lists, each with a tick; one of a kind Bowerbird does not read has why in place of its kind. */
function TheirLists(props: { app: string; lists: SourceList[]; ticked: (one: SourceList) => boolean; more: (one: SourceList) => string | undefined; onTick: (name: string, on: boolean) => void }) {
  return (
    <ColumnTable columns={LIST_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>List</th>
          <th>Kind</th>
          <th>Import</th>
        </TableRow>
      </thead>
      <tbody>
        {props.lists.map((one) => (
          <TableRow rowStyle={one.left_out ? "off" : "plain"} key={one.name}>
            <td>{one.name}</td>
            <td data-label="Kind">
              {one.kind === null ? (
                <span className="tag type-small tone-bad">{listLeftOut(one)}</span>
              ) : (
                <>
                  {choiceWords(one.kind)} {one.needs_key ? <span className="tag type-small">{LIST_NEEDS_KEY}</span> : one.off && <span className="tag type-small">Off</span>}
                  {props.more(one) && <span className="cell-note">{props.more(one)}</span>}
                </>
              )}
              {listAdvice(one) && <span className="cell-note">{listAdvice(one)}</span>}
            </td>
            <td data-label="Import">
              {!one.left_out && <Checkbox type="inside-table-row" on={props.ticked(one)} disabled={!canTick(one)} label={`Import list ${one.name} of ${props.app}`} onChange={(on) => props.onTick(one.name, on)} />}
            </td>
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

const NAME_COLUMNS: Columns = { name: "import-names", widths: ["132px", null, "35%", "72px"] };

/** What stands in a name without a space around it; one inside brackets does not count. */
const RUN = /((?:\{(?:[^{}]|\{[^{}]*\})*\}|\[[^[\]{}]*\]|[^\s{}])+)/;

/** A name or its format, wrapped at its spaces and between two brackets. */
const Name = ({ text }: { text: string }) =>
  text.split(RUN).map((run, at) =>
    at % 2 === 0
      ? run
      : run.split(/(?<=[}\]])(?=[{[])/).map((part, index) => (
          <span key={`${at}.${index}`} className="name-run">
            {part}
          </span>
        )),
  );

/** An app's names for folders and files, each with a tick and what it becomes here, or why it stays out. */
function TheirNames(props: { app: string; names: SourceName[]; instead: (name: SourceName) => string; ticked: (name: SourceName) => boolean; can: (name: SourceName) => boolean; onTick: (name: string, on: boolean) => void }) {
  return (
    <ColumnTable columns={NAME_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Name</th>
          <th>In {props.app}</th>
          <th>Here</th>
          <th>Import</th>
        </TableRow>
      </thead>
      <tbody>
        {props.names.map((one) => {
          const gives = sourceExample(one);
          return (
            <TableRow rowStyle={one.left_out ? "off" : "plain"} key={one.name}>
              <td>{SOURCE_NAME[one.name]}</td>
              <td data-label={`In ${props.app}`}>
                <code>
                  <Name text={one.theirs} />
                </code>
              </td>
              <td data-label="Here">
                {one.left_out ? <span className="tag type-small tone-bad">{NAME_LEFT_OUT[one.left_out]}</span> : <code><Name text={one.format ?? ""} /></code>}
                {gives !== undefined && <span className="cell-note"><Name text={gives} /></span>}
                {one.left_out && <span className="cell-note">Used instead: <Name text={props.instead(one)} /></span>}
                {one.other_ids.length > 0 && <span className="cell-note">{one.name.startsWith("film") ? "TMDB" : "TheTVDB"} id in place of <code><Name text={one.other_ids.join(" ")} /></code></span>}
                {one.without.length > 0 && <span className="cell-note">Left out: <code><Name text={one.without.join(" ")} /></code></span>}
              </td>
              <td data-label="Import">
                {!one.left_out && <Checkbox type="inside-table-row" on={props.ticked(one)} disabled={!props.can(one)} label={`Import ${props.app}: ${SOURCE_NAME[one.name]}`} onChange={(on) => props.onTick(one.name, on)} />}
              </td>
            </TableRow>
          );
        })}
      </tbody>
    </ColumnTable>
  );
}

/** Why `source` was not read; undefined for an error that is not about it. */
function whyNot(source: Source, error: OperationError | undefined): string | undefined {
  const [field, words] = fieldOf(error) ?? [];
  if (!field?.startsWith(`${source}_`)) return undefined;
  return words;
}

/** How long the import's end is seen before Media paths opens. */
const ENDED_MS = 2000;
/** How often a running import is asked whether it ended. */
const ASK_MS = 1000;

/**
 * Radarr and Sonarr, either or both. Connect counts what each holds, and saves nothing: a saved address starts Shadow's
 * own import. Next keeps their addresses and keys and brings their Titles in. Their files follow once the Media paths step is saved.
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
  /** What the last Connect came to for each app, until its fields are edited. */
  const [answers, setAnswers] = useState<Partial<Record<Source, Asked>>>({});
  // The last run's own error is about what it was given.
  const [edited, setEdited] = useState(false);
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const save = useAction();
  const next = useStepNext(props.onNext);
  const settings = useSettings();
  const secrets = useSecretList();
  const ruleSets = useRuleSets();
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
  if (choices.status === "loading" || run.status === "loading" || settings.status === "loading" || secrets.status === "loading" || ruleSets.status === "loading" || mode === undefined) return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (ruleSets.status === "failed") return <ErrorBox error={ruleSets.error} />;
  const sets = ruleSets.value;
  const keptOf = (source: Source) => (settings.status === "ready" && secrets.status === "ready" ? keptConnection(settings.value.values, secrets.value.secrets, source) : undefined);
  const fields = settings.status === "ready" ? settings.value.fields : [];
  const shadow = inShadow(mode);
  const pinned = fieldAt(fields, "server.mode")?.pinned != null;
  const state = run.value;
  const kept = ARR_SOURCES.some(({ source }) => keptOf(source));
  const typed = ARR_SOURCES.some(({ source }) => typedOver(arr, source, !!keptOf(source)));
  const usual = choices.value.new_want_profile_id;
  const ran = edited ? undefined : (state.error ?? undefined);
  const refusedAt = (setting: string) => refused.find((e) => e.field === setting)?.message;
  const elsewhere = refused.filter((e) => !ARR_SOURCES.some(({ source }) => [`compare.${source}.url`, `compare.${source}.api_key`].includes(e.field)));
  // An error that names no app, so no Connect says it.
  const loose = ARR_SOURCES.some(({ source }) => whyNot(source, ran)) ? undefined : ran;
  const apps = connected(arr);
  const bothFound: ImportCheckOutput = { radarr: shownFound(arr, state.found, "radarr"), sonarr: shownFound(arr, state.found, "sonarr") };
  const busy = next.mark !== undefined || running;
  const asked = ARR_SOURCES.map(({ source }) => source).filter((source) => isAsked(arr, source, !!keptOf(source)?.keySet));
  /** What stands under an app's fields. */
  const answerOf = (source: Source): Asked | "asking" | undefined => {
    const why = whyNot(source, ran);
    return asking.has(source) ? "asking" : why ? { ok: false, reason: why } : (answers[source] ?? (shownFound(arr, state.found, source) ? { ok: true } : undefined));
  };
  /** Asks one app by itself, so each shows its answer as it comes. `test` asks the saved connections. */
  const ask = async (source: Source, test: () => Promise<CompareTestOutput>): Promise<Asked | undefined> => {
    const sent = given[source];
    const same = () => now.current[source] === sent;
    const answered = (found: ImportCheckOutput[Source]) => same() && onArr((was) => ({ ...was, found: foundWith(was.found, source, found) }));
    // Kept and not typed over: its key is never read back, so its saved connection is asked.
    if (!isFilled(sent)) {
      const answer = await test().then(
        (tested) => reachedAsked(tested[source]),
        (error: unknown) => reachedAsked(undefined, toOperationError(error)),
      );
      return answer === "asking" || !same() ? undefined : answer;
    }
    try {
      const answer = await call<ImportCheckOutput>("import_check", arrInput(onlyOf(arr, [source]), usual));
      answered(answer[source]);
      return same() ? { ok: true } : undefined;
    } catch (thrown: unknown) {
      const error = toOperationError(thrown);
      answered(null);
      return same() ? { ok: false, reason: whyNot(source, error) ?? error.message } : undefined;
    }
  };
  /** Connect: every app that can be asked, both at once. */
  const connect = () => {
    if (asking.size > 0) return;
    setEdited(true);
    setAsking(new Set(asked));
    // One call tests both saved connections.
    let tested: Promise<CompareTestOutput> | undefined;
    const test = () => (tested ??= call<CompareTestOutput>("compare_test"));
    for (const source of asked) {
      void ask(source, test).then((answer) => {
        setAnswers((was) => ({ ...was, [source]: answer }));
        setAsking((was) => new Set([...was].filter((one) => one !== source)));
      });
    }
  };
  const edit = (source: Source, key: "url" | "api_key", value: string) => {
    const { typed, edited: changed } = connectionTyped(given[source], keptOf(source), !!arr.edited?.[`${source}.url`], key, value);
    onArr({
      ...arr,
      given: { ...given, [source]: typed },
      edited: { ...arr.edited, ...(changed ? { [`${source}.${key}`]: true } : { [`${source}.url`]: false, [`${source}.api_key`]: false }) },
      found: foundWith(found, source, null),
    });
    setEdited(true);
    setAnswers((was) => ({ ...was, [source]: undefined }));
    setRefused((old) => old.filter((e) => e.field !== `compare.${source}.${key}`));
    save.clear();
  };
  const settle = async (saving: SettingsSaveInput) => {
    const saved = await saveSettings(saving).catch(atFields(setRefused));
    if (saved.restarting) await restarted(saved.restart_in ?? 0);
  };
  /** Before their Titles come in, so each takes its Tags from the rules at once, and its folder the names. */
  const keepRules = async () => {
    const shown = Object.fromEntries(ARR_SOURCES.map(({ source }) => [source, shownFound(arr, state.found, source)])) as ImportCheckOutput;
    const config = ruleSetsSave(arr, shown, sets, state.found);
    const names = settings.status === "ready" ? namesSave(arr, shown, settings.value, state.found) : {};
    if (config.length > 0 || names.values || names.reset) await settle({ ...names, ...(config.length > 0 && { config, retag: true }) });
  };
  const apply = async (): Promise<boolean> => {
    // Kept from before: only a Profile picked or a rule ticked since is left to keep.
    if (apps.length === 0)
      return save.run(async () => {
        await call<ImportGetOutput>("import_run", { ...goesOnInput(arr), keep_only: true });
        await keepRules();
      });
    const from = onlyOf(arr, apps);
    const turned = modeAfterImport({ given: true, kept, shadow, pinned, ended });
    const connections = connectionsSave(from.given);
    setEdited(true);
    const started = await save.run(async () => {
      // Before the addresses: Shadow imports by itself from its next poll on.
      await call<ImportGetOutput>("import_run", { ...arrInput(from, usual), ...listsInput(from), keep_only: true });
      await keepRules();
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
      {!ended && (
        <p>
          Welcome to Bowerbird. Give it Radarr, Sonarr or both, and it brings in their films and shows.
          {shadow && " You start in Shadow Mode: Bowerbird picks Releases and downloads nothing until you turn it off in the last step."}
        </p>
      )}
      <div className="import-sources">
        {ARR_SOURCES.map(({ source, name, titles }) => {
          const stored = keptOf(source);
          const lacks = connectionLacks(arr, source, !!stored);
          const url = urlShown(given[source], stored, !!arr.edited?.[`${source}.url`]);
          const held = shownFound(arr, state.found, source);
          const imported = !!held && !!state.found?.[source] && !isEdited(arr, source) && !state.error;
          // Until its lists are read, an import counts none; Connect counted them.
          const listing = busy && state.counts.films + state.counts.shows === 0 && apps.includes(source) && !!held?.titles;
          const share = listing ? { done: 0, of: held.titles } : busy ? importShare(source, state.counts) : undefined;
          return (
            <fieldset key={source} disabled={busy}>
              <legend>
                {name}
                <span className="app-mark">
                  {share ? <Progress style="reel" value={share.done} total={share.of} label={doneOf(share.done, share.of)} /> : imported && <StatePill state={{ word: IMPORTED_LABEL }} />}
                </span>
              </legend>
              <ConnectionField fields={fields} setting={`compare.${source}.url`} leaf="url" typed={url} changed={stored && url !== stored.url} required={!!stored || given[source].api_key !== ""} refusal={lacks.url ? REQUIRED : undefined} error={refusedAt(`compare.${source}.url`)}>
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
                required={given[source].url.trim() !== ""}
                refusal={lacks.api_key ? REQUIRED : undefined}
                // A key goes only to the address it was saved for (BEHAVIORS 9.7): settings_save refuses the kept one at
                // another, and the import never reads it. So it is asked for before this field is left.
                error={(lacks.api_key && stored?.keySet && REQUIRED) || refusedAt(`compare.${source}.api_key`)}
              >
                <SecretBox label={`${name} api_key`} stored={stored?.keySet ?? false} typed={given[source].api_key} onType={(text) => edit(source, "api_key", text)} />
              </ConnectionField>
              <ConnectAnswer asked={answerOf(source)} />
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
              {held && (held.lists ?? []).length > 0 && (
                <TheirLists
                  app={name}
                  lists={held.lists}
                  ticked={(one) => listTicked(arr, source, one)}
                  more={(one) => (takesMore(arr, bothFound, source, one) ? LIST_TAKES_TOO[source] : undefined)}
                  onTick={(one, on) => onArr({ ...arr, lists: { ...arr.lists, [source]: { ...arr.lists?.[source], [one]: on } } })}
                />
              )}
              {held && (held.tag_rules ?? []).length > 0 && (
                <TheirRules
                  app={name}
                  found={held}
                  ticked={(rule) => ruleTicked(arr, sets, source, rule, state.found)}
                  onTick={(rule, on) => onArr({ ...arr, rules: { ...arr.rules, [source]: { ...arr.rules?.[source], [rule]: on } } })}
                />
              )}
              {held && settings.status === "ready" && (held.names ?? []).length > 0 && (
                <TheirNames
                  app={name}
                  names={held.names}
                  instead={(one) => usedInstead(settings.value, one)}
                  ticked={(one) => nameTicked(arr, settings.value, source, one, state.found)}
                  can={(one) => canTickName(settings.value, one)}
                  onTick={(one, on) => onArr({ ...arr, names: { ...arr.names, [source]: { ...arr.names?.[source], [one]: on } } })}
                />
              )}
            </fieldset>
          );
        })}
      </div>
      {loose && <ErrorBox error={loose} />}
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
        work={
          <AskingButton waits={asking.size > 0} disabled={busy || asked.length === 0} onClick={connect}>
            Connect
          </AskingButton>
        }
        // What is typed is saved only once Connect read it.
        now={{ given: importGiven({ connected: apps.length > 0, kept: ARR_SOURCES.filter(({ source }) => keptOf(source)).map(({ source }) => ({ answer: answerOf(source) })), typed, imported: importDone(state, false) }), asking: asking.size > 0 }}
        onNext={() => next.press(apply, apps.length > 0 ? ENDED_MS : undefined)}
        skip={skip(without)}
      />
    </form>
  );
}
