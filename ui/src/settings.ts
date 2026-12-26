// The settings as every page reads them, and the download client among them.
import { call } from "./api";
import { useLoad } from "./common";
import { CLIENT_NAMES, clientIn } from "./download-client";
import type { LiveMessage } from "./live";
import type { SettingsGetOutput } from "./types";

export const settingsSaved = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "settings_saved"].includes(change.event.name);

export const useSettings = () => useLoad("settings_get", () => call<SettingsGetOutput>("settings_get", {}), settingsSaved);

/** The name of the download client in use, or what it is until that is read. */
export function useClientName(): string {
  const settings = useSettings();
  return settings.status === "ready" ? CLIENT_NAMES[clientIn(settings.value.values)] : "Download client";
}
