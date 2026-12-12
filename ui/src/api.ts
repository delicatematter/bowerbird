const OPERATIONS = "/api/v1/operations";

export type OperationSpec = {
  name: string;
  description: string;
  read_only: boolean;
};

/** The largest `limit` the list operations accept. */
export const MAX_PAGE = 500;

export type OperationError = { kind: string; message: string; hint?: string };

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

async function parse<T>(response: Response): Promise<T> {
  if (response.status === 401) sessionEnded();
  if (!response.ok) {
    // An error body may not be JSON (an empty 404, a proxy page).
    const body = await response.json().catch(() => undefined);
    throw new ApiError(body?.error ?? { kind: "internal", message: response.statusText });
  }
  return (await response.json()) as T;
}

export async function listOperations(): Promise<OperationSpec[]> {
  return parse(await fetch(OPERATIONS, { headers: authorization() }));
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
