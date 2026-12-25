// Setup's Trackers step: each Connect saves and tests one Tracker, by itself on a line found with all it needs, and Next goes on once they answered.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonSecondary, type Asked } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, announceChange, toOperationError, useLoad } from "../common";
import { ConnectButton } from "../connect-button";
import { DraftProvider, FieldError, RequiredMark, SecretNamesUnder, useDraft, useLeaveGuard, useSecretList } from "../fields";
import { Refusals } from "../form";
import { FormHold, useRefusal } from "../form-hold";
import { Help, HintScope } from "../help";
import { TORZNAB, connectsItself, hasNoKey, isComplete, offerRows, offerSave, sourcesWords, urlOf, type OfferRow, type OfferTyped } from "../import-offers";
import { useKeyColumn } from "../key-column";
import { enterStays } from "../modal";
import { isConnected, trackersConnected, type Connection } from "../onboarding";
import { PageHead } from "../page-head";
import { PICKED_PROWLARR, PROWLARR, throughProwlarr } from "../prowlarr";
import { askRow } from "../reach";
import { SecretBox } from "../secret-box";
import { refusedFields, saveSettings } from "../settings-save";
import { StepButtons, useStepNext } from "../step-buttons";
import { TableRow } from "../table-row";
import { idsWithSecrets, newTrackerId } from "../tracker-add";
import { trackersFailing } from "../tracker-confirm";
import { Named, useAdapterList, useNames, useTrackerList } from "../tracker-names";
import type { ConfigListOutput, FeedListOutput, ImportOffers, ProwlarrTestOutput, SaveFieldError, TrackerListOutput } from "../types";
import { trackerTroubleWord, NO_API_KEY, REQUIRED, trackerOn, trackerState } from "../words";
import { importRunChanged, loadImport } from "./ImportStep";
import { RemoveItem, useSettings } from "./SettingsBlocks";
import { ProwlarrBin } from "./ProwlarrConnection";
import { NewSite, trackerAsked } from "./TrackerPage";
import { AdapterOf, StateWord, stateAsked, switchedOn, useConfigList, useFeeds } from "./Trackers";

/** What each Tracker answered on this page, by its id; a Prowlarr's is under `PICKED_PROWLARR`. */
type Answers = Record<string, Asked | "asking">;

/** The Prowlarr saved, asked whether it answers. */
const prowlarrAsked = askRow(
  () =>
    call<ProwlarrTestOutput>("prowlarr_test").then(
      (answer) => ({ answer }),
      (error: unknown) => ({ failed: toOperationError(error) }),
    ),
  (answer) => answer.prowlarr,
);

