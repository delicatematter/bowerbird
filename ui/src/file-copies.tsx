// Two files for one film or episode side by side, each with Keep this: Organize's duplicate and the
// Import tab's extra video draw the same table.
import { useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ErrorBox, PathName, toOperationError, useAction } from "./common";
import { atOf, keepChange, sameAt } from "./file-keep";
import { Help } from "./help";
import { TableRow } from "./table-row";
import { STATES } from "./states";
import { useEndedTask } from "./task-bar";
import type { FileAt, FileCopy, TaskAddOutput } from "./types";
import { HDR_SHORT, resolutionWord, shownError, sizeLabel } from "./words";

/** Queues keeping `at` of `files`, and answers its Task: plans it, then sends back what the plan said of the other file. */
async function queueKeep(files: FileCopy[], at: FileAt) {
  const change = keepChange(files, at);
  const [planned] = (await call<TaskAddOutput>("task_add", { changes: [change], plan: true })).items;
  if (planned?.refused) throw new Error(planned.refused);
  const answer = await call<TaskAddOutput>("task_add", { changes: [{ ...change, deletes_files: planned?.deletes_files }] });
  const refused = answer.items[0]?.refused;
  if (refused) throw new Error(refused);
  return answer.items[0]?.task_ids[0];
}

/** One line per file; `kept` reads pressed. */
export function FileCopies({ files, kept, onKeep, disabled }: { files: FileCopy[]; kept?: FileAt; onKeep: (file: FileCopy) => void; disabled?: boolean }) {
  // Beside a video the library does not hold, the one it does.
  const beside = files.some((file) => !file.title_id);
  const places = new Set(files.map((file) => file.media_path_id)).size > 1;
  return (
    <table className="file-copies stack">
      <thead>
        <TableRow rowStyle="head">
          <th>File</th>
          <th className="num">Size</th>
          <th>Res</th>
          <th>HDR</th>
          <th>Language</th>
          <th className="num">
            <Help tip="copies.score" about="Score" head="Score" />
          </th>
          <th>
            <Help tip="copies.keep" about="Keep this" />
          </th>
        </TableRow>
      </thead>
      <tbody>
        {files.map((file) => {
          const on = sameAt(kept, atOf(file));
          return (
            <TableRow rowStyle="plain" key={`${file.media_path_id}/${file.path}`}>
              <td>
                <PathName path={file.path} />
                {places && <span className="muted"> {file.media_path_id}</span>}
                {beside && file.title_id && <span className="muted"> {STATES.available.word}</span>}
              </td>
              <td data-label="Size" className="num">{sizeLabel(file.bytes)}</td>
              <td data-label="Res">{resolutionWord(file)}</td>
              <td data-label="HDR">{file.hdr ? HDR_SHORT[file.hdr] : ""}</td>
              <td data-label="Language">{file.language ?? ""}</td>
              <td data-label="Score" className="num">{file.score ?? ""}</td>
              <td>
                <ButtonSecondary pending={on} disabled={disabled} onClick={() => onKeep(file)}>
                  Keep this
                </ButtonSecondary>
              </td>
            </TableRow>
          );
        })}
      </tbody>
    </table>
  );
}

/** Both files; Keep this queues the one kept as a Task. One that fails says why, and can be pressed again. */
export function Copies({ files }: { files: FileCopy[] }) {
  const [kept, setKept] = useState<FileAt>();
  const [queued, setQueued] = useState<string>();
  const keep = useAction();
  const ended = useEndedTask(queued);
  const task = ended.status === "ready" ? ended.value : null;
  const error = keep.error ?? (task?.state === "failed" ? toOperationError(new Error(shownError(task.reason) ?? "")) : undefined);
  const choosing = !!kept && !error && task?.state !== "canceled";
  const choose = (at: FileAt) => {
    setKept(at);
    setQueued(undefined);
    void keep.run(async () => setQueued(await queueKeep(files, at)));
  };
  return (
    <>
      <FileCopies
        files={files}
        kept={choosing ? kept : undefined}
        onKeep={(one) => choose(atOf(one))}
        disabled={keep.pending || choosing}
      />
      {error && <ErrorBox error={error} />}
    </>
  );
}
