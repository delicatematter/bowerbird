// What a rule tests and an Automation does, edited.
import { useId, useState, type ReactNode } from "react";
import { BinButton } from "./bin";
import { ButtonLink, ButtonSecondary } from "./button";
import { Help } from "./help";
import { call } from "./api";
import { ErrorBox, Spinner, useLoad, useMediaPaths } from "./common";
import { deleteOf } from "./confirm";
import { ACTION_NAMES, ACTIONS, addedAndRemoved, barredAt, doesAction, isSwitch, type ActionName, type Actions } from "./automations";
import { FACTS, factInfo, factInside, offered, SIZE_WORDS, tagFactWord, takesOne, testsOf, testWord, valueOf, valueWord, withFact, withTest, type Condition, type Rule } from "./conditions";
import { FieldError } from "./fields";
import { PlayerNote } from "./player-note";
import { LIST } from "./lists";
import { configApplied } from "./live";
import { Segment, Segmented } from "./segmented";
import { SampleMenu } from "./sample-menu";
import { TagAdder } from "./title-head";
import { TagFact } from "./rule-words";
import type { ConfigListOutput, SaveFieldError, Trigger } from "./types";
import { afterPress } from "./press";
import { capitalized } from "./words";

export const FACT_CHOICES = FACTS.map(({ fact, word, sample, of }) => ({ value: fact, word, sample, group: of }));

const PLAY_FACTS = ["days_since_played", "episodes_played", "episodes_unplayed"];

const nothingOf = (action: ActionName): Actions => (isSwitch(action) ? { [action]: undefined } : { [action]: [], ...(action === "tag_add" && { tag_add_facts: [] }) });

/** What an Automation does, edited. One its `triggers` cannot carry says why, in the menu and in its row. `webhook`: the fields of Send webhook. */
export function RuleChanges(props: { rule: Actions; triggers: Trigger[]; /** What is saved, to mark what is not; unset where nothing is. */ was?: Actions; webhook: ReactNode; onChange: (change: Actions) => void }) {
  const { rule, triggers, was, onChange } = props;
  // The kinds of change shown: one just added holds nothing yet.
  const [shown, setShown] = useState<ActionName[]>(() => {
    const held = ACTION_NAMES.filter((change) => doesAction(rule, change));
    return held.length > 0 ? held : ["tag_add"];
  });
  const left = ACTION_NAMES.filter((change) => !shown.includes(change));
  const next = left.find((change) => !barredAt(triggers, change));
  const swap = (from: ActionName, to: ActionName) => {
    const tags = isSwitch(from) ? [] : rule[from];
    onChange({ ...nothingOf(from), [to]: isSwitch(to) ? true : tags });
    setShown(shown.map((one) => (one === from ? to : one)));
  };
  return (
    <>
      {shown.map((change) => (
        <div className="rule-condition rule-change" key={change}>
          <select aria-label="Action" value={change} onChange={(event) => swap(change, event.target.value as ActionName)}>
            {[change, ...left].map((one) => {
              const barred = one === change ? undefined : barredAt(triggers, one);
              return (
                <option key={one} value={one} disabled={!!barred}>
                  {barred ? `${ACTIONS[one]}, ${barred}` : ACTIONS[one]}
                </option>
              );
            })}
          </select>
          {change === "webhook_send" ? (
            <div className="action-fields">{props.webhook}</div>
          ) : change === "cleanup_mark" ? (
            <span className="action-help">
              <Help tip="automation.cleanup_mark" about={ACTIONS.cleanup_mark} />
            </span>
          ) : (
            <TagChips word={change === "tag_add" ? "Add tag" : "Tag"} facts={change === "tag_add" ? { held: rule.tag_add_facts ?? [], was: was && (was.tag_add_facts ?? []), onChange: (tag_add_facts) => onChange({ tag_add_facts }) } : undefined} tags={rule[change] ?? []} isNew={was && ((tag) => !was[change]?.includes(tag))} onChange={(tags) => onChange({ [change]: tags })} />
          )}
          <BinButton
            remove
            word="Remove"
            what={`action: ${ACTIONS[change]}`}
            onDelete={() => {
              onChange(nothingOf(change));
              setShown(shown.filter((one) => one !== change));
            }}
          />
          {doesAction(rule, change) && barredAt(triggers, change) && <FieldError>{capitalized(barredAt(triggers, change)!)}</FieldError>}
          {change === "tag_remove" && addedAndRemoved(rule).map((tag) => <FieldError key={tag}>{`Also added: ${tag}`}</FieldError>)}
        </div>
      ))}
      <ButtonSecondary
        off={next ? undefined : { tip: left.length > 0 ? "automation.mark_at" : "automation.all_added" }}
        onClick={() => {
          if (!next) return;
          if (isSwitch(next)) onChange({ [next]: true });
          setShown([...shown, next]);
        }}
      >
        Add action
      </ButtonSecondary>
    </>
  );
}

