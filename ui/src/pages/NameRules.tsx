// Settings > Storage: what new files are called. Rules by Tag, then the name of every other show and film. Edits stay in the page's draft.
import { useEffect, useId, useState } from "react";
import { BinButton } from "../bin";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, KindMark, KindTag, toOperationError } from "../common";
import { kindWord } from "../words";
import { same } from "../draft";
import { originMark } from "../field-marks";
import { FieldError, StateMarks, errorLookup, useDraft } from "../fields";
import { Dialog } from "../form";
import { Help } from "../help";
import { ResetIconButton } from "../icons";
import { MoveArrows, type Moved } from "../move-arrows";
import { fileName, isWholeName, NAME_RULES, nameExample, ruleExample, ruleMoved, type NameRule } from "../naming";
import { ListHead } from "../page-head";
import { Segment, Segmented } from "../segmented";
import { refusedFields, saveSettings } from "../settings-save";
import { TableRow } from "../table-row";
import { Conditions, Part } from "../tag-rule-dialog";
import { RuleIf } from "../tag-rule-words";
import type { Kind, OperationError, SaveFieldError } from "../types";
import { fieldAt, nameTip, useSettings } from "./SettingsBlocks";

const COLUMNS: Columns = { name: "name-rules", widths: ["68px", "260px", null, "180px"], narrow: ["60px", "190px", null, "170px"] };
/** Typing rests this long before the server is asked. */
const PAUSE_MS = 400;
const NEW_RULE = { kind: "show", match: "all", conditions: [{ fact: "tag", test: "is", values: [] }] } satisfies Omit<NameRule, "format">;

/** `at`: a rule's place, or the kind whose other files are named; undefined for a new rule. */
type Open = { at?: number | Kind };

export function NameRules() {
  const loaded = useSettings();
  const draft = useDraft();
  const [open, setOpen] = useState<Open>();
  const [moving, setMoving] = useState<Moved & { at: number }>();
  if (loaded.status !== "ready") return null;
  const { values, fields } = loaded.value;
  const stored = (values as { naming: Record<string, unknown> }).naming;
  const read = (name: string) => draft.settings[`naming.${name}`] ?? stored[name];
  const was = stored.rules as NameRule[];
  const rules = read("rules") as NameRule[];
  const setRules = (next: NameRule[]) => draft.setSetting(NAME_RULES, next, was);
  const pinned = (key: string) => fieldAt(fields, key)?.pinned != null;
  const pin = (key: string, name: string) => {
    const field = fieldAt(fields, key);
    const mark = field && originMark(field, false);
    return mark && <StateMarks name={name} states={[{ word: mark.origin, why: mark.why }]} />;
  };
  const errors = errorLookup(draft.errors.filter((error) => error.kind == null));
  const shift = (at: number, by: -1 | 1) => {
    const next = ruleMoved(rules, at, by);
    return next && (() => (setRules(next), setMoving((last) => ({ at: at + by, by, n: (last?.n ?? 0) + 1 }))));
  };
  const refusals = (key: string) => [errors.errorOf(key), ...errors.errorsUnder(key).map((error) => error.message)].filter((message) => message !== undefined);
  const others = (["show", "film"] as const).map((kind) => ({ kind, key: `naming.${fileName(kind)}`, format: String(read(fileName(kind))) }));
  const rest = (kind: Kind) => `Every ${rules.some((rule) => rule.kind === kind) ? "other " : ""}${kind}`;
  return (
    <>
      <ListHead
        title={
          <>
            Names of new files <Help tip={NAME_RULES} about="Names of new files" />
          </>
        }
        add={
          !pinned(NAME_RULES) && (
            <ButtonPrimary label="Add name" onClick={() => setOpen({})}>
              Add
            </ButtonPrimary>
          )
        }
      />
      <ColumnTable columns={COLUMNS} className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Order</th>
            <th>If</th>
            <th>Name</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {rules.map((rule, at) => {
            const refused = refusals(`${NAME_RULES}.${at}`);
            const name = `${rule.kind} name ${at + 1}`;
            return (
              <TableRow key={at} rowStyle={refused.length > 0 ? "invalid" : same(rule, was[at]) ? "plain" : "changed"} opens={pinned(NAME_RULES) ? undefined : () => setOpen({ at })}>
                <td className="figure" data-label="Order">
                  {at + 1}
                </td>
                <td data-label="If">
                  <span className="rule-lines">
                    <KindTag kind={rule.kind} />
                    <RuleIf rule={{ name, ...rule }} />
                  </span>
                </td>
                <Named format={rule.format} example={ruleExample(rule)} refused={refused} />
                <td className="row-actions">
                  {pinned(NAME_RULES) ? (
                    pin(NAME_RULES, name)
                  ) : (
                    <>
                      {rules.length > 1 && <MoveArrows name={name} up={shift(at, -1)} down={shift(at, 1)} moved={moving?.at === at ? moving : undefined} onFocused={() => setMoving(undefined)} />}
                      <ButtonSecondary label={`Edit ${name}`} onClick={() => setOpen({ at })}>
                        Edit
                      </ButtonSecondary>
                      <BinButton what={name} onDelete={() => setRules(rules.filter((_, index) => index !== at))} />
                    </>
                  )}
                </td>
              </TableRow>
            );
          })}
          {others.map(({ kind, key, format }) => {
            const refused = refusals(key);
            return (
              <TableRow key={kind} data-key={key} rowStyle={refused.length > 0 ? "invalid" : key in draft.settings ? "changed" : "plain"} opens={pinned(key) ? undefined : () => setOpen({ at: kind })}>
                <td />
                <td data-label="If">
                  <span className="kind">
                    <KindMark kind={kind} decorative />
                    {rest(kind)}
                  </span>
                </td>
                <Named format={format} example={nameExample(fileName(kind), format)} refused={refused} />
                <td className="row-actions">
                  {pinned(key) ? (
                    pin(key, rest(kind))
                  ) : (
                    <ButtonSecondary label={`Edit ${rest(kind)}`} onClick={() => setOpen({ at: kind })}>
                      Edit
                    </ButtonSecondary>
                  )}
                </td>
              </TableRow>
            );
          })}
        </tbody>
      </ColumnTable>
      {open &&
        (typeof open.at === "string" ? (
          <NameDialog
            label={rest(open.at)}
            start={{ kind: open.at, conditions: [], format: String(read(fileName(open.at))) }}
            shipped={String(fieldAt(fields, `naming.${fileName(open.at)}`)?.default ?? "")}
            values={({ kind, format }) => ({ [`naming.${fileName(kind)}`]: format })}
            onDone={({ kind, format }) => {
              draft.setSetting(`naming.${fileName(kind)}`, format, stored[fileName(kind)]);
              setOpen(undefined);
            }}
            onClose={() => setOpen(undefined)}
          />
        ) : (
          <NameDialog
            label={open.at === undefined ? "Add name" : "Edit name"}
            start={rules[open.at ?? -1] ?? { ...NEW_RULE, format: String(read("episode_file")) }}
            formats={{ film: String(read("film_file")), show: String(read("episode_file")) }}
            values={(rule) => ({ [NAME_RULES]: [rule] })}
            onDone={(rule) => {
              setRules(open.at === undefined ? [...rules, rule] : rules.map((one, at) => (at === open.at ? rule : one)));
              setOpen(undefined);
            }}
            onClose={() => setOpen(undefined)}
          />
        ))}
    </>
  );
}

