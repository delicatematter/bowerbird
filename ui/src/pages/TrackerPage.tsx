// A Tracker's own page, `/settings/trackers/<id>`, and the add page at `/settings/trackers/new`.
import { Fragment, useEffect, useState, type ReactNode } from "react";
import { call } from "../api";
import { ErrorBox, Loading, When, announceChange, anyLoading, failedRead, toOperationError, useLoad, useMediaPaths } from "../common";
import { NotFound } from "../not-found";
import { BinButton } from "../bin";
import { type Access, DraftProvider, FieldEditor, FieldError, FieldKey, HelpMark, Input, type InputProps, LockedWhy, PlainRow, SecretNamesUnder, SecretsAgain, useDraft, useSecretList } from "../fields";
import { RateLimitRows } from "../rate-limit-rows";
import { same, saveInput } from "../draft";
import { DraftPage } from "../form";
import { SettingsGroup } from "../page-head";
import { Link, redirect, useLocation } from "../router";
import { adapterPage } from "./AdapterPage";
import { ButtonSecondary, type Asked } from "../button";
import { CONDITIONS, type Condition, checked, enabled, NEEDS_CONDITION, needsCondition, withChecked, withEnabled } from "../seeding-rule";
import { useRefusal } from "../form-hold";
import { Help, HintScope } from "../help";
import { RULE_KINDS, kindsWord, tagsOf, tagsText } from "../placement-rules";
import { onlyKind, readSearchFor, searchForRefusal, writeSearchFor, type SearchFor } from "../search-for";
import { Checkbox } from "../checkbox";
import { ConnectButton } from "../connect-button";
import { TagsBox } from "../tags-box";
import { directDraft, idsWithSecrets, isUnread, newTracker, newTrackerId, offeredAdapters, renamedSecrets, renamedTracker, secretsOf, switchedAdapter, variableRows, variableValue, type VariableRow } from "../tracker-add";
import { isPersons, PICKED_PROWLARR, PROWLARR, PROWLARR_KEYS, prowlarrTyped, prowlarrUrl, throughProwlarr } from "../prowlarr";
import { askRow } from "../reach";
import SECTIONS from "../tracker-sections.json";
import { at, withAt } from "../tree";
import type { ConfigSchemaOutput, Field, GivenSecret, IndexerTestOutput, ListedAdapter, PlacementRule, ProwlarrTestInput, ProwlarrTestOutput, SettingsSaveInput, SignInHold } from "../types";
import {
  holdWords,
  capitalized,
  KEY_AGAIN,
  NO_API_KEY,
  NOT_SEARCHED,
  adapterSavedWords,
  trackerOn,
  trackerState,
  trackerTroubleWord,
  COMES_BACK,
  TRACKER_SECRETS_GO,
  TRACKER_STATE_WORDS,
} from "../words";
import { ProwlarrFields } from "./ProwlarrConnection";
import { ItemErrors, RemovePageItem, Rules, useItemAccess, useSettings } from "./SettingsBlocks";
import { useAdapterList, useTrackerList } from "../tracker-names";
import { ClearHold, MOVE_HERE, NEW_TRACKER, StateWord, TRACKERS, opensDirect, stateAsked, statedOf, switchedOn, trackerPage, useConfigList, useFeeds } from "./Trackers";

const BASE = "tracker";

type Section = keyof typeof SECTIONS;

const TITLES: Record<Section, string> = {
  site: "Site",
  rate_limit: "Rate limit",
  remove_seeded: "Remove seeded downloads",
  cross_seeding: "Cross-seeding to this tracker",
  searching: "Searching",
};

export function TrackerPage({ id }: { id: string }) {
  // The add page's Tracker takes an id once its Adapter is picked, and another as it is named. Kept across the redirect after its first
  // save: until config_list re-reads, the new Tracker's page loads instead of reading Not found.
  const [picked, setPicked] = useState<string>();
  return (
    <DraftProvider key={id} onSaved={() => id === NEW_TRACKER && picked && redirect(picked === PICKED_PROWLARR ? TRACKERS : trackerPage(picked))}>
      <HintScope value="tracker.">
        <TrackerForm id={id} picked={picked} setPicked={setPicked} />
      </HintScope>
    </DraftProvider>
  );
}

