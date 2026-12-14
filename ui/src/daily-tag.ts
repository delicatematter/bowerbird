// Type-only imports, so `node --test` runs its test without a bundler.
import type { TitleLookupOutput } from "./types";

/**
 * The add dialog's `daily` box: the person's choice, else `suggested_tags`. A Title that already
 * has the Tag keeps it, since want_add only adds Tags, so the box is `fixed` on.
 */
export function dailyBox(
  lookup: Pick<TitleLookupOutput, "tags" | "suggested_tags"> | undefined,
  chosen: boolean | undefined,
): { checked: boolean; fixed: boolean } {
  const fixed = !!lookup?.tags.includes("daily");
  return { fixed, checked: fixed || (chosen ?? !!lookup?.suggested_tags.includes("daily")) };
}
