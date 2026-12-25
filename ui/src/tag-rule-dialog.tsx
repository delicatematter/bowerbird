// One Tag rule in a dialog: its name, what it tests and the Tags it changes. Done puts it in the rule set's draft.
import { useEffect, useId, useState, type ReactNode } from "react";
import { BinButton } from "./bin";
import { ButtonSecondary } from "./button";
import { ErrorBox, Spinner, toOperationError, useMediaPaths } from "./common";
import { AskDelete } from "./delete";
import { same } from "./draft";
import { FieldError } from "./fields";
import { Dialog } from "./form";
import { Segment, Segmented } from "./segmented";
import { refusedFields, saveSettings } from "./settings-save";
import { addedAndRemoved, FACTS, factInfo, isWhole, matchedBy, offered, PROBE, probeOf, TAG_FACTS, TAG_RULE_SET, takesOne, testsOf, testWord, trimmed, valueOf, valueWord, withFact, withTest, type TagCondition, type TagRule } from "./tag-rules";
import { TagAdder } from "./title-head";
import type { OperationError, SaveFieldError } from "./types";
import { countOf, REQUIRED } from "./words";
import { useRefusal } from "./form-hold";
import { afterPress } from "./press";

const NEW_RULE: TagRule = { name: "", conditions: [{ fact: "", test: "is", values: [] }], add: [] };
const NAME_TAKEN = "Another rule has this name";
/** Typing rests this long before the server is asked what the rule matches. */
const PAUSE_MS = 400;

type Change = "add" | "remove" | "add_facts";
const CHANGES: Record<Change, string> = { add: "Add Tags", remove: "Remove Tags", add_facts: "Add a fact as a Tag" };

export function TagRuleDialog({ rule, taken, onDone, onClose }: { rule?: TagRule; /** The other rules' names. */ taken: string[]; onDone: (rule: TagRule) => void; onClose: () => void }) {
  const [edited, setEdited] = useState<TagRule>(rule ?? NEW_RULE);
  // The kinds of change shown: one just added holds nothing yet.
  const [shown, setShown] = useState<Change[]>(() => {
    const held = (Object.keys(CHANGES) as Change[]).filter((change) => (rule?.[change] ?? []).length > 0);
    return held.length > 0 ? held : ["add"];
  });
  const edit = (change: Partial<TagRule>) => setEdited((now) => ({ ...now, ...change }));
  const conditions = edited.conditions ?? [];
  const setCondition = (at: number, next: TagCondition) => edit({ conditions: conditions.map((one, index) => (index === at ? next : one)) });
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
        <Segmented label="How conditions combine" radio>
          <Segment on={edited.match !== "any"} onClick={() => edit({ match: "all" })}>
            All of
          </Segment>
          <Segment on={edited.match === "any"} onClick={() => edit({ match: "any" })}>
            Any of
          </Segment>
        </Segmented>
        {conditions.map((condition, at) => (
          <div className="rule-condition" key={at}>
            <FactPick value={condition.fact} onPick={(fact) => setCondition(at, withFact(condition, fact))} />
            <select aria-label="Test" value={condition.test} disabled={!condition.fact} onChange={(event) => setCondition(at, withTest(condition, event.target.value))}>
              {testsOf(condition.fact).map((test) => (
                <option key={test} value={test}>
                  {testWord(test)}
                </option>
              ))}
            </select>
            <Values condition={condition} onChange={(values) => setCondition(at, { ...condition, values })} />
            <BinButton remove word="Remove" what={`condition ${factInfo(condition.fact)?.word ?? at + 1}`} onDelete={() => edit({ conditions: conditions.filter((_, index) => index !== at) })} />
            {refusedAt(`rules.0.conditions.${at}`).map((error) => (
              <FieldError key={error.field}>{error.message}</FieldError>
            ))}
          </div>
        ))}
        <ButtonSecondary label="Add condition" onClick={() => edit({ conditions: [...conditions, { fact: "", test: "is", values: [] }] })}>
          Add
        </ButtonSecondary>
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
              <WordChips values={edited.add_facts ?? []} words={TAG_FACTS} add="Add fact" onChange={(add_facts) => edit({ add_facts })} />
            ) : (
              <TagChips tags={edited[change] ?? []} onChange={(tags) => edit({ [change]: tags })} />
            )}
            <BinButton
              remove
              word="Remove"
              what={CHANGES[change]}
              onDelete={() => {
                edit({ [change]: [] });
                setShown(shown.filter((one) => one !== change));
              }}
            />
            {change === "remove" && addedAndRemoved(edited).map((tag) => <FieldError key={tag}>{`This rule also adds ${tag}`}</FieldError>)}
          </div>
        ))}
        <ButtonSecondary label="Add Tag change" disabled={left.length === 0} onClick={() => setShown([...shown, left[0]])}>
          Add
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