function Named({ format, example, refused }: { format: string; example?: string; refused: string[] }) {
  return (
    <td data-label="Name">
      <code>{format}</code>
      {refused.length > 0 ? refused.map((message) => <FieldError key={message}>{message}</FieldError>) : example !== undefined && <span className="cell-note">{example}</span>}
    </td>
  );
}

type DialogProps = {
  label: string;
  start: NameRule;
  /** What a kind picked starts with; without it, the kind and every other condition are settled. */
  formats?: Record<Kind, string>;
  /** What Reset puts back. */
  shipped?: string;
  /** The settings that hold it, to ask the server what it refuses. */
  values: (rule: NameRule) => Record<string, unknown>;
  onDone: (rule: NameRule) => void;
  onClose: () => void;
};

/** One name in a dialog: whose files it is for, its format, and an example. Done puts it in the page's draft. */
function NameDialog({ label, start, formats, shipped, values, onDone, onClose }: DialogProps) {
  const [rule, setRule] = useState(start);
  const edit = (change: Partial<NameRule>) => setRule((now) => ({ ...now, ...change }));
  const whole = formats ? isWholeName(rule) : rule.format.trim() !== "";
  const { refused, error } = useRefused(values(rule), whole);
  const described = useId();
  const said = refused.filter(({ field }) => !field.includes(".conditions"));
  const example = ruleExample(rule);
  return (
    <Dialog
      label={label}
      className="rule-dialog"
      submit="Done"
      ready={whole && refused.length === 0}
      dirty={!same(rule, start)}
      onSubmit={() => {
        onDone({ ...rule, format: rule.format.trim() });
        return Promise.resolve(true);
      }}
      onClose={onClose}
    >
      {formats && (
        <Part word="If">
          <Segmented label="Kind" radio>
            {(["show", "film"] as const).map((kind) => (
              <Segment key={kind} on={rule.kind === kind} onClick={() => kind !== rule.kind && edit({ kind, format: formats[kind] })}>
                {kindWord(kind)}
              </Segment>
            ))}
          </Segmented>
          <Conditions only="tag" match={rule.match} conditions={rule.conditions} onChange={edit} refusedAt={(at) => refused.filter(({ field }) => field.includes(`.conditions.${at}`))} />
        </Part>
      )}
      <Part word="Name">
        <div className="field-value">
          <input type="text" className="text-long" aria-label="Name" aria-describedby={described} spellCheck={false} autoFocus={!formats} aria-invalid={said.length > 0 || undefined} value={rule.format} onChange={(event) => edit({ format: event.target.value })} />
          {shipped !== undefined && <ResetIconButton disabled={rule.format === shipped} onClick={() => edit({ format: shipped })} />}
          <Help text={nameTip(`naming.${fileName(rule.kind)}`)} about="Name" id={described} />
          {said.length > 0 ? said.map(({ field, message }) => <FieldError key={field}>{message}</FieldError>) : example !== undefined && <span className="field-example">{example}</span>}
        </div>
        {error && <ErrorBox error={error} />}
      </Part>
    </Dialog>
  );
}

/** What a save of `values` would refuse, by a plan that saves nothing. */
function useRefused(values: Record<string, unknown>, whole: boolean): { refused: SaveFieldError[]; error?: OperationError } {
  const [answer, setAnswer] = useState<{ refused: SaveFieldError[]; error?: OperationError }>({ refused: [] });
  const asked = JSON.stringify(values);
  useEffect(() => {
    setAnswer({ refused: [] });
    if (!whole) return;
    let stale = false;
    const timer = setTimeout(() => {
      saveSettings({ values: JSON.parse(asked), plan: true }).catch((thrown: unknown) => {
        if (stale) return;
        const refused = refusedFields(thrown);
        setAnswer(refused.length > 0 ? { refused } : { refused, error: toOperationError(thrown) });
      });
    }, PAUSE_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [asked, whole]);
  return answer;
}
