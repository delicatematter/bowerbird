// A Prowlarr whose indexers are Trackers here. Kept apart from the pages so node --test can import it without JSX.
import { at } from "./tree.ts";
import type { SettingsSaveInput } from "./types";

export const PROWLARR = "Prowlarr";

/** What the add form has picked in place of a new Tracker's id: no id holds a `:`. */
export const PICKED_PROWLARR = "prowlarr:";

/** The connection's settings, in the order its form asks for them. */
export const PROWLARR_KEYS = ["prowlarr.url", "prowlarr.api_key"];

/** The address of the Prowlarr connected, if one is. */
export function prowlarrUrl(values: unknown): string | undefined {
  const url = at(values, "prowlarr.url");
  return typeof url === "string" && url !== "" ? url : undefined;
}

/** The address and key a save would store, for `prowlarr_test`, which keeps neither. */
export function prowlarrTyped({ values, secrets }: SettingsSaveInput): { url: string; api_key?: string } {
  const key = secrets?.[String(values?.[PROWLARR_KEYS[1]])];
  return { url: String(values?.[PROWLARR_KEYS[0]] ?? ""), api_key: typeof key === "string" ? key : undefined };
}

/** Null, not a reset: a key left out would take its Secret again while that is set. */
export const PROWLARR_REMOVED: SettingsSaveInput = { values: Object.fromEntries(PROWLARR_KEYS.map((key) => [key, null])) };

/** Whether a Tracker's item is one of Prowlarr's indexers. */
export const throughProwlarr = (item: unknown) => typeof at(item, "prowlarr") === "number";

/** A Site row a person may set on a Tracker that is Prowlarr's: the others follow Prowlarr. */
export const isPersons = (key: string) => ["enabled", "proxy", "hit_and_run_threshold"].includes(key);
