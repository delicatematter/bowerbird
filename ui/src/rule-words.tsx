// What a form tests and does in words, the same on every page that lists it.
import { Fragment, type ReactNode } from "react";
import { ACTIONS, type Actions } from "./automations";
import { factInfo, factInside, tagFactWord, takesOne, testWord, valueWord, type Rule } from "./conditions";
import { TAG_MAX_CHARS } from "./placement-rules";
import { NOT_ADDED_LABEL } from "./words";

const Quiet = ({ children }: { children: string }) => <span className="tone-info">{children}</span>;

export function RuleTags({ tags }: { tags: string[] }) {
  return tags.map((tag) => (
    <span key={tag} className="tag type-small">
      {tag}
    </span>
  ));
}

/** A fact added as a Tag, told from a typed one by its words. */
export const TagFact = ({ fact }: { fact: string }) => (
  <span>
    its <span className="tone-primary">{tagFactWord(fact)}</span>
  </span>
);

export function RuleIf({ rule }: { rule: Rule }) {
  const conditions = rule.conditions ?? [];
  if (conditions.length === 0) return <Quiet>Every title</Quiet>;
  return (
    <span className="rule-lines">
      {conditions.map(({ fact, test, values }, at) => (
        <span key={at}>
          <Quiet>{`${at === 0 ? (factInfo(fact)?.word ?? (fact || "No fact")) : `${rule.match === "any" ? "or" : "and"} ${factInside(fact) ?? (fact || "no fact")}`} ${takesOne(test) ? "" : `${testWord(test)} `}`}</Quiet>
          {values.map((value, index) => (
            <Fragment key={index}>
              {index > 0 && <Quiet> or </Quiet>}
              <span className="rule-value">
                {takesOne(test) && <Quiet>{`${testWord(test)} `}</Quiet>}
                {valueWord(fact, value)}
              </span>
            </Fragment>
          ))}
        </span>
      ))}
    </span>
  );
}

/** Each action by the name its menu gives it. */
export function RuleThen({ rule, webhook }: { rule: Actions & { /** Tags a test left out. */ too_long?: string[] }; webhook?: ReactNode }) {
  const { tag_add = [], tag_add_facts = [], tag_remove = [], too_long = [], cleanup_mark } = rule;
  return (
    <span className="rule-lines">
      {tag_add.length + tag_add_facts.length > 0 && (
        <span className="media-line">
          <Quiet>{ACTIONS.tag_add}</Quiet>
          <RuleTags tags={tag_add} />
          {tag_add_facts.map((fact) => (
            <span key={fact} className="tag type-small">
              <TagFact fact={fact} />
            </span>
          ))}
        </span>
      )}
      {tag_remove.length > 0 && (
        <span className="media-line">
          <Quiet>{ACTIONS.tag_remove}</Quiet>
          <RuleTags tags={tag_remove} />
        </span>
      )}
      {too_long.length > 0 && (
        <span className="media-line">
          <Quiet>{`${NOT_ADDED_LABEL}: at most ${TAG_MAX_CHARS} characters`}</Quiet>
          <RuleTags tags={too_long} />
        </span>
      )}
      {cleanup_mark && <Quiet>{ACTIONS.cleanup_mark}</Quiet>}
      {webhook}
    </span>
  );
}
