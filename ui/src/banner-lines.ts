// Kept apart from banner.tsx and hard-errors.tsx so node --test can import it without JSX.
export type BannerLine = { key: string; text: string; to: string; fix: string };

/** One row per place: of lines that send to the same page, the first, the most blocking, stays. */
export function byPlace(lines: BannerLine[]): BannerLine[] {
  return lines.filter((line, at) => lines.findIndex((other) => other.to === line.to) === at);
}
