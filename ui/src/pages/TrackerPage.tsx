// A Tracker's own page, `/settings/trackers/<id>`, and the add page at `/settings/trackers/new` (#1217).
import { useState, type ReactNode } from "react";
import { call } from "../api";
import { ErrorBox, Loading, NotFound, When, announceChange, toOperationError, useAction, useLoad, useMediaPaths } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { BinButton } from "../bin";
import { type Access, DraftProvider, FieldEditor, FieldError, HelpMark, Input, type InputProps, SecretNamesUnder, useDraft } from "../fields";
import { frequencyUnit, unitWords } from "../units";
import { same } from "../draft";
import { DraftPage } from "../form";
import { Help, HintScope } from "../help";
import { Link, redirect } from "../router";
import { adapterPage } from "./AdapterPage";
import { TestButton } from "../test-button";
import { CONDITIONS, type Condition, checked, managed, needsCondition, withChecked, withManaged } from "../seeding-rule";
import { ruleWords } from "../placement-rule-list";
import { newTracker, offeredAdapters, switchedAdapter } from "../tracker-add";
import COLUMNS from "../tracker-sections.json";
import { at } from "../tree";
import type { ConfigSchemaOutput, Field, IndexerTestOutput, ListedAdapter, OperationError, PlacementRule, RateLimit, SignInHold } from "../types";
import {
  HOLD_WHY_WORDS,
  ADAPTER_ORIGIN_WORDS,
  countOf,
  pillClass,
  adapterSavedWords,
  TEST_FAILED,
  trackerOn,
  trackerState,
  shownError,
} from "../words";
import { ItemErrors, Rules, saveItems, useItemAccess } from "./SettingsBlocks";
import { useAdapterList, useTrackerList } from "../tracker-names";
import { NEW_TRACKER, StateWord, TRACKERS, switchedOn, trackerPage, useConfigList, useFeeds } from "./Trackers";

type Section = "site" | "rate_limit" | "seeding" | "searching";

const TITLES: Record<Section, string> = {
  site: "Site",
  rate_limit: "Rate limit",
  seeding: "Seeding",
  searching: "Searching",
};

export function TrackerPage({ id }: { id: string }) {
  // The add page's Tracker takes its Adapter's id once a site is picked. Kept across the redirect after its first
  // save: until config_list re-reads, the new Tracker's page loads instead of reading Not found.
  const [picked, setPicked] = useState<string>();
  return (
    <DraftProvider key={id} onSaved={() => id === NEW_TRACKER && picked && redirect(trackerPage(picked))}>
      <HintScope value="tracker.">
        <TrackerForm id={id} picked={picked} setPicked={setPicked} />
      </HintScope>
    </DraftProvider>
  );
}

