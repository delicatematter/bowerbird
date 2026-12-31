// A Tracker's `search_for` as its page's Switches edit it. The Draft holds what a save refuses too: a rule with no
// `kind` is both Kinds off, and one with an empty `tags` waits for its first Tag.
import { RULE_KINDS, kindsWord, type RuleKind } from "./placement-rules.ts";
import type { PlacementRule } from "./types";
import { capitalized } from "./words.ts";

export type SearchFor = { on: RuleKind[]; tags?: string[] };

const listed = (rules: unknown) => (Array.isArray(rules) ? (rules as Partial<PlacementRule>[]) : []);

/** Undefined where the Switches cannot say it: two rules of one Kind, or other Tags for films than for shows. */
export function readSearchFor(rules: unknown, served: readonly string[]): SearchFor | undefined {
  const all = listed(rules);
  if (all.length === 0) return { on: RULE_KINDS.filter((kind) => served.includes(kind)) };
  const kinds = all.map((rule) => rule.kind);
  const [tags, ...others] = all.map((rule) => rule.tags);
  if (new Set(kinds).size < kinds.length || others.some((other) => [...(other ?? [])].sort().join(" ") !== [...(tags ?? [])].sort().join(" "))) return undefined;
  return { on: RULE_KINDS.filter((kind) => served.includes(kind) && kinds.includes(kind)), ...(tags && { tags }) };
}

/** Every served Kind with no Tags is no rule at all. */
export function writeSearchFor({ on, tags }: SearchFor, served: readonly string[]): Partial<PlacementRule>[] | undefined {
  if (!tags && served.every((kind) => (on as string[]).includes(kind))) return undefined;
  const need = tags && { tags };
  return on.length > 0 ? on.map((kind) => ({ kind, ...need })) : [{ ...need }];
}

/** The one Kind an Adapter serves, in words; undefined where it serves both. */
export const onlyKind = (served: readonly string[]) => {
  const kinds = RULE_KINDS.filter((kind) => served.includes(kind));
  return kinds.length === 1 ? kindsWord(kinds[0]) : undefined;
};

/** What the row refuses, in words; the save waits for it. */
export function searchForRefusal({ on, tags }: SearchFor, served: readonly string[]) {
  const only = onlyKind(served);
  if (on.length === 0) return only ? `turn on ${capitalized(only)}` : "films, shows or both";
  return tags?.length === 0 ? "at least one tag" : undefined;
}