function TrackerForm({ id: address, picked, setPicked }: { id: string; picked?: string; setPicked: (id: string) => void }) {
  const listed = useTrackerList();
  const adapterList = useAdapterList();
  const configured = useConfigList("tracker");
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const settings = useSettings();
  const secretList = useSecretList();
  const feeds = useFeeds();
  const mediaPaths = useMediaPaths();
  const draft = useDraft();
  const [connected, setConnected] = useState(false);
  const [nothingToType, setNothingToType] = useState(false);
  /** Each press of Move to Bowerbird starts its Connect anew. */
  const [moves, setMoves] = useState(0);
  /** What the last press filled in. */
  const [filled, setFilled] = useState<unknown>();
  const adding = address === NEW_TRACKER;
  const connecting = adding && picked === PICKED_PROWLARR;
  const id = adding ? (connecting ? "" : (picked ?? "")) : address;
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const file = adding ? undefined : saved.find((item) => item.id === id);
  const adapters = adapterList.status === "ready" ? adapterList.value.adapters : [];
  const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === id) : undefined;
  const fields = schema.status === "ready" ? (schema.value.fields.tracker ?? []) : [];
  const own = useItemAccess({
    kind: "tracker",
    id,
    fields,
    file,
    base: BASE,
  });
  const { item, errors } = own;
  // Imported, it is the person's own from the first edit on.
  const prowlarrs = !adding && throughProwlarr(item);
  const direct = prowlarrs ? tracker?.direct : undefined;
  const reader = direct && adapters.find((a) => a.id === direct.adapter);
  const readDirectly = () => {
    if (!direct || !reader) return;
    const { item: next, secrets } = directDraft(id, item, reader, direct, { prowlarr: Number(at(item, "prowlarr")) });
    own.replace(next);
    setFilled(next);
    for (const [name, given] of Object.entries(secrets)) draft.setSecret(name, given);
    setNothingToType(reader.variables.every(({ name, secret, optional }) => !secret || optional || direct.keys?.includes(name)));
    setMoves((was) => was + 1);
  };
  // It waits for a Connect that worked, as a new Tracker does.
  const moving = !adding && !prowlarrs && (throughProwlarr(file?.item ?? own.original) || (own.drafted !== undefined && own.original === undefined));
  // The site went from Prowlarr meanwhile, and its Tracker with it: Save puts the one typed here in its place.
  const goneFromProwlarr = !adding && configured.status === "ready" && !file && !prowlarrs && throughProwlarr(own.original);
  useEffect(() => {
    if (goneFromProwlarr) draft.anew("tracker", id);
  }, [goneFromProwlarr]);
  const { query } = useLocation();
  const opened = opensDirect(query) && listed.status === "ready" && adapterList.status === "ready" && configured.status === "ready";
  useEffect(() => {
    if (!opened) return;
    readDirectly();
    redirect(trackerPage(id));
  }, [opened]);
  const adapter = adapters.find((a) => a.id === at(item, "adapter"));
  const inForce = adapter?.rate_limit;
  const access: Access = {
    ...own.access,
    input: trackerInputs(adapters, adapter),
    write: (key, value) => {
      const next = key === "adapter" && adapters.find((a) => a.id === value);
      if (next) own.replace(switchedAdapter(item, next, moving ? filled : own.original));
      else own.access.write(key, variableValue(key, value, adapter?.variables ?? []));
    },
  };
  // Its name is known without these two, so its head stays over their error.
  const unread = failedRead(feeds, mediaPaths);
  const needed = [listed, adapterList, configured, schema, settings, secretList];
  const failed = failedRead(...needed) && failedRead(...needed, feeds, mediaPaths);
  if (failed) return <ErrorBox error={failed} />;
  if (anyLoading(settings, secretList, feeds, mediaPaths) || listed.status !== "ready" || adapterList.status !== "ready" || configured.status !== "ready" || schema.status !== "ready") return <Loading />;
  if (!adding && !file && !own.drafted) return id === picked ? <Loading /> : <NotFound />;
  const seedingField = fields.find((field) => field.key === "remove_seeded");
  const crossSeeding = fields.find((field) => field.key === "cross_seeding");
  const limitField = fields.find((field) => field.key === "rate_limit");
  const tags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined;
  const extra: Partial<Record<Section, ReactNode>> = {
    site: tracker?.sign_in_hold && <Held id={id} name={tracker.name} hold={tracker.sign_in_hold} />,
    rate_limit: tracker?.quota && (
      <PlainRow name="Used today" tip="tracker.today" data-key="today">
        {tracker.quota.used} · {tracker.quota.left} left
      </PlainRow>
    ),
  };
  const shown = {
    site: siteRows(fields, adapter, item, at(file?.item, "name") != null).filter(({ field }) => !prowlarrs || isPersons(field.key)),
    searching: sectionFields(fields, "searching"),
  };
  const given = id !== "" || connecting;
  const ready = given && draft.changes > 0 && ((!adding && !moving) || connected);
  // An unsaved Tracker is not listed yet: its typed name names it.
  const typed = at(item, "name");
  const drafted = (typeof typed === "string" && typed.trim()) || undefined;
  const title = connecting ? PROWLARR : adding ? (drafted ?? "Add tracker") : (tracker?.name ?? (file ? undefined : drafted) ?? id);
  const state = trackerState(tracker, feed, switchedOn(file?.item), !!file && !!trackerTroubleWord(file));
  const known = stateAsked(state, feed);
  // The rest its Connect's mark says, or its want of one.
  const summary = file && !known && statedOf(file, tracker, feed) && (
    <StateWord file={file} listed={tracker} feed={feed} brief />
  );
  const edited = draft.changes > 0;
  const side = (clearSave: () => void) => (
    <ConnectButton
      key={moves}
      name={title}
      typed={edited ? [draft.items, draft.secrets] : undefined}
      saving={draft.saving}
      // An edit may be what turns it on again, such as the key it lacks.
      form
      itself={moving && nothingToType}
      onMark={(mark) => setConnected(!!mark?.ok)}
      disabled={draft.saving || !(moving || (edited ? switchedOn(item) : trackerOn(state)))}
      known={edited ? undefined : known}
      connect={async () => (clearSave(), !edited ? trackerAsked(id) : (await draft.check(true)) ? trackerAsked(id, { tracker: item, secrets: secretsOf(item, draft.secrets) }) : undefined)}
    />
  );
  const connectNew = (clearSave: () => void, buttons: ReactNode) => (
    <ConnectButton
      typed={[draft.items, draft.secrets, draft.settings]}
      form
      off={given ? undefined : { tip: "tracker.pick_first" }}
      disabled={draft.saving}
      connect={async () => (clearSave(), (await draft.check()) ? inputAsked(picked ?? "", saveInput(draft.settings, draft.items, draft.secrets)) : undefined)}
      onMark={(mark) => {
        setConnected(!!mark?.ok);
        // An edit takes a refused add's cross along, or it would slide into this mark's place (rule 34).
        if (!mark) clearSave();
      }}
    >
      {buttons}
    </ConnectButton>
  );
  return (
    <DraftPage
      title={title}
      summary={summary}
      side={adding ? undefined : side}
      back={{ to: "/settings/trackers", label: "Trackers" }}
      submit={adding ? "Add tracker" : "Save"}
      ready={ready}
      off={(moving || (adding && given)) && !connected ? { tip: "tracker.connect_first" } : undefined}
      top={!adding}
      bottom={adding}
      connect={adding ? connectNew : undefined}
      remove={
        file && (
          // Prowlarr would bring its own back.
          <RemovePageItem kind="tracker" id={id} name={title} to={TRACKERS} off={throughProwlarr(file?.item) ? { tip: "tracker.from_prowlarr" } : undefined} text={<TrackerGoes />} />
        )
      }
    >
      <ItemErrors file={file} errors={errors} fields={[...fields.filter((field) => field.key !== "variables"), ...shown.site.map((row) => row.field)]} base={access.base} />
      {unread ? (
        <ErrorBox error={unread} />
      ) : (
      <SecretNamesUnder value={`tracker.${id}.`}>
        <SecretsAgain value={moving}>
        {(Object.keys(SECTIONS) as Section[]).map((section) =>
          section === "site" && adding ? (
            <Panel key={section} section={section}>
              <NewSite focus picked={picked} onPick={setPicked} />
            </Panel>
          ) : id === "" ? null : section === "remove_seeded" ? (
            seedingField && (
              <Panel key={section} section={section} widest="tracker.remove_seeded.remove_when" help={prowlarrs ? <> <Help tip="tracker.prowlarr.remove_seeded" about={TITLES.remove_seeded} /></> : <HelpMark field={seedingField} name="tracker.remove_seeded" />}>
                <Seeding field={seedingField} access={access} />
              </Panel>
            )
          ) : section === "cross_seeding" ? (
            crossSeeding && <CrossSeeding key={section} field={crossSeeding} access={access} />
          ) : section === "rate_limit" ? (
            limitField && (
              <Panel key={section} section={section} help={<HelpMark field={limitField} name="tracker.rate_limit" />}>
                <RateLimitRows field={limitField} access={access} inForce={inForce} />
                {extra[section]}
              </Panel>
            )
          ) : (
            <Panel key={section} section={section}>
              {section === "site" && prowlarrs && (
                <PlainRow code name="tracker.adapter" tip={reader ? "tracker.move" : "tracker.prowlarr"} data-key="adapter">
                  <span className="adapter-pick">
                    {PROWLARR}
                    {reader && <ButtonSecondary onClick={readDirectly}>{MOVE_HERE}</ButtonSecondary>}
                  </span>
                </PlainRow>
              )}
              {section === "site" && <SiteRows rows={shown.site} access={access} />}
              {section === "searching" && shown.searching.map((field) =>
                field.key === SEARCH_FOR ? (
                  <SearchForRow key={field.key} field={field} access={access} tags={tags} adapter={adapter} />
                ) : field.key === "pages_per_search" && adapter?.search.length === 0 ? (
                  <PlainRow key={field.key} code name={`${BASE}.${field.key}`} tip="tracker.not_searched" data-key={field.key}>
                    {NOT_SEARCHED}
                  </PlainRow>
                ) : (
                  <FieldEditor key={field.key} field={field} access={access} />
                ),
              )}
              {extra[section]}
            </Panel>
          ),
        )}
        </SecretsAgain>
      </SecretNamesUnder>
      )}
    </DraftPage>
  );
}

