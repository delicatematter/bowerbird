import { call } from "./api";
import { useLoad } from "./common";
import type { LiveMessage } from "./live";
import { kindsWord } from "./placement-rules";
import { Banner } from "./banner";
import { type BannerLine, invalidItemLine } from "./banner-lines";
import { DOWNLOADS_PATH } from "./pages/Downloads";
import { WARNINGS_PATH } from "./pages/Warnings";
import { ONBOARDING_PATH, stepPath, type Step } from "./onboarding";
import { useLocation } from "./router";
import type { ClientState, HardError, HardErrorKind, SystemInfoOutput, TrackersCause } from "./types";
import { CLIENT_SET_UP, DOWNLOAD_CLIENT_NAME, listWords, NO_CLIENT } from "./words";

/** Every kind but a Config file's, whose line names the file. */
type StateKind = Exclude<HardErrorKind, "config_item">;

/** Each banner is a sentence: what is wrong, then what it stops. `unset`: nothing is set, so no Warning stands behind it. */
const HARD_ERROR: Record<StateKind, { broken: string; unset?: string; to: string; fix: string }> = {
  download_client: { broken: "The download client is not available", to: "/settings/downloads", fix: DOWNLOAD_CLIENT_NAME },
  media_paths: {
    broken: "No Media path can be written to, so nothing can be added to the Library",
    unset: "No Media path is set, so nothing can be added to the Library",
    to: "/settings/storage",
    fix: "Media paths",
  },
  trackers: {
    broken: "No Tracker is working, so nothing can be searched",
    to: "/settings/trackers",
    fix: "Trackers",
  },
  media_path_defaults: { broken: "No Media path is the default", to: "/settings/storage", fix: "Media paths" },
};

/** The client's own state, as its Settings page says it. */
const CLIENT_BANNER: Record<ClientState, string> = {
  off: NO_CLIENT,
  down: "The download client is not answering",
  refused: "The download client refused the sign-in",
  error: "The download client answered with an error",
  ready: HARD_ERROR.download_client.broken,
};

const TRACKERS_BANNER: Record<TrackersCause, string> = {
  none_on: "No Tracker is turned on, so nothing can be searched",
  none_working: HARD_ERROR.trackers.broken,
};

function hardErrorLine(error: HardError): BannerLine {
  const { kind, client, config_item } = error;
  if (config_item) return invalidItemLine(config_item);
  const { to, fix } = HARD_ERROR[kind as StateKind];
  return { key: kind, text: hardErrorWords(error), to, fix: client === "off" ? CLIENT_SET_UP : fix };
}

function hardErrorWords({ kind, warning_ids, missing, client, trackers }: HardError): string {
  const { broken, unset } = HARD_ERROR[kind as StateKind];
  if (client) return CLIENT_BANNER[client];
  if (trackers) return TRACKERS_BANNER[trackers];
  if (missing.length > 0) return `${broken} for ${listWords(missing.map(kindsWord), "or")}, so they have nowhere to go`;
  return warning_ids.length === 0 && unset ? unset : broken;
}

// A Hard error is read off open Warnings and Config, so either changing may change it.
const changed = (change: LiveMessage) =>
  change.kind === "event" && (change.event.name.startsWith("warning_") || change.event.name === "config_applied");

/** Undefined until read. */
function useHardErrors(): HardError[] | undefined {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}), changed);
  return info.status === "ready" ? info.value.hard_errors : undefined;
}

/** The client's banner sentence while it is a Hard error: nothing can be taken. */
export function useClientDown(): string | undefined {
  const down = useHardErrors()?.find((error) => error.kind === "download_client");
  return down && hardErrorWords(down);
}

/** What keeps Active from downloading: no working download client, no working Tracker. */
export function useMissing(): string[] {
  return (useHardErrors() ?? []).filter(({ kind }) => kind === "download_client" || kind === "trackers").map(hardErrorWords);
}

/**
 * A page that says it already: Downloads heads with the state of a client that has an address; Warnings, its shown tab, lists the Warnings not dismissed;
 * setup's step line shows what is not set yet.
 */
function saidOnPage(error: HardError, path: string, query: URLSearchParams): boolean {
  if (path === ONBOARDING_PATH && (error.client === "off" || error.trackers === "none_on")) return true;
  if (path === DOWNLOADS_PATH) return error.kind === "download_client" && error.client !== "off";
  return path === WARNINGS_PATH && !query.has("show") && error.warning_ids.length > 0 && !error.dismissed;
}

/** In setup only its steps are open, so a line leads to the step that sets the same thing. */
const STEP_FOR: Record<string, Step> = { "/settings/downloads": "client_and_trackers", "/settings/storage": "paths", "/settings/trackers": "client_and_trackers" };

function inSetupLine(line: BannerLine): BannerLine {
  const step = STEP_FOR[line.to];
  return step ? { ...line, to: stepPath(step) } : line;
}

/** Above every page: what keeps Bowerbird from its work, each linked to where it is fixed. */
export function HardErrors({ inSetup }: { inSetup: boolean }) {
  const { path, query } = useLocation();
  const lines = useHardErrors()?.filter((error) => !saidOnPage(error, path, query)).map(hardErrorLine).map((line) => (inSetup ? inSetupLine(line) : line));
  return <Banner lines={lines} label="Hard errors" page={path} />;
}
