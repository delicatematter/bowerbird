// An Adapter's own page, `/settings/adapters/<id>`.
import { Th } from "../columns";
import { useState } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { fixturePasses, sourceLine, type CheckResult } from "../adapter-check";
import { type AnyText, type FreeText, joinedText, readToday, shownError } from "../free-text";
import { SourceEditor } from "../source-editor";
import { Empty, ErrorBox, Loading, When, failedRead, readBack, toOperationError, useAction, useLoad, type Loaded } from "../common";
import { NotFound } from "../not-found";
import { same } from "../draft";
import { DraftProvider, FieldEditor, FieldError, HelpMark, useDraft, type Access } from "../fields";
import { FormPage } from "../form";
import { Help, HintScope } from "../help";
import { configApplied } from "../live";
import { ListHead, SettingsGroup } from "../page-head";
import { saveSettings } from "../settings-save";
import { isSet } from "../rate-limit";
import { RateLimitRows } from "../rate-limit-rows";
import { at } from "../tree";
import { ButtonSecondary, type Asked } from "../button";
import { TableRow } from "../table-row";
import { TrackerNames, useAdapterList } from "../tracker-names";
import type {
  AdapterCheckOutput,
  AdapterContractOutput,
  AdapterFixture,
  AdapterFixtureListOutput,
  AdapterId,
  AdapterProblem,
  ConfigSchemaOutput,
  Field,
  TrackerResponseOutput,
} from "../types";
import { ADAPTER_CHECK_FAILS, ADAPTER_CHECK_PASSES, HOSTS_ADDED, NOT_READ_LABEL, adapterCheckWords, fixtureExpectWords, pillClass } from "../words";
import { ItemErrors, RemovePageItem, useItemAccess } from "./SettingsBlocks";
import { ADAPTERS_LIST, trackerPage, useConfigList } from "./Trackers";

export const ADAPTERS = "/settings/adapters";
export const adapterPage = (id: AdapterId) => `${ADAPTERS}/${encodeURIComponent(id)}`;

const KIND = "adapter";

type Section = "site" | "rate_limit" | "seeding" | "sign_in" | "searches";

/** Header keys by panel; a key no panel names goes under Site, so none is lost. */
const SECTIONS: Record<Section, { title: string; keys: string[] }> = {
  site: { title: "Site", keys: ["name", "url", "hosts"] },
  rate_limit: { title: "Rate limit", keys: ["rate_limit"] },
  seeding: { title: "Seeding", keys: ["hit_and_run_threshold"] },
  sign_in: { title: "Sign-in", keys: ["sign_in", "session_cookie", "variables", "link_access", "plain_params"] },
  searches: { title: "Searches", keys: ["search", "categories", "added_dub"] },
};
/** The Source panel's, in no panel of fields. */
const SOURCE = "source";

const sectionFields = (fields: Field[], section: Section) => {
  const named = Object.values(SECTIONS).flatMap((s) => s.keys);
  return fields
    .filter((field) => SECTIONS[section].keys.includes(field.key) || (section === "site" && !named.includes(field.key) && field.key !== SOURCE))
    // Left empty, one is Not set: an example would read as its value.
    .map((field) => (field.nullable ? { ...field, example: null } : field));
};

export function AdapterPage({ id }: { id: string }) {
  return (
    <DraftProvider key={id} onSaved={() => undefined}>
      <HintScope value="adapter.">
        <AdapterForm id={id} />
      </HintScope>
    </DraftProvider>
  );
}