/** What deleting a Tracker's own connection also does. */
export function TrackerGoes({ prowlarr }: { /** One is connected and not saved yet. */ prowlarr?: boolean }) {
  const settings = useSettings();
  const connected = prowlarr || (settings.status === "ready" && prowlarrUrl(settings.value.values) !== undefined);
  return connected ? `${TRACKER_SECRETS_GO}. ${COMES_BACK}` : TRACKER_SECRETS_GO;
}

/** Set in the Tuner alone. */
const IN_TUNER = ["film_points", "show_points"];

const sectionFields = (fields: Field[], section: Section) =>
  SECTIONS[section].filter((key) => !IN_TUNER.includes(key)).flatMap((key) => fields.filter((field) => field.key === key));

/** The Site's own rows, then what its Adapter asks for. `named`: a name must be given; an old Tracker without one goes by its Adapter's. */
const siteRows = (fields: Field[], adapter: ListedAdapter | undefined, item: unknown, named: boolean): VariableRow[] => [
  ...sectionFields(fields, "site")
    .filter((field) => !["variables", "prowlarr", "prowlarr_feed"].includes(field.key))
    .map((field) => ({
      field:
        field.key === "name" && named
          ? { ...field, required: true, nullable: false, example: null }
          : // Left empty, these two are its Adapter's.
            field.key === "name" || field.key === "hit_and_run_threshold"
            ? { ...field, example: adapter?.[field.key] ?? null }
            : // An example there would read as a proxy in use.
              field.key === "proxy"
              ? { ...field, example: null }
              : field,
    })),
  ...variableRows(fields, adapter?.variables ?? [], item),
];