function TrackerForm({ id: address, picked, setPicked }: { id: string; picked?: string; setPicked: (adapter: string) => void }) {
  const listed = useTrackerList();
  const adapterList = useAdapterList();
  const configured = useConfigList("tracker");
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const feeds = useFeeds();
  const mediaPaths = useMediaPaths();
  const draft = useDraft();
  const adding = address === NEW_TRACKER;
  const id = adding ? (picked ?? "") : address;
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const file = adding ? undefined : saved.find((item) => item.id === id);
  const adapters = adapterList.status === "ready" ? adapterList.value.adapters : [];
  const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === id) : undefined;
  const own = useItemAccess({
    kind: "tracker",
    id,
    file,
    inForce: (item, field) => {
      if (field.key !== "rate_limit") return undefined;
      const limit = tracker?.rate_limit ?? adapters.find((adapter) => adapter.id === at(item, "adapter"))?.rate_limit;
      // Edit starts from the limit in force, not from zero (#2007).
      return limit && { words: rateLimitWords(limit), value: limit };
    },
  });
  const { item, errors } = own;
  const adapter = adapters.find((a) => a.id === at(item, "adapter"));
  const access: Access = {
    ...own.access,
    input: trackerInputs(adapters, adapter),
    write: (key, value) => {
      const next = key === "adapter" && adapters.find((a) => a.id === value);
      if (next) own.replace(switchedAdapter(item, next, own.original));
      else own.access.write(key, value);
    },
  };
  const failed = [listed, adapterList, configured, schema].find((load) => load.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (listed.status !== "ready" || adapterList.status !== "ready" || configured.status !== "ready" || schema.status !== "ready") return <Loading />;
  if (!adding && !file) return id === picked ? <Loading /> : <NotFound back={{ to: TRACKERS, label: "Trackers" }} />;
  const fields = schema.value.fields.tracker ?? [];
  const seedingField = fields.find((field) => field.key === "seeding");
  const tags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined;
  const extra: Partial<Record<Section, ReactNode>> = {
    site: tracker?.sign_in_hold && <Held id={id} name={tracker.name} hold={tracker.sign_in_hold} />,
    rate_limit: tracker?.quota && (
      <div className="field" data-key="today">
        <span className="field-key">today</span>
        <div className="field-value">
          {tracker.quota.used} used{tracker.quota.reserved > 0 && ` · ${tracker.quota.reserved} reserved`} · {tracker.quota.left} left
        </div>
      </div>
    ),
  };
  const ready = id !== "" && draft.changes > 0;
  // An unsaved Tracker is not listed yet: its picked Adapter names it.
  const title = adding ? (adapter?.name ?? (id || "Add Tracker")) : (tracker?.name ?? id);
  const summary = !adding && (
    <>
      <StateWord listed={tracker} feed={feed} on={switchedOn(file?.item)} />
      {tracker?.refused_until && (
        <>
          {" "}
          back <When at={tracker.refused_until} due />
        </>
      )}
    </>
  );
  const side = !adding && <TrackerTest id={id} name={title} disabled={draft.changes > 0 || !trackerOn(trackerState(tracker, feed, switchedOn(file?.item)))} />;
  return (
    <DraftPage
      title={title}
      summary={summary}
      side={side}
      back={{ to: "/settings/trackers", label: "Trackers" }}
      name={title}
      submit={adding ? "Add" : "Save"}
      ready={ready}
      top={!adding}
      after={!adding && <RemoveTracker id={id} name={title} />}
    >
      <ItemErrors file={file} errors={errors} fields={fields} />
      <SecretNamesUnder value={`tracker.${id}.`}>
        <div className="tracker-sections">
          {(COLUMNS as Section[][]).map((column) => (
            <div key={column[0]} className="tracker-column">
              {column.map((section) =>
                section === "site" && adding ? (
                  <Panel key={section} section={section}>
                    <NewSite picked={picked} onPick={setPicked} />
                  </Panel>
                ) : section === "seeding" ? (
                  id !== "" &&
                  seedingField && (
                    <Panel key={section} section={section} help={<HelpMark field={seedingField} name="seeding" />}>
                      <Seeding field={seedingField} access={access} />
                    </Panel>
                  )
                ) : (
                  id !== "" && (
                    <Panel key={section} section={section}>
                      {[...(section === "site" ? fields.filter((field) => field.key === "adapter") : []), ...sectionFields(fields, section)].map((field) =>
                        field.key === USED_FOR ? (
                          <RuleRows key={field.key} field={field} access={access} tags={tags} empty={adapter && usedForWords(adapter)} />
                        ) : (
                          <FieldEditor key={field.key} field={field} access={access} />
                        ),
                      )}
                      {extra[section]}
                    </Panel>
                  )
                ),
              )}
            </div>
          ))}
        </div>
      </SecretNamesUnder>
    </DraftPage>
  );
}

// `site` and `searching` hold their keys; `rate_limit` is one.
const sectionFields = (fields: Field[], section: Section) =>
  fields.filter((field) => field.key === section).flatMap((field) => (section === "site" || section === "searching" ? field.fields : [field]));

