/**
 * The one list of table row styles. `TableRow` takes its type from here, and design-check holds the table in
 * docs/design-language.md to it. Every row has exactly one.
 */
export const ROW_STYLES = {
  head: "The column heads",
  plain: "A row with nothing to say about itself",
  held: "The file held, over the releases to choose from",
  current: "Picked or active now",
  recommended: "Recommended by Bowerbird",
  changed: "Edited, not saved",
  invalid: "Refused, or missing something it needs",
  off: "Ruled out or not in play",
  finding: "Found by library doctor, or up for cleanup",
  decided: "The fact that decided a comparison",
  arrived: "Just brought by the live stream; the tint fades",
  episode: "An episode under its season",
  "episode-off": "An episode not wanted",
  more: "What a row opens to, under it",
} as const;

export type RowStyle = keyof typeof ROW_STYLES;