const Part = ({ word, children }: { word: string; children: ReactNode }) => (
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

function FactPick({ value, onPick }: { value: string; onPick: (fact: string) => void }) {
  return (
    <select className="fact-pick" aria-label="Fact" value={value} onChange={(event) => onPick(event.target.value)}>
      <option value="" disabled hidden>
        Pick a fact
      </option>
      {(["Films and shows", "Films", "Shows"] as const).map((group) => (
        <optgroup key={group}>
          <legend>{group}</legend>
          {FACTS.filter((one) => one.of === group).map(({ fact, word, sample }) => (
            <option key={fact} value={fact} data-sample={sample}>
              {word}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  );
}

function Values({ condition, onChange }: { condition: TagCondition; onChange: (values: string[]) => void }) {
  const { fact, test, values } = condition;
  const info = factInfo(fact);
  if (info?.words) return <WordChips values={values} words={Object.fromEntries(info.words.map((word) => [word, valueWord(fact, word)]))} add="Add value" or onChange={onChange} />;
  const one = takesOne(test);
  return <ValueChips fact={fact} values={values} full={one && values.length > 0} onChange={onChange} />;
}

type ChipsProps = { values: string[]; word: (value: string) => string; or?: boolean; onRemove: (value: string) => void; children: ReactNode };

/** The values held, each with its ×, then the box that adds one. */
function Chips({ values, word, or, onRemove, children }: ChipsProps) {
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
          <AskDelete
            what={word(value)}
            word="Remove"
            onDelete={() => onRemove(value)}
            button={(ask) => (
              <button type="button" className="link" aria-label={`Remove ${word(value)}`} onClick={ask}>
                ×
              </button>
            )}
          />
        </li>,
      ])}
      <li>{children}</li>
    </ul>
  );
}

const without = (values: string[], value: string) => values.filter((one) => one !== value);

function WordChips({ values, words, add, or, onChange }: { values: string[]; words: Record<string, string>; add: string; or?: boolean; onChange: (values: string[]) => void }) {
  const left = Object.keys(words).filter((word) => !values.includes(word));
  return (
    <Chips values={values} word={(value) => words[value] ?? value} or={or} onRemove={(value) => onChange(without(values, value))}>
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

/** Enter adds what is typed, and so does leaving the box, so Done never drops a value. */
function ValueChips({ fact, values, full, onChange }: { fact: string; values: string[]; full: boolean; onChange: (values: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const list = useId();
  const number = factInfo(fact)?.holds === "number";
  const mediaPaths = useMediaPaths();
  const known = offered(fact, mediaPaths.status === "ready" ? mediaPaths.value.tags : []);
  const add = () => {
    const value = valueOf(fact, typed);
    setTyped("");
    if (value !== "" && !values.includes(value)) onChange([...values, value]);
  };
  return (
    <Chips values={values} word={(value) => valueWord(fact, value)} or onRemove={(value) => onChange(without(values, value))}>
      {!full && (
        <div className="toolbar">
          <input
            type="text"
            aria-label="Add value"
            placeholder={number ? "Add" : "Add value"}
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
    <Chips values={tags} word={(tag) => tag} onRemove={(tag) => onChange(without(tags, tag))}>
      <TagAdder has={tags} onAdd={(tag) => onChange([...without(tags, tag), tag])} />
    </Chips>
  );
}
