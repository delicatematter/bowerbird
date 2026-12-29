// An Automation's own page at `/settings/automations/<id>`, or the add page: its form or its code, and a test of it.
import { Fragment, type ReactNode, useEffect, useState } from "react";
import { call } from "../api";
import {
  ACTIONS,
  areWholeHeaders,
  AUTOMATION,
  AUTOMATIONS_PATH,
  automationFile,
  automationPage,
  barredAt,
  blankAutomation,
  changedParts,
  codeState,
  countChanged,
  doesNothing,
  errorLine,
  errorMarks,
  factsAt,
  fittedForm,
  headerRows,
  isBarred,
  isWholeForm,
  makesCode,
  needsUrl,
  NEW,
  nextPriority,
  opensIn,
  outcomeOf,
  resetCode,
  showsWebhook,
  toSave,
  TRIGGER_CHOICES,
  trimmedForm,
  withCode,
  withActions,
  withHeaders,
  withTriggers,
  type Automation,
  type AutomationForm as FormOf,
  type HeaderRow,
  type View,
} from "../automations";
import { ButtonSecondary, SwitchWord } from "../button";
import { newItemId } from "../conditions";
import { Checkbox } from "../checkbox";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, ItemTrouble, KindMark, Loading, readBack, toOperationError, useSettled } from "../common";
import { download } from "../download";
import { FieldError, stopAt, useLeaveGuard } from "../fields";
import { FormHold, useFormHold, useRefusal } from "../form-hold";
import { Help } from "../help";
import { ResetIconButton } from "../icons";
import { LibraryTitleSearch } from "../library-title-search";
import { NotFound } from "../not-found";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { Link, navigate, redirect } from "../router";
import { Conditions, RuleChanges, WordChips } from "../rule-fields";
import { PlayerNote } from "../player-note";
import { SaveCancel, useSaving } from "../save-cancel";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { SourceEditor } from "../source-editor";
import { TableRow } from "../table-row";
import type { AutomationCheckInput, AutomationCheckOutput, Item, OperationError, SampleOutcome, SaveFieldError, ScriptError, SettingsSaveInput, Trigger } from "../types";
import { REQUIRED, runError, runErrors, seasonLabel } from "../words";
import { automationsOf, broughtAutomation, isNothing, itemsOf, LastRunAt, Outcome, useAutomationItems, useLastRuns } from "./Automations";
import { RemovePageItem } from "./SettingsBlocks";
import { Row } from "./automation-row";
import { WebhookFields, WebhookSent } from "./AutomationWebhook";

export function AutomationPage({ id }: { id: string }) {
  const loaded = useAutomationItems();
  const [start] = useState(() => (id === NEW ? broughtAutomation() : undefined));
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (loaded.status !== "ready") return <Loading />;
  const items = itemsOf(loaded.value);
  const all = automationsOf(items);
  const file = items.find((item) => item.id === id);
  const saved = all.find((one) => one.id === id)?.automation;
  if (id !== NEW && !file) return <NotFound />;
  if (file && !saved)
    return (
      <>
        <Back />
        <PageHead title={id} />
        <ItemTrouble file={file} />
      </>
    );
  return <AutomationForm key={id} id={id} file={file} saved={saved} blank={blankAutomation(nextPriority(all))} start={start} taken={items.map((one) => one.id)} />;
}

const Back = () => (
  <p className="form-page-back">
    <Link to={AUTOMATIONS_PATH}>← Automations</Link>
  </p>
);

type DraftForm = AutomationCheckInput["draft"]["form"];

const check = (input: AutomationCheckInput) => call<AutomationCheckOutput>("automation_check", input);

/** `input`'s answer, asked again when it changes; the last one stays until then. `of`: the input it answers. */
function useCheck(input: AutomationCheckInput | undefined) {
  const [answer, setAnswer] = useState<{ of: string; value?: AutomationCheckOutput; error?: OperationError }>();
  const asked = JSON.stringify(input ?? null);
  useEffect(() => {
    if (asked === "null") return;
    let stale = false;
    const say = (next: { value?: AutomationCheckOutput; error?: OperationError }) => !stale && setAnswer({ of: asked, ...next });
    check(JSON.parse(asked) as AutomationCheckInput).then(
      (value) => say({ value }),
      (error: unknown) => say({ error: toOperationError(error) }),
    );
    return () => {
      stale = true;
    };
  }, [asked]);
  return { ...answer, asked };
}

