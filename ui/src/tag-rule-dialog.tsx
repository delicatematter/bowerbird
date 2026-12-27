// One Tag rule in a dialog: its name, what it tests and the Tags it changes. Done puts it in the rule set's draft.
import { useEffect, useId, useState, type ReactNode } from "react";
import { BinButton } from "./bin";
import { ButtonLink, ButtonSecondary } from "./button";
import { call } from "./api";
import { ErrorBox, Spinner, toOperationError, useLoad, useMediaPaths } from "./common";
import { deleteOf } from "./confirm";
import { same } from "./draft";
import { FieldError } from "./fields";
import { Dialog } from "./form";
import { LIST } from "./lists";
import { configApplied } from "./live";
import { Segment, Segmented } from "./segmented";
import { SampleMenu } from "./sample-menu";
import { refusedFields, saveSettings } from "./settings-save";
import { addedAndRemoved, FACTS, factInfo, isWhole, matchedBy, offered, PROBE, probeOf, TAG_FACTS, TAG_RULE_SET, takesOne, testsOf, testWord, trimmed, valueOf, valueWord, withFact, withTest, type TagCondition, type TagRule } from "./tag-rules";
import { TagAdder } from "./title-head";
import type { ConfigListOutput, OperationError, SaveFieldError } from "./types";
import { countOf, REQUIRED } from "./words";
import { useRefusal } from "./form-hold";
import { afterPress } from "./press";

const NEW_RULE: TagRule = { name: "", conditions: [{ fact: "", test: "is", values: [] }], add: [] };
export const FACT_CHOICES = FACTS.map(({ fact, word, sample, of }) => ({ value: fact, word, sample, group: of }));
const NAME_TAKEN = "Another rule has this name";
/** Typing rests this long before the server is asked what the rule matches. */
const PAUSE_MS = 400;

type Change = "add" | "remove" | "add_facts";
const CHANGES: Record<Change, string> = { add: "Add Tags", remove: "Remove Tags", add_facts: "Add fact" };

export function TagRuleDialog({ rule, taken, onDone, onClose }: { rule?: TagRule; /** The other rules' names. */ taken: string[]; onDone: (rule: TagRule) => void; onClose: () => void }) {
  const [edited, setEdited] = useState<TagRule>(rule ?? NEW_RULE);
  // The kinds of change shown: one just added holds nothing yet.
  const [shown, setShown] = useState<Change[]>(() => {
    const held = (Object.keys(CHANGES) as Change[]).filter((change) => (rule?.[change] ?? []).length > 0);
    return held.length > 0 ? held : ["add"];
  });
  const edit = (change: Partial<TagRule>) => setEdited((now) => ({ ...now, ...change }));
  const conditions = edited.conditions ?? [];
  const nameTaken = taken.includes(edited.name.trim());
  const [nameRefused, leaveName] = useRefusal(edited.name.trim() === "" ? REQUIRED : nameTaken ? NAME_TAKEN : undefined, edited.name);
  const whole = isWhole(edited);
  const matched = useMatches(edited, whole);
  const refusedAt = (field: string) => matched.refused.filter((error) => error.field === field || error.field.startsWith(`${field}.`));
  const unplaced = matched.refused.filter((error) => !/^rules\.0\.conditions\.\d+/.test(error.field));
  const left = (Object.keys(CHANGES) as Change[]).filter((change) => !shown.includes(change));
  const swap = (from: Change, to: Change) => {
    const tags = from === "add_facts" || to === "add_facts" ? [] : edited[from];
    edit({ [from]: [], [to]: tags });
    setShown(shown.map((one) => (one === from ? to : one)));
  };
  return (
    <Dialog
      label={rule ? rule.name : "Add rule"}
      className="rule-dialog"
      submit="Done"
      ready={whole && !nameTaken && matched.refused.length === 0}
      dirty={!same(trimmed(edited), trimmed(rule ?? NEW_RULE))}
      onSubmit={() => {
        onDone(trimmed(edited));
        return Promise.resolve(true);
      }}
      onClose={onClose}
    >
      <Part word="Name">
        <input type="text" aria-label="Name" autoFocus={!rule} value={edited.name} aria-invalid={!!nameRefused || undefined} onBlur={leaveName} onChange={(event) => edit({ name: event.target.value })} />
        {nameRefused && <FieldError>{nameRefused}</FieldError>}
      </Part>
      <Part word="If">
        <Conditions match={edited.match} conditions={conditions} onChange={edit} refusedAt={(at) => refusedAt(`rules.0.conditions.${at}`)} />
      </Part>
      <Part word="Then">
        {shown.map((change) => (
          <div className="rule-condition rule-change" key={change}>
            <select aria-label="Change" value={change} onChange={(event) => swap(change, event.target.value as Change)}>
              {[change, ...left].map((one) => (
                <option key={one} value={one}>
                  {CHANGES[one]}
                </option>
              ))}
            </select>
            {change === "add_facts" ? (
              <WordChips values={edited.add_facts ?? []} of="fact" words={TAG_FACTS} add="Fact" onChange={(add_facts) => edit({ add_facts })} />
            ) : (
              <TagChips tags={edited[change] ?? []} onChange={(tags) => edit({ [change]: tags })} />
            )}
            <BinButton
              remove
              word="Remove"
              what={`Tag change: ${CHANGES[change]}`}
              onDelete={() => {
                edit({ [change]: [] });
                setShown(shown.filter((one) => one !== change));
              }}
            />
            {change === "remove" && addedAndRemoved(edited).map((tag) => <FieldError key={tag}>{`This rule also adds ${tag}`}</FieldError>)}
          </div>
        ))}
        <ButtonSecondary disabled={left.length === 0} onClick={() => setShown([...shown, left[0]])}>
          Add Tag change
        </ButtonSecondary>
        {unplaced.map((error) => (
          <FieldError key={error.field}>{error.message}</FieldError>
        ))}
      </Part>
      <Part word="Matches">
        <span className="rule-matches" aria-live="polite">
          {matched.error ? <ErrorBox error={matched.error} /> : matched.titles ? <Matches titles={matched.titles} /> : matched.asking && <Spinner />}
        </span>
      </Part>
    </Dialog>
  );
}

