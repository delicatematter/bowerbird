// Setup's import waits while Radarr or Sonarr name a folder none of whose files are found: a person says where it is here.
import { useEffect, useRef, useState, type RefObject } from "react";
import { call } from "../api";
import { Checkbox } from "../checkbox";
import { CheckedMark } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, toOperationError, useAction } from "../common";
import { FieldError, RequiredMark } from "../fields";
import { lookedAsked } from "../folder-mark";
import { BrowseFolder } from "../folder-pick";
import { useRefusal } from "../form-hold";
import { Help } from "../help";
import { ListHead } from "../page-head";
import { answerRefused, unseenAnswered, unseenAnswers, unseenDrafts, unseenKey, unseenTyped, type UnseenTyped } from "../setup-arr";
import { TableRow } from "../table-row";
import type { FolderLooked, ImportFolderCheckOutput, ImportRescanOutput, UnseenFolder } from "../types";
import { FOLDERS_TO_CONFIRM, REQUIRED, countOf, shownError } from "../words";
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

/**
 * `answer` is set to what Next does here: sends each folder and has the disk looked at again, true once none was
 * refused. `onChecking` says while a typed folder is looked at. `onPlaced`: the folders a person just said are the
 * same, each with its folder here.
 */
export function UnseenFolders(props: {
  unseen: UnseenFolder[];
  answer: RefObject<() => Promise<boolean>>;
  onChecking: (now: boolean) => void;
  onPlaced: (placed: { source: UnseenFolder["source"]; folder: string; path: string }[]) => void;
}) {
  const { unseen, onPlaced } = props;
  const [here, setTyped] = useState<UnseenTyped>({});
  const typed = unseenTyped(unseen, here);
  const rescan = useAction();
  // The row the last answer refused. While it is asked again, or once any row was edited, as that may be the one to change,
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
  const pathOf = (one: UnseenFolder) => typed[unseenKey(one)]?.path ?? one.suggested?.path ?? "";
  const change = (one: UnseenFolder, to: UnseenTyped[string]) => {
    setEdited(true);
    setTyped({ ...here, [unseenKey(one)]: { ...here[unseenKey(one)], ...to } });
  };
  const checking = unseen.some((one) => !typed[unseenKey(one)]?.out && pathOf(one).trim() !== "" && !looked(one, pathOf(one).trim()));
  useEffect(() => props.onChecking(checking), [checking]);
  props.answer.current = () => {
    const folders = unseenAnswers(unseen, typed);
    setEdited(false);
    return rescan.run(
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
  if (unseen.length === 0) return null;
  return (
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
            <th>
              Folder
              <RequiredMark when /> <Help tip="library.media_paths.path" about="Folder" />
            </th>
            <th>Files found</th>
            <Th tip="import.leave_out">Leave files out</Th>
          </TableRow>
        </thead>
        <tbody>
          {unseen.map((one) => {
            const path = pathOf(one);
            return (
              <UnseenRow
                key={unseenKey(one)}
                one={one}
                path={path}
                out={typed[unseenKey(one)]?.out ?? false}
                found={path.trim() === "" ? undefined : looked(one, path.trim())}
                missing={!unseenAnswered(one, typed)}
                refused={refused?.key === unseenKey(one) ? refused.why : undefined}
                settling={edited || rescan.pending}
                onChange={(to) => change(one, to)}
              />
            );
          })}
        </tbody>
      </ColumnTable>
      {rescan.error && !refused && <ErrorBox error={rescan.error} />}
    </section>
  );
}

function UnseenRow(props: {
  one: UnseenFolder;
  path: string;
  out: boolean;
  /** What the folder holds of the row's files, once looked at. */
  found?: FolderLooked;
  /** No answer yet: neither a folder nor the tick. */
  missing: boolean;
  /** Why the last answer was refused. */
  refused?: string;
  /** The last refusal may no longer stand. */
  settling: boolean;
  onChange: (to: UnseenTyped[string]) => void;
}) {
  const { one, path, out, found, onChange } = props;
  const [required, leave] = useRefusal(props.missing ? REQUIRED : undefined, path);
  const own = required ?? found?.refused;
  const said = own ?? props.refused;
  // The room of a refusal stays, so neither it nor a press moves the row.
  const why = said ?? REQUIRED;
  const held = out || !said || (props.settling && !own);
  return (
    <TableRow rowStyle={out || path !== (one.suggested?.path ?? "") ? "changed" : "plain"}>
      <td>
        <span>
          <code>{one.folder}</code>
          <span className="cell-note">{ARR_SOURCES.find(({ source }) => source === one.source)?.name}</span>
        </span>
      </td>
      <td data-label="Folder *" onBlur={leave}>
        <span className="folder-field">
          <input type="text" className="text-long" aria-label={`Folder for ${one.folder}`} spellCheck={false} disabled={out} value={path} onChange={(event) => onChange({ path: event.target.value })} />
          <BrowseFolder folder={path.trim()} label={`Folder for ${one.folder}`} disabled={out} onPick={(picked) => onChange({ path: picked })} />
          <CheckedMark asked={out ? undefined : lookedAsked(path, found, !props.settling && props.refused !== undefined)} />
        </span>
        <FieldError aside={held} held={held}>
          {why}
        </FieldError>
      </td>
      <td data-label="Files found">
        {/* While it is looked at, the count keeps its room. */}
        <span className={path.trim() !== "" && !found ? "held-room" : undefined}>
          {(found?.files_found ?? 0).toLocaleString("en-US")} of {one.files.toLocaleString("en-US")}
          {found !== undefined && found.files_differ > 0 && <span className="cell-note">{countOf(found.files_differ, "file")} of another size</span>}
        </span>
      </td>
      <td data-label="Leave files out">
        <Checkbox type="inside-table-row" on={out} label={`Leave out files in ${one.folder}`} onChange={(on) => onChange({ out: on })} />
      </td>
    </TableRow>
  );
}
