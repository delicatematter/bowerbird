import type { Field } from "./types";

/** Settings drawn only while another holds one value. */
export const SHOWN_WHEN: Record<string, { key: string; is: unknown }> = {
  // The two seeding limits act only on a kept Download.
  "downloads.remove_at_ratio": { key: "downloads.after_placing", is: "keep" },
  "downloads.remove_after_days": { key: "downloads.after_placing", is: "keep" },
};

/** Whether setting `key` is drawn; `read` gives a key's value as edited. */
export function shownNow(key: string, read: (key: string) => unknown, sections: Field[]): boolean {
  const when = SHOWN_WHEN[key];
  if (when === undefined) return true;
  return (read(when.key) ?? fieldAt(sections, when.key)?.default) === when.is;
}

function fieldAt(fields: Field[], key: string): Field | undefined {
  for (const field of fields) {
    if (field.key === key) return field;
    const below = fieldAt(field.fields, key);
    if (below) return below;
  }
  return undefined;
}
