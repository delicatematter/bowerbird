// Every list of Releases to choose from (#3033): held, recommended and ruled out read by the row's look, no column.
import { Fragment, type ReactNode } from "react";
import { ReleaseName } from "./common";
import type { Quality } from "./types";
import { qualityTags } from "./words";

export type ReleaseRowView = {
  name: string;
  tracker: ReactNode;
  /** Written by words.ts's size helpers. */
  sizeText: ReactNode;
  seeders: number | null;
  /** Null where the list serves none: the list then has no Quality column. */
  quality?: Quality | null;
  score?: number;
  /** The saved settings' score, while others are tried. */
  scoreWas?: number;
  /** What the row is, in a word, before its name. */
  state?: string;
  /** Held, or picked in this list. */
  selected: boolean;
  recommended: boolean;
  out: boolean;
  /** Ruled out for too few seeders: the count is red beside its reason. */
  fewSeeders: boolean;
  /** Why it is ruled out, drawn as a red tag. */
  reason?: ReactNode;
  /** Under the row, outside its look: what it is compared against. */
  extra?: ReactNode;
  action?: ReactNode;
  onToggle?: () => void;
  open?: boolean;
  /** Under the row while `open`. */
  expansion?: ReactNode;
};

/** A list without scores: the engine's served order, the ruled out after. One with scores comes sorted by them. */
const ordered = (rows: ReleaseRowView[]) => [...rows.filter((row) => !row.out), ...rows.filter((row) => row.out)];

/** `picks`: a click on a row picks it, where it else opens what is under it. */
export function ReleaseTable(props: { rows: ReleaseRowView[]; quality: boolean; score: boolean; action?: string; label?: string; picks?: boolean }) {
  const { rows, quality, score, action, picks } = props;
  const columns = 4 + Number(quality) + Number(score) + Number(action !== undefined);
  return (
    <table className="release-table" aria-label={props.label}>
      <thead>
        <tr>
          <th>Release</th>
          <th>Tracker</th>
          <th className="num">Size</th>
          <th className="num">Seeders</th>
          {quality && <th>Quality</th>}
          {score && <th className="num">Score</th>}
          {action !== undefined && <th aria-label={action} />}
        </tr>
      </thead>
      <tbody>
        {(score ? rows : ordered(rows)).map((row) => (
          <Fragment key={row.name}>
            <Row row={row} quality={quality} score={score} action={action !== undefined} picks={picks} />
            {row.extra && (
              <tr className="more">
                <td colSpan={columns}>{row.extra}</td>
              </tr>
            )}
            {row.open && row.expansion && (
              <tr className="more">
                <td colSpan={columns}>{row.expansion}</td>
              </tr>
            )}
          </Fragment>
        ))}
      </tbody>
    </table>
  );
}

function Row({ row, quality, score, action, picks }: { row: ReleaseRowView; quality: boolean; score: boolean; action: boolean; picks?: boolean }) {
  const look = row.selected ? "selected" : row.recommended ? "recommended" : row.out ? "off" : undefined;
  const reason = row.out && row.reason ? <span className="tag release-tag tone-bad">{row.reason}</span> : null;
  return (
    <tr className={look} data-release={row.name} onClick={row.onToggle}>
      <td className="rel" title={row.name}>
        {row.state && <strong className="release-state">{row.state}</strong>}
        {row.onToggle ? (
          <button
            type="button"
            className="release-table-name"
            aria-expanded={picks ? undefined : !!row.open}
            aria-pressed={picks ? row.selected : undefined}
            onClick={(event) => {
              event.stopPropagation();
              row.onToggle?.();
            }}
          >
            <ReleaseName name={row.name} />
          </button>
        ) : (
          <ReleaseName name={row.name} />
        )}
        {!quality && reason}
      </td>
      <td>{row.tracker}</td>
      <td className="num">{row.sizeText}</td>
      <td className={`num${row.out && row.fewSeeders ? " tone-bad" : ""}`}>{row.seeders ?? ""}</td>
      {quality && (
        <td>
          {row.quality && (
            <span className="release-tags">
              {qualityTags(row.quality).map((tag) => (
                <span key={tag} className="tag release-tag">
                  {tag}
                </span>
              ))}
            </span>
          )}
          {reason}
        </td>
      )}
      {score && (
        <td className="num release-score">
          {row.scoreWas !== undefined && row.scoreWas !== row.score && <span className="muted">{row.scoreWas} → </span>}
          {row.score}
        </td>
      )}
      {action && <td className="release-table-action">{row.action}</td>}
    </tr>
  );
}
