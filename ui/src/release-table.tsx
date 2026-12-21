// Every list of Releases to choose from (#3033): held, recommended and ruled out read by the row's look, no column.
import { Fragment, type ReactNode } from "react";
import { ReleaseName } from "./common";
import { signed } from "./tuner";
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
  /** Held, or picked in this list. */
  selected: boolean;
  recommended: boolean;
  out: boolean;
  /** Ruled out for too few seeders: the count is red and no reason tag is drawn. */
  fewSeeders: boolean;
  /** A reason with no number, drawn as a red tag. */
  reason?: ReactNode;
  /** Under the row, outside its look: what it is compared against. */
  extra?: ReactNode;
  action?: ReactNode;
  onToggle?: () => void;
  open?: boolean;
  /** Under the row while `open`. */
  expansion?: ReactNode;
};

/** In the engine's served order, the ruled out after: Level and the language check rank before the score number. */
const ordered = (rows: ReleaseRowView[]) => [...rows.filter((row) => !row.out), ...rows.filter((row) => row.out)];

export function ReleaseTable(props: { rows: ReleaseRowView[]; quality: boolean; score: boolean; action?: string; label?: string }) {
  const { rows, quality, score, action } = props;
  const columns = 4 + Number(quality) + Number(score) + Number(action !== undefined);
  return (
    <table className="list release-table" aria-label={props.label}>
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
        {ordered(rows).map((row) => (
          <Fragment key={row.name}>
            <Row row={row} quality={quality} score={score} action={action !== undefined} />
            {row.extra && (
              <tr className="release-table-more">
                <td colSpan={columns}>{row.extra}</td>
              </tr>
            )}
            {row.open && row.expansion && (
              <tr className="release-table-more">
                <td colSpan={columns}>{row.expansion}</td>
              </tr>
            )}
          </Fragment>
        ))}
      </tbody>
    </table>
  );
}

function Row({ row, quality, score, action }: { row: ReleaseRowView; quality: boolean; score: boolean; action: boolean }) {
  const look = row.selected ? "selected" : row.recommended ? "recommended" : row.out ? "out" : undefined;
  const reason = row.out && row.reason ? <span className="tag release-tag why">{row.reason}</span> : null;
  return (
    <tr className={look} data-release={row.name} onClick={row.onToggle}>
      <td className="rel" title={row.name}>
        {row.onToggle ? (
          <button
            type="button"
            className="release-table-name"
            aria-expanded={!!row.open}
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
      <td className={`num${row.out && row.fewSeeders ? " why" : ""}`}>{row.seeders ?? ""}</td>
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
      {score && <td className="num">{row.score === undefined ? "" : signed(row.score)}</td>}
      {action && <td className="release-table-action">{row.action}</td>}
    </tr>
  );
}