/** What a rule tests, edited, in every rule's dialog. `only`: the one fact this rule can test, so it is not asked for and one condition stays. */
export function Conditions(props: { match?: TagRule["match"]; conditions: TagCondition[]; only?: string; onChange: (change: Pick<TagRule, "match" | "conditions">) => void; refusedAt: (at: number) => Pick<SaveFieldError, "field" | "message">[] }) {
  const { match, conditions, only, onChange } = props;
  const set = (at: number, next: TagCondition) => onChange({ conditions: conditions.map((one, index) => (index === at ? next : one)) });
  return (
    <>
      <Segmented label="How conditions combine" radio>
        <Segment on={match !== "any"} onClick={() => onChange({ match: "all" })}>
          All conditions
        </Segment>
        <Segment on={match === "any"} onClick={() => onChange({ match: "any" })}>
          Any condition
        </Segment>
      </Segmented>
      {conditions.map((condition, at) => (
        <div className={only ? "rule-condition rule-one-fact" : "rule-condition"} key={at}>
          {only ? <span>{factInfo(only)?.word}</span> : <SampleMenu label="Fact" empty="Pick a fact" value={condition.fact} choices={FACT_CHOICES} onPick={(fact) => set(at, withFact(condition, fact))} />}
          <select aria-label="Test" value={condition.test} disabled={!condition.fact} onChange={(event) => set(at, withTest(condition, event.target.value))}>
            {testsOf(condition.fact).map((test) => (
              <option key={test} value={test}>
                {testWord(test)}
              </option>
            ))}
          </select>
          <Values condition={condition} onChange={(values) => set(at, { ...condition, values })} />
          {(!only || conditions.length > 1) && <BinButton remove word="Remove" what={`condition ${factInfo(condition.fact)?.word ?? at + 1}`} onDelete={() => onChange({ conditions: conditions.filter((_, index) => index !== at) })} />}
          {props.refusedAt(at).map((error) => (
            <FieldError key={error.field}>{error.message}</FieldError>
          ))}
        </div>
      ))}
      <ButtonSecondary onClick={() => onChange({ conditions: [...conditions, { fact: only ?? "", test: "is", values: [] }] })}>
        Add condition
      </ButtonSecondary>
    </>
  );
}

export const Part = ({ word, children }: { word: string; children: ReactNode }) => (
  <div className="rule-part">
    <span className="rule-word type-name">{word}</span>
    <div className="rule-body">{children}</div>
  </div>
);

/** Named while they fit on a line. */
const NAMED = 3;

function Matches({ titles }: { titles: string[] }) {
  const more = titles.length - NAMED;
  return (
    <>
      {countOf(titles.length, "Title")}
      {titles.length > 0 && `: ${titles.slice(0, NAMED).join(", ")}${more > 0 ? ` and ${more} more` : ""}`}
    </>
  );
}

type Matched = { asking?: boolean; titles?: string[]; refused: SaveFieldError[]; error?: OperationError };

