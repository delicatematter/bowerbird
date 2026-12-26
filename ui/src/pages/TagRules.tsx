// Settings > Metadata > Tag rules: the list of rule sets, and a set's own page at `/settings/metadata/<id>`.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import { BinButton } from "../bin";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { Changed } from "../changed";
import { ColumnTable, type Columns } from "../columns";
import { Empty, ErrorBox, ItemTrouble, Loading, announceChange, readBack, toOperationError, useLoad, type Loaded } from "../common";
import { same } from "../draft";
import { withAt } from "../tree";
import { FieldEditor, FieldError, errorLookup, stopAt, useLeaveGuard, type Access } from "../fields";
import { FormHold, useFormHold } from "../form-hold";
import { Help, HintScope } from "../help";
import { configApplied } from "../live";
import { MoveArrows, type Moved } from "../move-arrows";
import { ListHead, PageHead, SettingsGroup } from "../page-head";
import { Link, navigate, redirect, useCarried } from "../router";
import { NotFound } from "../not-found";
import { SaveButton, SaveCancel, useSaving, type Before } from "../save-cancel";
import { SavedCheckbox } from "../saved-checkbox";
import { refusedFieldsOrThrow, saveSettings } from "../settings-save";
import { TableRow } from "../table-row";
import { saveOf, useTagPreview, type TagSave } from "../tag-preview";
import { TagRuleDialog } from "../tag-rule-dialog";
import { RuleIf, RuleTags, RuleThen } from "../tag-rule-words";
import { BUILT_IN, changedRules, factsAdded, filled, inOrder, isOn, lastPriority, movedSets, newSetId, setChanges, setFile, setFrom, TAG_FACTS, TAG_RULE_SET, tagsAdded, trimmed, type SetOf, type TagRule, type TagRuleSet } from "../tag-rules";
import type { ConfigListOutput, ConfigSchemaOutput, Item, OperationError, SaveFieldError, SettingsSaveInput } from "../types";
import { countOf } from "../words";
import { ItemErrors, RemovePageItem } from "./SettingsBlocks";

const METADATA = "/settings/metadata";
/** The add page's address. */
const NEW_SET = "new";
export const ruleSetPage = (id: string) => `${METADATA}/${encodeURIComponent(id)}`;

/** A set Import read, for the add page it opens; the list drops it when it comes back. */
let brought: TagRuleSet | undefined;

const useSets = () => useLoad(`config_list:${TAG_RULE_SET}`, () => call<ConfigListOutput>("config_list", { kind: TAG_RULE_SET }), configApplied);

const itemsOf = (list: ConfigListOutput): Item[] => list.kinds[0]?.items ?? [];
const setsOf = (items: Item[]): SetOf[] => items.flatMap(({ id, item }) => (item !== null && typeof item === "object" ? [{ id, set: filled(item) }] : []));

/** Every rule set that reads. */
export function useRuleSets(): Loaded<SetOf[]> {
  const loaded = useSets();
  return loaded.status === "ready" ? { ...loaded, value: setsOf(itemsOf(loaded.value)) } : loaded;
}

const SET_COLUMNS: Columns = { name: "rule-sets", widths: ["68px", "190px", "76px", null, "96px", "92px"], narrow: ["60px", "150px", "64px", null, "84px", "80px"] };
const NOT_A_SET: OperationError = { kind: "invalid_input", message: "Not an exported rule set" };

