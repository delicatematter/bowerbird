// A Tag rule in words: what it tests and which Tags it adds and removes, the same on every page that lists rules.
import { Fragment } from "react";
import { factInfo, SEVERAL, TAG_FACTS, testWord, valueWord, type TagRule } from "./tag-rules";

const Quiet = ({ children }: { children: string }) => <span className="tone-info">{children}</span>;

export function RuleTags({ tags }: { tags: string[] }) {
  return tags.map((tag) => (
    <span key={tag} className="tag type-small">
      {tag}
    </span>
  ));
}

export function RuleIf({ rule }: { rule: TagRule }) {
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
              {valueWord(fact, value)}
            </Fragment>
          ))}
        </span>
      ))}
    </span>
  );
}

/** `adds`: its column head says Add, where no rule of the table removes a Tag. */
export function RuleThen({ rule, adds }: { rule: TagRule; adds?: boolean }) {
  const { add = [], add_facts = [], remove = [] } = rule;
  return (
    <span className="media-line">
      {add_facts.map((fact) => (
        <span key={fact}>
          <Quiet>{`${adds ? "" : "Add "}${SEVERAL.includes(fact) ? "each " : "its "}`}</Quiet>
          {TAG_FACTS[fact] ?? fact}
          {!adds && <Quiet> as a Tag</Quiet>}
        </span>
      ))}
      {add.length > 0 && (
        <span className="media-line">
          {!adds && <Quiet>Add</Quiet>}
          <RuleTags tags={add} />
        </span>
      )}
      {remove.length > 0 && (
        <span className="media-line">
          <Quiet>Remove</Quiet>
          <RuleTags tags={remove} />
        </span>
      )}
    </span>
  );
}
