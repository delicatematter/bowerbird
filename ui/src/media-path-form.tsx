import { kindWord } from "./words";
import type { PlacementRule } from "./types";

/** A placement rule in words: `Films`, `Films + standup`. */
export const ruleWords = (rule: PlacementRule) => [`${kindWord(rule.kind)}s`, ...(rule.tags ?? [])].join(" + ");

/** Placement rules in words, in order; drawn as chips they read as the Title's own Tags. */
export function PlacementRules({ rules }: { rules: PlacementRule[] }) {
  if (rules.length === 0) return <span className="muted">None</span>;
  return (
    <ul className="rule-list">
      {rules.map((rule, index) => (
        <li key={`${index} ${ruleWords(rule)}`}>{ruleWords(rule)}</li>
      ))}
    </ul>
  );
}
