// A Release held against a file, everywhere one is shown: its line, and opened, the table.
// A video refused after download, held against the file it would replace, in the same table.
import type { ReactNode } from "react";
import { bySeason, shownFacts } from "./comparison-season.ts";
import { TableRow } from "./table-row";
import type { Comparison, Fact, Facts, FileComparison, FileFact } from "./types";
import {
  BOWERBIRD,
  COMPARISON_COLUMN_LABEL,
  comparisonWords,
  decidedFact,
  differenceCell,
  FACT_LABEL,
  FACTS,
  FILE_FACT_LABEL,
  FILE_FACTS,
  factCell,
  fileFactLines,
  litFact,
  overMaxLabel,
  capitalized,
  reasonWords,
  rivalWords,
  targetLabel,
  type Rival,
} from "./words";

/** Each comparison's reason line over its table, open: a show's one per season, only the facts that differ. */
export function Comparisons({ compared }: { compared: Comparison[] }) {
  if (compared.length === 0) return null;
  return (
    <div className="comparisons">
      {bySeason(compared).map((comparison, index) => {
        const facts = shownFacts(comparison);
        const differences = facts.map((fact) => differenceCell(fact, comparison));
        const differ = differences.some((difference) => difference != null);
        const columns: string[] = [COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.new];
        return (
          <Compared key={index} line={comparisonWords(comparison)}>
            <FactTable
              columns={differ ? [...columns, COMPARISON_COLUMN_LABEL.difference] : columns}
              rows={facts.map((fact, at) => {
                const target = fact === "size" ? sharedTarget(comparison.held, comparison.release) : undefined;
                const cells = [comparison.held, comparison.release].map((side, n) => <Cell key={n} fact={fact} side={side} target={!target} />);
                return {
                  label: FACT_LABEL[fact],
                  note: target,
                  cells: differ
                    ? [
                        ...cells,
                        <td key="difference" className={wholeOf(fact)}>{differences[at]}</td>,
                      ]
                    : cells,
                  decided: litFact(comparison) === fact,
                };
              })}
            />
          </Compared>
        );
      })}
    </div>
  );
}

/** A choice beside the release Sonarr or Radarr took: what set it above that one, over the facts that differ. */
export function ChosenOver({ facts, theirs }: { facts: Facts; theirs: Rival }) {
  const decided = decidedFact(theirs.decided);
  const target = sharedTarget(theirs.facts, facts);
  return (
    <Compared line={rivalWords(facts, theirs)}>
      <FactTable
        columns={[theirs.name, BOWERBIRD]}
        rows={shownFacts({ decided, held: theirs.facts, release: facts }).map((fact) => ({
          label: FACT_LABEL[fact],
          note: fact === "size" ? target : undefined,
          cells: [theirs.facts, facts].map((side, at) => <Cell key={at} fact={fact} side={side} target={!target} />),
          decided: decided === fact,
        }))}
      />
    </Compared>
  );
}

/** A refusal's `line`; opened, the held file against the downloaded video, the deciding row marked. Nothing held: the video alone. */
export function FileCompared({ compared, line }: { compared: FileComparison; line: string }) {
  const { held } = compared;
  const sides = held ? [held, compared.new] : [compared.new];
  const lines = (fact: (typeof FILE_FACTS)[number], side: (typeof sides)[number]) => fileFactLines(fact, side).join("\n");
  // Beside a held file, only what differs and what decided; the video alone shows every fact.
  const facts = FILE_FACTS.filter((fact) => !held || fact === compared.decided || lines(fact, held) !== lines(fact, compared.new));
  return (
    <Compared line={capitalized(reasonWords(line))}>
      <FactTable
        columns={held ? [COMPARISON_COLUMN_LABEL.held, COMPARISON_COLUMN_LABEL.new] : [COMPARISON_COLUMN_LABEL.new]}
        rows={facts.map((fact) => ({
          label: FILE_FACT_LABEL[fact],
          cells: sides.map((side, at) => (
            <td key={at} className={wholeOf(fact)}>
              {fileFactLines(fact, side).map((line, n) => (
                <div key={n}>{line}</div>
              ))}
            </td>
          )),
          decided: compared.decided === fact,
        }))}
      />
    </Compared>
  );
}

/** A reason's line over its table, open until closed. */
function Compared({ line, children }: { line: string; children: ReactNode }) {
  return (
    <details className="comparison" open>
      <summary>{line}</summary>
      {children}
    </details>
  );
}

/** "Blu-ray" and "2 GB/h" stay on one line where a phone squeezes the columns. */
const wholeOf = (fact: Fact | FileFact) => (fact === "source" || fact === "size" ? "nowrap" : undefined);

/** One target line for both sides when they share it. */
function sharedTarget(held: Facts, release: Facts): string | undefined {
  const [a, b] = [held.target && targetLabel(held.target), release.target && targetLabel(release.target)];
  return a && a === b ? a : undefined;
}

/** `note`: a line under the label that holds for every side. */
type Row = { label: string; note?: string; cells: ReactNode[]; decided?: boolean };

/** The one held-against table (docs/components.md): a row per fact, a column per side, the deciding row lit. */
export function FactTable({ columns, rows }: { columns: string[]; rows: Row[] }) {
  return (
    <div className="table-scroll">
      <table className="comparison-table">
        {columns.length > 0 && (
          <thead>
            <TableRow rowStyle="head">
              <th />
              {columns.map((column) => (
                <th key={column}>{column}</th>
              ))}
            </TableRow>
          </thead>
        )}
        <tbody>
          {rows.map((row) => (
            <TableRow rowStyle={row.decided ? "decided" : "plain"} key={row.label}>
              <th scope="row">
                {row.label}
                {row.note && <div className="muted comparison-target">{row.note}</div>}
              </th>
              {row.cells}
            </TableRow>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** One side's fact; a size with its own Level's target under it, unless the row says it once, and the max it is over. */
function Cell({ fact, side, target = true }: { fact: Fact; side: Facts; target?: boolean }) {
  return (
    <td className={wholeOf(fact)}>
      {factCell(fact, side)}
      {target && fact === "size" && side.target && <div className="muted comparison-target">{targetLabel(side.target)}</div>}
      {fact === "size" && side.over_max && <div className="muted comparison-target">{overMaxLabel(side.over_max)}</div>}
    </td>
  );
}

/** What is held, where nothing was chosen to hold against it: the held column alone. */
export function HeldFacts({ held }: { held: Facts }) {
  return (
    <Compared line={`${COMPARISON_COLUMN_LABEL.held}: ${factCell("level", held)}`}>
      <FactTable
        columns={[]}
        rows={FACTS.filter((fact) => fact !== "tracker").map((fact) => ({
          label: FACT_LABEL[fact],
          cells: [<Cell key={fact} fact={fact} side={held} />],
        }))}
      />
    </Compared>
  );
}