export function SetupTrackersStep({ onNext, skip }: { onNext: () => void; skip: ReactNode }) {
  const next = useStepNext(onNext);
  const [given, setGiven] = useState(false);
  const [answers, setAnswers] = useState<Answers>({});
  const [lacks, setLacks] = useState<string>();
  /** Asks a saved Tracker, or the Prowlarr, whether it answers; its line says so. */
  const ask = async (id: string): Promise<Asked> => {
    setAnswers((was) => ({ ...was, [id]: "asking" }));
    const asked = await (id === PICKED_PROWLARR ? prowlarrAsked() : trackerAsked(id));
    // Deleted meanwhile, it has no answer to keep.
    setAnswers((was) => (was[id] === "asking" ? { ...was, [id]: asked } : was));
    return asked;
  };
  /** One added again under the name of one deleted is asked itself. */
  const forget = (ids: string[]) => setAnswers((was) => Object.fromEntries(Object.entries(was).filter(([id]) => !ids.includes(id))));
  const trackersWork = async () => {
    // The Trackers of one connected here may not be listed yet.
    if (answers[PICKED_PROWLARR] && !(await ask(PICKED_PROWLARR)).ok) return false;
    const [config, listed, feeds] = await Promise.all([
      call<ConfigListOutput>("config_list", { kind: "tracker" }),
      call<TrackerListOutput>("tracker_list"),
      call<FeedListOutput>("feed_list"),
    ]);
    const all = (config.kinds[0]?.items ?? []).map((file) => {
      const seen = listed.trackers.find((one) => one.id === file.id);
      const state = trackerState(
        seen,
        feeds.feeds.find((one) => one.indexer_id === file.id),
        switchedOn(file.item),
      );
      // One that just answered its Connect is not called again.
      return { id: file.id, state: state !== "off" && isConnected({ answer: answers[file.id] }) ? "working" : state, prowlarr: throughProwlarr(file.item) };
    });
    if (!all.some(({ state }) => state !== "off")) {
      setLacks("No Trackers");
      return false;
    }
    return (await trackersFailing(all, async (id) => (await ask(id)).ok)).length === 0;
  };
  const apply = async () => {
    setLacks(undefined);
    const works = await trackersWork();
    // The first line that says why, once drawn: the list may be longer than the window.
    if (!works) setTimeout(() => document.querySelector(".connect-why")?.scrollIntoView({ block: "center" }));
    return works;
  };
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const asking = imported.status === "loading";
  return (
    <>
      <PageHead
        title={
          <>
            Trackers <Help tip="setup.trackers" about="Trackers" />
          </>
        }
      />
      <DraftProvider inHead onSaved={() => undefined}>
        <Trackers answers={answers} ask={ask} forget={forget} onTyped={() => setLacks(undefined)} onGiven={setGiven} offers={imported.status === "ready" ? imported.value.offers : undefined} loading={asking} />
      </DraftProvider>
      {lacks && (
        <ErrorBox>
          <p>{lacks}</p>
        </ErrorBox>
      )}
      <StepButtons next={next} now={{ given, asking }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}

/** The offers a person removed, or added: a reload keeps them away. */
const REMOVED = "bowerbird.setup.dismissed_offers";
const removedOffers = (): string[] => JSON.parse(sessionStorage.getItem(REMOVED) ?? "[]") as string[];

const FOUND_COLUMNS: Columns = { name: "found-trackers", widths: ["120px", "96px", null, "200px", "150px", "380px"], narrow: ["96px", "84px", null, "150px", "90px", "250px"] };
const SAVED_COLUMNS: Columns = { name: "saved-trackers", widths: ["200px", null, "560px"], narrow: ["150px", null, "400px"] };

/**
 * Each Tracker Radarr and Sonarr use, whole: its address to change and its key to type. One saved here keeps its line,
 * so a key that was refused is typed again where it stands.
 */
function useFound(offers: ImportOffers | null | undefined, saved: ConfigListOutput["kinds"][number]["items"] | undefined) {
  const settings = useSettings();
  const secrets = useSecretList();
  const adapters = useAdapterList();
  const [removed, setRemoved] = useState(removedOffers);
  const [typed, setTyped] = useState<Record<string, OfferTyped>>({});
  // By line: the id it was saved under, and what was typed then.
  const [kept, setKept] = useState<Record<string, { id: string; typed?: OfferTyped }>>({});
  const [refused, setRefused] = useState<Record<string, SaveFieldError[]>>({});
  const [saving, setSaving] = useState<string[]>([]);
  // By line, ahead of any draw: lines connect at the same time, and two may have one name.
  const ids = useRef<Record<string, string>>({});
  const torznab = adapters.status === "ready" ? adapters.value.adapters.find((one) => one.id === TORZNAB) : undefined;
  const all = saved && torznab && secrets.status === "ready" && settings.status === "ready" ? offerRows(offers, settings.value.values, saved.map((file) => file.item), removed, Object.keys(kept)) : [];
  const edited = (row: OfferRow) => {
    const [now, last] = [typed[row.key], kept[row.key]?.typed];
    return urlOf(row, now) !== urlOf(row, last) || (now?.api_key ?? "") !== (last?.api_key ?? "") || hasNoKey(row, now) !== hasNoKey(row, last);
  };
  const unsaved = all.filter((row) => !kept[row.key] || edited(row));
  const guard = useLeaveGuard(all.some(edited));
  const type = (row: OfferRow, now: OfferTyped) => {
    setTyped((was) => ({ ...was, [row.key]: { ...was[row.key], ...now } }));
    setRefused((was) => ({ ...was, [row.key]: [] }));
  };
  const leaveOut = (rows: OfferRow[]) => {
    const now = [...removedOffers(), ...rows.map((row) => row.key)];
    sessionStorage.setItem(REMOVED, JSON.stringify(now));
    setRemoved(now);
  };
  const drop = (row: OfferRow) => {
    leaveOut([row]);
    setKept((was) => Object.fromEntries(Object.entries(was).filter(([key]) => key !== row.key)));
  };
  /** Each line's Tracker id once all are saved; undefined where one was refused, which saves none (rule 60). */
  const save = async (rows: OfferRow[]): Promise<Record<string, string> | undefined> => {
    if (!torznab) return undefined;
    const taken = [...(saved ?? []).map((file) => file.id), ...Object.values(ids.current), ...(secrets.status === "ready" ? idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)) : [])];
    const sent = rows.map((row) => {
      const id = !row.tracker ? PICKED_PROWLARR : (ids.current[row.key] ??= newTrackerId(row.name, TORZNAB, taken));
      return { row, id, input: offerSave(row, typed[row.key], id, torznab) };
    });
    const keys = rows.map((row) => row.key);
    const others = <T,>(all: Record<string, T>, not = false) => Object.fromEntries(Object.entries(all).filter(([key]) => keys.includes(key) === not));
    const before = others(kept, true);
    setSaving((was) => [...was, ...keys]);
    // Ahead of its answer: the lists may be read again first, and would show it twice.
    setKept((was) => ({ ...was, ...Object.fromEntries(sent.map(({ row, id }) => [row.key, { id, typed: typed[row.key] }])) }));
    try {
      await saveSettings({
        values: Object.assign({}, ...sent.map(({ input }) => input.values)),
        config: sent.flatMap(({ input }) => input.config ?? []),
        secrets: Object.assign({}, ...sent.map(({ input }) => input.secrets)),
      });
    } catch (thrown) {
      setKept((was) => ({ ...others(was), ...before }));
      const errors = refusedFields(thrown);
      if (errors.length === 0) throw thrown;
      setRefused((was) => ({ ...was, ...Object.fromEntries(sent.map(({ row, id }) => [row.key, errors.filter((error) => (row.tracker ? error.id === id : error.kind == null))])) }));
      return undefined;
    } finally {
      setSaving((was) => was.filter((key) => !keys.includes(key)));
    }
    leaveOut(rows);
    announceChange();
    return Object.fromEntries(sent.map(({ row, id }) => [row.key, id]));
  };
  const keyLabel = torznab?.variables.find((one) => one.name === "api_key")?.label ?? "";
  /** What goes with the Prowlarr once it is deleted. */
  const ofProwlarr = (saved ?? []).filter((file) => throughProwlarr(file.item)).map((file) => file.id);
  return { rows: all, ofProwlarr, adapter: torznab?.name, typed, kept, edited, keyLabel, refused, saving, unsaved, type, drop, save, guard };
}

