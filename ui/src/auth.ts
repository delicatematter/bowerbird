// The server's sign-in routes, outside the operations: they work before anyone signs in.
import { ApiError, ask, authorization, forgetSession, keepSession, refused, sessionEnded, sessionValue, signedInBy } from "./api";
import { type FreeText, freeText } from "./free-text.ts";
import { oidcReturn } from "./oidc-return";
import { redirect } from "./router";
import type { Agent, Consented, OidcStarted, SessionState, SignedIn, SignedOut, TokenScope } from "./types";

const OIDC = "/auth/oidc";
const OIDC_CALLBACK = "/auth/oidc/callback";
/** The OIDC sign-in under way; session storage, so only this tab can finish it. */
const OIDC_PENDING = "bowerbird.oidc";
/** That sign-in's `state`, which the provider sends back with a refusal too. */
const OIDC_STATE = "bowerbird.oidc.state";
/** Where a sign-in started, when it was not the home page. */
const OIDC_RETURN = "bowerbird.oidc.return";

/** `oidcFailed`: why the OIDC sign-in this tab just came back from failed. The next check no longer has it. */
export type Checked = SessionState & { oidcFailed?: FreeText };

export async function session(): Promise<Checked> {
  let oidcFailed: FreeText | undefined;
  await finishOidc().catch((e: unknown) => {
    oidcFailed = e instanceof ApiError ? e.error.message : freeText(String(e));
  });
  const sent = sessionValue();
  const response = await ask("/auth/session", { headers: authorization() });
  if (!response.ok) await refused(response);
  const state = (await response.json()) as SessionState;
  signedInBy(state.proxy);
  // Another tab may have signed in while this was in flight.
  if (!state.user && sessionValue() === sent) forgetSession();
  // The proxy signs in only a request without a Session.
  if (!state.user && state.proxy && sent) return { ...(await session()), oidcFailed };
  return { ...state, oidcFailed };
}

async function post<T>(path: string, body?: object): Promise<T> {
  const response = await ask(path, {
    method: "POST",
    headers: { "content-type": "application/json", ...authorization() },
    body: body && JSON.stringify(body),
  });
  if (!response.ok) await refused(response);
  return (await response.json()) as T;
}

/** For what only a signed-in person sends: a 401 shows sign-in, which comes back to this address. */
const postSignedIn = <T,>(path: string, body: object) =>
  post<T>(path, body).catch((error: unknown) => {
    if (error instanceof ApiError && error.error.kind === "unauthenticated") sessionEnded();
    throw error;
  });

async function signedIn(path: string, body: object): Promise<void> {
  const answer = await post<SignedIn>(path, body);
  keepSession(answer.session);
}

/** The display name defaults to the email's local part. */
export const setup = (email: string, password: string) => signedIn("/auth/setup", { email, password });

export const signIn = (email: string, password: string) => signedIn("/auth/sign-in", { email, password });

/** Through a proxy the browser leaves for its sign-out, and this never ends. */
export async function signOut(): Promise<void> {
  const { next } = await post<SignedOut>("/auth/sign-out");
  forgetSession();
  if (!next) return;
  location.assign(next);
  await new Promise(() => undefined);
}

/** Off to the provider, which sends the browser back to the sign-in page with `code` and `state`. */
export async function startOidc(): Promise<void> {
  const started = await ask(OIDC);
  if (!started.ok) throw new ApiError({ kind: "unavailable", message: freeText(started.statusText) });
  const { url, pending } = (await started.json()) as OidcStarted;
  sessionStorage.setItem(OIDC_PENDING, pending);
  sessionStorage.setItem(OIDC_STATE, new URL(url).searchParams.get("state") ?? "");
  sessionStorage.setItem(OIDC_RETURN, location.pathname + location.search);
  location.assign(url);
}

/** Finishes the sign-in this tab started, when the provider has just sent it back. */
async function finishOidc(): Promise<void> {
  const sentBack = oidcReturn(new URLSearchParams(location.search), sessionStorage.getItem(OIDC_STATE));
  if (location.pathname !== "/sign-in" || !sentBack) return;
  const pending = sessionStorage.getItem(OIDC_PENDING) ?? "";
  const back = sessionStorage.getItem(OIDC_RETURN) ?? "/";
  sessionStorage.removeItem(OIDC_PENDING);
  sessionStorage.removeItem(OIDC_STATE);
  sessionStorage.removeItem(OIDC_RETURN);
  // The code is single use: a reload must not send it again.
  const local = back.startsWith("/") && !back.startsWith("//") && !back.startsWith("/sign-in");
  redirect(local ? back : "/");
  if ("refused" in sentBack) throw new ApiError({ kind: "unauthenticated", message: freeText(sentBack.refused) });
  await signedIn(OIDC_CALLBACK, { ...sentBack, pending });
}

/** The agent an MCP login request (`/authorize`'s query string) is for. */
export async function agent(request: string): Promise<Agent> {
  return postSignedIn<Agent>("/auth/authorize", { request });
}

/** Allow with these scopes, or Deny with none; then the browser goes back to the agent. */
export async function consent(request: string, allow: boolean, scopes: TokenScope[]): Promise<void> {
  const answer = await postSignedIn<Consented>("/auth/consent", { request, allow, scopes });
  location.assign(answer.redirect);
}