/** What a rule tests, edited, in every form. `only`: the one fact this rule can test, so it is not asked for and one condition stays. `facts`: those to pick from, not every one. */
export function Conditions(props: { match?: Rule["match"]; conditions: Condition[]; /** What is saved, to mark what is not. */ was?: Condition[]; only?: string; facts?: string[]; onChange: (change: Rule) => void; refusedAt: (at: number) => Pick<SaveFieldError, "field" | "message">[] }) {
  const { match, conditions, was, only, facts, onChange } = props;
  const choices = facts ? FACT_CHOICES.filter(({ value }) => facts.includes(value)) : FACT_CHOICES;
  const set = (at: number, next: Condition) => onChange({ conditions: conditions.map((one, index) => (index === at ? next : one)) });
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
          {only ? <span>{factInfo(only)?.word}</span> : <SampleMenu label="Fact" empty="Pick a fact" value={condition.fact} choices={choices} onPick={(fact) => set(at, withFact(condition, fact))} />}
          <select aria-label="Test" value={condition.test} disabled={!condition.fact} onChange={(event) => set(at, withTest(condition, event.target.value))}>
            {testsOf(condition.fact).map((test) => (
              <option key={test} value={test}>
                {testWord(test)}
              </option>
            ))}
          </select>
          <Values condition={condition} isNew={was && ((value) => !was.some((one) => one.fact === condition.fact && one.values.includes(value)))} onChange={(values) => set(at, { ...condition, values })} />
          {(!only || conditions.length > 1) && <BinButton remove word="Remove" what={`condition ${factInside(condition.fact) ?? at + 1}`} onDelete={() => onChange({ conditions: conditions.filter((_, index) => index !== at) })} />}
          {PLAY_FACTS.includes(condition.fact) && <PlayerNote className="condition-note" />}
          {condition.cleared && <FieldError>{condition.cleared}</FieldError>}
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

type IsNew = (value: string) => boolean;

function Values({ condition, isNew, onChange }: { condition: Condition; isNew?: IsNew; onChange: (values: string[]) => void }) {
  const { fact, test, values } = condition;
  const info = factInfo(fact);
  if (info?.words) return <WordChips values={values} isNew={isNew} of={factInside(fact) ?? "value"} words={Object.fromEntries(info.words.map((word) => [word, valueWord(fact, word)]))} add={`Add ${factInside(fact)}`} or onChange={onChange} />;
  if (info?.holds === "list") return <ListChips values={values} isNew={isNew} onChange={onChange} />;
  const one = takesOne(test);
  return <ValueChips fact={fact} values={values} isNew={isNew} full={one && values.length > 0} onChange={onChange} />;
}

type ChipsProps = { values: string[]; /** Not saved yet. */ isNew?: IsNew; word: (value: string) => string; /** What a value is, before it in the question: `Tag`. */ of: string; or?: boolean; /** Chips after the values. */ more?: ReactNode; onRemove: (value: string) => void; children: ReactNode };

const Chip = ({ edited, named, onRemove, children }: { edited?: boolean; /** In its × and what that asks. */ named: string; onRemove: () => void; children: ReactNode }) => (
  <li className={edited ? "tag type-small edited" : "tag type-small"}>
    {children}
    <ButtonLink label={`Remove ${named}`} confirm={deleteOf(named, "Remove")} onClick={onRemove}>
      ×
    </ButtonLink>
  </li>
);

/** The values held, each with its ×, then the box that adds one. */
function Chips({ values, isNew, word, of, or, more, onRemove, children }: ChipsProps) {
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
        <Chip key={value} edited={isNew?.(value)} named={named(value)} onRemove={() => onRemove(value)}>
          {word(value)}
        </Chip>,
      ])}
      {more}
      <li>{children}</li>
    </ul>
  );
}