function SiteRows({ rows, access }: { rows: VariableRow[]; access: Access }) {
  return rows.map(({ keyless, ...row }) => {
    const { field, label, help } = row;
    return keyless ? <KeyRow key={field.key} row={row} access={access} /> : <FieldEditor key={field.key} field={field} access={access} label={label} plain={label !== undefined} reason={help} />;
  });
}

/** An API key some of its Adapter's sites do without: it must be given, unless No API key says there is none. */
function KeyRow({ row: { field, label, help }, access }: { row: VariableRow; access: Access }) {
  const draft = useDraft();
  const { value, original } = access.read(field.key);
  // A saved Tracker without a key has none, until the draft holds "" for one to come. A new one says so here.
  const [said, setSaid] = useState(false);
  const none = !value && (access.fresh ? said : value == null);
  const say = (on: boolean) => {
    if (typeof value === "string" && value !== "") draft.setSecret(value, undefined);
    setSaid(on);
    access.write(field.key, on || access.fresh ? undefined : (original ?? ""));
  };
  const input: Access["input"] = (props) => <Input {...props} label={field.key} disabled={props.disabled || none} fresh />;
  return (
    <>
      <FieldEditor field={{ ...field, required: !none, nullable: false }} access={{ ...access, input }} label={label} plain={label !== undefined} reason={help} />
      <PlainRow name={NO_API_KEY} changed={none !== (!access.fresh && original == null)}>
        <Checkbox type="switch" on={none} label={NO_API_KEY} onChange={say} />
      </PlainRow>
    </>
  );
}

