import { kindsWord } from "./placement-rules";
import { capitalized } from "./words";
import type { PlacementRule } from "./types";

/** A placement rule in words: `Films`, `Films + standup`. */
export const ruleWords = (rule: PlacementRule) => [capitalized(kindsWord(rule.kind)), ...(rule.tags ?? [])].join(" + ");
