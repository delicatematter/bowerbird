// The settings as every page reads them, and the download client among them.
import { call } from "./api";
import { useLoad } from "./common";
import { CLIENT_NAMES, clientIn } from "./download-client";
import { configApplied } from "./live";
import type { SettingsGetOutput } from "./types";

/** How long a new Token lasts. */
export const TOKEN_LIFETIME = "auth.token_lifetime";

export const useSettings = () => useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), configApplied);

/** The name of the download client in use, or what it is until that is read. */
export function useClientName(): string {
  const settings = useSettings();
  return settings.status === "ready" ? CLIENT_NAMES[clientIn(settings.value.values)] : "Download client";
}
