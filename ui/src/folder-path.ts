// A folder's path as the folder picker walks it.

/** The top, which holds the first folders and is never one to pick. */
export const TOP = "/";

/** The folder `path` is in, or undefined at the top. */
export function folderAbove(path: string): string | undefined {
  if (path === TOP) return undefined;
  return path.slice(0, path.lastIndexOf("/")) || TOP;
}

/** The folder called `name` in `path`. */
export const folderIn = (path: string, name: string) => (path === TOP ? `/${name}` : `${path}/${name}`);

/** Every folder from the top down to `path`, itself included. */
export function foldersTo(path: string): string[] {
  const names = path.split("/").filter(Boolean);
  return [TOP, ...names.map((_, at) => `/${names.slice(0, at + 1).join("/")}`)];
}

/** `from`, or the nearest folder above it that `there` finds, with whether `from` itself is missing. */
export async function nearestFolder(from: string, there: (path: string) => Promise<boolean>): Promise<{ path: string; missing: boolean }> {
  // A path without its `/` names no folder on the way to it.
  const folders = from === "" || from.startsWith("/") ? foldersTo(from) : [TOP, from];
  let path = folders.pop() ?? TOP;
  const asked = path;
  while (path !== TOP && !(await there(path))) path = folders.pop() ?? TOP;
  return { path, missing: path !== asked };
}
