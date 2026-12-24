// Kept apart from the pages so node --test can import it without JSX.
import { at } from "./tree.ts";
import type { SecretListOutput, SettingsSaveInput } from "./types";

export type Source = "radarr" | "sonarr";
export type Given = Record<Source, { url: string; api_key: string }>;

/** In the order Settings > Connections lists them. */
export const SOURCES: { source: Source; name: string }[] = [
  { source: "sonarr", name: "Sonarr" },
  { source: "radarr", name: "Radarr" },
];

/** Each app's address at its default port. */
export const ADDRESS_PLACEHOLDER: Record<Source, string> = {
  sonarr: "http://sonarr:8989",
  radarr: "http://radarr:7878",
};

/** A connection the settings keep. `keySet`: its key has a value, which is never read. */
export type Kept = { url: string; keyName: string | null; keySet: boolean };

export function keptConnection(values: unknown, secrets: Pick<SecretListOutput["secrets"][number], "name" | "set">[], source: Source): Kept | undefined {
  const url = at(values, `compare.${source}.url`);
  const key = at(values, `compare.${source}.api_key`);
  const keyName = typeof key === "string" && key !== "" ? key : null;
  if ((typeof url !== "string" || url === "") && keyName === null) return undefined;
  return { url: typeof url === "string" ? url : "", keyName, keySet: keyName !== null && secrets.some((secret) => secret.name === keyName && secret.set) };
}

/** The address setup shows: the kept one until a person `edited` it. */
export const urlShown = (typed: Given[Source], kept: Kept | undefined, edited: boolean): string => (edited || typed.url ? typed.url : (kept?.url ?? ""));

/** One field typed over what they show. Back at what is kept, nothing is typed. */
export function connectionTyped(typed: Given[Source], kept: Kept | undefined, edited: boolean, key: "url" | "api_key", value: string): { typed: Given[Source]; edited: boolean } {
  const next = { ...typed, url: urlShown(typed, kept, edited), [key]: value };
  return next.url === kept?.url && next.api_key === "" ? { typed: { url: "", api_key: "" }, edited: false } : { typed: next, edited: true };
}

/** The Secret a new key is kept in: the field's own key. */
export const keyName = (source: Source) => `compare.${source}.api_key`;

/**
 * One connection's save: its address, and the key when one was typed, kept in the Secret the field
 * already names or in a new one of the field's name. No key typed keeps the one set.
 */
export function connectionSave(source: Source, url: string, typedKey: string, named?: string | null): SettingsSaveInput {
  const values: Record<string, unknown> = { [`compare.${source}.url`]: url.trim() };
  const secrets: Record<string, string> = {};
  if (typedKey !== "") {
    const name = named || keyName(source);
    values[`compare.${source}.api_key`] = name;
    secrets[name] = typedKey;
  }
  return { values, secrets };
}

/** Setup's Start in Shadow: saved as the switch turns on, so nothing after it runs in Active. */
export const START_IN_SHADOW: SettingsSaveInput = { values: { "server.mode": "shadow" } };

/**
 * One save of each source given as its Compare connection; undefined when none is. An address without a key
 * names no Secret, so the save refuses it there and then.
 */
export function connectionsSave(given: Given): SettingsSaveInput | undefined {
  const values: Record<string, unknown> = {};
  const secrets: Record<string, string> = {};
  for (const source of ["radarr", "sonarr"] as const) {
    const { url, api_key } = given[source];
    if (!url.trim()) continue;
    const saved = connectionSave(source, url, api_key);
    Object.assign(values, saved.values);
    Object.assign(secrets, saved.secrets);
  }
  return Object.keys(values).length > 0 ? { values, secrets } : undefined;
}
