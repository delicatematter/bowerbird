/** What the provider's redirect to the sign-in page holds: a code to finish with, or why it refused. */
export type OidcReturn = { code: string; state: string } | { refused: string };

/**
 * Reads the redirect's query. A refusal counts only with `started`, the state this tab's sign-in sent: anyone can write
 * a link with an `error` in it, and the page would show their text as its own.
 */
export function oidcReturn(query: URLSearchParams, started: string | null): OidcReturn | undefined {
  const state = query.get("state");
  const code = query.get("code");
  if (!state) return undefined;
  if (code) return { code, state };
  const refused = query.get("error_description") || query.get("error");
  return refused && state === started ? { refused } : undefined;
}