/** The Titles `rule` holds for, by a plan of a set that saves nothing. */
function useMatches(rule: TagRule, whole: boolean): Matched {
  const [matched, setMatched] = useState<Matched>({ refused: [] });
  // Its own Tags change no match.
  const asked = JSON.stringify({ match: rule.match, conditions: rule.conditions });
  useEffect(() => {
    setMatched({ asking: whole, refused: [] });
    if (!whole) return;
    let stale = false;
    const say = (next: Matched) => !stale && setMatched(next);
    const timer = setTimeout(() => {
      saveSettings({ config: [{ kind: TAG_RULE_SET, id: PROBE, item: probeOf(rule) }], plan: true, retag: true }).then(
        (plan) => say({ titles: matchedBy(plan.tag_changes ?? []), refused: [] }),
        (thrown: unknown) => {
          const refused = refusedFields(thrown);
          say(refused.length > 0 ? { refused } : { refused, error: toOperationError(thrown) });
        },
      );
    }, PAUSE_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [asked, whole]);
  return matched;
}

function Values({ condition, onChange }: { condition: TagCondition; onChange: (values: string[]) => void }) {
  const { fact, test, values } = condition;
  const info = factInfo(fact);
  if (info?.words) return <WordChips values={values} of={info.word} words={Object.fromEntries(info.words.map((word) => [word, valueWord(fact, word)]))} add={`Add ${info.word}`} or onChange={onChange} />;
  if (info?.holds === "list") return <ListChips values={values} onChange={onChange} />;
  const one = takesOne(test);
  return <ValueChips fact={fact} values={values} full={one && values.length > 0} onChange={onChange} />;
}

type ChipsProps = { values: string[]; word: (value: string) => string; /** What a value is, before it in the question: `Tag`. */ of: string; or?: boolean; onRemove: (value: string) => void; children: ReactNode };

/** The values held, each with its ×, then the box that adds one. */
function Chips({ values, word, of, or, onRemove, children }: ChipsProps) {
  const named = (value: string) => `${of} ${word(value)}`;
  return (
    <ul className="tags tag-editor rule-chips">
      {values.flatMap((value, at) => [
        ...(or && at > 0
          ? [
              <li key={`or ${value}`} className="type-small tone-info">
                or
              </li>,
            ]
          : []),
        <li key={value} className="tag type-small">
          {word(value)}
          <ButtonLink label={`Remove ${named(value)}`} confirm={deleteOf(named(value), "Remove")} onClick={() => onRemove(value)}>
            ×
          </ButtonLink>
        </li>,
      ])}
      <li>{children}</li>
    </ul>
  );
}

const without = (values: string[], value: string) => values.filter((one) => one !== value);

function WordChips({ values, of, words, add, or, onChange }: { values: string[]; of: string; words: Record<string, string>; add: string; or?: boolean; onChange: (values: string[]) => void }) {
  const left = Object.keys(words).filter((word) => !values.includes(word));
  return (
    <Chips values={values} of={of} word={(value) => words[value] ?? value} or={or} onRemove={(value) => onChange(without(values, value))}>
      {left.length > 0 && (
        <select aria-label={add} value="" onChange={(event) => onChange([...values, event.target.value])}>
          <option value="" disabled hidden>
            {add}
          </option>
          {left.map((word) => (
            <option key={word} value={word}>
              {words[word]}
            </option>
          ))}
        </select>
      )}
    </Chips>
  );
}

/** The Lists there are, to pick from; one named here and gone since stays. */
function ListChips({ values, onChange }: { values: string[]; onChange: (values: string[]) => void }) {
  const lists = useLoad(`config_list:${LIST}`, () => call<ConfigListOutput>("config_list", { kind: LIST }), configApplied);
  if (lists.status === "loading") return <Spinner />;
  if (lists.status === "failed") return <ErrorBox error={lists.error} />;
  const ids = (lists.value.kinds[0]?.items ?? []).map(({ id }) => id);
  if (ids.length + values.length === 0) return <span className="muted">No Lists</span>;
  return <WordChips values={values} of="List" words={Object.fromEntries(ids.map((id) => [id, id]))} add="Add List" or onChange={onChange} />;
}

/** Enter adds what is typed, and so does leaving the box, so Done never drops a value. */
function ValueChips({ fact, values, full, onChange }: { fact: string; values: string[]; full: boolean; onChange: (values: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const list = useId();
  const info = factInfo(fact);
  const number = info?.holds === "number";
  const label = `Add ${info?.word ?? "value"}`;
  const mediaPaths = useMediaPaths();
  const known = offered(fact, mediaPaths.status === "ready" ? mediaPaths.value.tags : []);
  const add = () => {
    const value = valueOf(fact, typed);
    setTyped("");
    if (value !== "" && !values.includes(value)) onChange([...values, value]);
  };
  return (
    <Chips values={values} of={info?.word ?? "value"} word={(value) => valueWord(fact, value)} or onRemove={(value) => onChange(without(values, value))}>
      {!full && (
        <div className="toolbar">
          <input
            type="text"
            aria-label={label}
            placeholder={number ? "Add" : label}
            inputMode={number ? "decimal" : undefined}
            list={known.length > 0 ? list : undefined}
            value={typed}
            disabled={fact === ""}
            onChange={(event) => setTyped(event.target.value)}
            onBlur={() => afterPress(add)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              add();
            }}
          />
          {known.length > 0 && (
            <datalist id={list}>
              {known.map((one) => (
                <option key={one} value={one} />
              ))}
            </datalist>
          )}
        </div>
      )}
    </Chips>
  );
}

function TagChips({ tags, onChange }: { tags: string[]; onChange: (tags: string[]) => void }) {
  return (
    <Chips values={tags} of="Tag" word={(tag) => tag} onRemove={(tag) => onChange(without(tags, tag))}>
      <TagAdder has={tags} onAdd={(tag) => onChange([...without(tags, tag), tag])} />
    </Chips>
  );
}
