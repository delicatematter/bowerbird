/** A Secret field's value, and what it held before typing filled in a new Secret's name. */
export type SecretTyping = { value: unknown; before?: { value: unknown } };

/**
 * Typing `text` into a Secret field, where `fresh` names a new Secret: which Secret it goes to,
 * its pending value (`undefined` drops it), and the field after. Emptying what was typed puts
 * back what the field held before, so no name is left that no Secret backs (#896).
 */
export function secretTyped(
  field: SecretTyping,
  fresh: string,
  text: string,
): { name: string; pending: string | undefined; field: SecretTyping } {
  const named = typeof field.value === "string" && field.value !== "" ? field.value : null;
  const name = named ?? fresh;
  if (text !== "") {
    return { name, pending: text, field: named === null ? { value: fresh, before: { value: field.value } } : field };
  }
  return { name, pending: undefined, field: field.before ? { value: field.before.value } : field };
}
