// Kept apart from unmatched.tsx so node --test can import it without JSX.
export type UnmatchedCounts = { files: number; picks: number; notFound: number; total?: number; shown?: boolean };

/** The tab's address, `/?unmatched`, with the rest of `query`. */
export function unmatchedAddress(query: URLSearchParams): string {
  const rest = new URLSearchParams(query);
  rest.delete("unmatched");
  const search = rest.toString();
  return search ? `/?unmatched&${search}` : "/?unmatched";
}