/** A new Tracker's Site: its Adapter, then its name, its address and what the Adapter asks for. `picked`: the id it will have. `unsaved`: the ids of others waiting for the same save. */
export function NewSite({ picked, unsaved = [], focus = false, onPick }: { picked?: string; unsaved?: string[]; /** It is the first field of its page. */ focus?: boolean; onPick: (id: string) => void }) {
  const listed = useAdapterList();
  const configured = useConfigList("tracker");
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const secrets = useSecretList();
  const settings = useSettings();
  const draft = useDraft();
  const adapters = listed.status === "ready" ? listed.value.adapters : [];
  const connecting = picked === PICKED_PROWLARR;
  // Saved, until its page opens.
  const file = configured.status === "ready" ? configured.value.kinds[0]?.items.find((item) => item.id === picked) : undefined;
  const fields = schema.status === "ready" ? (schema.value.fields.tracker ?? []) : [];
  const own = useItemAccess({ kind: "tracker", id: connecting ? "" : (picked ?? ""), fields, file, base: BASE });
  const { item } = own;
  const adapter = adapters.find((adapter) => adapter.id === at(item, "adapter"));
  const failed = failedRead(listed, configured, schema, secrets, settings);
  if (failed) return <ErrorBox error={failed} />;
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready" || secrets.status !== "ready" || settings.status !== "ready") return <Loading />;
  const taken = [...(configured.value.kinds[0]?.items ?? []).map((item) => item.id), ...idsWithSecrets(secrets.value.secrets.map((secret) => secret.name)), ...unsaved];
  const offersProwlarr = prowlarrUrl(settings.value.values) === undefined && !unsaved.includes(PICKED_PROWLARR);
  const dropProwlarr = () => {
    for (const key of PROWLARR_KEYS) {
      draft.setSetting(key, undefined, undefined);
      draft.setSecret(key, undefined);
    }
  };
  const pickProwlarr = () => {
    if (picked) {
      draft.setItem("tracker", picked, null, null);
      for (const { from } of renamedSecrets(draft.secrets, picked, picked)) draft.setSecret(from, undefined);
    }
    onPick(PICKED_PROWLARR);
  };
  /** Drafts `next` under the id its name gives, and the Secrets `typed` for it. */
  const put = (next: unknown, adapterId: string, typed: Record<string, GivenSecret>) => {
    const id = newTrackerId(at(next, "name"), adapterId, taken);
    if (picked && !connecting && picked !== id) {
      draft.setItem("tracker", picked, null, null);
      for (const secret of renamedSecrets(typed, picked, id)) {
        draft.setSecret(secret.from, undefined);
        draft.setSecret(secret.to, secret.value);
      }
    }
    draft.setItem("tracker", id, picked && !connecting ? renamedTracker(next, picked, id) : next, undefined);
    onPick(id);
  };
  const pick = (next: ListedAdapter) => {
    // The last Adapter's typed Secrets are not this one's.
    if (connecting) dropProwlarr();
    else if (picked) for (const { from } of renamedSecrets(draft.secrets, picked, picked)) draft.setSecret(from, undefined);
    put(newTracker(next, at(item, "name")), next.id, {});
  };
  const access: Access = {
    ...own.access,
    // With no Adapter picked there is no Tracker, so nothing is missing from it.
    fresh: adapter !== undefined && own.access.fresh,
    input: (props) =>
      props.field.key === "adapter" ? (
        <SitePick focus={focus} adapters={offeredAdapters(adapters)} prowlarr={offersProwlarr || connecting} picked={connecting ? PICKED_PROWLARR : adapter?.id} describedBy={props.describedBy} onPick={(id) => props.onChange(id)} />
      ) : (
        trackerInputs(adapters, adapter)?.(props)
      ),
    write: (key, value) => {
      const next = key === "adapter" && adapters.find((a) => a.id === value);
      if (key === "adapter" && value === PICKED_PROWLARR) pickProwlarr();
      else if (next) pick(next);
      else if (key === "name" && adapter) put(withAt(item, "name", value), adapter.id, draft.secrets);
      else own.access.write(key, variableValue(key, value, adapter?.variables ?? []));
    },
  };
  return (
    <>
      {/* A new Tracker is on, so its switch is on its page alone. */}
      <SiteRows rows={siteRows(fields, adapter, item, true).filter(({ field }) => (picked && !connecting ? field.key !== "enabled" : field.key === "adapter"))} access={access} />
      {connecting && <ProwlarrFields />}
    </>
  );
}

