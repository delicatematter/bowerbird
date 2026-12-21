// An Adapter's own page, `/settings/adapters/<id>`, and a Duplicate's at `/settings/adapters/new?from=<id>` (#1821).
import { Th } from "../columns";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { fixturePasses, sourceLine, type CheckResult } from "../adapter-check";
import { ErrorBox, Loading, NotFound, When, remember, remembered, toOperationError, useAction, useCopy, useLoad, type Loaded } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { same } from "../draft";
import { DraftProvider, FieldEditor, FieldError, HelpMark, useDraft, type Access } from "../fields";
import { FormPage, Refusals } from "../form";
import { HintScope } from "../help";
import { useKeyColumn } from "../key-column";
import { PageHead } from "../page-head";
import { isSet } from "../rate-limit";
import { RateLimitRows } from "../rate-limit-rows";
import { at } from "../tree";
import { Link, redirect, useLocation } from "../router";
import { ButtonSecondary, type Asked } from "../button";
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
  OperationError,
} from "../types";
import { ADAPTER_CHECK_WORDS, ADAPTER_ORIGIN_WORDS, BUILT_IN_CHANGED, HOSTS_ADDED, adapterCheckWords, fixtureExpectWords, pillClass, shownError } from "../words";
import { ItemErrors, RemoveItem, useItemAccess } from "./SettingsBlocks";
import { ADAPTERS_LIST, trackerPage, useConfigList } from "./Trackers";

export const ADAPTERS = "/settings/adapters";
// #2575: an Adapter whose id is `new` never opens its page.
export const NEW_ADAPTER = "new";
export const adapterPage = (id: AdapterId) => `${ADAPTERS}/${encodeURIComponent(id)}`;
export const duplicatePage = (from: AdapterId) => `${ADAPTERS}/${NEW_ADAPTER}?from=${encodeURIComponent(from)}`;

const KIND = "adapter";

type Section = "site" | "rate_limit" | "sign_in" | "searches";

/** Header keys by panel; a key no panel names goes under Site, so none is lost. */
const SECTIONS: Record<Section, { title: string; keys: string[] }> = {
  site: { title: "Site", keys: ["name", "url", "hosts"] },
  rate_limit: { title: "Rate limit", keys: ["rate_limit"] },
  sign_in: { title: "Sign-in", keys: ["sign_in", "session_cookie", "access", "link_access", "plain_params"] },
  searches: { title: "Searches", keys: ["search", "categories"] },
};
/** Set by the page: the Source panel, and Duplicate. */
const OWN_KEYS = ["source", "based_on"];

const sectionFields = (fields: Field[], section: Section) => {
  const named = Object.values(SECTIONS).flatMap((s) => s.keys);
  return fields.filter(
    (field) => SECTIONS[section].keys.includes(field.key) || (section === "site" && !named.includes(field.key) && !OWN_KEYS.includes(field.key)),
  );
};

/** A Duplicate's fixture copies a save could not keep, shown on the copy's page. */
type Refused = { name: string; error: OperationError };
const refusedKey = (id: AdapterId) => `adapter_fixture_copy:${id}`;

export function AdapterPage({ id }: { id: string }) {
  const from = useLocation().query.get("from") ?? undefined;
  // Set by the form: what follows a save nothing refused.
  const saved = useRef<() => void>(undefined);
  return (
    <DraftProvider key={`${id}?${from ?? ""}`} onSaved={() => saved.current?.()}>
      <HintScope value="adapter.">
        <AdapterForm id={id} from={from} saved={saved} />
      </HintScope>
    </DraftProvider>
  );
}