type Found = ReturnType<typeof useFound>;
type Asking = { answers: Answers; ask: (id: string) => Promise<Asked>; forget: (ids: string[]) => void };

function FoundTrackers({ found, ...asking }: { found: Found } & Asking) {
  return (
    <FormHold>
      <ColumnTable columns={FOUND_COLUMNS} className="stack found-trackers">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Adapter</th>
            <th>
              Address
              <RequiredMark when />
            </th>
            <th>
              {found.keyLabel}
              <RequiredMark when />
            </th>
            <th>From</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {found.rows.map((row) => (
            <FoundLine key={row.key} row={row} found={found} {...asking} />
          ))}
        </tbody>
      </ColumnTable>
    </FormHold>
  );
}

function FoundLine({ row, found, answers, ask, forget }: { row: OfferRow; found: Found } & Asking) {
  const typed = found.typed[row.key];
  const url = typed?.url ?? row.url;
  const key = typed?.api_key ?? "";
  const keyless = hasNoKey(row, typed);
  const [noUrl, leaveUrl] = useRefusal(url.trim() === "" ? REQUIRED : undefined, url);
  const [noKey, leaveKey] = useRefusal(!keyless && key === "" ? REQUIRED : undefined, key);
  const errors = found.refused[row.key] ?? [];
  const atUrl = errors.filter(({ field }) => field.endsWith("url"));
  const said = (own: string | undefined, theirs: SaveFieldError[]) => [...(own ? [own] : []), ...theirs.map(({ message }) => message)].map((message) => <FieldError key={message}>{message}</FieldError>);
  const id = found.kept[row.key]?.id;
  const edited = found.edited(row);
  const connect = async (): Promise<Asked | undefined> => {
    if (id !== undefined && !edited) return ask(id);
    try {
      const saved = await found.save([row]);
      return saved ? await ask(saved[row.key]!) : undefined;
    } catch (error: unknown) {
      return { ok: false, reason: toOperationError(error).message };
    }
  };
  return (
    <TableRow rowStyle={edited || found.saving.includes(row.key) ? "changed" : "plain"}>
      <td className="row-name">{row.name}</td>
      <td data-label="Adapter">{row.tracker ? found.adapter : PROWLARR}</td>
      <td data-label="Address *" onBlur={leaveUrl}>
        <input type="text" className="text-long" inputMode="url" spellCheck={false} aria-label={`${row.name} address`} value={url} onChange={(event) => found.type(row, { url: event.target.value })} />
        {said(noUrl, atUrl)}
      </td>
      <td data-label={`${found.keyLabel}${keyless ? "" : " *"}`} onBlur={leaveKey}>
        <SecretBox label={`${row.name} ${found.keyLabel}`} stored={false} typed={key} disabled={keyless} onType={(api_key) => found.type(row, { api_key })} />
        {row.tracker && (
          <label className="switch-word">
            <Checkbox type="inside-table-row" on={keyless} label={`${row.name}: ${NO_API_KEY}`} onChange={(no_key) => found.type(row, { no_key, api_key: "" })} />
            {NO_API_KEY}
          </label>
        )}
        {said(noKey, errors.filter((error) => !atUrl.includes(error)))}
      </td>
      <td data-label="From">{sourcesWords(row.from)}</td>
      <td className="row-actions">
        <ConnectButton name={row.name} itself={connectsItself(row, typed, id !== undefined)} typed={typed} disabled={!isComplete(row, typed) || errors.length > 0} known={id === undefined || edited ? undefined : answers[id]} connect={connect}>
          {id === undefined ? (
            <BinButton word="Remove" what={row.name} onDelete={async () => found.drop(row)} />
          ) : row.tracker ? (
            <BinButton
              what={`Tracker ${row.name}`}
              onDelete={async () => {
                await saveSettings({ config: [{ kind: "tracker", id, item: null }] });
                forget([id]);
                found.drop(row);
              }}
            />
          ) : (
            <ProwlarrBin
              onDeleted={() => {
                forget([id, ...found.ofProwlarr]);
                found.drop(row);
              }}
            />
          )}
        </ConnectButton>
      </td>
    </TableRow>
  );
}

