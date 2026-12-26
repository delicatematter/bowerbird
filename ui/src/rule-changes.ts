// What an edit changes in an ordered list of rules, row by row, for the column that shows it.

/** `was`: the rule as it began, none for one just added. `order`: the place it had, where it moved. */
export type RuleChange<T> = { was?: T; order?: number; changed: boolean };

/**
 * Each of `rules` against the one of `from` it was. `alike` tells two of them for the same rule, the surest way first;
 * the first way is that nothing of it changed. A rule deleted or added moves no other. `count` is the rows marked and
 * the rules deleted.
 */
export function ruleChanges<T>(rules: T[], from: T[], alike: ((a: T, b: T) => boolean)[]): { rows: RuleChange<T>[]; count: number } {
  const places = rules.map((): number | undefined => undefined);
  for (const one of alike) {
    rules.forEach((rule, at) => {
      const place = places[at] ?? from.findIndex((old, index) => !places.includes(index) && one(rule, old));
      places[at] = place === -1 ? undefined : place;
    });
  }
  const held = places.filter((place) => place !== undefined);
  const before = [...held].sort((a, b) => a - b);
  const rows = rules.map((rule, at): RuleChange<T> => {
    const place = places[at];
    if (place === undefined) return { changed: true };
    const order = before.indexOf(place);
    const moved = order !== held.indexOf(place);
    return { was: from[place], ...(moved && { order: order + 1 }), changed: moved || !alike[0](rule, from[place]) };
  });
  return { rows, count: rows.filter(({ changed }) => changed).length + from.length - held.length };
}
