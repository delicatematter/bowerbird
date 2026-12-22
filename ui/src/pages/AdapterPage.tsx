// An Adapter's own page, `/settings/adapters/<id>` (#1821).
import { Th } from "../columns";
import { useState, type ReactNode } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { fixturePasses, sourceLine, type CheckResult } from "../adapter-check";
import { Empty, ErrorBox, Loading, NotFound, When, toOperationError, useAction, useLoad, type Loaded } from "../common";
import { same } from "../draft";
import { DraftProvider, FieldEditor, FieldError, HelpMark, useDraft, type Access } from "../fields";
import { FormPage, Refusals } from "../form";
import { HintScope } from "../help";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { isSet } from "../rate-limit";
import { RateLimitRows } from "../rate-limit-rows";
import { at } from "../tree";
import { Link, redirect } from "../router";
import { ButtonSecondary, type Asked } from "../button";
import { TableRow } from "../table-row";
import { TrackerNames, useAdapterList } from "../tracker-names";
import type {
  AdapterCheckOutput,
  AdapterContractOutput,
  AdapterFixture,
  AdapterFixtureListOutput,
  AdapterId,
  ConfigSchemaOutput,
  Field,
  IndexerResponseOutput,
} from "../types";
import { ADAPTER_CHECK_WORDS, ADAPTER_ORIGIN_WORDS, BUILT_IN_CHANGED, HOSTS_ADDED, adapterCheckWords, fixtureExpectWords, pillClass, shownError } from "../words";
import { ItemErrors, RemoveItem, useItemAccess } from "./SettingsBlocks";
import { ADAPTERS_LIST, trackerPage, useConfigList } from "./Trackers";

export const ADAPTERS = "/settings/adapters";
export const adapterPage = (id: AdapterId) => `${ADAPTERS}/${encodeURIComponent(id)}`;

const KIND = "adapter";

type Section = "site" | "rate_limit" | "sign_in" | "searches";

/** Header keys by panel; a key no panel names goes under Site, so none is lost. */
const SECTIONS: Record<Section, { title: string; keys: string[] }> = {
  site: { title: "Site", keys: ["name", "url", "hosts"] },
  rate_limit: { title: "Rate limit", keys: ["rate_limit"] },
  sign_in: { title: "Sign-in", keys: ["sign_in", "session_cookie", "variables", "link_access", "plain_params"] },
  searches: { title: "Searches", keys: ["search", "categories", "added_dub"] },
};
/** Not in a panel of fields: the Source panel, and what a copy was made from. */
const OWN_KEYS = ["source", "based_on"];

