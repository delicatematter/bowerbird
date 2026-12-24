// Switch to Active: what its list, its lines and its three choices read. BEHAVIORS 5.13.
// node --test runs this file, and node needs the extension on a runtime import.
import type { HeldQuality, LeaveUpgrades, LevelResolution, Resolution, ShadowPlanOutput, UnmetTitle } from "./types.ts";
import { SOURCE_WORDS, UNKNOWN_FACT, capitalized, choiceWords, wholeCountOf, wholeNumber } from "./words.ts";

/** A Title judged again after its Profile changed; `row` unset once it meets it. */
export type Judged = { at: number; row?: UnmetTitle };

/** The plan's rows with each Title judged since the plan was asked for (`began`) in its place. */
export const rowsNow = (plan: ShadowPlanOutput, began: number, judged: ReadonlyMap<string, Judged>): UnmetTitle[] =>
  plan.unmet.flatMap((row) => {
    const again = judged.get(row.title_id);
    return !again || again.at < began ? [row] : again.row ? [again.row] : [];
  });

/** "200 of 650 Titles do not meet their selected Profile". */
export function leadWords(unmet: number, titles: number): string {
  if (unmet > 0) return `${wholeNumber(unmet)} of ${wholeCountOf(titles, "Title")} ${unmet === 1 ? "does not meet its" : "do not meet their"} selected Profile`;
  return titles === 1 ? "1 Title meets its selected Profile" : `All ${wholeNumber(titles)} Titles meet their selected Profile`;
}

/** Unset when nothing is missing. */
export const missingWords = (missing: number): string | undefined =>
  missing > 0 ? `Switching also downloads ${missing === 1 ? "1 missing film or episode" : `${wholeNumber(missing)} missing films and episodes`}.` : undefined;

/** The three tiles, in their order. */
export function choicesOf(rows: UnmetTitle[]): { upgrades: LeaveUpgrades; title: string; words: string; button: string }[] {
  const files = wholeCountOf(rows.reduce((sum, row) => sum + row.files, 0), "file");
  const titles = wholeCountOf(rows.length, "Title");
  return [
    { upgrades: "queue", title: "Queue up upgrades", words: `Upgrade ${files}. Searches will be spaced out`, button: `Queue ${titles}` },
    { upgrades: "lock", title: "Lock in current quality", words: `Do not upgrade ${files}. Missing episodes still get downloaded`, button: `Lock ${titles}` },
    { upgrades: "skip", title: "Skip upgrades", words: "Do nothing. Upgrades may happen over time as Trackers receive new uploads", button: `Skip ${titles}` },
  ];
}

const within = (resolution: Resolution | null, asked: LevelResolution) =>
  asked === "any" || resolution === asked || (asked === "sd" && (resolution === "480p" || resolution === "576p"));

/** "480p and 720p" held, "1080p" asked for. Compressed is said only beside lossless at the same resolution. */
export function qualityWords(row: UnmetTitle): { yours: string; target: string } {
  const { target_resolution: resolution, target_compression: compression } = row;
  const held = (one: HeldQuality) =>
    [
      one.resolution ?? capitalized(UNKNOWN_FACT),
      one.pre_release ? (SOURCE_WORDS[one.pre_release] ?? one.pre_release) : one.compression === "lossless" ? "lossless" : compression === "lossless" && within(one.resolution, resolution) && "compressed",
    ]
      .filter(Boolean)
      .join(" ");
  const said = compression === "lossless" || (compression === "compressed" && row.qualities.some((one) => within(one.resolution, resolution) && one.compression === "lossless"));
  return {
    yours: new Intl.ListFormat("en-US").format([...new Set(row.qualities.map(held))]),
    target: said ? `${choiceWords(resolution)} ${compression}` : choiceWords(resolution),
  };
}
