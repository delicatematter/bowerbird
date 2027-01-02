import { freeText, quoted } from "./free-text.ts";
import { noteServed } from "./newer-ui.ts";
import { NO_ANSWER, signedOutAt } from "./words.ts";
import { READ_OPERATIONS, type OperationError } from "./types.ts";

export type { OperationError };

const OPERATIONS = "/api/v1/operations";

/** The largest `limit` the list operations accept. */
export const MAX_PAGE = 500;

export class ApiError extends Error {
  readonly error: OperationError;
  constructor(error: OperationError) {
    super(quoted(error.message));
    this.error = error;
  }
}

/** Fired when a call comes back 401: the Session ended, so show sign-in again. */
export const SIGNED_OUT = "bowerbird:signed-out";

/** Fired with the error when Bowerbird refuses a call for a scope the caller lacks (`unauthorized.tsx`). */
export const SCOPE_REFUSED = "bowerbird:scope-refused";

/** Fired with the proxy's name when it answered in Bowerbird's place: its own sign-in ended (`proxy-signed-out.tsx`). */
export const PROXY_SIGNED_OUT = "bowerbird:proxy-signed-out";

/** The proxy that signs people in, once `/auth/session` has named it. */
let proxy: string | null = null;

export function signedInBy(name: string | null) {
  proxy = name;
}

/**
 * Whether the proxy sent its own sign-in instead of Bowerbird's answer: a redirect, or a 401 that is not Bowerbird's JSON.
 */
export const fromProxySignIn = ({ type, status, headers }: Pick<Response, "type" | "status" | "headers">): boolean =>
  type === "opaqueredirect" || (status === 401 && !headers.get("content-type")?.includes("json"));

/** The browser's own words for no answer, such as "Failed to fetch", name nothing a person knows. */
const answer = (path: string, init: RequestInit) =>
  fetch(path, init).catch((error: unknown) => {
    throw init.signal?.aborted ? error : new ApiError({ kind: "unavailable", message: freeText(NO_ANSWER) });
  });

/** `fetch` for Bowerbird's own addresses. Its Session is kept when only the proxy's sign-in ended. */
export async function ask(path: string, init: RequestInit = {}): Promise<Response> {
  if (!proxy) return answer(path, init);
  // Followed, the redirect leads to another site, which the browser reports as a network failure.
  const headers = { ...init.headers, "x-requested-with": "XMLHttpRequest" };
  const response = await answer(path, { ...init, headers, redirect: "manual" });
  if (!fromProxySignIn(response)) return response;
  window.dispatchEvent(new CustomEvent<string>(PROXY_SIGNED_OUT, { detail: proxy }));
  throw new ApiError({ kind: "unauthenticated", message: freeText(signedOutAt(proxy)) });
}

/** The Session's JWT in local storage; other tabs see it change through the storage event. */
export const SESSION_KEY = "bowerbird.session";

export const sessionValue = (): string | null => localStorage.getItem(SESSION_KEY);

export function keepSession(value: string) {
  localStorage.setItem(SESSION_KEY, value);
}

export function forgetSession() {
  localStorage.removeItem(SESSION_KEY);
}

/** `Authorization: Bearer` with the Session, when there is one. */
export function authorization(): Record<string, string> {
  const value = sessionValue();
  return value ? { authorization: `Bearer ${value}` } : {};
}

/** A 401: forget the Session and show sign-in. */
export function sessionEnded() {
  forgetSession();
  window.dispatchEvent(new Event(SIGNED_OUT));
}

/**
 * Whether a proxy answered for a Bowerbird that is not up, as during a deploy: 502 to 504, or a 404, as a reverse proxy
 * gives with nothing to route to. JSON is Bowerbird's own answer, such as a 503 for a Radarr that did not answer.
 */
const unanswered = ({ status, headers }: Pick<Response, "status" | "headers">): boolean =>
  ((status >= 502 && status <= 504) || status === 404) && !headers.get("content-type")?.includes("json");

/** Throws a failed answer's error. A body that is no error gets the status as its message: HTTP/2 has no `statusText`. */
export async function refused(response: Response): Promise<never> {
  const body = await response.json().catch(() => undefined);
  if (body?.error?.message) {
    // Only these: another service's `forbidden`, as a tracker's refused key, shows where it was asked.
    if (body.error.lacks?.length) window.dispatchEvent(new CustomEvent<OperationError>(SCOPE_REFUSED, { detail: body.error }));
    throw new ApiError(body.error);
  }
  const { status, statusText } = response;
  const code = `HTTP ${status}${statusText ? ` ${statusText}` : ""}`;
  throw new ApiError(
    unanswered(response) ? { kind: "unavailable", message: freeText(`Unavailable: ${code}`) } : { kind: "internal", message: freeText(code) },
  );
}

async function parse<T>(response: Response): Promise<T> {
  if (response.status === 401) sessionEnded();
  if (!response.ok) await refused(response);
  return (await response.json()) as T;
}

const READS = new Set(READ_OPERATIONS);

/** The waits before each new try of a read the server did not answer, as during a restart: 12 s in all. */
export const READ_WAITS_MS = [2_000, 4_000, 6_000];

/**
 * How long to wait before trying `name` again after `tries` tries, or undefined to stop there. Only a read is tried
 * again, and only when no `response` came or a proxy answered in Bowerbird's place.
 */
export function retryWait(name: string, tries: number, response?: Pick<Response, "status" | "headers">): number | undefined {
  if (!READS.has(name) || (response && !unanswered(response))) return undefined;
  return READ_WAITS_MS[tries - 1];
}

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** `signal` drops a call whose answer is no longer wanted, as a search typed past. */
export async function call<T>(name: string, args: object = {}, signal?: AbortSignal): Promise<T> {
  for (let tries = 1; ; tries++) {
    let response: Response;
    try {
      response = await ask(`${OPERATIONS}/${encodeURIComponent(name)}`, {
        method: "POST",
        headers: { "content-type": "application/json", ...authorization() },
        body: JSON.stringify(args),
        signal,
      });
    } catch (error) {
      const wait = signal?.aborted || (error instanceof ApiError && error.error.kind === "unauthenticated") ? undefined : retryWait(name, tries);
      if (wait === undefined) throw error;
      await pause(wait);
      continue;
    }
    noteServed(response);
    const wait = retryWait(name, tries, response);
    if (wait === undefined) return parse(response);
    await pause(wait);
  }
}