const sectionFields = (fields: Field[], section: Section) => {
  const named = Object.values(SECTIONS).flatMap((s) => s.keys);
  return fields.filter(
    (field) => SECTIONS[section].keys.includes(field.key) || (section === "site" && !named.includes(field.key) && !OWN_KEYS.includes(field.key)),
  );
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
  const [checked, setChecked] = useState<CheckResult & { of: unknown }>();
  const adapter = listed.status === "ready" ? listed.value.adapters.find((a) => a.id === id) : undefined;
  const builtIn = adapter?.origin === "builtin";
  const file = builtIn || configured.status !== "ready" ? undefined : configured.value.kinds[0]?.items.find((item) => item.id === id);
  const shipped = contract.status === "ready" ? contract.value.adapter : undefined;
  const own = useItemAccess({ kind: KIND, id, file, seed: builtIn && shipped ? { id, item: shipped.item } : undefined });
  const { item, errors } = own;

  const failed = [listed, configured, schema, contract].find((load) => load.status === "failed");
  if (failed?.status === "failed") {
    return failed === contract && failed.error.kind === "not_found" ? <NotFound back={{ to: ADAPTERS_LIST, label: "Adapters" }} /> : <ErrorBox error={failed.error} />;
  }
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready" || contract.status !== "ready" || !shipped) return <Loading />;
  if (!adapter || (!builtIn && !file) || item === undefined) return <NotFound back={{ to: ADAPTERS_LIST, label: "Adapters" }} />;

  const fields = schema.value.fields[KIND] ?? [];
  const access: Access = { ...own.access, disabled: builtIn };
  const sourceText = typeof (item as { source?: unknown } | null)?.source === "string" ? (item as { source: string }).source : "";
  const result: CheckResult = checked && same(checked.of, item) ? checked : { passes: shipped.check.passes, total: shipped.check.total, problems: shipped.problems };
  const check = (): Promise<Asked> =>
    call<AdapterCheckOutput>("adapter_check", builtIn ? { id } : { adapter: item, id }).then(
      (answer) => {
        setChecked({ ...answer, of: item });
        return answer.passes ? { ok: true } : { ok: false, reason: adapterCheckWords(answer) };
      },
      (error: unknown) => ({ ok: false, reason: shownError(toOperationError(error).message) }),
    );
  const name = adapter.name ?? id;
  const written = draft.written.find((w) => w.kind === KIND && w.id === id);
  const head = {
    title: name,
    summary: (
      <>
        <span className="pill">{ADAPTER_ORIGIN_WORDS[adapter.origin]}</span>{" "}
        {adapter.built_in_changed && <><span className="pill">{BUILT_IN_CHANGED}</span>{" "}</>}
        <span className={pillClass(result.passes ? undefined : "trouble")}>{adapterCheckWords(result)}</span>
      </>
    ),
    side: (
      <ButtonSecondary label={`Check ${name}`} ask={check}>Check</ButtonSecondary>
    ),
    back: { to: ADAPTERS_LIST, label: "Adapters" },
  };
  const body = (
    <>
      <ItemErrors file={file} errors={errors} fields={fields} />
      {!builtIn && <Refusals />}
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
            <SourceEditor
              text={sourceText}
              refused={access.errorOf("source")}
              problems={result}
              readOnly={builtIn}
              onChange={(text) => access.write("source", text)}
              changed={!same(sourceText, (own.original as { source?: unknown } | null | undefined)?.source ?? sourceText)}
            />
          </div>
          <Fixtures adapter={id} editable={!builtIn} fixtures={fixtures} result={result} />
          <RecentAnswers adapter={id} editable={!builtIn} trackers={recentTrackers(listed.value.adapters, adapter)} fixtures={fixtures} />
    </>
  );
  if (builtIn) {
    return (
      <section className="form-page">
        <p className="form-page-back">
          <Link to={ADAPTERS_LIST}>← Adapters</Link>
        </p>
        <PageHead title={head.title} summary={head.summary} actions={head.side} />
        {body}
      </section>
    );
  }
  const removable = adapter.used_by.length === 0;
  return (
    <FormPage
      {...head}
      submit="Save"
      top
      bottom={false}
      ready={draft.changes > 0}
      busy={draft.saving}
      // A refused save shows the check it ran, marks and all.
      onSubmit={() =>
        draft.save().then((worked) => {
          if (!worked) void check().catch(() => undefined);
          return worked && { name };
        })
      }
      after={removable && <RemoveAdapter id={id} name={name} />}
    >
      {body}
    </FormPage>
  );
}

const configApplied = (change: { kind: string; event?: { name: string } }) => change.kind === "event" && change.event?.name === "config_applied";

/** The Trackers whose answers repair it: those using it, and for a copy those using its built-in. */
function recentTrackers(adapters: { id: string; used_by: string[] }[], adapter: { used_by: string[]; based_on?: { id: string } | null }): string[] {
  const built = adapter.based_on ? (adapters.find((a) => a.id === adapter.based_on?.id)?.used_by ?? []) : [];
  return [...new Set([...adapter.used_by, ...built])];
}

/** Rhai in a monospace textarea; the gutter numbers each line and marks those a problem names. */
function SourceEditor(props: { text: string; refused?: string; problems: CheckResult; readOnly: boolean; changed: boolean; onChange: (text: string) => void }) {
  const lines = props.text.split("\n");
  const marks = new Map<number, string[]>();
  for (const problem of props.problems.problems) {
    const line = sourceLine(problem);
    if (line !== undefined) marks.set(line, [...(marks.get(line) ?? []), `${problem.at} ${problem.message}`]);
  }
  const unplaced = props.problems.problems.filter((problem) => sourceLine(problem) === undefined && problem.fixture == null);
  return (
    <>
      <div className={`source-editor${props.changed ? " changed" : ""}`}>
        <ol className="source-gutter" aria-hidden="true">
          {lines.map((_, index) => {
            const said = marks.get(index + 1);
            return (
              <li key={index} className={said ? "problem" : undefined} data-line={index + 1} title={said?.join("\n")}>
                {index + 1}
              </li>
            );
          })}
        </ol>
        <textarea
          aria-label="source"
          spellCheck={false}
          wrap="off"
          rows={lines.length}
          value={props.text}
          readOnly={props.readOnly}
          onChange={(event) => props.onChange(event.target.value)}
        />
      </div>
      {props.refused && <FieldError>{props.refused}</FieldError>}
      {props.problems.problems.length > 0 && (
        <ul className="adapter-problems">
          {props.problems.problems
            .filter((problem) => sourceLine(problem) !== undefined || unplaced.includes(problem))
            .map((problem, index) => (
              <li key={index} data-at={problem.at}>
                <FieldError aside field={problem.at}>{problem.message}</FieldError>
              </li>
            ))}
        </ul>
      )}
    </>
  );
}

