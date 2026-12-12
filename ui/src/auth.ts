// The server's sign-in routes, outside the operations: they work before anyone signs in.
import { ApiError } from "./api";
import type { User } from "./types";

/** What `GET /auth/session` says; mirrors `SessionState` in crates/bowerbird-auth/src/routes.rs. */
export type SessionState = {
  /** No user yet: only setup, or a first OIDC sign-in, works. */
  setup: boolean;
  /** Email and password sign-in is on. */
  password: boolean;
  /** The OIDC provider's name, when OIDC sign-in is on. */
  oidc: string | null;
  user: User | null;
};

export const OIDC_START = "/auth/oidc";

export async function session(): Promise<SessionState> {
  const response = await fetch("/auth/session");
  if (!response.ok) throw new ApiError({ kind: "unavailable", message: response.statusText });
  return (await response.json()) as SessionState;
}

async function post(path: string, body?: object): Promise<void> {
  const response = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: body && JSON.stringify(body),
  });
  if (!response.ok) {
    const parsed = await response.json().catch(() => undefined);
    throw new ApiError(parsed?.error ?? { kind: "internal", message: response.statusText });
  }
}

/** The display name defaults to the email's local part. */
export const setup = (email: string, password: string) => post("/auth/setup", { email, password });

export const signIn = (email: string, password: string) => post("/auth/sign-in", { email, password });

export const signOut = () => post("/auth/sign-out");
