// Dotted-key access to plain values: a Config item or a setting value.

/** Each object `withAt` copied, to the first object it descends from: how a list item is followed through edits. */
const copiedFrom = new WeakMap<object, object>();

const isObject = (value: unknown): value is object => value !== null && typeof value === "object";
const firstOf = (value: object): object => copiedFrom.get(value) ?? value;

/** The value under a dotted `key`, a list's items by index; `""` is `tree` itself. */
export function at(tree: unknown, key: string): unknown {
  if (key === "") return tree;
  let value = tree;
  for (const part of key.split(".")) {
    if (!isObject(value)) return undefined;
    value = (value as Record<string, unknown>)[part];
  }
  return value;
}

/** `tree` with `value` under `key`, or without the key when `value` is undefined, copying only what is on the way. */
export function withAt(tree: unknown, key: string, value: unknown): unknown {
  if (key === "") return value;
  const [head, ...rest] = key.split(".");
  const inner = withAt(at(tree, head), rest.join("."), value);
  let copy: Record<string, unknown> | unknown[];
  if (Array.isArray(tree)) copy = tree.map((item, index) => (String(index) === head ? inner : item));
  else {
    const map: Record<string, unknown> = isObject(tree) ? { ...(tree as Record<string, unknown>) } : {};
    if (inner === undefined) delete map[head];
    else map[head] = inner;
    copy = map;
  }
  if (isObject(tree)) copiedFrom.set(copy, firstOf(tree));
  return copy;
}

/**
 * Where `key`, a path in `original`, is in `item`, an edit of it: each list index follows its item through removals
 * and edits of other items. Undefined once an item on the way is gone.
 */
export function followed(original: unknown, item: unknown, key: string): string | undefined {
  const path: string[] = [];
  let was = original;
  let now = item;
  for (const part of key.split(".")) {
    if (Array.isArray(was) && Array.isArray(now)) {
      const from = was[Number(part)];
      // In a list of plain values the first equal one matches; Unknown keys end in objects, not in such lists.
      const index = now.findIndex((entry) => entry === from || (isObject(entry) && firstOf(entry) === from));
      if (index < 0) return undefined;
      path.push(String(index));
      was = from;
      now = now[index];
    } else {
      path.push(part);
      was = at(was, part);
      now = at(now, part);
    }
  }
  return path.join(".");
}
