// Two files for one film or episode side by side, each with Keep this (#3078): Organize's duplicate and the
// Unmatched tab's extra video draw the same table.
import { ButtonSecondary } from "./button";
import { Help } from "./help";
import { TableRow } from "./table-row";
import type { FileAt, FileCopy } from "./types";
import { HDR_SHORT, sizeLabel } from "./words";

export const atOf = (file: FileCopy): FileAt => ({ media_path_id: file.media_path_id, path: file.path });

export const sameAt = (a: FileAt | undefined, b: FileAt) => !!a && a.media_path_id === b.media_path_id && a.path === b.path;

/** The `file.keep` change that keeps `kept` of `files`, dropping the rest. */
export function keepChange(files: FileCopy[], kept: FileAt) {
  return { kind: "file.keep" as const, keep: kept, drop: files.map(atOf).filter((at) => !sameAt(kept, at)) };
}

/** One line per file; `kept` reads pressed. */
export function FileCopies({ files, kept, onKeep, disabled }: { files: FileCopy[]; kept?: FileAt; onKeep: (file: FileCopy) => void; disabled?: boolean }) {
  const places = new Set(files.map((file) => file.media_path_id)).size > 1;
  return (
    <table className="file-copies">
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
              <td className="file-copies-path">
                <code title={file.path}>{file.path}</code>
                {places && <span className="muted"> {file.media_path_id}</span>}
              </td>
              <td className="num">{sizeLabel(file.bytes)}</td>
              <td>{file.resolution ?? "?"}</td>
              <td>{file.hdr ? HDR_SHORT[file.hdr] : ""}</td>
              <td>{file.language ?? ""}</td>
              <td className="num">{file.score ?? ""}</td>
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
