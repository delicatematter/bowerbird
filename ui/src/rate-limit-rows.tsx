import { FieldEditor, type Access } from "./fields";
import { isSet, limitField, withLimit } from "./rate-limit";
import { lastKey } from "./draft";
import type { Field, RateLimit } from "./types";

/** `rate_limit`'s keys as plain rows of the group they sit in, whose heading carries its hint. `inForce`: the limit that applies while none is set. */
export function RateLimitRows({ field, access, inForce }: { field: Field; access: Access; inForce?: RateLimit | null }) {
  const { value: limit, original } = access.read(field.key);
  const set = isSet(limit);
  const own: Access = {
    ...access,
    // A key missing from a limit that is set reads null, which its Field refuses as Required.
    read: (key) => {
      const { value, original } = access.read(key);
      return { value: value ?? null, original: original ?? null };
    },
    write: (key, value) => access.write(field.key, withLimit(limit, original, lastKey(key), value)),
  };
  return field.fields.map((child) => <FieldEditor key={child.key} field={limitField(child, set, inForce)} access={own} above={field} />);
}