/**
 * `adapter` as a pick of every Adapter, a used one too, on its own row as every other fact on the page sits on its
 * key's row, and a value the picked Adapter does not ask for with a bin.
 */
const trackerInputs =
  (adapters: ListedAdapter[], picked: ListedAdapter | undefined): Access["input"] =>
  (props) => {
    const { field } = props;
    if (field.key === "adapter") return <AdapterPick adapters={adapters} picked={picked} {...props} />;
    return picked && isUnread(field.key, picked.variables) ? <Unread {...props} /> : undefined;
  };

function AdapterPick({ adapters, picked, value, disabled, describedBy, onChange }: InputProps & { adapters: ListedAdapter[]; picked?: ListedAdapter }) {
  const id = typeof value === "string" ? value : "";
  return (
    <span className="adapter-pick">
      <select aria-label="tracker.adapter" aria-describedby={describedBy} value={id} disabled={disabled} onChange={(event) => onChange(event.target.value)}>
        {!picked && <option value={id}>{id}</option>}
        {adapters.map((adapter) => (
          <option key={adapter.id} value={adapter.id}>
            {adapter.name ?? adapter.id}
          </option>
        ))}
      </select>
      {picked && (
        <Link to={adapterPage(picked.id)} className="button">
          Open adapter
        </Link>
      )}
      {picked && <AdapterSaved adapter={picked} />}
    </span>
  );
}

/** A key the Adapter does not name, and its bin. */
function Unread(props: InputProps) {
  const { field, disabled, onChange } = props;
  return (
    <>
      <Input {...props} label={field.key} />
      <BinButton remove word="Remove" what={`${BASE}.${field.key}`} disabled={disabled} onDelete={() => onChange(undefined)} />
    </>
  );
}

const SEARCH_FOR = "search_for";
const ONLY_TAGS = "Only for following tags";

/** An empty `search_for` is not None: it is every Kind the Adapter's `used_for` serves. */
const usedForWords = (adapter: Pick<ListedAdapter, "used_for">) => adapter.used_for.map((kind) => capitalized(kindsWord(kind))).join(", ");

/** Its Switches; the rule rows where the saved rules say more than the Switches can. */
function SearchForRow(props: { field: Field; access: Access; tags: string[]; adapter?: ListedAdapter }) {
  const { field, access, adapter } = props;
  const read = access.read(field.key);
  const served = adapter?.used_for ?? RULE_KINDS;
  const said = readSearchFor(read.original, served) && readSearchFor(read.value, served);
  if (!said) return <RuleRows field={field} access={access} tags={props.tags} empty={adapter && usedForWords(adapter)} />;
  return <SearchForSwitches {...props} served={served} said={said} />;
}

function SearchForSwitches({ field, access, tags, served, said }: { field: Field; access: Access; tags: string[]; served: readonly string[]; said: SearchFor }) {
  const read = access.read(field.key);
  const changed = !same(read.value ?? [], read.original ?? []);
  const [known, leave] = useRefusal(changed ? searchForRefusal(said, served) : undefined, read.value);
  const error = known ?? access.errorOf(field.key) ?? access.errorsUnder(field.key)[0]?.message;
  const name = `${BASE}.${field.key}`;
  const only = onlyKind(served);
  const write = (next: SearchFor) => access.write(field.key, writeSearchFor(next, served));
  return (
    <div className={`field${changed ? " changed" : ""}${error ? " invalid" : ""}`} data-key={field.key} onBlur={leave}>
      <FieldKey name={name}>
        <HelpMark field={field} name={name} />
      </FieldKey>
      <div className="field-value search-for">
        {RULE_KINDS.map((kind) => {
          const word = capitalized(kindsWord(kind));
          return (
            <Fragment key={kind}>
              <label className="switch-word">
                <Checkbox type="switch"
                  on={said.on.includes(kind)}
                  label={word}
                  disabled={access.disabled || !served.includes(kind)}
                  onChange={(on) => write({ ...said, on: RULE_KINDS.filter((other) => (other === kind ? on : said.on.includes(other))) })}
                />
                {word}
              </label>
              {only && !served.includes(kind) && <LockedWhy>Its adapter searches for {only} only</LockedWhy>}
            </Fragment>
          );
        })}
        <label className="switch-word">
          <Checkbox type="switch" on={said.tags !== undefined} label={ONLY_TAGS} disabled={access.disabled} onChange={(on) => write({ on: said.on, ...(on && { tags: [] }) })} />
          <span>
            {ONLY_TAGS} <Help tip="tracker.search_for.tags" about={ONLY_TAGS} />
          </span>
        </label>
        {said.tags && <SearchForTags tags={said.tags} known={tags} disabled={access.disabled} onChange={(next) => write({ ...said, tags: next })} />}
        {error && <FieldError>{error}</FieldError>}
      </div>
    </div>
  );
}

