// Where a Title's files are, as its page's Media path line shows it.
import type { TitleFile } from "./types.ts";

type Place = Pick<TitleFile, "media_path_id" | "path">;

/** Each film file, or each folder a show's files are in, once. */
export function placesOf(files: Place[], show: boolean): Place[] {
  const places = new Map<string, Place>();
  for (const { media_path_id, path } of files) {
    // A show's file loose in its Media path has no folder: the file stands for it.
    const at = show && path.includes("/") ? path.slice(0, path.indexOf("/")) : path;
    places.set(`${media_path_id}/${at}`, { media_path_id, path: at });
  }
  return [...places.values()];
}
