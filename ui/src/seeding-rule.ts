// A Tracker's `seeding` as its page edits it (#1230). No runtime imports, so `node --test` runs its test.

export type Condition = "ratio" | "seed_time";

export const CONDITIONS: Condition[] = ["ratio", "seed_time"];

type SeedingRule = Record<string, unknown>;

const rule = (seeding: unknown): SeedingRule => (seeding !== null && typeof seeding === "object" ? (seeding as SeedingRule) : {});

/** A checked condition holds its key, even with no value yet. */
export const checked = (seeding: unknown, condition: Condition) => rule(seeding)[condition] !== undefined;

export const enabled = (seeding: unknown) => rule(seeding).enabled === true;

/** Off keeps the conditions, so on brings them back. Off with nothing else is no rule at all: Unmanaged. */
export function withEnabled(seeding: unknown, on: boolean): SeedingRule | undefined {
  const next = { ...rule(seeding), enabled: on };
  if (!on && Object.keys(next).length === 1) return undefined;
  return next;
}

export function withChecked(seeding: unknown, condition: Condition, on: boolean): SeedingRule {
  const next = { ...rule(seeding) };
  if (on) next[condition] ??= null;
  else delete next[condition];
  return next;
}

/** As settings_save says it. */
export const NEEDS_CONDITION = "needs a ratio or a seed_time";

/** Managed with no condition set: the save refuses it (#1217). */
export const needsCondition = (seeding: unknown) => enabled(seeding) && !CONDITIONS.some((c) => rule(seeding)[c] != null);