function SearchForTags({ tags, known, disabled, onChange }: { tags: string[]; known: string[]; disabled?: boolean; onChange: (tags: string[]) => void }) {
  // As typed, so a comma after a Tag stays while the rules keep them parsed.
  const [typed, setTyped] = useState(tagsText(tags));
  useEffect(() => {
    if (!same(tagsOf(typed), tags)) setTyped(tagsText(tags));
  }, [tagsText(tags)]);
  return (
    <TagsBox
      label="Tags"
      autoFocus={tags.length === 0}
      typed={typed}
      known={known}
      disabled={disabled}
      // Ready for the next one.
      onEnter={() => tags.length > 0 && setTyped(`${tagsText(tags)}, `)}
      onType={(text) => {
        setTyped(text);
        onChange(tagsOf(text));
      }}
    />
  );
}

/** A list of placement rules. */
function RuleRows({ field, access, tags, empty }: { field: Field; access: Access; tags: string[]; empty?: string }) {
  const read = access.read(field.key);
  const rulesOf = (value: unknown) => (Array.isArray(value) ? (value as PlacementRule[]) : []);
  const rules = rulesOf(read.value);
  const error = access.errorOf(field.key);
  const errors = [...(error ? [error] : []), ...access.errorsUnder(field.key).map((under) => under.message)];
  const write = (next: PlacementRule[]) => access.write(field.key, next.length > 0 ? next : undefined);
  return (
    <Rules field={field} name={`${BASE}.${field.key}`} rules={rules} tags={tags} errors={errors} changed={!same(rules, rulesOf(read.original))} empty={empty} onChange={write} />
  );
}

function Panel({ section, help, widest, children }: { section: Section; help?: ReactNode; widest?: string; children: ReactNode }) {
  return (
    <SettingsGroup title={<>{TITLES[section]}{help}</>} widest={widest} data-section={section}>
      {children}
    </SettingsGroup>
  );
}

/** `remove_seeded.enabled`, then each condition behind its own Switch, then `remove_seeded.remove_when` once both are on. */
function Seeding({ field, access }: { field: Field; access: Access }) {
  const seeding = access.read("remove_seeded").value;
  const child = (key: string) => field.fields.find((f) => f.key === `remove_seeded.${key}`);
  // A condition that is on needs a value, so its input never offers unset.
  const needed = (f: Field): Field => ({ ...f, nullable: false });
  const own: Access = {
    ...access,
    // The schema leaves the default out, as the file does: `any` is never written.
    write: (key, value) => (key === "remove_seeded.enabled" ? access.write("remove_seeded", withEnabled(seeding, value === true)) : access.write(key, key === "remove_seeded.remove_when" && value === "any" ? undefined : value)),
    // Known before a save, so it stands from the Switch until a condition has a value.
    errorOf: (key) => (key !== "remove_seeded.enabled" ? access.errorOf(key) : needsCondition(seeding) ? NEEDS_CONDITION : undefined),
  };
  const enabledField = child("enabled");
  const removeWhen = child("remove_when");
  const shown = (key: Condition) => {
    const f = child(key);
    return (
      f && (
        <FieldEditor
          key={key}
          field={needed(f)}
          access={own}
          check={{ on: checked(seeding, key), onChange: (on) => access.write("remove_seeded", withChecked(seeding, key, on)) }}
        />
      )
    );
  };
  const error = access.errorOf("remove_seeded");
  return (
    <>
      {enabledField && <FieldEditor field={enabledField} access={own} />}
      {enabled(seeding) && CONDITIONS.map(shown)}
      {enabled(seeding) && removeWhen && CONDITIONS.every((key) => checked(seeding, key)) && (
        <FieldEditor field={{ ...removeWhen, default: "any" }} access={own} />
      )}
      {error && <FieldError>{error}</FieldError>}
    </>
  );
}

