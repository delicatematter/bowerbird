import type { PlacementRule } from "./types";

/** What the add form offers a new Media path. `both` is the default so a one-folder Library takes everything. */
export const TAKES: Record<"both" | "film" | "show" | "none", { words: string; rules: PlacementRule[] }> = {
  both: { words: "Films and shows", rules: [{ kind: "film" }, { kind: "show" }] },
  film: { words: "Films", rules: [{ kind: "film" }] },
  show: { words: "Shows", rules: [{ kind: "show" }] },
  none: { words: "None", rules: [] },
};

export type Takes = keyof typeof TAKES;

export const DEFAULT_TAKES: Takes = "both";

export const rulesOf = (takes: Takes): PlacementRule[] => TAKES[takes].rules.map((rule) => ({ ...rule }));
