// Setup's import waits while Radarr or Sonarr name a folder none of whose files are found: a person says where it is here.
import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { Checkbox } from "../checkbox";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Spinner, toOperationError, useAction } from "../common";
import { FieldError } from "../fields";
import { BrowseFolder } from "../folder-pick";
import { FormHold, SubmitButton } from "../form-hold";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { answerRefused, unseenAnswers, unseenDrafts, unseenKey, unseenTyped, type UnseenTyped } from "../setup-arr";
import { TableRow } from "../table-row";
import type { FolderLooked, ImportFolderCheckOutput, ImportRescanOutput, UnseenFolder } from "../types";
import { FOLDERS_TO_CONFIRM, countOf, shownError } from "../words";
import { ARR_SOURCES } from "./ImportStep";

const COLUMNS: Columns = { name: "setup-unseen", widths: ["32%", null, "200px", "170px"], narrow: ["24%", null, "130px", "130px"] };

/** How long typing rests before a folder is checked and kept. */
const PAUSE = 400;

/** What each typed folder holds of its row's files, once typing rests; none while it is asked. */
function useLooked(unseen: UnseenFolder[], typed: UnseenTyped): (one: UnseenFolder, path: string) => FolderLooked | undefined {
  const [looked, setLooked] = useState<Record<string, FolderLooked>>({});
  const asked = useRef(new Set<string>());
  const at = (one: UnseenFolder, path: string) => `${unseenKey(one)}\n${path}`;
  const known = (one: UnseenFolder, path: string) => (one.suggested?.path === path ? one.suggested : looked[at(one, path)]);
  const waits = unseen.flatMap((one) => {
    const path = typed[unseenKey(one)]?.path?.trim();
    return path && !known(one, path) ? [{ one, path }] : [];
  });
  useEffect(() => {
    const timer = setTimeout(
      () =>
        waits.forEach(({ one, path }) => {
          const key = at(one, path);
          if (asked.current.has(key)) return;
          asked.current.add(key);
          const { source, folder } = one;
          const failed = (error: unknown): FolderLooked => ({ path, files_found: 0, files_differ: 0, refused: shownError(toOperationError(error).message) });
          void call<ImportFolderCheckOutput>("import_folder_check", { source, folder, path })
            .catch(failed)
            .then((answer) => {
              asked.current.delete(key);
              setLooked((was) => ({ ...was, [key]: answer }));
            });
        }),
      PAUSE,
    );
    return () => clearTimeout(timer);
  }, [waits.map(({ one, path }) => at(one, path)).join("\n\n")]);
  return known;
}

/** `onPlaced`: the folders a person just said are the same, each with its folder here. */
export function UnseenFolders({ unseen, onPlaced }: { unseen: UnseenFolder[]; onPlaced: (placed: { source: UnseenFolder["source"]; folder: string; path: string }[]) => void }) {
  const [here, setTyped] = useState<UnseenTyped>({});
  const typed = unseenTyped(unseen, here);
  const rescan = useAction();
  // The row the last Rescan refused. While it is asked again, or once any row was edited, as that may be the one to change,
  // the refusal keeps only its room.
  const [refused, setRefused] = useState<ReturnType<typeof answerRefused>>();
  const [edited, setEdited] = useState(false);
  const looked = useLooked(unseen, typed);
  // Kept as typed, so a reload or a restart brings it back. One that fails is kept with the next change or read.
  const drafts = unseenDrafts(unseen, here);
  useEffect(() => {
    if (drafts.length === 0) return;
    const timer = setTimeout(() => void call<ImportRescanOutput>("import_rescan", { folders: drafts, draft: true }).catch(() => undefined), PAUSE);
    return () => clearTimeout(timer);
  }, [JSON.stringify(drafts), unseen]);
  if (unseen.length === 0) return null;
  const pathOf = (one: UnseenFolder) => typed[unseenKey(one)]?.path ?? one.suggested?.path ?? "";
  const change = (one: UnseenFolder, to: UnseenTyped[string]) => {
    setEdited(true);
    setTyped({ ...here, [unseenKey(one)]: { ...here[unseenKey(one)], ...to } });
  };
  const checking = unseen.some((one) => !typed[unseenKey(one)]?.out && pathOf(one).trim() !== "" && !looked(one, pathOf(one).trim()));
  const again = () => {
    const folders = unseenAnswers(unseen, typed);
    setEdited(false);
    void rescan.run(
      () =>
        call<ImportRescanOutput>("import_rescan", { folders }).catch((error: unknown) => {
          setRefused(answerRefused(toOperationError(error).message, folders));
          throw error;
        }),
      () => {
        setRefused(undefined);
        onPlaced(folders.flatMap(({ path, ...folder }) => (path ? [{ ...folder, path }] : [])));
      },
    );
  };
  return (
    <FormHold>
      <section aria-label={FOLDERS_TO_CONFIRM}>
        <ListHead
          title={
            <>
              {FOLDERS_TO_CONFIRM} <Help tip="setup.unseen" about={FOLDERS_TO_CONFIRM} />
            </>
          }
        />
        <ColumnTable columns={COLUMNS} className="stack import-table">
          <thead>
            <TableRow rowStyle="head">
              <th>In Radarr and Sonarr</th>
              <Th tip="library.media_paths.path">Folder</Th>
              <th>Files found</th>
              <Th tip="import.leave_out">Leave files out</Th>
            </TableRow>
          </thead>
          <tbody>
            {unseen.map((one) => {
              const out = typed[unseenKey(one)]?.out ?? false;
              const path = pathOf(one);
              const found = path.trim() === "" ? undefined : looked(one, path.trim());
              const held = out || ((edited || rescan.pending) && !found?.refused);
              const why = found?.refused ?? (refused?.key === unseenKey(one) ? refused.why : undefined);
              return (
                <TableRow key={unseenKey(one)} rowStyle={out || path !== (one.suggested?.path ?? "") ? "changed" : "plain"}>
                  <td>
                    <span>
                      <code>{one.folder}</code>
                      <span className="cell-note">{ARR_SOURCES.find(({ source }) => source === one.source)?.name}</span>
                    </span>
                  </td>
                  <td data-label="Folder">
                    <span className="folder-field">
                      <input type="text" className="text-long" aria-label={`Folder for ${one.folder}`} spellCheck={false} disabled={out} value={path} onChange={(event) => change(one, { path: event.target.value })} />
                      <BrowseFolder folder={path.trim()} label={`Folder for ${one.folder}`} disabled={out} onPick={(picked) => change(one, { path: picked })} />
                    </span>
                    {why && (
                      <FieldError aside={held} held={held}>
                        {why}
                      </FieldError>
                    )}
                  </td>
                  <td data-label="Files found">
                    {path.trim() !== "" && !found ? (
                      <Spinner />
                    ) : (
                      <span>
                        {(found?.files_found ?? 0).toLocaleString("en-US")} of {one.files.toLocaleString("en-US")}
                        {found !== undefined && found.files_differ > 0 && <span className="cell-note">{countOf(found.files_differ, "file")} of another size</span>}
                      </span>
                    )}
                  </td>
                  <td data-label="Leave files out">
                    <Checkbox type="inside-table-row" on={out} label={`Leave out files in ${one.folder}`} onChange={(on) => change(one, { out: on })} />
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </ColumnTable>
        {rescan.error && !refused && <ErrorBox error={rescan.error} />}
        <p className="actions">
          <SubmitButton disabled={rescan.pending || checking} onClick={again}>
            Rescan
          </SubmitButton>
        </p>
      </section>
    </FormHold>
  );
}