function AdapterForm({ id }: { id: string }) {
  const listed = useAdapterList();
  const configured = useConfigList(KIND);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const contract = useLoad(`adapter_contract:${id}`, () => call<AdapterContractOutput>("adapter_contract", { adapter: id }), configApplied);
  const fixtures = useLoad(`adapter_fixture_list:${id}`, () => call<AdapterFixtureListOutput>("adapter_fixture_list", { adapter: id }), configApplied);
  const draft = useDraft();
  const [checked, setChecked] = useState<CheckResult & { of: unknown; pressed?: boolean }>();
  const adapter = listed.status === "ready" ? listed.value.adapters.find((a) => a.id === id) : undefined;
  const file = configured.status !== "ready" ? undefined : configured.value.kinds[0]?.items.find((item) => item.id === id);
  const saved = contract.status === "ready" ? contract.value.adapter : undefined;
  const fields = schema.status === "ready" ? (schema.value.fields[KIND] ?? []) : [];
  const own = useItemAccess({ kind: KIND, id, fields, file });
  const { item, errors } = own;

  if (contract.status === "failed" && contract.error.kind === "not_found") return <NotFound />;
  const failed = failedRead(listed, configured, schema, contract);
  if (failed) return <ErrorBox error={failed} />;
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready" || contract.status !== "ready" || !saved) return <Loading />;
  if (!adapter || !file || item === undefined) return <NotFound />;

  const access: Access = own.access;
  const sourceText = typeof (item as { source?: unknown } | null)?.source === "string" ? (item as { source: string }).source : "";
  // What a check runs on.
  const held = fixtures.status === "ready" ? fixtures.value.fixtures.map((fixture) => fixture.name) : [];
  const result: CheckResult = checked && same(checked.of, [item, held]) ? checked : { passes: saved.check.passes, total: saved.check.total, problems: saved.problems };
  // `pressed`: by the button, whose cross then says it.
  const check = (pressed = false): Promise<Asked> =>
    call<AdapterCheckOutput>("adapter_check", { adapter: item, id }).then(
      (answer) => {
        setChecked({ ...answer, of: [item, held], pressed });
        return answer.passes ? { ok: true } : { ok: false, reason: adapterCheckWords(answer) };
      },
      (error: unknown) => ({ ok: false, reason: shownError(toOperationError(error).message) }),
    );
  // Drafted, so Save shows what it changes and Cancel keeps the person's own. With only a fixture to bring back,
  // there is no change to draft.
  const restore = async (): Promise<Asked | undefined> => {
    try {
      const { shipped_item } = await call<AdapterContractOutput>("adapter_contract", { shipped: id });
      own.replace(shipped_item);
      if (!same(own.original, shipped_item)) return undefined;
      await saveSettings({ config: [{ kind: KIND, id, item: shipped_item }] });
      await readBack();
      return undefined;
    } catch (error) {
      return { ok: false, reason: shownError(toOperationError(error).message) };
    }
  };
  const name = adapter.name ?? id;
  const written = draft.written.find((w) => w.kind === KIND && w.id === id);
  const head = {
    title: name,
    // A Check's own cross says it (rule 25).
    summary: !(result === checked && checked.pressed) && !result.passes && <span className={pillClass("trouble")}>{adapterCheckWords(result)}</span>,
    side: (clearSave: () => void) => (
      <>
        {adapter.differs_from_shipped && <ButtonSecondary label={`Restore default ${name}`} ask={() => (clearSave(), restore())}>Restore default</ButtonSecondary>}
        <ButtonSecondary key={held.join()} label={`Check ${name}`} ask={() => (clearSave(), check(true))}>Check</ButtonSecondary>
        <Help tip="adapter.check" about="Check" />
      </>
    ),
    back: { to: ADAPTERS_LIST, label: "Adapters" },
  };
  const body = (
    <>
      <ItemErrors file={file} errors={errors} fields={fields} />
      {written?.hosts_added && written.hosts_added.length > 0 && (
        <p className="adapter-hosts-added" data-key="hosts_added">
          {HOSTS_ADDED}: {written.hosts_added.map((host, index) => (
            <span key={host}>
              {index > 0 && ", "}
              <code>{host}</code>
            </span>
          ))}
        </p>
      )}
          {(Object.keys(SECTIONS) as Section[]).map((section) => (
            <SettingsGroup
              key={section}
              title={
                <>
                  {SECTIONS[section].title}
                  {section === "rate_limit" && sectionFields(fields, section).map((field) => <HelpMark key={field.key} field={field} name={field.key} />)}
                </>
              }
              data-section={section}
            >
              {sectionFields(fields, section).map((field) =>
                section === "rate_limit" ? <RateLimitRows key={field.key} field={field} access={access} inForce={isSet(at(own.original, "rate_limit")) ? undefined : adapter.rate_limit} /> : <FieldEditor key={field.key} field={field} access={access} />,
              )}
            </SettingsGroup>
          ))}
          <div data-section="source">
            <ListHead title="Source" />
            <Source
              text={sourceText}
              refused={access.errorOf("source")}
              problems={result}
              onChange={(text) => access.write("source", text)}
              changed={!same(sourceText, (own.original as { source?: unknown } | null | undefined)?.source ?? sourceText)}
            />
          </div>
          <Fixtures adapter={id} fixtures={fixtures} result={result} />
          <RecentAnswers adapter={id} trackers={adapter.used_by} fixtures={fixtures} />
    </>
  );
  const removable = adapter.used_by.length === 0;
  return (
    <FormPage
      {...head}
      submit="Save"
      top
      bottom={false}
      changed={draft.changes > 0}
      reset={draft.cancel}
      busy={draft.saving}
      why={draft.failed?.message}
      // A refused save shows the check it ran, marks and all.
      onSubmit={() =>
        draft.save().then((worked) => {
          if (!worked) void check().catch(() => undefined);
          return worked;
        })
      }
      remove={<RemovePageItem kind={KIND} id={id} name={name} to={ADAPTERS_LIST} off={removable ? undefined : { tip: "adapter.used" }} />}
    >
      {body}
    </FormPage>
  );
}

