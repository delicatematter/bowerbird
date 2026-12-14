// Kept apart from pages/Onboarding.tsx so node --test can import it without JSX.
import type { SettingsSaveInput } from "./types";

export type Source = "radarr" | "sonarr";
export type Given = Record<Source, { url: string; api_key: string }>;

/**
 * Setup's Start in Shadow: one save of the mode and each source given as its Compare connection,
 * the key a Secret of the field's own name. An address without a key names no Secret, so the save
 * refuses it there and then. Off, nothing is saved.
 */
export function startInShadow(on: boolean, given: Given): SettingsSaveInput | undefined {
  if (!on) return undefined;
  const values: Record<string, unknown> = { "serve.mode": "shadow" };
  const secrets: Record<string, string> = {};
  for (const source of ["radarr", "sonarr"] as const) {
    const { url, api_key } = given[source];
    if (!url.trim()) continue;
    const key = `compare.${source}.api_key`;
    values[`compare.${source}.url`] = url.trim();
    if (!api_key) continue;
    values[key] = key;
    secrets[key] = api_key;
  }
  return { values, secrets };
}