type Tested = { of: string; events: SampleOutcome[]; error?: OperationError };

function AutomationForm({ id, file, saved, blank, start, taken }: { id: string; file?: Item; saved?: Automation; blank: Automation; start?: Automation; taken: string[] }) {
  const adding = saved === undefined;
  // `from`: the Automation as its edits began, which the save names, so one saved elsewhere since is refused.
  const [draft, setDraft] = useState<{ automation: Automation; from: Automation; rows?: HeaderRow[] } | undefined>(start && { automation: { ...start, priority: blank.priority }, from: blank });
  const [view, setView] = useState<View>(() => opensIn(start ?? saved ?? blank));
  const [errors, setErrors] = useState<SaveFieldError[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const [titles, setTitles] = useState<string[]>([]);
  const [tested, setTested] = useState<Tested>();
  // A canceled edit draws the actions anew.
  const [drawn, setDrawn] = useState(0);
  const saving = useSaving();
  const hold = useFormHold();

  const from = draft?.from ?? saved ?? blank;
  const automation = draft?.automation ?? saved ?? blank;
  const { triggers, form, description = "", webhook, code } = automation;
  const rows = draft?.rows ?? headerRows(webhook);
  const changed = changedParts(automation, from, draft?.rows);
  const changes = countChanged(changed);
  const leaving = useLeaveGuard(changes > 0);
  const state = codeState(automation, view);
  const shows = showsWebhook(automation, state);
  const urlNeeded = needsUrl(automation, rows);
  const lastRuns = useLastRuns();
  const lastRun = lastRuns.status === "ready" ? lastRuns.value.automations.find((one) => one.id === id)?.last_run : undefined;

  // What a file leaves empty, such as a header's value, is asked for at once.
  const { attempt } = hold;
  useEffect(() => {
    if (start) attempt(true);
  }, [start, attempt]);

  // What the form makes: the unedited code, and what Reset goes back to.
  const fitted = form && fittedForm(form, triggers);
  const made = useCheck(view === "code" && makesCode(fitted) ? { draft: { name: "", triggers, form: trimmedForm(fitted) as DraftForm } } : undefined);
  const generated = made.value?.code;
  const text = code ?? generated;
  // Typed code is asked about once typing rests.
  const typed = useSettled(JSON.stringify(code === undefined ? null : { draft: { name: "", triggers, code } }));
  const judged = useCheck((JSON.parse(typed) as AutomationCheckInput | null) ?? undefined);
  const cannotRun: ScriptError | undefined = (code !== undefined && judged.of === JSON.stringify({ draft: { name: "", triggers, code } }) && judged.value?.error) || undefined;
  // The test events depend on When and the Titles picked.
  const events = useCheck({ draft: { name: "", triggers, form: {} }, title_ids: titles });

  const url = webhook?.url ?? "";
  const testInput: AutomationCheckInput = {
    draft: { name: automation.name.trim(), triggers, ...(code === undefined ? { form: trimmedForm(form ?? {}) as DraftForm } : { code }), ...(url.trim() !== "" && { webhook: { url: url.trim() } }) },
    title_ids: titles,
  };
  const testKey = JSON.stringify(testInput);
  const outcome = tested?.of === testKey ? tested : undefined;
  const test = async () => {
    const answer = await check(testInput).then(
      (value): Tested => ({ of: testKey, events: value.events }),
      (error: unknown): Tested => ({ of: testKey, events: [], error: toOperationError(error) }),
    );
    setTested(answer);
    return undefined;
  };

  const edit = (next: Automation, rows = draft?.rows) => {
    setErrors([]);
    setDraft(countChanged(changedParts(next, from, rows)) === 0 ? undefined : { automation: next, from, rows });
  };
  const reopen = (from: Automation) => {
    setDraft(undefined);
    setErrors([]);
    setFailed(undefined);
    setDrawn(drawn + 1);
    if (opensIn(from) === "code") setView("code");
    hold.attempt(false);
  };

  const savedId = adding ? newItemId(automation.name, taken, "automation") : id;
  const { automation: item, secrets } = withHeaders(toSave(automation), rows, savedId);
  const input: SettingsSaveInput = { config: [{ kind: AUTOMATION, id: savedId, item, ...(!adding && { was: from }) }], ...(Object.keys(secrets).length > 0 && { secrets }) };
  const refuse = (refused: SaveFieldError[]) => {
    setErrors(refused);
    // A script refused for one event says which in the test.
    if (refused.some((error) => error.field === "code")) void test();
    setTimeout(stopAt); // Once React has drawn them.
  };
  const save = async () => {
    hold.attempt(true);
    setFailed(undefined);
    if (hold.held) {
      setTimeout(stopAt);
      return false;
    }
    try {
      const refused = await saveSettings(input).then(() => [], refusedFieldsOrThrow);
      if (refused.length > 0) {
        refuse(refused);
        return false;
      }
      await readBack();
      setDraft(undefined);
      hold.attempt(false);
      if (adding) redirect(automationPage(savedId));
      return true;
    } catch (error) {
      setFailed(toOperationError(error));
      return false;
    }
  };

  const refusals = [...(draft ? [] : (file?.errors ?? [])), ...errors].map((error) => ({ ...error, message: runError(error.message) }));
  const errorsAt = (...fields: string[]) => refusals.filter((error) => fields.some((field) => error.field === field || error.field.startsWith(`${field}.`)));
  const placed = errorsAt("name", "triggers", "description", "code", "form.add", "form.add_facts", "form.remove", "form.cleanup_mark", "form.webhook", "form.conditions", ...(shows ? ["webhook"] : []));
  const setForm = (change: Partial<Automation["form"]>) => edit({ ...automation, form: { ...form, ...change } });
  const setActions = (change: Parameters<typeof withActions>[1]) => {
    const next = withActions(automation, change);
    edit(next, next.webhook ? draft?.rows : undefined);
  };
  const webhookFields = (inAction?: boolean) => (
    <WebhookFields inAction={inAction} url={url} needed={urlNeeded} rows={rows} changed={changed} errorsAt={errorsAt} onUrl={(url) => edit({ ...automation, webhook: { ...webhook, url } })} onRows={(rows) => edit({ ...automation, webhook: { ...webhook, url } }, rows)} />
  );
  const ready = (code !== undefined ? !cannotRun : isWholeForm(form) && !isBarred(form!, triggers)) && triggers.length > 0 && (!urlNeeded || url.trim() !== "") && areWholeHeaders(rows);
  const failing = (outcome?.events ?? []).flatMap((one) => (one.error ? [one.error] : []));
  const cannotSave = cannotRun || failing.length > 0 || errorsAt("code").length > 0 ? "automation.cannot_run" : !ready || hold.held ? "automation.finish_form" : undefined;
  return (
    <section className="form-page automation-page">
      {leaving}
      <FormHold hold={hold}>
        <Back />
        <PageHead
          title={saved?.name || automation.name.trim() || "Add Automation"}
          summary={
            <>
              {!adding && lastRuns.status === "loading" && <LastRunAt loading />}
              {lastRun && (
                <span>
                  Last run <LastRunAt loading={false} run={lastRun} />
                </span>
              )}
              {changes > 0 && <span className="changed-count">{changes} changed</span>}
            </>
          }
          actions={
            <>
              <SaveCancel className="page-head-save" saving={saving} off={cannotSave ? { tip: cannotSave } : undefined} idle={changes === 0} onSave={save} onCancel={() => (adding ? navigate(AUTOMATIONS_PATH) : reopen(from))} />
              {state === "form" && (
                <ButtonSecondary off={makesCode(form) ? undefined : { tip: "automation.finish_conditions" }} onClick={() => setView("code")}>
                  <SwitchWord shown="Switch to code" other="Switch to form" />
                </ButtonSecondary>
              )}
              {(state === "unedited" || state === "edited") && (
                <ButtonSecondary off={state === "edited" ? { tip: "automation.reset_first" } : undefined} onClick={() => setView("form")}>
                  <SwitchWord shown="Switch to form" other="Switch to code" />
                </ButtonSecondary>
              )}
              {!adding && <ButtonSecondary onClick={() => download(`${id}.json`, automationFile(from))}>Export</ButtonSecondary>}
              {!adding && <RemovePageItem kind={AUTOMATION} id={id} name={from.name} to={AUTOMATIONS_PATH} text={from.webhook && "Waiting webhooks are not sent"} />}
            </>
          }
        />
        {failed && <ErrorBox error={failed} />}
        {refusals
          .filter((error) => !placed.includes(error))
          .map((error, at) => (
            <FieldError key={at} aside>
              {error.message}
            </FieldError>
          ))}
        {runErrors(lastRun).map((message, at) => (
          <FieldError key={at} aside>
            {message}
          </FieldError>
        ))}
        <SettingsGroup>
          <NameRow name={automation.name} changed={changed.name} errors={errorsAt("name")} onChange={(name) => edit({ ...automation, name })} />
          <DescriptionRow description={description} changed={changed.description} errors={errorsAt("description")} onChange={(description) => edit({ ...automation, description })} />
          <Row word="Enabled" changed={changed.enabled}>
            <Checkbox type="switch" on={automation.enabled !== false} label="Enabled" onChange={(enabled) => edit({ ...automation, enabled })} />
          </Row>
          <Row word="When" tip="automation.when" wide required changed={changed.triggers} errors={triggers.length === 0 ? [{ message: REQUIRED }] : errorsAt("triggers")}>
            <WordChips values={triggers} isNew={saved && ((one) => !saved.triggers.includes(one as Trigger))} of="trigger" words={TRIGGER_CHOICES} add="Add trigger" or onChange={(next) => edit(withTriggers(automation, next as Trigger[]))} />
          </Row>
          {state === "form" && form && (
            <>
              <Row word="If" wide changed={changed.conditions}>
                <div className="rule-body">
                  <Conditions match={form.match} conditions={form.conditions ?? []} was={saved?.form?.conditions} facts={factsAt(triggers)} onChange={setForm} refusedAt={(at) => errorsAt(`form.conditions.${at}`)} />
                </div>
              </Row>
              <ThenRow form={form} last={changes > 0 && automation.name.trim() !== "" && triggers.length > 0 && makesCode(form)} changed={changed.actions || changed.url || changed.headers} errors={errorsAt("form.add", "form.add_facts", "form.remove", "form.cleanup_mark", "form.webhook", "code")}>
                <RuleChanges key={drawn} rule={form} triggers={triggers} was={saved?.form} webhook={webhookFields(true)} onChange={setActions} />
              </ThenRow>
              {changed.code && (
                <Row word="Code" wide changed>
                  <s className="tone-pending">Edited</s>
                </Row>
              )}
            </>
          )}
        </SettingsGroup>
        {state !== "form" && (
          <>
            <ListHead
              title={
                <>
                  Code
                  {state !== "own" && (
                    <span className="code-reset">
                      <ResetIconButton
                        disabled={state === "unedited"}
                        onClick={() => {
                          setDrawn(drawn + 1);
                          edit(resetCode(automation));
                        }}
                      />
                      <Help tip="automation.reset" about="Reset" />
                    </span>
                  )}
                </>
              }
              add={state !== "unedited" && <span className="tone-info">{state === "own" ? "Written as code, so it has no form" : "Stays code after Save"}</span>}
            />
            {made.error && text === undefined ? (
              <ErrorBox error={made.error} />
            ) : text === undefined ? (
              <Loading />
            ) : (
              <>
                <SourceEditor text={text} marks={errorMarks([cannotRun, ...failing])} changed={changed.code || changed.conditions || changed.actions} onChange={(next) => edit(withCode(automation, next, generated))} />
                {cannotRun && <FieldError>{errorLine(cannotRun)}</FieldError>}
                {code === undefined && form && isBarred(form, triggers) && <FieldError>{`${ACTIONS.cleanup_mark}, ${barredAt(triggers, "cleanup_mark")}`}</FieldError>}
                {!cannotRun && errorsAt("code", "form").map((error, at) => <FieldError key={at}>{error.message}</FieldError>)}
              </>
            )}
            {shows && webhookFields()}
          </>
        )}
        <ListHead
          title={
            <>
              Test Events <Help tip="automation.test_events" about="Test Events" />
            </>
          }
          add={
            <>
              <LibraryTitleSearch onPick={(title) => setTitles((now) => [...now.filter((one) => one !== title.id), title.id])} />
              <ButtonSecondary off={ready ? undefined : { tip: cannotRun ? "automation.cannot_run" : "automation.finish_form" }} ask={test}>
                Test
              </ButtonSecondary>
            </>
          }
        />
        {(outcome?.error ?? events.error) && <ErrorBox error={(outcome?.error ?? events.error)!} />}
        {outcome && !outcome.error ? (
          <TestEvents events={outcome.events} tested={{ url: url.trim(), rows }} />
        ) : events.value ? (
          <TestEvents events={events.value.events} />
        ) : (
          !events.error && <Loading />
        )}
      </FormHold>
    </section>
  );
}

function NameRow({ name, changed, errors, onChange }: { name: string; changed: boolean; errors: Pick<SaveFieldError, "message">[]; onChange: (name: string) => void }) {
  const [refused, leave] = useRefusal(name.trim() === "" ? REQUIRED : undefined, name);
  return (
    <Row word="Name" required changed={changed} errors={refused ? [{ message: refused }] : errors}>
      <input type="text" aria-label="Name" value={name} aria-invalid={!!refused || undefined} onBlur={leave} onChange={(event) => onChange(event.target.value)} />
    </Row>
  );
}

/** `last`: the rest of the form is filled in, so a missing action is said at once. */
function ThenRow({ form, last, changed, errors, children }: { form: FormOf; last: boolean; changed: boolean; errors: Pick<SaveFieldError, "message">[]; children: ReactNode }) {
  const missing = doesNothing(form) ? REQUIRED : undefined;
  const [said, leave] = useRefusal(missing, form);
  const refused = last ? missing : said;
  return (
    <Row word="Then" wide required changed={changed} errors={refused ? [{ message: refused }] : errors}>
      <div className="rule-body" onBlur={leave}>
        {children}
      </div>
    </Row>
  );
}

function DescriptionRow({ description, changed, errors, onChange }: { description: string; changed: boolean; errors: Pick<SaveFieldError, "message">[]; onChange: (description: string) => void }) {
  return (
    <Row word="Description" changed={changed} errors={errors}>
      <input type="text" className="text-long" aria-label="Description" value={description} onChange={(event) => onChange(event.target.value)} />
    </Row>
  );
}

const EVENT_COLUMNS: Columns = { name: "automation-events", widths: ["224px", "330px", null, "300px"], narrow: ["160px", "220px", null, "200px"] };

/** `tested`: where a webhook would go; before a test, Would do is empty. */
function TestEvents({ events, tested }: { events: SampleOutcome[]; tested?: { url: string; rows: HeaderRow[] } }) {
  return (
    <ColumnTable columns={EVENT_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Event</th>
          <th>Title</th>
          <th>Details</th>
          <th>Would do</th>
        </TableRow>
      </thead>
      <tbody>
        {events.map((one, at) => (
          <TableRow key={at} rowStyle={tested && one.error ? "invalid" : "plain"}>
            <td>
              <code>{one.trigger}</code>
            </td>
            <td data-label="Title">
              <span className="event-title">
                <KindMark kind={one.kind} />
                <span>
                  {one.name}
                  {one.year != null && <span className="tone-info"> ({one.year})</span>}
                  {one.season != null && ` ${seasonLabel(one.season)}`}
                </span>
              </span>
            </td>
            <td className="tone-info" data-label="Details">
              <span className="rule-lines">
                {one.detail && <DetailParts detail={one.detail} />}
                {one.plays_unknown && <PlayerNote unlisted />}
              </span>
            </td>
            <td data-label={tested && "Would do"}>{tested && (one.error ? <FieldError>{errorLine(one.error)}</FieldError> : <Did outcome={one} {...tested} />)}</td>
          </TableRow>
        ))}
      </tbody>
    </ColumnTable>
  );
}

/** Breaks between the parts, never inside one. */
function DetailParts({ detail }: { detail: string }) {
  const parts = detail.split(", ");
  return (
    <span>
      {parts.map((part, at) => (
        <Fragment key={at}>
          {at > 0 && " "}
          <span className="name-run">{at < parts.length - 1 ? `${part},` : part}</span>
        </Fragment>
      ))}
    </span>
  );
}

function Did({ outcome, url, rows }: { outcome: SampleOutcome; url: string; rows: HeaderRow[] }) {
  const { webhook, ...rest } = outcomeOf(outcome.actions);
  return (
    <span className="rule-lines">
      {!(webhook && isNothing(rest)) && <Outcome outcome={rest} />}
      {webhook && <WebhookSent request={webhook} url={url} rows={rows} />}
    </span>
  );
}