/** An Adapter's code, the lines a problem names marked, and those problems under it. */
function Source(props: { text: string; refused?: AnyText; problems: CheckResult; changed: boolean; onChange: (text: string) => void }) {
  const marks = new Map<number, FreeText[]>();
  for (const problem of props.problems.problems) {
    const line = sourceLine(problem);
    if (line !== undefined) marks.set(line, [...(marks.get(line) ?? []), joinedText([problem.at, problem.message], " ")]);
  }
  const unplaced = props.problems.problems.filter((problem) => sourceLine(problem) === undefined && problem.fixture == null);
  return (
    <>
      <SourceEditor text={props.text} marks={marks} changed={props.changed} onChange={props.onChange} />
      {props.refused && <FieldError>{props.refused}</FieldError>}
      {props.problems.problems.length > 0 && (
        <ul className="adapter-problems">
          {props.problems.problems
            .filter((problem) => sourceLine(problem) !== undefined || unplaced.includes(problem))
            .map((problem, index) => (
              <li key={index} data-at={problem.at}>
                <FieldError aside field={readToday(problem.at)}>{problem.message}</FieldError>
              </li>
            ))}
        </ul>
      )}
    </>
  );
}

function Fixtures(props: { adapter: AdapterId; fixtures: Loaded<AdapterFixtureListOutput>; result: CheckResult }) {
  const { fixtures, result } = props;
  if (fixtures.status === "failed") return <ErrorBox error={fixtures.error} />;
  const rows = fixtures.status === "ready" ? fixtures.value.fixtures : [];
  const failing = rows.some((fixture) => problemOf(result, fixture));
  return (
    <div data-section="fixtures">
      <ListHead title="Fixtures" />
      {fixtures.status === "ready" && rows.length === 0 && <Empty title="No fixtures" />}
      {rows.length > 0 && (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <Th tip="column.function">Function</Th>
              <Th tip="column.expects">Expects</Th>
              {failing && <th>Result</th>}
              <th />
            </TableRow>
          </thead>
          <tbody>
            {rows.map((fixture) => (
              <FixtureRow key={fixture.name} adapter={props.adapter} fixture={fixture} problem={problemOf(result, fixture)} passes={fixturePasses(result, fixture.name)} failing={failing} />
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

const problemOf = (result: CheckResult, fixture: AdapterFixture) => result.problems.find((problem) => problem.fixture === fixture.name);

/** `failing`: some fixture fails, so each row says its result. */
function FixtureRow({ adapter, fixture, problem, passes, failing }: { adapter: AdapterId; fixture: AdapterFixture; problem?: AdapterProblem; passes?: boolean; failing: boolean }) {
  return (
    <TableRow rowStyle="plain" data-fixture={fixture.name}>
      <td className="row-name">
        <code>{fixture.name}</code>
      </td>
      <td data-label="Function">
        <code>{fixture.function}</code>
      </td>
      <td data-label="Expects">{fixtureExpectWords(fixture.expect)}</td>
      {failing && (
        <td data-label="Result">
          <span className={pillClass(problem && "trouble")}>{problem ? ADAPTER_CHECK_FAILS : passes ? ADAPTER_CHECK_PASSES : NOT_READ_LABEL}</span>
          {problem?.got && <span className="muted"> {problem.got}</span>}
        </td>
      )}
      <td className="row-actions"><BinButton what={`fixture ${fixture.name}`} onDelete={() => call("adapter_fixture_remove", { adapter, name: fixture.name })} /></td>
    </TableRow>
  );
}

/** Each Tracker's last Site answers; Keep makes one a fixture of this Adapter. */
function RecentAnswers(props: { adapter: AdapterId; trackers: string[]; fixtures: Loaded<AdapterFixtureListOutput> }) {
  // Names a Keep claimed before the fixture list re-reads: a second Keep must not replace the first.
  const [claimed, setClaimed] = useState<string[]>([]);
  const taken = [...(props.fixtures.status === "ready" ? props.fixtures.value.fixtures.map((f) => f.name) : []), ...claimed];
  const claim = (name: string) => setClaimed((names) => [...names, name]);
  return (
    <div data-section="recent">
      <ListHead title="Recent answers" />
      {props.trackers.length === 0 && <Empty title="No recent answers" />}
      {props.trackers.length > 0 && (
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Tracker</th>
              <Th tip="column.function">Function</Th>
              <th>Status</th>
              <th>When</th>
              <th />
            </TableRow>
          </thead>
          {props.trackers.map((tracker) => (
            <TrackerAnswers key={tracker} adapter={props.adapter} tracker={tracker} taken={taken} claim={claim} />
          ))}
        </table>
      )}
    </div>
  );
}

function TrackerAnswers(props: { adapter: AdapterId; tracker: string; taken: string[]; claim: (name: string) => void }) {
  const answers = useLoad(`tracker_response:${props.tracker}`, () => call<TrackerResponseOutput>("tracker_response", { tracker_id: props.tracker }));
  if (answers.status !== "ready") return null;
  return (
    <tbody data-tracker={props.tracker}>
      {answers.value.responses.map((answer, index) => (
        <TableRow rowStyle="plain" key={`${answer.at}/${index}`} data-answer={index} opens>
          <td className="row-name">
            <TrackerNames ids={[props.tracker]} link={trackerPage} />
          </td>
          <td data-label="Function">
            <code>{answer.function}</code>
          </td>
          <td data-label="Status">{answer.response.status}</td>
          <td className="muted" data-label="When">
            <When at={answer.at} />
          </td>
          <td className="row-actions">
            <KeepAnswer adapter={props.adapter} tracker={props.tracker} index={index} name={fixtureName(answer.function, props.taken)} claim={props.claim} />
          </td>
        </TableRow>
      ))}
    </tbody>
  );
}

/** A new fixture's name: the function, then the lowest number no fixture has. */
function fixtureName(fn: string, taken: string[]): string {
  let n = 1;
  while (taken.includes(`${fn}-${n}`)) n++;
  return `${fn}-${n}`;
}

function KeepAnswer(props: { adapter: AdapterId; tracker: string; index: number; name: string; claim: (name: string) => void }) {
  const action = useAction();
  const keep = () => {
    props.claim(props.name);
    return action.run(() => call("adapter_fixture_keep", { adapter: props.adapter, name: props.name, from: { recent: { tracker_id: props.tracker, index: props.index } } }));
  };
  return (
    <>
      <button type="button" aria-label={`Keep as ${props.name}`} disabled={action.pending} onClick={() => void keep()}>
        Keep
      </button>
      {action.error && <FieldError aside>{shownError(action.error.message)}</FieldError>}
    </>
  );
}
