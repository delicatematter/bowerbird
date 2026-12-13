// The server's sign-in routes, outside the operations: they work before anyone signs in.
import { ApiError, authorization, forgetSession, keepSession, sessionValue } from "./api";
import { redirect } from "./router";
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

const OIDC = "/auth/oidc";
const OIDC_CALLBACK = "/auth/oidc/callback";
/** The OIDC sign-in under way; session storage, so only this tab can finish it. */
const OIDC_PENDING = "bowerbird.oidc";
/** Where a sign-in started, when it was not the home page. */
const OIDC_RETURN = "bowerbird.oidc.return";

export async function session(): Promise<SessionState> {
  await finishOidc().catch((e: unknown) => {
    const message = e instanceof ApiError ? e.error.message : String(e);
    redirect(`/sign-in?${new URLSearchParams({ error: message })}`);
  });
  const sent = sessionValue();
  const response = await fetch("/auth/session", { headers: authorization() });
  if (!response.ok) throw new ApiError({ kind: "unavailable", message: response.statusText });
  const state = (await response.json()) as SessionState;
  // Another tab may have signed in while this was in flight.
  if (!state.user && sessionValue() === sent) forgetSession();
  return state;
}

async function post<T>(path: string, body?: object): Promise<T | undefined> {
  const response = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json", ...authorization() },
    body: body && JSON.stringify(body),
  });
  const parsed = await response.json().catch(() => undefined);
  if (!response.ok) throw new ApiError(parsed?.error ?? { kind: "internal", message: response.statusText });
  return parsed as T | undefined;
}

async function signedIn(path: string, body: object): Promise<void> {
  const answer = await post<{ session: string }>(path, body);
  if (!answer) throw new ApiError({ kind: "internal", message: "no session" });
  keepSession(answer.session);
}

/** The display name defaults to the email's local part. */
export const setup = (email: string, password: string) => signedIn("/auth/setup", { email, password });

export const signIn = (email: string, password: string) => signedIn("/auth/sign-in", { email, password });

export async function signOut(): Promise<void> {
  await post("/auth/sign-out");
  forgetSession();
}

/** Off to the provider, which sends the browser back to the sign-in page with `code` and `state`. */
export async function startOidc(): Promise<void> {
  const started = await fetch(OIDC);
  if (!started.ok) throw new ApiError({ kind: "unavailable", message: started.statusText });
  const { url, pending } = (await started.json()) as { url: string; pending: string };
  sessionStorage.setItem(OIDC_PENDING, pending);
  sessionStorage.setItem(OIDC_RETURN, location.pathname + location.search);
  location.assign(url);
}

/** Finishes the sign-in this tab started, when the provider has just sent it back. */
async function finishOidc(): Promise<void> {
  const query = new URLSearchParams(location.search);
  const code = query.get("code");
  const state = query.get("state");
  if (location.pathname !== "/sign-in" || !code || !state) return;
  const pending = sessionStorage.getItem(OIDC_PENDING) ?? "";
  const back = sessionStorage.getItem(OIDC_RETURN) ?? "/";
  sessionStorage.removeItem(OIDC_PENDING);
  sessionStorage.removeItem(OIDC_RETURN);
  // The code is single use: a reload must not send it again.
  const local = back.startsWith("/") && !back.startsWith("//") && !back.startsWith("/sign-in");
  redirect(local ? back : "/");
  await signedIn(OIDC_CALLBACK, { code, state, pending });
}

/** Who asks to log in through MCP; mirrors `Client` in crates/bowerbird-auth/src/mcp_login.rs. */
export type Agent = {
  name: string;
  /** The host of its metadata document: who vouches for the name. */
  host: string;
  /** Where the browser goes back to. */
  redirect_host: string;
};

/** The agent an MCP login request (`/authorize`'s query string) is for. */
export async function agent(request: string): Promise<Agent> {
  const answer = await post<Agent>("/auth/authorize", { request });
  if (!answer) throw new ApiError({ kind: "internal", message: "no agent" });
  return answer;
}

/** Allow or Deny; then the browser goes back to the agent. */
export async function consent(request: string, allow: boolean): Promise<void> {
  const answer = await post<{ redirect: string }>("/auth/consent", { request, allow });
  if (!answer) throw new ApiError({ kind: "internal", message: "no redirect" });
  location.assign(answer.redirect);
}
