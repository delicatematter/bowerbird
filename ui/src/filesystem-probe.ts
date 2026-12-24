import type { FilesystemPreset, MediaPathCheckOutput } from "./types";

type Check = MediaPathCheckOutput & { failed?: boolean };

/** The folder whose filesystem the field holds: `probed`, else saved or picked by hand. */
export type Settled = { folder: string; probed: boolean };

/** The Probe of a folder's filesystem: running, then what it found. */
export type Probed = { state: "running" } | { state: "found" } | { state: "unsure" };

/** What the field says of its Probe. Nothing for a saved or picked filesystem, nor where the folder's own line says what is wrong. */
export function probeOf(folder: string, check: Check | undefined, settled: Settled | undefined): Probed | undefined {
  if (folder === "" || (settled?.folder === folder && !settled.probed)) return undefined;
  if (!check) return { state: "running" };
  if (!check.filesystem) return undefined;
  return { state: check.filesystem.unsure ? "unsure" : "found" };
}

/** The filesystem to fill in: a folder's as found, until it is settled. */
export const foundFor = (folder: string, check: Check | undefined, settled: Settled | undefined): FilesystemPreset | undefined =>
  folder === "" || settled?.folder === folder ? undefined : check?.filesystem?.kind;

type Entry = { path?: unknown; storage?: { filesystem?: unknown } };

/** The Library with each filesystem found filled in where a Media path has none; Plain is what none means. */
export function withFilesystems(item: Record<string, unknown>, checks: Record<string, Check>): Record<string, unknown> {
  if (!Array.isArray(item.media_paths)) return item;
  const media_paths = item.media_paths.map((entry: Entry) => {
    const kind = typeof entry.path === "string" ? checks[entry.path]?.filesystem?.kind : undefined;
    return !kind || kind === "plain" || entry.storage?.filesystem ? entry : { ...entry, storage: { ...entry.storage, filesystem: kind } };
  });
  return { ...item, media_paths };
}

/** The filesystem the Library has for a Media path. */
export const filesystemOf = (item: Record<string, unknown>, id: string): FilesystemPreset | undefined =>
  (Array.isArray(item.media_paths) ? item.media_paths : []).find((entry) => entry?.id === id)?.storage?.filesystem;
