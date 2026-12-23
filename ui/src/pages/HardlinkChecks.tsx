// The Download client step's check: whether a file the client finished can be hard linked into each Media path.
import { useRef, useState } from "react";
import { call } from "../api";
import { ButtonSecondary, type Asked } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, Loading, toOperationError } from "../common";
import { type Check, HardlinkWord } from "../folder-check";
import { hardlinkReason, hardlinkRefusals, hardlinksSettled } from "../hardlink-check";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { TableRow } from "../table-row";
import { shownError } from "../words";
import type { MediaPathCheckOutput, MediaPathListOutput, OperationError } from "../types";

const COLUMNS: Columns = { name: "setup-hardlinks", widths: ["28%", null, "200px"] };

type Listed = { id: string; path: string };
export type Hardlinks = { listed: Listed[]; checks: Record<string, Check> };

/**
 * `run` asks for every Media path and answers what it found; only the newest run shows, and the last answers stay drawn
 * meanwhile. `running` leaves out Check again, whose button shows its own.
 */
export function useHardlinks() {
  const [found, setFound] = useState<Hardlinks>();
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<OperationError>();
  const [asked, setAsked] = useState(false);
  const latest = useRef(0);
  const run = async (again = false): Promise<Hardlinks> => {
    const mine = ++latest.current;
    setAsked(true);
    setRunning(!again);
    try {
      const { media_paths } = await call<MediaPathListOutput>("media_path_list");
      const listed = media_paths.map(({ media_path_id, path }) => ({ id: media_path_id, path }));
      const checks = await Promise.all(
        listed.map(({ id, path }) =>
          call<MediaPathCheckOutput>("media_path_check", { path, media_path_id: id, hardlink: true }).catch(
            (error: unknown): Check => ({ folder: false, failed: true, error: shownError(toOperationError(error).message) }),
          ),
        ),
      );
      const answer = { listed, checks: Object.fromEntries(listed.map(({ id }, at) => [id, checks[at] as Check])) };
      if (mine === latest.current) {
        setFound(answer);
        setError(undefined);
      }
      return answer;
    } catch (failed) {
      if (mine === latest.current) setError(toOperationError(failed));
      throw failed;
    } finally {
      if (mine === latest.current) setRunning(false);
    }
  };
  return { found, error, asked, running, run };
}

export function HardlinkChecks({ hardlinks, edited }: { hardlinks: ReturnType<typeof useHardlinks>; edited: boolean }) {
  const { found, error, running, run } = hardlinks;
  const settled = !error && (!found || hardlinksSettled(found.checks));
  const again = (): Promise<Asked> =>
    run(true).then(
      ({ checks }) => (hardlinksSettled(checks) ? { ok: true } : { ok: false, reason: hardlinkReason(checks) }),
      (error: unknown) => ({ ok: false, reason: shownError(toOperationError(error).message) }),
    );
  const refusals = found ? hardlinkRefusals(found.checks) : [];
  const head = (
    <>
      Hardlinks <Help tip="storage.hardlinks" about="Hardlinks" />
    </>
  );
  return (
    <>
      <ListHead
        title={head}
        add={
          <ButtonSecondary disabled={running || edited || settled} ask={again}>
            Check again
          </ButtonSecondary>
        }
      />
      {found && (
        <ColumnTable columns={COLUMNS} className="stack import-table">
          <thead>
            <TableRow rowStyle="head">
              <th>Media path</th>
              <th>Folder</th>
              <th>State</th>
            </TableRow>
          </thead>
          <tbody>
            {found.listed.map(({ id, path }) => (
              <TableRow rowStyle="plain" key={id}>
                <td className="row-name">{id}</td>
                <td data-label="Folder">
                  <code>{path}</code>
                </td>
                <td data-label="State">
                  <span>
                    <HardlinkWord folder={path} check={found.checks[id]} />
                  </span>
                </td>
              </TableRow>
            ))}
          </tbody>
        </ColumnTable>
      )}
      {running && <Loading />}
      {error && !running && <ErrorBox error={error} />}
      {refusals.length > 0 && !running && (
        <ErrorBox>
          {refusals.map((fix) => (
            <p key={fix}>{fix}</p>
          ))}
        </ErrorBox>
      )}
    </>
  );
}
