// A Level's sizes as a picture: the range as a bar, the target as a tick, the tolerance around it. Read-only.
import { Help } from "./help";
import { MEASURES, sizesFor, trackOf, type LevelRange } from "./level-range";
import { ANY_SIZE, sizeLabel, sizeRange } from "./words";

/** A span of a track, in percent of its width. */
export const across = ({ from, to }: { from: number; to: number }) => ({ left: `${from}%`, width: `${to - from}%` });

/** The scale's numbers, for the head of a column of tracks. */
export function RangeScale() {
  return (
    <span className="range-scale" aria-hidden="true">
      {MEASURES.map(({ gb, at }) => (
        <span key={gb} className="type-tiny tone-info" style={{ left: `${at}%` }}>
          {gb}
        </span>
      ))}
    </span>
  );
}

export function RangeTrack({ range }: { range: LevelRange }) {
  const { bar, tolerance, tick } = trackOf(range);
  return (
    <span className="range-track" data-mark="track" role="img" aria-label={sizeRange(range.min, range.max, "/h")}>
      {MEASURES.map(({ gb, at }) => (
        <span key={gb} className="range-measure" data-mark="tick" style={{ left: `${at}%` }} />
      ))}
      <span className="range-bar" data-mark="range" style={across(bar)} />
      {tolerance && <span className="range-band" data-mark="band" style={across(tolerance)} />}
      {tick !== null && <span className="range-tick" data-mark="target" style={{ left: `${tick}%` }} />}
    </span>
  );
}

/** The size a Level aims for in a file `minutes` long; what it takes at all shows on hover. */
export function SizeFor({ range, minutes }: { range: LevelRange; minutes: number }) {
  const { min, aim, max } = sizesFor(range, minutes);
  const shown = aim === null ? ANY_SIZE : sizeLabel(aim);
  return <Help head={shown} about={shown} text={sizeRange(min, max)} />;
}