function Fixtures(props: { adapter: AdapterId; editable: boolean; fixtures: Loaded<AdapterFixtureListOutput>; result: CheckResult }) {
  const { fixtures, result } = props;
  if (fixtures.status === "failed") return <ErrorBox error={fixtures.error} />;
  const rows = fixtures.status === "ready" ? fixtures.value.fixtures : [];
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
              <th>Result</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {rows.map((fixture) => (
              <FixtureRow key={fixture.name} adapter={props.adapter} fixture={fixture} result={result} editable={props.editable} />
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

function FixtureRow({ adapter, fixture, result, editable }: { adapter: AdapterId; fixture: AdapterFixture; result: CheckResult; editable: boolean }) {
  const passes = fixturePasses(result, fixture.name);
  const problem = result.problems.find((p) => p.fixture === fixture.name);
  return (
    <TableRow rowStyle="plain" data-fixture={fixture.name}>
      <td className="row-name">
        <code>{fixture.name}</code>
      </td>
      <td data-label="Function">
        <code>{fixture.function}</code>
      </td>
      <td data-label="Expects">{fixtureExpectWords(fixture.expect)}</td>
      <td data-label="Result">
        {passes !== undefined && <span className={pillClass(passes ? undefined : "trouble")}>{ADAPTER_CHECK_WORDS[passes ? "passes" : "fails"]}</span>}
        {problem?.got && <span className="muted"> {problem.got}</span>}
      </td>
      <td className="row-actions">{editable && <BinButton what={`fixture ${fixture.name}`} onDelete={() => call("adapter_fixture_remove", { adapter, name: fixture.name })} />}</td>
    </TableRow>
  );
}

/** Each Tracker's last Site answers; Keep makes one a fixture of this Adapter. */
function RecentAnswers(props: { adapter: AdapterId; editable: boolean; trackers: string[]; fixtures: Loaded<AdapterFixtureListOutput> }) {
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
            <TrackerAnswers key={tracker} adapter={props.adapter} tracker={tracker} editable={props.editable} taken={taken} claim={claim} />
          ))}
        </table>
      )}
    </div>
  );
}

function TrackerAnswers(props: { adapter: AdapterId; tracker: string; editable: boolean; taken: string[]; claim: (name: string) => void }) {
  const answers = useLoad(`indexer_response:${props.tracker}`, () => call<IndexerResponseOutput>("indexer_response", { indexer_id: props.tracker }));
  if (answers.status !== "ready") return null;
  return (
    <tbody data-tracker={props.tracker}>
      {answers.value.responses.map((answer, index) => (
        <TableRow rowStyle="plain" key={`${answer.at}/${index}`} data-answer={index}>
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
            {props.editable && <KeepAnswer adapter={props.adapter} tracker={props.tracker} index={index} name={fixtureName(answer.function, props.taken)} claim={props.claim} />}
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
    return action.run(() => call("adapter_fixture_keep", { adapter: props.adapter, name: props.name, from: { recent: { indexer_id: props.tracker, index: props.index } } }));
  };
  return (
    <>
      <button type="button" aria-label={`Keep as ${props.name}`} disabled={action.pending} onClick={() => void keep()}>
        Keep
      </button>
      {action.error && <FieldError aside>{action.error.message}</FieldError>}
    </>
  );
}

function RemoveAdapter({ id, name }: { id: AdapterId; name: string }): ReactNode {
  return (
    <div className="tracker-remove">
      <RemoveItem kind={KIND} id={id} name={name} onDone={() => redirect(ADAPTERS_LIST)} />
    </div>
  );
}
