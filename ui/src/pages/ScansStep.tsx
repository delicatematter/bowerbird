// The Media paths step once they are saved: each one's scan, beside the import from Radarr and Sonarr.
import { call, type OperationError } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Loading, Spinner, useAction, useLoad, useMediaPaths } from "../common";
import { Help } from "../help";
import { IMPORTABLE } from "../import-rows";
import { Progress, everyListed, importChanged } from "../import-screen";
import { refusalWords } from "../scan";
import { scanEnded } from "../setup-arr";
import { TableRow } from "../table-row";
import type { LibraryScanOutput } from "../types";
import { SCANNED_LABEL, WARNING_KIND_LABEL } from "../words";
import { ImportRan, importRunChanged, loadImport } from "./ArrStep";

const COLUMNS: Columns = { name: "setup-scans", widths: [null, "150px", "190px", "170px", "190px"] };
const ALONE: Columns = { name: "setup-scans-alone", widths: [null, "150px", "170px", "190px"] };

/** `names`: the Media paths whose scans Next waits for. `onImport`: there is a Radarr or Sonarr to import from again. */
export function ScansStep(props: { names: string[]; error?: OperationError; onImport?: () => Promise<void>; onNext: () => void; onBack: () => void }) {
  const { names, onImport } = props;
  const media = useMediaPaths();
  const run = useLoad("import_get", loadImport, (change) => importRunChanged(change) || importChanged(change));
  const listed = useLoad("library_unmatched:every", everyListed, importChanged);
  const again = useAction();
  if (media.status === "failed") return <ErrorBox error={media.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  if (media.status !== "ready" || run.status !== "ready" || listed.status !== "ready") return <Loading />;
  const paths = media.value.media_paths;
  const { running, counts, compared } = run.value;
  const waiting = listed.value.rows.filter((row) => IMPORTABLE.includes(row.reason));
  const ended = !running && !again.pending && names.every((name) => paths.some((one) => one.media_path_id === name && scanEnded(one)));
  const count = (n: number | undefined) => n?.toLocaleString("en-US");
  const error = props.error ?? run.value.error;
  return (
    <div className="paths-step">
      {onImport && running && (
        <div className="import-band">
          <Progress label="Importing" done={counts.done} total={Math.max(1, counts.films + counts.shows)} />
        </div>
      )}
      <ColumnTable columns={onImport ? COLUMNS : ALONE} className="stack import-table">
        <thead>
          <TableRow rowStyle="head">
            <th>Media path</th>
            <th className="num">Files</th>
            {onImport && <th className="num">In Radarr and Sonarr</th>}
            <Th tip="import.to_import" className="num">
              To import
            </Th>
            <th>State</th>
          </TableRow>
        </thead>
        <tbody>
          {paths.map((one) => {
            const found = waiting.filter((row) => row.media_path_id === one.media_path_id);
            const theirs = compared?.media_paths.find((row) => row.media_path_id === one.media_path_id)?.theirs;
            const done = scanEnded(one);
            return (
              <TableRow key={one.media_path_id} rowStyle="plain">
                <td>
                  <span>
                    {one.media_path_id}
                    <span className="cell-note">
                      <code>{one.path}</code>
                    </span>
                  </span>
                </td>
                <td className="num" data-label="Files">
                  {done && !one.refused && count(one.held.files + found.reduce((sum, row) => sum + (row.found?.files ?? 1), 0))}
                </td>
                {onImport && (
                  <td className="num" data-label="In Radarr and Sonarr">
                    {compared && count(theirs ?? 0)}
                  </td>
                )}
                <td className="num" data-label="To import">
                  {done && !one.refused && count(found.length)}
                </td>
                <td data-label="State">
                  <span className="import-state">
                    {one.scanning ? (
                      <>
                        <Spinner /> Scanning
                      </>
                    ) : one.refused ? (
                      <>
                        <span className="tone-error">
                          {WARNING_KIND_LABEL.scan_refused} <Help text={refusalWords(one.refused)} about={WARNING_KIND_LABEL.scan_refused} />
                        </span>
                        <ButtonSecondary disabled={again.pending} label={`Scan ${one.media_path_id}`} onClick={() => void again.run(() => call<LibraryScanOutput>("library_scan", { media_path_id: one.media_path_id }))}>
                          Scan
                        </ButtonSecondary>
                      </>
                    ) : done ? (
                      SCANNED_LABEL
                    ) : (
                      <span className="tone-info">Queued</span>
                    )}
                  </span>
                </td>
              </TableRow>
            );
          })}
        </tbody>
      </ColumnTable>
      {error && (
        <ErrorBox error={error}>{onImport && <ButtonSecondary onClick={() => void again.run(onImport)}>Import again</ButtonSecondary>}</ErrorBox>
      )}
      {again.error && <ErrorBox error={again.error} />}
      {onImport && !running && <ImportRan state={run.value} />}
      <p className="actions">
        <ButtonPrimary disabled={!ended} onClick={props.onNext}>
          Next
        </ButtonPrimary>
        <ButtonSecondary disabled={!ended} onClick={props.onBack}>
          Change paths
        </ButtonSecondary>
      </p>
    </div>
  );
}