function AdapterForm({ id: address, from, saved }: { id: string; from?: string; saved: { current?: () => void } }) {
  const adding = address === NEW_ADAPTER;
  // The Adapter read: this one, or the one a Duplicate copies.
  const source = adding ? (from ?? "") : address;
  const listed = useAdapterList();
  const configured = useConfigList(KIND);
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const contract = useLoad(`adapter_contract:${source}`, () => call<AdapterContractOutput>("adapter_contract", { adapter: source }), configApplied);
  const fixtures = useLoad(`adapter_fixture_list:${source}`, () => call<AdapterFixtureListOutput>("adapter_fixture_list", { adapter: source }), configApplied);
  const draft = useDraft();
  const [copyId, setCopyId] = useState<string>();
  const [checked, setChecked] = useState<CheckResult & { of: unknown }>();
  // A Duplicate's refused fixture copies show on the copy's first page only.
  const [refused] = useState(() => remembered<Refused[]>(refusedKey(address)) ?? []);
  useEffect(() => remember(refusedKey(address), undefined), []);
  const id = adding ? (copyId ?? "") : address;
  const adapter = listed.status === "ready" ? listed.value.adapters.find((a) => a.id === source) : undefined;
  const builtIn = !adding && adapter?.origin === "builtin";
  const file = adding || builtIn || configured.status !== "ready" ? undefined : configured.value.kinds[0]?.items.find((item) => item.id === id);
  const shipped = contract.status === "ready" ? contract.value.adapter : undefined;
  const own = useItemAccess({ kind: KIND, id, file, seed: builtIn && shipped ? { id, item: shipped.item } : undefined });
  const { item, errors } = own;

  // A Duplicate drafts its copy once, under an id no Adapter has, so Save sends it whole.
  const copy = adding && listed.status === "ready" && contract.status === "ready" ? contract.value : undefined;
  useEffect(() => {
    if (!copy?.adapter || listed.status !== "ready") return;
    const taken = new Set(listed.value.adapters.map((a) => a.id));
    const next = freeId(`${source}-copy`, taken);
    const builtInOf = copy.adapter.origin === "builtin" ? copy.built_in?.find((b) => b.id === source) : undefined;
    const based_on = builtInOf ? { id: source, hash: builtInOf.hash } : (copy.adapter.item.based_on ?? null);
    setCopyId(next);
    // The copy is named as its page is titled: the name it was copied from, then "copy".
    const named = typeof copy.adapter.item.name === "string" ? { name: `${copy.adapter.item.name} copy` } : {};
    draft.setItem(KIND, next, { ...copy.adapter.item, ...named, based_on }, undefined);
  }, [copy !== undefined]);

  // After a Duplicate's save: its fixtures are kept on the copy, then its own page opens.
  saved.current = () => {
    if (!adding || !copyId) return;
    const names = fixtures.status === "ready" ? fixtures.value.fixtures.map((f) => f.name) : [];
    void Promise.all(
      names.map((name) =>
        call("adapter_fixture_keep", { adapter: copyId, name, from: { fixture: { adapter: source, name } } }).then(
          () => undefined,
          (error: unknown): Refused => ({ name, error: toOperationError(error) }),
        ),
      ),
    ).then((answers) => {
      const refused = answers.filter((answer) => answer !== undefined);
      if (refused.length > 0) remember(refusedKey(copyId), refused);
      redirect(adapterPage(copyId));
    });
  };

  const failed = [listed, configured, schema, contract].find((load) => load.status === "failed");
  if (failed?.status === "failed") {
    return failed === contract && failed.error.kind === "not_found" ? <NotFound back={{ to: ADAPTERS_LIST, label: "Adapters" }} /> : <ErrorBox error={failed.error} />;
  }
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready" || contract.status !== "ready" || !shipped) return <Loading />;
  if (!adapter || (!builtIn && !adding && !file) || item === undefined) return adding ? <Loading /> : <NotFound back={{ to: ADAPTERS_LIST, label: "Adapters" }} />;

  const fields = schema.value.fields[KIND] ?? [];
  const access: Access = { ...own.access, disabled: builtIn };
  const sourceText = typeof (item as { source?: unknown } | null)?.source === "string" ? (item as { source: string }).source : "";
  const result: CheckResult = checked && same(checked.of, item) ? checked : { passes: shipped.check.passes, total: shipped.check.total, problems: shipped.problems };
  const check = (): Promise<Asked> =>
    call<AdapterCheckOutput>("adapter_check", builtIn ? { id: source } : { adapter: item, id: source }).then(
      (answer) => {
        setChecked({ ...answer, of: item });
        return answer.passes ? { ok: true } : { ok: false, reason: adapterCheckWords(answer) };
      },
      (error: unknown) => ({ ok: false, reason: shownError(toOperationError(error).message) }),
    );
  const typedName = (item as { name?: unknown } | null)?.name;
  const name = adding ? (typeof typedName === "string" && typedName !== "" ? typedName : id) : (adapter.name ?? id);
  const written = draft.written.find((w) => w.kind === KIND && w.id === id);
  const head = {
    title: name,
    summary: !adding && (
      <>
        <span className="pill">{ADAPTER_ORIGIN_WORDS[adapter.origin]}</span>{" "}
        {adapter.built_in_changed && <><span className="pill">{BUILT_IN_CHANGED}</span>{" "}</>}
        <span className={pillClass(result.passes ? undefined : "trouble")}>{adapterCheckWords(result)}</span>
      </>
    ),
    side: (
      <span className="adapter-actions">
        <ButtonSecondary label={`Check ${name}`} ask={check}>Check</ButtonSecondary>
        {!adding && (
          <Link to={duplicatePage(source)} className="button">
            Duplicate
          </Link>
        )}
        {!adding && <CopyForAgent id={source} />}
      </span>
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
      <div className="adapter-sections">
        <Header>
          {(Object.keys(SECTIONS) as Section[]).map((section) => (
            <div key={section} className="panel adapter-section" data-section={section}>
              <h2>
                {SECTIONS[section].title}
                {section === "rate_limit" && sectionFields(fields, section).map((field) => <HelpMark key={field.key} field={field} name={field.key} />)}
              </h2>
              {sectionFields(fields, section).map((field) =>
                section === "rate_limit" ? <RateLimitRows key={field.key} field={field} access={access} inForce={isSet(at(own.original, "rate_limit")) ? undefined : adapter.rate_limit} /> : <FieldEditor key={field.key} field={field} access={access} />,
              )}
            </div>
          ))}
        </Header>
        <div className="adapter-body">
          <div className="panel adapter-section" data-section="source">
            <h2>Source</h2>
            <SourceEditor
              text={sourceText}
              problems={result}
              readOnly={builtIn}
              onChange={(text) => access.write("source", text)}
              changed={!same(sourceText, (own.original as { source?: unknown } | null | undefined)?.source ?? sourceText)}
            />
          </div>
          <Fixtures adapter={source} editable={!adding && !builtIn} fixtures={fixtures} result={result} refused={adding ? [] : refused} />
          {!adding && <RecentAnswers adapter={id} editable={!builtIn} trackers={recentTrackers(listed.value.adapters, adapter)} fixtures={fixtures} />}
        </div>
      </div>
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
  const removable = !adding && adapter.used_by.length === 0;
  return (
    <FormPage
      {...head}
      submit="Save"
      top
      bottom={false}
      ready={draft.changes > 0 && id !== ""}
      busy={draft.saving}
      onAttempt={draft.attempt}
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

/** `wanted`, else it with the lowest `-<n>` from 2 that no Adapter has. */
function freeId(wanted: string, taken: Set<string>): string {
  if (!taken.has(wanted)) return wanted;
  let n = 2;
  while (taken.has(`${wanted}-${n}`)) n++;
  return `${wanted}-${n}`;
}

/** The Trackers whose answers repair it: those using it, and for a copy those using its built-in. */
function recentTrackers(adapters: { id: string; used_by: string[] }[], adapter: { used_by: string[]; based_on?: { id: string } | null }): string[] {
  const built = adapter.based_on ? (adapters.find((a) => a.id === adapter.based_on?.id)?.used_by ?? []) : [];
  return [...new Set([...adapter.used_by, ...built])];
}

/** The header's panels, their key column their own widest key, as a Tracker's: the page-wide one pushes a value out of a half-width panel. */
function Header({ children }: { children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useKeyColumn(box);
  return (
    <div className="adapter-header" ref={box}>
      {children}
    </div>
  );
}

/** Rhai in a monospace textarea; the gutter numbers each line and marks those a problem names. */
function SourceEditor(props: { text: string; problems: CheckResult; readOnly: boolean; changed: boolean; onChange: (text: string) => void }) {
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
      {props.problems.problems.length > 0 && (
        <ul className="adapter-problems">
          {props.problems.problems
            .filter((problem) => sourceLine(problem) !== undefined || unplaced.includes(problem))
            .map((problem, index) => (
              <li key={index} data-at={problem.at}>
                <FieldError field={problem.at}>{problem.message}</FieldError>
              </li>
            ))}
        </ul>
      )}
    </>
  );
}

function Fixtures(props: { adapter: AdapterId; editable: boolean; fixtures: Loaded<AdapterFixtureListOutput>; result: CheckResult; refused: Refused[] }) {
  const { fixtures, result } = props;
  if (fixtures.status === "failed") return <ErrorBox error={fixtures.error} />;
  const rows = fixtures.status === "ready" ? fixtures.value.fixtures : [];
  return (
    <div className="panel adapter-section" data-section="fixtures">
      <h2>Fixtures</h2>
      {rows.length > 0 && (
        <table className="stack adapter-fixtures">
          <thead>
            <tr>
              <th>Name</th>
              <Th tip="column.function">Function</Th>
              <Th tip="column.expects">Expects</Th>
              <th>Result</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {rows.map((fixture) => (
              <FixtureRow key={fixture.name} adapter={props.adapter} fixture={fixture} result={result} editable={props.editable} />
            ))}
          </tbody>
        </table>
      )}
      {props.refused.map((refused) => (
        <FieldError key={refused.name} field={refused.name}>
          {refused.error.message}
        </FieldError>
      ))}
    </div>
  );
}

function FixtureRow({ adapter, fixture, result, editable }: { adapter: AdapterId; fixture: AdapterFixture; result: CheckResult; editable: boolean }) {
  const passes = fixturePasses(result, fixture.name);
  const problem = result.problems.find((p) => p.fixture === fixture.name);
  return (
    <tr data-fixture={fixture.name}>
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
      <td className="row-actions">{editable && <RemoveFixture adapter={adapter} name={fixture.name} />}</td>
    </tr>
  );
}

function RemoveFixture({ adapter, name }: { adapter: AdapterId; name: string }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <>
      {confirm.asking ? (
        <Confirm
          as="span"
          action="Remove"
          busy={action.pending}
          onConfirm={() => action.run(() => call("adapter_fixture_remove", { adapter, name }), confirm.done)}
          onBack={confirm.back}
        >
          Remove {name}?
        </Confirm>
      ) : (
        <BinButton opener={confirm.opener} label={`Remove ${name}`} onClick={() => confirm.ask(true)} />
      )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Each Tracker's last Site answers; Keep makes one a fixture of this Adapter. */
function RecentAnswers(props: { adapter: AdapterId; editable: boolean; trackers: string[]; fixtures: Loaded<AdapterFixtureListOutput> }) {
  // Names a Keep claimed before the fixture list re-reads: a second Keep must not replace the first.
  const [claimed, setClaimed] = useState<string[]>([]);
  const taken = [...(props.fixtures.status === "ready" ? props.fixtures.value.fixtures.map((f) => f.name) : []), ...claimed];
  const claim = (name: string) => setClaimed((names) => [...names, name]);
  return (
    <div className="panel adapter-section" data-section="recent">
      <h2>Recent answers</h2>
      {props.trackers.length > 0 && (
        <table className="stack adapter-recent">
          <thead>
            <tr>
              <th>Tracker</th>
              <Th tip="column.function">Function</Th>
              <th>Status</th>
              <th>When</th>
              <th />
            </tr>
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
        <tr key={`${answer.at}/${index}`} data-answer={index}>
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
        </tr>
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
      {action.error && <FieldError>{action.error.message}</FieldError>}
    </>
  );
}

/** `adapter_contract`'s `text` for this Adapter: what an agent fetches, in one copy. */
function CopyForAgent({ id }: { id: AdapterId }) {
  const [copied, copy] = useCopy();
  // Read ahead: Safari refuses a clipboard write that waits on a call after the click.
  const text = useLoad(`adapter_contract:${id}:text`, () => call<AdapterContractOutput>("adapter_contract", { adapter: id, text: true }));
  return (
    <button type="button" disabled={text.status !== "ready"} onClick={() => text.status === "ready" && copy(() => text.value.text ?? "")}>
      {copied ?? "Copy for agent"}
    </button>
  );
}

function RemoveAdapter({ id, name }: { id: AdapterId; name: string }): ReactNode {
  return (
    <div className="tracker-remove">
      <RemoveItem kind={KIND} id={id} name={name} onDone={() => redirect(ADAPTERS_LIST)} />
    </div>
  );
}
