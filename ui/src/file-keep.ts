import type { FileAt, FileCopy } from "./types";

export const atOf = (file: FileCopy): FileAt => ({ media_path_id: file.media_path_id, path: file.path });

/** The last part of its path. */
export const fileName = (at: FileAt) => at.path.slice(at.path.lastIndexOf("/") + 1);

export const sameAt = (a: FileAt | undefined, b: FileAt) => !!a && a.media_path_id === b.media_path_id && a.path === b.path;

/** The `file.keep` change that keeps `kept` of `files`, dropping the rest. */
export function keepChange(files: FileCopy[], kept: FileAt) {
  return { kind: "file.keep" as const, keep: kept, drop: files.map(atOf).filter((at) => !sameAt(kept, at)) };
}
