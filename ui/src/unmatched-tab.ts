// Kept apart from unmatched.tsx so node --test can import it without JSX.
export type UnmatchedCounts = { files: number; picks: number; notFound: number; total?: number };

/** `1 to pick · 1 not found · 7 not recognised`, zeros left out. */
export function unmatchedWords({ files, picks, notFound }: UnmatchedCounts): string[] {
  return [
    picks > 0 && `${picks} to pick`,
    notFound > 0 && `${notFound} not found`,
    files > 0 && `${files} not recognised`,
  ].filter((words): words is string => !!words);
}

/** The tab's address, `/?unmatched`, with the rest of `query`. */
export function unmatchedAddress(query: URLSearchParams): string {
  const rest = new URLSearchParams(query);
  rest.delete("unmatched");
  const search = rest.toString();
  return search ? `/?unmatched&${search}` : "/?unmatched";
}
