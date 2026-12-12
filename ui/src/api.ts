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

async function parse<T>(response: Response): Promise<T> {
  if (response.status === 401) window.dispatchEvent(new Event(SIGNED_OUT));
  if (!response.ok) {
    // An error body may not be JSON (an empty 404, a proxy page).
    const body = await response.json().catch(() => undefined);
    throw new ApiError(body?.error ?? { kind: "internal", message: response.statusText });
  }
  return (await response.json()) as T;
}

export async function listOperations(): Promise<OperationSpec[]> {
  return parse(await fetch(OPERATIONS));
}

/** `signal` drops a call whose answer is no longer wanted, as a search typed past. */
export async function call<T>(name: string, args: object = {}, signal?: AbortSignal): Promise<T> {
  const response = await fetch(`${OPERATIONS}/${encodeURIComponent(name)}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(args),
    signal,
  });
  return parse(response);
}
