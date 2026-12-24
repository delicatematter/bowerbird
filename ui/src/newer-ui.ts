// How an open tab moves to the UI of a new build: every answer names the server's UI by its entry script, which has
// a new name whenever anything in the bundle changed.

const UI_HEADER = "x-bowerbird-ui";

let served: string | null = null;

/** Keeps the UI an answer names. A proxy's own answer names none. */
export function noteServed({ headers }: Pick<Response, "headers">) {
  served = headers.get(UI_HEADER) ?? served;
}

/**
 * Whether going to another page loads it from the server: the server's UI is not the `running` one, and nothing here
 * is `unsaved`. `running` is undefined under Vite's dev server.
 */
export const loadsNewUi = (running: string | undefined, unsaved: boolean): boolean =>
  running !== undefined && served !== null && served !== running && !unsaved;