export function TagRules() {
  const loaded = useSets();
  const [failed, setFailed] = useState<OperationError>();
  // A move shows at once; saves go one after another, so a quick second move builds on the first.
  const [sent, setSent] = useState<SetOf[]>();
  const queue = useRef<{ last: Promise<unknown>; waiting: number }>({ last: Promise.resolve(), waiting: 0 });
  const [moving, setMoving] = useState<Moved & { id: string }>();
  const file = useRef<HTMLInputElement>(null);
  const items = loaded.status === "ready" ? itemsOf(loaded.value) : [];
  const saved = setsOf(items);
  const sets = inOrder(sent ?? saved);
  const broken = items.filter(({ item }) => item === null || typeof item !== "object");

  // The add page is opened once the carry holds, so a newer UI's reload does not drop the set.
  const [bringing, setBringing] = useState(false);
  useCarried(bringing);
  useEffect(() => {
    if (bringing) navigate(ruleSetPage(NEW_SET));
    else brought = undefined;
  }, [bringing]);

  const read = async (picked: File | undefined) => {
    setFailed(undefined);
    const set = picked && setFrom(await picked.text());
    if (picked && !set) return setFailed(NOT_A_SET);
    brought = set;
    setBringing(set !== undefined);
  };

  const move = (id: string, by: -1 | 1) => {
    const changed = movedSets(sets, id, by);
    if (changed.length === 0) return undefined;
    return () => {
      setFailed(undefined);
      setSent(sets.map((one) => changed.find((other) => other.id === one.id) ?? one));
      setMoving((last) => ({ id, by, n: (last?.n ?? 0) + 1 }));
      const before = new Map(sets.map((one) => [one.id, one.set]));
      queue.current.waiting++;
      queue.current.last = queue.current.last
        .then(() => saveSettings({ config: changed.map((one) => ({ kind: TAG_RULE_SET, id: one.id, item: one.set, was: before.get(one.id) })) }))
        .then(readBack, (error: unknown) => setFailed(toOperationError(error)))
        .finally(() => {
          if (--queue.current.waiting === 0) setSent(undefined);
        });
    };
  };

  return (
    <>
      <ListHead
        title={
          <>
            Tag rules <Help tip="tag_rules.order" about="Tag rules" />
          </>
        }
        add={
          <>
            <ButtonSecondary label="Import rule set" onClick={() => file.current?.click()}>
              Import
            </ButtonSecondary>
            <ButtonPrimary label="Add rule set" onClick={() => navigate(ruleSetPage(NEW_SET))}>
              Add
            </ButtonPrimary>
          </>
        }
      />
      <input
        ref={file}
        type="file"
        accept=".json,application/json"
        hidden
        onChange={(event) => {
          void read(event.target.files?.[0]);
          // The same file picked again is a change too.
          event.target.value = "";
        }}
      />
      {failed && <ErrorBox error={failed} />}
      {loaded.status === "failed" ? (
        <ErrorBox error={loaded.error} />
      ) : loaded.status !== "ready" ? (
        <Loading />
      ) : (
        <ColumnTable columns={SET_COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Order</th>
              <th>Name</th>
              <th className="num">Rules</th>
              <th>Tags</th>
              <th>Enabled</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {sets.map(({ id, set }, at) => {
              const file = items.find((item) => item.id === id);
              return (
              <TableRow key={id} rowStyle={file?.errors.length ? "invalid" : "plain"} data-item={`${TAG_RULE_SET}/${id}`} opens>
                <td className="figure" data-label="Order">
                  {at + 1}
                </td>
                <td>
                  <Link to={ruleSetPage(id)}>
                    <span className="row-name">{set.name}</span>
                  </Link>
                  {file && <ItemTrouble file={file} />}
                </td>
                <td className="num" data-label="Rules">
                  {set.rules?.length ?? 0}
                </td>
                <td data-label="Tags">
                  <SetTags set={set} />
                </td>
                <td data-label="Enabled">
                  <SavedCheckbox
                    on={isOn(set)}
                    label={`${set.name} enabled`}
                    onSet={(enabled) => saveSettings({ config: [{ kind: TAG_RULE_SET, id, item: withAt(set, "enabled", enabled), was: set }] })}
                  />
                </td>
                <td className="row-actions">
                  {id !== BUILT_IN && <MoveArrows name={set.name} up={move(id, -1)} down={move(id, 1)} moved={moving?.id === id ? moving : undefined} onFocused={() => setMoving(undefined)} />}
                </td>
              </TableRow>
              );
            })}
            {broken.map((item) => (
              <TableRow key={item.id} rowStyle="invalid">
                <td />
                <td className="row-name">{item.id}</td>
                <td colSpan={4}>
                  <ItemTrouble file={item} />
                </td>
              </TableRow>
            ))}
            <Older />
          </tbody>
        </ColumnTable>
      )}
    </>
  );
}

const SetTags = ({ set }: { set: TagRuleSet }) => {
  const facts = factsAdded(set).map((fact) => (TAG_FACTS[fact] ?? fact).toLowerCase());
  return (
    <span className="media-line">
      <RuleTags tags={tagsAdded(set)} />
      {facts.length > 0 && <span className="type-small tone-info">+ its {facts.join(", ")}</span>}
    </span>
  );
};

/** The Titles a save left with the Tags they had, and the way to bring them up to date. */
function Older() {
  const older = useLoad("settings_save:older_tags", () => saveSettings({ plan: true, retag: true }));
  const preview = useTagPreview();
  const saving = useSaving();
  const choice = useRef<TagSave>(undefined);
  const [failed, setFailed] = useState<OperationError>();
  const left = older.status === "ready" ? (older.value.tag_changes ?? []).length : 0;
  // The row stays as it was until its button has said how the save went.
  const last = useRef(0);
  if (!saving.now) last.current = left;
  const n = last.current;
  if (n === 0) return null;
  const before: Before = async (shown) => {
    setFailed(undefined);
    const asked = preview.ask({}, true);
    shown();
    const { go, refused } = await asked;
    if (refused) setFailed({ kind: "invalid_input", message: refused.map((error) => error.message).join("; ") });
    choice.current = go;
    return refused ? "refused" : go !== undefined;
  };
  const save = async () => {
    try {
      await saveSettings(choice.current ? saveOf(choice.current) : {});
      announceChange();
      return true;
    } catch (error) {
      setFailed(toOperationError(error));
      return false;
    }
  };
  return (
    <TableRow rowStyle="plain">
      <td />
      <td colSpan={5}>
        <span className="rules-behind">
          {countOf(n, "Title")} {n === 1 ? "keeps the Tags it" : "keep the Tags they"} had before these rules
          <SaveButton submit="Preview" saving={saving} before={before} onSave={save} />
        </span>
        {failed && <ErrorBox error={failed} />}
        {preview.dialog}
      </td>
    </TableRow>
  );
}

/** A set's own page, or the add page. */
export function TagRuleSetPage({ id }: { id: string }) {
  const loaded = useSets();
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const [start] = useState(() => (id === NEW_SET ? brought : undefined));
  const failed = [loaded, schema].find((load) => load.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (loaded.status !== "ready" || schema.status !== "ready") return <Loading />;
  const items = itemsOf(loaded.value);
  const sets = setsOf(items);
  const file = items.find((item) => item.id === id);
  const saved = sets.find((one) => one.id === id)?.set;
  if (id !== NEW_SET && !file) return <NotFound />;
  if (file && !saved)
    return (
      <>
        <p className="form-page-back">
          <Link to={METADATA}>← Metadata</Link>
        </p>
        <PageHead title={id} />
        <ItemTrouble file={file} />
      </>
    );
  const blank: TagRuleSet = { name: "", enabled: true, priority: lastPriority(sets), rules: [] };
  return <SetForm key={id} id={id} file={file} saved={saved} blank={blank} start={start} sets={sets} fields={schema.value.fields[TAG_RULE_SET] ?? []} />;
}

type SetFormProps = { id: string; file?: Item; saved?: TagRuleSet; blank: TagRuleSet; start?: TagRuleSet; sets: SetOf[]; fields: ConfigSchemaOutput["fields"][string] };

function SetForm({ id, file, saved, blank, start, sets, fields }: SetFormProps) {
  const adding = saved === undefined;
  const built = id === BUILT_IN;
  // `from`: the set as its edits began, which the save names, so one saved elsewhere since is refused.
  const [draft, setDraft] = useState<{ set: TagRuleSet; from: TagRuleSet } | undefined>(start && { set: { ...blank, ...start }, from: blank });
  const [errors, setErrors] = useState<SaveFieldError[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const [open, setOpen] = useState<{ at?: number }>();
  const [moving, setMoving] = useState<Moved & { at: number }>();
  const choice = useRef<TagSave>(undefined);
  const saving = useSaving();
  const hold = useFormHold();
  const preview = useTagPreview();
  const from = draft?.from ?? saved ?? blank;
  const set = draft?.set ?? saved ?? blank;
  const rules = set.rules ?? [];
  const changes = setChanges(set, from);
  const leaving = useLeaveGuard(changes > 0);
  const marks = changedRules(rules, from.rules ?? []).rows;

  const edit = (next: TagRuleSet) => {
    setErrors([]);
    setDraft(setChanges(next, from) === 0 ? undefined : { set: next, from });
  };
  const setRules = (next: TagRule[]) => edit({ ...set, rules: next });
  const cancel = () => {
    if (adding) return navigate(METADATA);
    setDraft(undefined);
    setErrors([]);
    setFailed(undefined);
    hold.attempt(false);
  };

  const savedId = adding ? newSetId(set.name, sets.map((one) => one.id)) : id;
  const input: SettingsSaveInput = { config: [{ kind: TAG_RULE_SET, id: savedId, item: set, ...(!adding && { was: from }) }] };
  const refuse = (refused: SaveFieldError[]) => {
    setErrors(refused);
    setTimeout(stopAt); // Once React has drawn them.
  };
  const before: Before = async (shown) => {
    hold.attempt(true);
    setFailed(undefined);
    if (hold.held || set.name.trim() === "") {
      setTimeout(stopAt);
      return "refused";
    }
    const asked = preview.ask(input);
    shown();
    const { go, refused } = await asked;
    if (refused) refuse(refused);
    choice.current = go;
    return refused ? "refused" : go !== undefined;
  };
  const save = async () => {
    try {
      const refused = await saveSettings({ ...input, ...(choice.current && saveOf(choice.current)) }).then(() => [], refusedFieldsOrThrow);
      if (refused.length > 0) {
        refuse(refused);
        return false;
      }
      await readBack();
      setDraft(undefined);
      hold.attempt(false);
      if (adding) redirect(ruleSetPage(savedId));
      return true;
    } catch (error) {
      setFailed(toOperationError(error));
      return false;
    }
  };

  const access: Access = {
    base: "rule_set.",
    read: (key) => ({ value: set[key as keyof TagRuleSet], original: adding ? set[key as keyof TagRuleSet] : from[key as keyof TagRuleSet] }),
    write: (key, value) => edit({ ...set, [key]: value }),
    fresh: adding,
    ...errorLookup(errors),
  };
  const shown = fields.filter((field) => field.key === "enabled" || (field.key === "name" && !built));
  const refusals = [...(file?.errors ?? []), ...errors];
  const errorOfRule = (at: number) => refusals.filter((error) => error.field === `rules.${at}` || error.field.startsWith(`rules.${at}.`));
  const shift = (at: number, by: -1 | 1) => {
    if (at + by < 0 || at + by >= rules.length) return undefined;
    return () => {
      const next = [...rules];
      [next[at], next[at + by]] = [next[at + by], next[at]];
      setRules(next);
      setMoving((last) => ({ at: at + by, by, n: (last?.n ?? 0) + 1 }));
    };
  };
  return (
    <section className="form-page">
      {leaving}
      {preview.dialog}
      <FormHold hold={hold}>
        <p className="form-page-back">
          <Link to={METADATA}>← Metadata</Link>
        </p>
        <PageHead
          title={saved?.name ?? (set.name.trim() || "Add rule set")}
          actions={
            <>
              {changes > 0 && <span className="changed-count">{changes} changed</span>}
              <SaveCancel className="page-head-save" submit="Preview" saving={saving} idle={changes === 0} before={before} onSave={save} onCancel={cancel} />
              {!adding && <ButtonSecondary onClick={() => download(`${id}.json`, setFile(from))}>Export</ButtonSecondary>}
            </>
          }
        />
        {failed && <ErrorBox error={failed} />}
        <ItemErrors errors={refusals.filter((error) => !error.field.startsWith("rules."))} fields={shown} base="rule_set." />
        <SettingsGroup title="General">
          <HintScope value="tag_rule_set.">
            {shown.map((field) => (
              <FieldEditor key={field.key} field={field} access={access} />
            ))}
          </HintScope>
        </SettingsGroup>
        <ListHead
          title={
            <>
              Rules <Help tip="tag_rules.order" about="Rules" />
            </>
          }
          add={
            !built && (
              <ButtonPrimary label="Add rule" onClick={() => setOpen({})}>
                Add
              </ButtonPrimary>
            )
          }
        />
        {rules.length === 0 ? (
          <Empty title="No rules" />
        ) : (
          <RuleTable read={built}>
            {rules.map((rule, at) => {
              const { was, order, changed } = marks[at];
              const differs = (of: (rule: TagRule) => unknown) => !was || !same(of(trimmed(rule)), of(trimmed(was)));
              return (
                <TableRow key={at} rowStyle={errorOfRule(at).length > 0 ? "invalid" : changed ? "changed" : "plain"} opens={built ? undefined : () => setOpen({ at })}>
                  <td className="figure" data-label="Order">
                    <Changed on={!was || order !== undefined} was={order}>
                      {at + 1}
                    </Changed>
                  </td>
                  <td>
                    <span className="row-name">
                      <Changed lines on={differs(({ name }) => name)} was={was?.name}>
                        {rule.name}
                      </Changed>
                    </span>
                    <Refused errors={errorOfRule(at).filter((error) => !/\.(conditions|add|add_facts|remove)\b/.test(error.field))} />
                  </td>
                  <td data-label="If">
                    <Changed lines on={differs(({ match, conditions }) => [match, conditions])} was={was && <RuleIf rule={was} />}>
                      <RuleIf rule={rule} />
                    </Changed>
                    <Refused errors={errorOfRule(at).filter((error) => /\.conditions\b/.test(error.field))} />
                  </td>
                  <td data-label={built ? "Then add" : "Then"}>
                    <Changed lines on={differs(({ add, add_facts, remove }) => [add, add_facts, remove])} was={was && <RuleThen rule={was} />}>
                      <RuleThen rule={rule} adds={built} />
                    </Changed>
                    <Refused errors={errorOfRule(at).filter((error) => /\.(add|add_facts|remove)\b/.test(error.field))} />
                  </td>
                  {!built && (
                    <td className="row-actions">
                      {rules.length > 1 && <MoveArrows name={rule.name} up={shift(at, -1)} down={shift(at, 1)} moved={moving?.at === at ? moving : undefined} onFocused={() => setMoving(undefined)} />}
                      <ButtonSecondary label={`Edit ${rule.name}`} onClick={() => setOpen({ at })}>
                        Edit
                      </ButtonSecondary>
                      <BinButton what={`rule ${rule.name}`} onDelete={() => setRules(rules.filter((_, index) => index !== at))} />
                    </td>
                  )}
                </TableRow>
              );
            })}
          </RuleTable>
        )}
        {!adding && !built && <RemovePageItem kind={TAG_RULE_SET} id={id} name={from.name} to={METADATA} />}
        {open && (
          <TagRuleDialog
            rule={open.at === undefined ? undefined : rules[open.at]}
            taken={rules.filter((_, at) => at !== open.at).map((rule) => rule.name)}
            onDone={(rule) => {
              setRules(open.at === undefined ? [...rules, rule] : rules.map((one, at) => (at === open.at ? rule : one)));
              setOpen(undefined);
            }}
            onClose={() => setOpen(undefined)}
          />
        )}
      </FormHold>
    </section>
  );
}

const RULE_COLUMNS: Columns = { name: "tag-rules", widths: ["68px", "180px", null, "250px", "180px"], narrow: ["60px", "130px", null, "170px", "170px"] };
const READ_COLUMNS: Columns = { name: "tag-rules-read", widths: ["68px", "180px", null, "300px"], narrow: ["60px", "130px", null, "200px"] };

type Refusal = Pick<SaveFieldError, "field" | "message">;
const Refused = ({ errors }: { errors: Refusal[] }) => errors.map((error) => <FieldError key={error.field}>{error.message}</FieldError>);

/** `read`: view only, without the actions' column. */
function RuleTable({ read, children }: { read?: boolean; children: ReactNode }) {
  return (
    <ColumnTable columns={read ? READ_COLUMNS : RULE_COLUMNS} className="stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Order</th>
          <th>Name</th>
          <th>If</th>
          <th>{read ? "Then add" : "Then"}</th>
          {!read && <th />}
        </TableRow>
      </thead>
      <tbody>{children}</tbody>
    </ColumnTable>
  );
}

function download(name: string, text: string) {
  const address = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  const link = document.createElement("a");
  link.href = address;
  link.download = name;
  link.click();
  URL.revokeObjectURL(address);
}
