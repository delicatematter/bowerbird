// Type-only imports, so `node --test` runs its test without a bundler.
import type { Tag, MetadataLookupOutput } from "./types";

/**
 * The add dialog's switch for a Numbering Tag: the person's choice, else on when the Title's Tags
 * hold it. One in the Library already keeps the Tag, so the switch is `fixed` on. `given`: the
 * switch only says what to add or take off.
 */
export function numberingBox(
  tag: Tag,
  lookup: Pick<MetadataLookupOutput, "tags" | "known"> | undefined,
  chosen: boolean | undefined,
): { checked: boolean; fixed: boolean; given: boolean } {
  const given = !!lookup?.tags.includes(tag);
  const fixed = given && !!lookup?.known;
  return { fixed, given, checked: fixed || (chosen ?? given) };
}