const without = (values: string[], value: string) => values.filter((one) => one !== value);

/** Values picked from a fixed list. */
export function WordChips({ values, isNew, of, words, add, or, onChange }: { values: string[]; isNew?: IsNew; of: string; words: Record<string, string>; add: string; or?: boolean; onChange: (values: string[]) => void }) {
  const left = Object.keys(words).filter((word) => !values.includes(word));
  return (
    <Chips values={values} isNew={isNew} of={of} word={(value) => words[value] ?? value} or={or} onRemove={(value) => onChange(without(values, value))}>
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
function ListChips({ values, isNew, onChange }: { values: string[]; isNew?: IsNew; onChange: (values: string[]) => void }) {
  const lists = useLoad(`config_list:${LIST}`, () => call<ConfigListOutput>("config_list", { kind: LIST }), configApplied);
  if (lists.status === "loading") return <Spinner />;
  if (lists.status === "failed") return <ErrorBox error={lists.error} />;
  const ids = (lists.value.kinds[0]?.items ?? []).map(({ id }) => id);
  if (ids.length + values.length === 0) return <span className="muted">No lists</span>;
  return <WordChips values={values} isNew={isNew} of="list" words={Object.fromEntries(ids.map((id) => [id, id]))} add="Add list" or onChange={onChange} />;
}

/** Enter adds what is typed, and so does leaving the box, so Done never drops a value. */
function ValueChips({ fact, values, isNew, full, onChange }: { fact: string; values: string[]; isNew?: IsNew; full: boolean; onChange: (values: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const [unit, setUnit] = useState("GB");
  const list = useId();
  const info = factInfo(fact);
  const number = info?.holds === "number" || (info?.holds === "held" && !info.words);
  const label = `Add ${factInside(fact) ?? "value"}`;
  const mediaPaths = useMediaPaths();
  const known = offered(fact, mediaPaths.status === "ready" ? mediaPaths.value.tags : []);
  const add = () => {
    const value = valueOf(fact, typed, unit);
    setTyped("");
    if (value !== "" && !values.includes(value)) onChange([...values, value]);
  };
  return (
    <Chips values={values} isNew={isNew} of={factInside(fact) ?? "value"} word={(value) => valueWord(fact, value)} or onRemove={(value) => onChange(without(values, value))}>
      {!full && (
        // Not on the way to the unit, which says what the number is.
        <div className={number ? "unit-input" : "toolbar"} onBlur={(event) => event.currentTarget.contains(event.relatedTarget) || afterPress(add)}>
          <input
            type="text"
            aria-label={label}
            // A number's box is 7 digits wide (rule 9), which has no room for the name.
            placeholder={number ? "Add" : label}
            inputMode={number ? "decimal" : undefined}
            list={known.length > 0 ? list : undefined}
            value={typed}
            disabled={fact === ""}
            onChange={(event) => setTyped(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              add();
            }}
          />
          {info?.size && (
            <select className="unit unit-menu" aria-label={`${label} unit`} value={unit} onChange={(event) => setUnit(event.target.value)}>
              {SIZE_WORDS.map((one) => (
                <option key={one}>{one}</option>
              ))}
            </select>
          )}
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

/** `facts`: those added as Tags too, each a chip after the typed ones. */
type Facts = { held: string[]; was?: string[]; onChange: (facts: string[]) => void };

function TagChips({ word, tags, isNew, facts, onChange }: { word: string; tags: string[]; isNew?: IsNew; facts?: Facts; onChange: (tags: string[]) => void }) {
  const factChips = facts?.held.map((fact) => (
    <Chip key={`its ${fact}`} edited={!!facts.was && !facts.was.includes(fact)} named={`its ${tagFactWord(fact)}`} onRemove={() => facts.onChange(without(facts.held, fact))}>
      <TagFact fact={fact} />
    </Chip>
  ));
  return (
    <Chips values={tags} isNew={isNew} of="tag" word={(tag) => tag} more={factChips} onRemove={(tag) => onChange(without(tags, tag))}>
      <TagAdder has={tags} word={word} facts={facts && { held: facts.held, onAdd: (fact) => facts.onChange([...facts.held, fact]) }} onAdd={(tag) => onChange([...without(tags, tag), tag])} />
    </Chips>
  );
}
