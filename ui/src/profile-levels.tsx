// A Profile's Levels as plain values; editing is the Tuner's.
import { TableRow } from "./table-row";
import type { LevelSummary } from "./types";
import { choiceWords, perHour, PREFER_HDR_WORD, rateLabel, sizeLabel } from "./words";

/** "prefer HDR" after the resolution. */
// A no-break space: a long name wraps before "prefer".
const PREFER_HDR = (PREFER_HDR_WORD.charAt(0).toLowerCase() + PREFER_HDR_WORD.slice(1)).replace(" ", "\u00a0");

/** A size per hour as shown: a Rate, or for a film's running time the size it comes to (ui-library.md). */
const sizeOf = (minutes?: number | null) => (bytesPerHour: number | null) => {
  if (bytesPerHour == null || bytesPerHour <= 0) return "None";
  return minutes ? sizeLabel((bytesPerHour * minutes) / 60) : rateLabel(bytesPerHour);
};

/** A Level's name: its resolution, "remux" when it takes only those, and "prefer HDR". */
export const levelLabel = (level: LevelSummary) => `${choiceWords(level.resolution)}${level.remux_only ? " remux only" : ""}${level.prefer_hdr ? `, ${PREFER_HDR}` : ""}`;

/** A Profile's Levels, best first, in force: `two_hours` has the defaults filled in. */
export function ProfileLevels({ levels, minutes }: { levels: LevelSummary[]; minutes?: number | null }) {
  const shown = sizeOf(minutes);
  return (
    <table className="profile-levels">
      <thead>
        <TableRow rowStyle="head">
          <th>Level</th>
          <th className="num">Smallest</th>
          <th className="num">Target</th>
          <th className="num">Largest</th>
        </TableRow>
      </thead>
      <tbody>
        {levels.map((level, index) => (
          <TableRow rowStyle="plain" key={index}>
            <td>{levelLabel(level)}</td>
            <td className="num">{shown(perHour(level.two_hours.min))}</td>
            <td className="num">{shown(perHour(level.two_hours.target))}</td>
            <td className="num">{shown(perHour(level.two_hours.max))}</td>
          </TableRow>
        ))}
      </tbody>
    </table>
  );
}

/** "1080p, 3 GB/h": what a Level aims for. `size`: that for one Title. */
export function levelBrief(level: LevelSummary | undefined, size?: string): string | undefined {
  if (!level) return undefined;
  const target = perHour(level.two_hours.target);
  const aim = size ?? (target === null ? undefined : rateLabel(target));
  return aim ? `${level.resolution ?? levelLabel(level)}, ${aim}` : levelLabel(level);
}
