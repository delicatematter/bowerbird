// Dotted-key access to plain values: a Config item or a setting value.

const isObject = (value: unknown): value is object => value !== null && typeof value === "object";

/** A list's item that `part` names: the one with that `id`, as a save's refusal names it (`entry_field`), else by index. An id wins over an index. */
function place(list: unknown[], part: string): number {
  const named = list.findIndex((item) => isObject(item) && (item as Record<string, unknown>).id === part);
  return named >= 0 ? named : list.findIndex((_, index) => String(index) === part);
}

/** The value under a dotted `key`, a list's items by id or index; `""` is `tree` itself. */
export function at(tree: unknown, key: string): unknown {
  if (key === "") return tree;
  let value = tree;
  for (const part of key.split(".")) {
    if (!isObject(value)) return undefined;
    value = Array.isArray(value) ? value[place(value, part)] : (value as Record<string, unknown>)[part];
  }
  return value;
}

/** `tree` with `value` under `key`, or without the key when `value` is undefined, copying only what is on the way. */
export function withAt(tree: unknown, key: string, value: unknown): unknown {
  if (key === "") return value;
  const [head, ...rest] = key.split(".");
  const inner = withAt(at(tree, head), rest.join("."), value);
  if (Array.isArray(tree)) {
    const index = place(tree, head);
    return tree.map((item, i) => (i === index ? inner : item));
  }
  const map: Record<string, unknown> = isObject(tree) ? { ...(tree as Record<string, unknown>) } : {};
  if (inner === undefined) delete map[head];
  else map[head] = inner;
  return map;
}