/** Each Tracker saved, those Radarr and Sonarr use, then Settings > Trackers' Site form for one more: Connect saves it, and one that answers joins the list. */
function Trackers({ onTyped, onGiven, offers, loading, answers, ask, forget }: { onTyped: () => void; /** Whether what is listed is connected. */ onGiven: (given: boolean) => void; offers?: ImportOffers | null; loading: boolean } & Asking) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const names = useNames();
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const stored = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : undefined;
  const found = useFound(offers, stored);
  // One on a found line or in the form below shows there alone.
  const elsewhere = [picked, ...Object.values(found.kept).map(({ id }) => id)];
  const saved = (stored ?? []).filter((file) => !elsewhere.includes(file.id));
  const edited = draft.changes > 0;
  const typed = edited || found.unsaved.length > 0;
  useEffect(onTyped, [typed]);
  /** What a saved Tracker's line shows. */
  const lineOf = (file: NonNullable<typeof stored>[number]) => {
    const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
    const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
    const state = trackerState(tracker, feed, switchedOn(file.item), !!trackerTroubleWord(file));
    return { tracker, feed, state, known: answers[file.id] ?? stateAsked(state, feed) };
  };
  const on = saved.filter((file) => switchedOn(file.item));
  const lines = (prowlarr: boolean): Connection[] => on.filter((file) => throughProwlarr(file.item) === prowlarr).map((file) => ({ answer: lineOf(file).known }));
  const given = trackersConnected({
    own: [
      ...lines(false),
      ...found.rows.map((row) => ({ answer: answers[found.kept[row.key]?.id ?? ""], edited: found.edited(row) })),
      // In the form until it answers.
      ...(picked !== undefined || edited ? [{}] : []),
    ],
    theirs: [...(answers[PICKED_PROWLARR] ? [{ answer: answers[PICKED_PROWLARR] }] : []), ...lines(true)],
  });
  useEffect(() => onGiven(given), [given]);
  const answered = picked === undefined ? undefined : answers[picked];
  const works = !edited && typeof answered === "object" && answered.ok;
  // It is in the list above now, and the form is free for one more.
  useEffect(() => {
    if (!works || !picked) return;
    setPicked(undefined);
  }, [works]);
  const connect = async (id: string) => (edited && !(await draft.save(true)) ? undefined : ask(id));
  const clear = () => {
    draft.cancel();
    setPicked(undefined);
  };
  return (
    <form ref={form} noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()}>
      {saved.length > 0 && (
        <ColumnTable columns={SAVED_COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>Adapter</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => {
              const { tracker, feed, state, known } = lineOf(file);
              const name = names.tracker(file.id);
              return (
                <TableRow rowStyle="plain" key={file.id}>
                  <td className="row-name">
                    <Named id={file.id} name={name} />
                  </td>
                  <td data-label="Adapter">
                    <AdapterOf item={file.item} names={names} />
                  </td>
                  <td className="row-actions">
                    <ConnectButton name={name} disabled={!trackerOn(state)} known={known} connect={() => ask(file.id)}>
                      {listed.status === "ready" && !known && state !== "not_read" && (
                        <span className="connect-word">
                          <StateWord file={file} listed={tracker} feed={feed} />
                        </span>
                      )}
                      {throughProwlarr(file.item) ? <BinButton what={`Tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} onDeleted={() => forget([file.id])} />}
                    </ConnectButton>
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </ColumnTable>
      )}
      {loading && <Loading />}
      {found.guard}
      {found.rows.length > 0 && <FoundTrackers found={found} answers={answers} ask={ask} forget={forget} />}
      <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
        <HintScope value="tracker.">
          <div className="panel settings-form">
            <NewSite picked={picked} onPick={setPicked} />
          </div>
        </HintScope>
      </SecretNamesUnder>
      {picked !== undefined && (
        <div className="actions form-actions">
          <ConnectButton typed={[draft.items, draft.secrets, draft.settings]} form disabled={draft.saving} known={edited ? undefined : answered} connect={() => connect(picked)}>
            <ButtonSecondary disabled={draft.saving} onClick={clear}>
              Cancel
            </ButtonSecondary>
          </ConnectButton>
        </div>
      )}
      {picked !== undefined && <Refusals />}
    </form>
  );
}