/** A new Tracker's Site: a named Adapter no Tracker uses yet, then its address and Access. */
export function NewSite({ picked, onPick }: { picked?: string; onPick: (adapter: string) => void }) {
  const listed = useAdapterList();
  const configured = useConfigList("tracker");
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const draft = useDraft();
  const adapters = listed.status === "ready" ? listed.value.adapters : [];
  const { access } = useItemAccess({ kind: "tracker", id: picked ?? "", input: trackerInputs(adapters, adapters.find((adapter) => adapter.id === picked)) });
  const failed = [listed, configured, schema].find((load) => load.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready") return <Loading />;
  const pick = (next: ListedAdapter) => {
    if (picked) draft.setItem("tracker", picked, null, null);
    draft.setItem("tracker", next.id, newTracker(next), undefined);
    onPick(next.id);
  };
  return (
    <>
      <SitePick adapters={offeredAdapters(listed.value.adapters, configured.value.kinds[0]?.items ?? [])} picked={picked} onPick={pick} />
      {picked && sectionFields(schema.value.fields.tracker ?? [], "site").map((field) => <FieldEditor key={field.key} field={field} access={access} />)}
    </>
  );
}

/**
 * `site.access` with its Adapter's names fixed, as text: the Adapter reads only those. `adapter` as a pick of every
 * Adapter, a used one too, on its own row as every other fact on the page sits on its key's row (#1810).
 */
const trackerInputs =
  (adapters: ListedAdapter[], picked: ListedAdapter | undefined): Access["input"] =>
  (props) => {
    const { field } = props;
    if (field.key === "site.access") return picked && field.item ? <AccessRows {...props} item={field.item} names={picked.access} /> : undefined;
    if (field.key !== "adapter") return undefined;
    return <AdapterPick adapters={adapters} picked={picked} {...props} />;
  };

function AdapterPick({ adapters, picked, value, disabled, describedBy, onChange }: InputProps & { adapters: ListedAdapter[]; picked?: ListedAdapter }) {
  const id = typeof value === "string" ? value : "";
  return (
    <span className="adapter-pick">
      <select aria-label="adapter" aria-describedby={describedBy} value={id} disabled={disabled} onChange={(event) => onChange(event.target.value)}>
        {!picked && <option value={id}>{id}</option>}
        {adapters.map((adapter) => (
          <option key={adapter.id} value={adapter.id}>
            {adapter.name ?? adapter.id} · {ADAPTER_ORIGIN_WORDS[adapter.origin]}
          </option>
        ))}
      </select>
      {picked && (
        <Link to={adapterPage(picked.id)} className="button">
          Open
        </Link>
      )}
      {picked && <AdapterSaved adapter={picked} />}
    </span>
  );
}

/** One line per name: the name, its Secret field, and × for a name the Adapter does not give. */
function AccessRows({ field, item, names, value, disabled, errors, onChange }: InputProps & { item: Field; names: string[] }) {
  const map = value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
  const shown = [...names, ...Object.keys(map).filter((name) => !names.includes(name))];
  return (
    <div className="access-rows" role="group" aria-label={field.key}>
      {shown.map((name) => {
        const key = `${field.key}.${name}`;
        const error = errors.errorOf(key);
        return (
          <div key={name} className="access-row">
            <code>{name}</code>
            <span className="access-value">
              <Input field={item} value={map[name]} disabled={disabled} label={key} errors={errors} onChange={(v) => onChange({ ...map, [name]: v })} />
              {!names.includes(name) && (
                <BinButton remove label={`Remove ${key}`} disabled={disabled} onClick={() => onChange(Object.fromEntries(Object.entries(map).filter(([k]) => k !== name)))} />
              )}
              {error && <FieldError>{error}</FieldError>}
            </span>
          </div>
        );
      })}
    </div>
  );
}

const USED_FOR = "searching.used_for";

/** An empty `used_for` is not None: it is every Kind the Adapter's `used_for` serves (#2208). */
const usedForWords = (adapter: Pick<ListedAdapter, "used_for">) => adapter.used_for.map((kind) => ruleWords({ kind })).join(", ");

/** A list of placement rules, edited as a Media path's are. */
function RuleRows({ field, access, tags, empty }: { field: Field; access: Access; tags: string[]; empty?: string }) {
  const read = access.read(field.key);
  const rulesOf = (value: unknown) => (Array.isArray(value) ? (value as PlacementRule[]) : []);
  const rules = rulesOf(read.value);
  const error = access.errorOf(field.key);
  const errors = [...(error ? [error] : []), ...access.errorsUnder(field.key).map((under) => under.message)];
  const write = (next: PlacementRule[]) => access.write(field.key, next.length > 0 ? next : undefined);
  return (
    <Rules id={field.key} field={field} rules={rules} tags={tags} errors={errors} changed={!same(rules, rulesOf(read.original))} empty={empty} onChange={write} />
  );
}

function Panel({ section, help, children }: { section: Section; help?: ReactNode; children: ReactNode }) {
  return (
    <div className="panel tracker-section" data-section={section}>
      <h2>
        {TITLES[section]}
        {help}
      </h2>
      {children}
    </div>
  );
}

/** `seeding.managed`, then each condition behind its own Switch, then `seeding.remove_when` once both are on. */
function Seeding({ field, access }: { field: Field; access: Access }) {
  const seeding = access.read("seeding").value;
  const child = (key: string) => field.fields.find((f) => f.key === `seeding.${key}`);
  // A condition that is on needs a value, so its input never offers unset.
  const needed = (f: Field): Field => ({ ...f, nullable: false });
  const own: Access = {
    ...access,
    write: (key, value) => (key === "seeding.managed" ? access.write("seeding", withManaged(seeding, value === true)) : access.write(key, value)),
    // The save's refusal stands until a condition has a value, not only until the Switch changes.
    errorOf: (key) => (key === "seeding.managed" && !needsCondition(seeding) ? undefined : access.errorOf(key)),
  };
  const managedField = child("managed");
  const removeWhen = child("remove_when");
  const shown = (key: Condition) => {
    const f = child(key);
    return (
      f && (
        <FieldEditor
          key={key}
          field={needed(f)}
          access={own}
          label={f.key}
          check={{ on: checked(seeding, key), onChange: (on) => access.write("seeding", withChecked(seeding, key, on)) }}
        />
      )
    );
  };
  const error = access.errorOf("seeding");
  return (
    <>
      {managedField && <FieldEditor field={managedField} access={own} label={managedField.key} />}
      {managed(seeding) && CONDITIONS.map(shown)}
      {managed(seeding) && removeWhen && CONDITIONS.every((key) => checked(seeding, key)) && (
        // The schema leaves the default out, as the file does: `any` is never written.
        <FieldEditor field={{ ...removeWhen, default: "any" }} access={own} label={removeWhen.key} />
      )}
      {error && <FieldError>{error}</FieldError>}
    </>
  );
}

/** The add page's first field: a named Adapter no Tracker uses yet. */
function SitePick({ adapters, picked, onPick }: { adapters: ListedAdapter[]; picked?: string; onPick: (adapter: ListedAdapter) => void }) {
  return (
    <div className="tracker-site-pick">
      <select
          aria-label="Site"
          autoFocus
          value={picked ?? ""}
          onChange={(event) => {
            const adapter = adapters.find((s) => s.id === event.target.value);
            if (adapter) onPick(adapter);
          }}
        >
          <option value="" disabled>
            {adapters.length === 0 ? "Every site added" : "Pick a site"}
          </option>
          {adapters.map((adapter) => (
            <option key={adapter.id} value={adapter.id}>
              {adapter.name}
            </option>
          ))}
      </select>
    </div>
  );
}

/** Who saved the Adapter, and when. */
function AdapterSaved({ adapter }: { adapter: ListedAdapter }) {
  const saved = adapterSavedWords(adapter, Date.now());
  return saved ? <span className="adapter-saved muted">{saved}</span> : null;
}

/** As the fields below it read: `10 /min · burst 5 · 1000 /d` (design language rule 43). */
function rateLimitWords(limit: RateLimit): string {
  const words = [unitWords(limit.calls, frequencyUnit("m")), `burst ${limit.burst}`];
  if (limit.quota != null) words.push(unitWords(limit.quota, frequencyUnit("d")));
  return words.join(" · ");
}

/**
 * Reads the saved Tracker's first Feed page under its Rate limit and quota; it calls the site, so only a click runs
 * it. The state word beside it gives the answer's word once the re-read after it lands.
 */
export function TrackerTest({ id, name, disabled }: { id: string; name: string; disabled: boolean }) {
  const [result, setResult] = useState<{ read: number } | { error: OperationError }>();
  const test = () =>
    call<IndexerTestOutput>("indexer_test", { indexer_id: id, feed: true })
      .then(
        (answer) => {
          setResult({ read: answer.releases.length });
          return countOf(answer.releases.length, "Release");
        },
        (error: unknown) => {
          setResult({ error: toOperationError(error) });
          return TEST_FAILED;
        },
      )
      .finally(announceChange);
  return (
    <span className="tracker-test">
      {result && "error" in result ? (
        <span>
          <span className={pillClass("trouble")}>{TEST_FAILED}</span>
          <Help text={shownError(result.error.message)} about={TEST_FAILED} />
        </span>
      ) : (
        result && countOf(result.read, "Release")
      )}
      <TestButton label={`Test ${name}`} disabled={disabled} ask={test} />
    </span>
  );
}

/** Clearing a Sign-in hold: the next poll or search signs in once. */
function Held({ id, name, hold }: { id: string; name: string; hold: SignInHold }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <div className="field" data-key="sign_in_hold">
      <span className="field-key">Sign-in hold</span>
      <div className="field-value">
        <span>
          {HOLD_WHY_WORDS[hold.why]} · <When at={hold.since} />
        </span>
        {confirm.asking ? (
          <Confirm
            as="span"
            action="Clear hold"
            busy={action.pending}
            onConfirm={() => action.run(() => call("sign_in_hold_clear", { indexer_id: id }), confirm.done)}
            onBack={confirm.back}
          >
            Clear hold?
          </Confirm>
        ) : (
          <button ref={confirm.opener} type="button" aria-label={`Clear ${name}'s hold`} onClick={() => confirm.ask(true)}>
            Clear hold…
          </button>
        )}
        {action.error && <ErrorBox error={action.error} />}
      </div>
    </div>
  );
}

function RemoveTracker({ id, name }: { id: string; name: string }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <div className="tracker-remove">
      {confirm.asking ? (
        <Confirm
          as="span"
          action="Remove"
          busy={action.pending}
          // Past the leave guard: unsaved edits to a removed Tracker have nothing to keep.
          onConfirm={() => action.run(() => saveItems([{ kind: "tracker", id, item: null }]), () => redirect("/settings/trackers"))}
          onBack={confirm.back}
        >
          Remove {name}?
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" aria-label={`Remove ${name}`} onClick={() => confirm.ask(true)}>
          Remove…
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

