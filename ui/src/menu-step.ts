/** The entry `key` moves to from `at` (-1: none) in a menu of `words`, as in a native menu: arrows, Home, End, and a letter for the next word that starts with it. Nothing for any other key. */
export function menuStep(key: string, at: number, words: string[]): number | undefined {
  const last = words.length - 1;
  if (key === "ArrowDown") return Math.min(at + 1, last);
  if (key === "ArrowUp") return Math.max(at - 1, 0);
  if (key === "Home") return 0;
  if (key === "End") return last;
  if (key.length !== 1) return undefined;
  const from = at + 1;
  const found = [...words.slice(from), ...words.slice(0, from)].findIndex((word) => word.toLowerCase().startsWith(key.toLowerCase()));
  return found < 0 ? undefined : (from + found) % words.length;
}
