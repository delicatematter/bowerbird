import type { OperationError } from "./types";

export type { OperationError };

const OPERATIONS = "/api/v1/operations";

/** The largest `limit` the list operations accept. */
export const MAX_PAGE = 500;

export class ApiError extends Error {
  readonly error: OperationError;
  constructor(error: OperationError) {
    super(error.message);
    this.error = error;
  }
}

/** Fired when a call comes back 401: the Session ended, so show sign-in again. */
export const SIGNED_OUT = "bowerbird:signed-out";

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
 * Throws a failed answer's error. A body that is no error (an empty 404, a proxy page) gets the status as its message:
 * HTTP/2 has no `statusText`. A proxy's 502 to 504 means Bowerbird is not answering, as during a restart.
 */
export async function refused(response: Response): Promise<never> {
  const body = await response.json().catch(() => undefined);
  if (body?.error?.message) throw new ApiError(body.error);
  const { status, statusText } = response;
  const code = `HTTP ${status}${statusText ? ` ${statusText}` : ""}`;
  throw new ApiError(
    status >= 502 && status <= 504 ? { kind: "unavailable", message: `Unavailable: ${code}` } : { kind: "internal", message: code },
  );
}

async function parse<T>(response: Response): Promise<T> {
  if (response.status === 401) sessionEnded();
  if (!response.ok) await refused(response);
  return (await response.json()) as T;
}

/** `signal` drops a call whose answer is no longer wanted, as a search typed past. */
export async function call<T>(name: string, args: object = {}, signal?: AbortSignal): Promise<T> {
  const response = await fetch(`${OPERATIONS}/${encodeURIComponent(name)}`, {
    method: "POST",
    headers: { "content-type": "application/json", ...authorization() },
    body: JSON.stringify(args),
    signal,
  });
  return parse(response);
}
