// The Media paths step once they are saved: each one's scan, beside the import from Radarr and Sonarr.
import type { ComponentProps } from "react";
import type { OperationError } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Loading, Spinner, useAction, useLoad, useMediaPaths } from "../common";
import { Help } from "../help";
import { IMPORTABLE } from "../import-rows";
import { Progress, everyListed, importChanged } from "../import-screen";
import { imported, importWaits } from "../onboarding";
import { libraryWithout } from "../placement-rules";
import { ScanButton, refusalWords } from "../scan";
import { saveSettings } from "../settings-save";
import { allScanned, scanSucceeded } from "../setup-arr";
import { TableRow } from "../table-row";
import { SCANNED_LABEL, WARNING_KIND_LABEL } from "../words";
import { ImportRan, importRunChanged, loadImport } from "./ArrStep";
import { entriesOf } from "./MediaPathsStep";
import { RemovePath } from "./SettingsBlocks";
import { UnseenFolders } from "./UnseenFolders";

const COLUMNS: Columns = { name: "setup-scans", widths: [null, "150px", "190px", "170px", "240px", "72px"], narrow: [null, "80px", "160px", "120px", "110px", "52px"] };
const ALONE: Columns = { name: "setup-scans-alone", widths: [null, "150px", "170px", "240px", "72px"], narrow: [null, "80px", "120px", "180px", "52px"] };

/** `names`: the Media paths just saved, waited for until they are listed. `saved`: the Library item. `onImport`: imports again, while the page has the addresses and keys. */
export function ScansStep(props: { names: string[]; saved: unknown; onRemoved: (id: string) => void; onPlaced: ComponentProps<typeof UnseenFolders>["onPlaced"]; error?: OperationError; onImport?: () => Promise<void>; onNext: () => void; onBack: () => void }) {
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
  const { running, counts, compared, unseen } = run.value;
  const waiting = listed.value.rows.filter((row) => IMPORTABLE.includes(row.reason));
  const busy = running || again.pending;
  // Radarr's and Sonarr's keys are gone once the page is opened again; their import is not.
  const theirs = !!onImport || running || importWaits(run.value) || imported(run.value) || run.value.finished_at !== null;
  const item = (props.saved ?? {}) as Record<string, unknown>;
  const remove = async (id: string, defaults: Record<string, string>) => {
    await saveSettings({ config: [{ kind: "library", id: "library", item: libraryWithout(item, id, defaults), was: item }] });
    props.onRemoved(id);
  };
  const count = (n: number | undefined) => n?.toLocaleString("en-US");
  const error = props.error ?? run.value.error;
  return (
    <div className="paths-step">
      {running && (
        <div className="import-band">
          <Progress label="Importing" done={counts.done} total={Math.max(1, counts.films + counts.shows)} />
        </div>
      )}
      <ColumnTable columns={theirs ? COLUMNS : ALONE} className="stack import-table">
        <thead>
          <TableRow rowStyle="head">
            <th>Media path</th>
            <th className="num">Files</th>
            {theirs && <th className="num">In Radarr and Sonarr</th>}
            <Th tip="import.to_import" className="num">
              To import
            </Th>
            <th>State</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {paths.map((one) => {
            const found = waiting.filter((row) => row.media_path_id === one.media_path_id);
            const files = compared?.media_paths.find((row) => row.media_path_id === one.media_path_id)?.theirs;
            const done = scanSucceeded(one);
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
                  {done && count(one.last_scan?.files ?? one.held.files)}
                </td>
                {theirs && (
                  <td className="num" data-label="In Radarr and Sonarr">
                    {compared?.read && count(files ?? 0)}
                  </td>
                )}
                <td className="num" data-label="To import">
                  {done && count(found.length)}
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
                        <ScanButton mediaPath={one.media_path_id} />
                      </>
                    ) : done ? (
                      SCANNED_LABEL
                    ) : (
                      <span className="tone-info">Queued</span>
                    )}
                  </span>
                </td>
                <td className="row-actions">
                  <RemovePath
                    id={one.media_path_id}
                    named=""
                    others={entriesOf(item).filter((other) => other.id !== one.media_path_id)}
                    defaultOf={one.default_for}
                    status={one}
                    onRemove={(defaults) => remove(one.media_path_id, defaults)}
                  />
                </td>
              </TableRow>
            );
          })}
        </tbody>
      </ColumnTable>
      <UnseenFolders unseen={unseen} onPlaced={props.onPlaced} />
      {error && (
        <ErrorBox error={error}>{onImport && <ButtonSecondary onClick={() => void again.run(onImport)}>Import again</ButtonSecondary>}</ErrorBox>
      )}
      {again.error && <ErrorBox error={again.error} />}
      {!running && <ImportRan state={run.value} />}
      <p className="actions">
        <ButtonPrimary disabled={busy || importWaits(run.value) || !allScanned(paths, names)} onClick={props.onNext}>
          Next
        </ButtonPrimary>
        <ButtonSecondary disabled={busy || paths.some((one) => !scanSucceeded(one) && !one.refused)} onClick={props.onBack}>
          Change paths
        </ButtonSecondary>
      </p>
    </div>
  );
}
