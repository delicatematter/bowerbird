// What a form tests and does in words, the same on every page that lists it.
import { Fragment, type ReactNode } from "react";
import { ACTIONS, type AutomationForm } from "./automations";
import { factInfo, TAG_FACTS, testWord, valueWord, type Rule } from "./conditions";

const Quiet = ({ children }: { children: string }) => <span className="tone-info">{children}</span>;

export function RuleTags({ tags }: { tags: string[] }) {
  return tags.map((tag) => (
    <span key={tag} className="tag type-small">
      {tag}
    </span>
  ));
}

export function RuleIf({ rule }: { rule: Rule }) {
  const conditions = rule.conditions ?? [];
  if (conditions.length === 0) return <Quiet>Every Title</Quiet>;
  return (
    <span className="rule-lines">
      {conditions.map(({ fact, test, values }, at) => (
        <span key={at}>
          <Quiet>{`${at === 0 ? "" : rule.match === "any" ? "or " : "and "}${factInfo(fact)?.word ?? (fact || "No fact")} ${testWord(test)} `}</Quiet>
          {values.map((value, index) => (
            <Fragment key={index}>
              {index > 0 && <Quiet> or </Quiet>}
              <span className="rule-value">{valueWord(fact, value)}</span>
            </Fragment>
          ))}
        </span>
      ))}
    </span>
  );
}

/** Each action by the name its menu gives it. */
export function RuleThen({ rule, webhook }: { rule: Pick<AutomationForm, "add" | "add_facts" | "remove" | "cleanup_mark">; webhook?: ReactNode }) {
  const { add = [], add_facts = [], remove = [], cleanup_mark } = rule;
  const tags = (word: string, tags: string[]) =>
    tags.length > 0 && (
      <span className="media-line">
        <Quiet>{word}</Quiet>
        <RuleTags tags={tags} />
      </span>
    );
  return (
    <span className="rule-lines">
      {add_facts.length > 0 && (
        <span>
          <Quiet>{`${ACTIONS.add_facts} `}</Quiet>
          {add_facts.map((fact) => TAG_FACTS[fact] ?? fact).join(", ")}
        </span>
      )}
      {tags(ACTIONS.add, add)}
      {tags(ACTIONS.remove, remove)}
      {cleanup_mark && <Quiet>{ACTIONS.cleanup_mark}</Quiet>}
      {webhook}
    </span>
  );
}
