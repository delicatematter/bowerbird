// How the download client signs in: a user name and password, or an API key. Kept apart from the page so node --test can import it.
export type SignInWith = "password" | "api_key";

export const USERNAME = "qbittorrent.username";
export const PASSWORD = "qbittorrent.password";
export const API_KEY = "qbittorrent.api_key";

const given = (value: unknown) => value != null && value !== "";

/** The one a value is given for; with none, the one `picked`, else the key where it is `asked` for. */
export function signInWith(value: (key: string) => unknown, picked: SignInWith | undefined, asked: boolean): SignInWith {
  if (given(value(API_KEY))) return "api_key";
  if (given(value(USERNAME)) || given(value(PASSWORD))) return "password";
  return picked ?? (asked ? "api_key" : "password");
}

/** What a change to `next` writes: the other's fields emptied, its own as saved. `username`: the one shown before, filled in but not saved. */
export const signInWrites = (next: SignInWith, saved: (key: string) => unknown, username: unknown): [string, unknown][] =>
  next === "api_key"
    ? [
        [USERNAME, null],
        [PASSWORD, null],
        [API_KEY, saved(API_KEY)],
      ]
    : [
        [API_KEY, null],
        [USERNAME, saved(USERNAME) ?? username ?? null],
        [PASSWORD, saved(PASSWORD)],
      ];
