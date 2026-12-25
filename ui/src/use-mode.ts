import { call } from "./api";
import { useLoad } from "./common";
import type { Mode, SystemInfoOutput } from "./types";

/** The mode this process started in; a restart reads it again. */
export function useMode(): Mode | undefined {
  const info = useLoad(
    "system_info",
    () => call<SystemInfoOutput>("system_info", {}),
    () => false,
  );
  return info.status === "ready" ? info.value.mode : undefined;
}
