// Every list of Releases to choose from: chosen, recommended and ruled out read by the row's look, no column. What is
// held stands first, a line under the heads.
import { Fragment, type ReactNode } from "react";
import { ReleaseName } from "./common";
import { TableRow } from "./table-row";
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
  /** The file held. */
  held: boolean;
  /** Picked in this list, which reads as every selected row does. */
  picked?: boolean;
  recommended: boolean;
  out: boolean;
  /** Ruled out for too few seeders: the count is red beside its reason. */
  fewSeeders: boolean;
  /** Why it is ruled out, drawn as a red tag. */
  reason?: ReactNode;
  action?: ReactNode;
  onToggle?: () => void;
  open?: boolean;
  /** Under the row while `open`. */
  expansion?: ReactNode;
};

/** A list without scores: the engine's served order, the ruled out after. One with scores comes sorted by them. */
const ordered = (rows: ReleaseRowView[]) => [...rows.filter((row) => !row.out), ...rows.filter((row) => row.out)];

/** `picks`: a click on a row picks it. */
export function ReleaseTable(props: { rows: ReleaseRowView[]; quality: boolean; score: boolean; action?: string; label?: string; picks?: boolean; /** On a phone each row is a card of labeled lines. */ stack?: boolean }) {
  const { rows, quality, score, action, picks, stack } = props;
  const held = rows.filter((row) => row.held);
  const others = rows.filter((row) => !row.held);
  const columns = 4 + Number(quality) + Number(score) + Number(action !== undefined);
  return (
    <table className={stack ? "release-table stack" : "release-table"} aria-label={props.label}>
      <thead>
        <TableRow rowStyle="head">
          <th>Release</th>
          <th>Tracker</th>
          <th className="num">Size</th>
          <th className="num">Seeders</th>
          {quality && <th>Quality</th>}
          {score && <th className="num">Score</th>}
          {action !== undefined && <th aria-label={action} />}
        </TableRow>
      </thead>
      {[held, score ? others : ordered(others)].map(
        (body, at) =>
          body.length > 0 && (
            <tbody key={at}>
              {body.map((row) => (
                <Fragment key={row.name}>
                  <Row row={row} quality={quality} score={score} action={action !== undefined} picks={picks} />
                  {row.open && row.expansion && (
                    <TableRow rowStyle="more">
                      <td colSpan={columns}>{row.expansion}</td>
                    </TableRow>
                  )}
                </Fragment>
              ))}
            </tbody>
          ),
      )}
    </table>
  );
}

function Row({ row, quality, score, action, picks }: { row: ReleaseRowView; quality: boolean; score: boolean; action: boolean; picks?: boolean }) {
  const look = row.held ? "held" : row.picked ? "current" : row.recommended ? "recommended" : row.out ? "off" : "plain";
  const reason = row.out && row.reason ? <span className="tag release-tag tone-bad">{row.reason}</span> : null;
  // One run of text: a name that wraps starts beside its word, inside the button too.
  const named = (
    <>
      {row.state && <strong className="release-state">{row.state}</strong>}
      <ReleaseName name={row.name} />
    </>
  );
  return (
    <TableRow rowStyle={look} aria-selected={row.picked || undefined} data-release={row.name} opens={row.onToggle}>
      <td className="rel" title={row.name}>
        {row.onToggle ? (
          <button
            type="button"
            className="release-table-name"
            aria-expanded={row.expansion ? !!row.open : undefined}
            aria-pressed={picks ? !!row.picked : undefined}
            onClick={row.onToggle}
          >
            {named}
          </button>
        ) : (
          named
        )}
        {!quality && reason}
      </td>
      <td data-label="Tracker">{row.tracker}</td>
      <td className="num" data-label="Size">{row.sizeText}</td>
      <td className={`num${row.out && row.fewSeeders ? " tone-bad" : ""}`} data-label="Seeders">{row.seeders ?? ""}</td>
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
        <td className="num release-score" data-label="Score">
          {row.scoreWas !== undefined && row.scoreWas !== row.score && <span className="muted">{row.scoreWas} → </span>}
          {row.score}
        </td>
      )}
      {action && <td className="release-table-action">{row.action}</td>}
    </TableRow>
  );
}
