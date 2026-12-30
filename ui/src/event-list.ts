// No imports, so `node --test` runs its test without a bundler.

type Page<T> = { items: T[]; total: number };

/**
 * Events newest first, each once: those that arrived, the first page, then `below`, the list as it stood when older
 * ones were read, `left` of which were still unread. `total` counts the rows and what is left, so it moves with them.
 */
export function eventList<T extends { id: string }>(arrived: T[], first: Page<T>, below?: { events: T[]; left: number }): { events: T[]; left: number; total: number } {
  const seen = new Set<string>();
  const events = [...arrived, ...first.items, ...(below?.events ?? [])].filter(({ id }) => !seen.has(id) && seen.add(id));
  // `first.total` counts from the first page's newest down, some of which may be among `arrived`.
  const newest = events.findIndex(({ id }) => id === first.items[0]?.id);
  const left = below ? below.left : newest < 0 ? 0 : first.total - (events.length - newest);
  return { events, left, total: events.length + left };
}
