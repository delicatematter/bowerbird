// A folder's path as the folder picker walks it.

/** The folder `path` is in, or undefined at the top. */
export function folderAbove(path: string): string | undefined {
  if (path === "/") return undefined;
  return path.slice(0, path.lastIndexOf("/")) || "/";
}

/** The folder called `name` in `path`. */
export const folderIn = (path: string, name: string) => (path === "/" ? `/${name}` : `${path}/${name}`);