/** `cross_seeding.enabled`, then `match` while it is on. */
function CrossSeeding({ field, access }: { field: Field; access: Access }) {
  const row = (key: string) => {
    const shown = field.fields.find((f) => f.key === `cross_seeding.${key}`);
    return shown && <FieldEditor field={shown} access={access} />;
  };
  const on = access.read("cross_seeding.enabled").value === true;
  return (
    <Panel section="cross_seeding">
      {row("enabled")}
      {on && row("match")}
    </Panel>
  );
}

/** A new Tracker's first pick: a named Adapter, or a Prowlarr while none is connected. */
function SitePick({ focus, adapters, prowlarr, picked, describedBy, onPick }: { focus: boolean; adapters: ListedAdapter[]; prowlarr: boolean; picked?: string; describedBy?: string; onPick: (id: string) => void }) {
  return (
    <select aria-label="tracker.adapter" aria-describedby={describedBy} autoFocus={focus} value={picked ?? ""} onChange={(event) => onPick(event.target.value)}>
      <option value="" disabled>
        Pick an adapter
      </option>
      {adapters.map((adapter) => (
        <option key={adapter.id} value={adapter.id}>
          {adapter.name}
        </option>
      ))}
      {prowlarr && <option value={PICKED_PROWLARR}>{PROWLARR}</option>}
    </select>
  );
}

/** Who saved the Adapter, and when. */
function AdapterSaved({ adapter }: { adapter: ListedAdapter }) {
  const saved = adapterSavedWords(adapter, Date.now());
  return saved ? <span className="adapter-saved muted">{saved}</span> : null;
}

/**
 * Reads the Tracker's first Feed page under its Rate limit and quota: a real call to its site, so only a click makes it.
 * `unsaved`: asked with these values, and nothing is saved.
 */
export const trackerAsked = (id: string, unsaved?: { tracker: unknown; secrets: Record<string, GivenSecret> }): Promise<Asked> =>
  call<IndexerTestOutput>("indexer_test", { indexer_id: id, feed: true, ...unsaved })
    .then(
      ({ errors }): Asked => (errors?.length ? { ok: false, reason: errors[0].cause?.code === "secret_not_sent" ? KEY_AGAIN : errors[0].message } : { ok: true }),
      (error: unknown): Asked => ({ ok: false, reason: toOperationError(error).message }),
    )
    .finally(announceChange);

export type OnSites = (sites: Pick<ProwlarrTestOutput, "direct" | "others">) => void;

/** The Prowlarr typed, asked whether it answers and which sites it would bring in. One that fails gives none. */
const prowlarrAsked = (typed: ProwlarrTestInput, onSites?: OnSites) =>
  askRow(
    () =>
      call<ProwlarrTestOutput>("prowlarr_test", typed).then(
        (answer) => (answer.prowlarr === "ready" && onSites?.(answer), { answer }),
        (error: unknown) => ({ failed: toOperationError(error) }),
      ),
    (answer) => answer.prowlarr,
  )();

/** Asks what `input` would save whether it answers, and saves nothing. `unsaved`: what a Prowlarr counts as saved. */
export async function inputAsked(id: string, input: SettingsSaveInput, unsaved?: Pick<ProwlarrTestInput, "trackers" | "secrets">, onSites?: OnSites): Promise<Asked> {
  if (id === PICKED_PROWLARR) {
    const typed = prowlarrTyped(input);
    return typed.api_key ? prowlarrAsked({ ...typed, ...unsaved }, onSites) : { ok: false, reason: KEY_AGAIN };
  }
  const tracker = input.config?.find((one) => one.id === id)?.item;
  return trackerAsked(id, { tracker, secrets: secretsOf(tracker, input.secrets ?? {}) });
}

/** Clearing a Sign-in hold: the next poll or search signs in once. */
function Held({ id, name, hold }: { id: string; name: string; hold: SignInHold }) {
  return (
    <div className="field" data-key="sign_in_hold">
      <span className="field-key">{TRACKER_STATE_WORDS.sign_in_held}</span>
      <div className="field-value">
        <span>
          {holdWords(hold)} · <When at={hold.since} />
        </span>
        <ClearHold id={id} name={name} />
      </div>
    </div>
  );
}
