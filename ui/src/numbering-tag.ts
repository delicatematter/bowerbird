// Type-only imports, so `node --test` runs its test without a bundler.
import type { Tag, MetadataLookupOutput } from "./types";

/**
 * The add dialog's switch for a Numbering Tag: the person's choice, else `suggested_tags`. A Title
 * that already has the Tag keeps it, since title_create only adds Tags, so the switch is `fixed` on.
 */
export function numberingBox(
  tag: Tag,
  lookup: Pick<MetadataLookupOutput, "tags" | "suggested_tags"> | undefined,
  chosen: boolean | undefined,
): { checked: boolean; fixed: boolean } {
  const fixed = !!lookup?.tags.includes(tag);
  return { fixed, checked: fixed || (chosen ?? !!lookup?.suggested_tags.includes(tag)) };
}
