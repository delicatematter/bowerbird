// Every page names a Tracker and an Adapter by name, its id behind it.
import { call } from "./api";
import { useLoad } from "./common";
import { configApplied, type LiveMessage } from "./live";
import { Link } from "./router";
import type { AdapterListOutput, TrackerListOutput } from "./types";

// The `feed` Nudge too: a poll that signs in or has its key answered moves the Tracker's standing. A Prowlarr
// read may name other sites left out and change no Tracker.
const trackerChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["config.updated", "tracker.auth_hold_cleared"].includes(change.event.name)) ||
  (change.kind === "nudge" && (change.nudge.name === "feed" || (change.nudge.name === "schedule" && change.nudge.schedule_id === "prowlarr_sync" && !change.nudge.running)));

export const useTrackerList = () => useLoad("tracker_list", () => call<TrackerListOutput>("tracker_list"), trackerChanged);

export const useAdapterList = () => useLoad("adapter_list", () => call<AdapterListOutput>("adapter_list"), configApplied);

export type Names = {
  tracker: (id: string) => string;
  adapter: (id: string) => string;
  /** A Config item's: a Tracker's or an Adapter's name, any other kind's id. */
  item: (kind: string, id: string) => string;
};

/** Names by id. A Tracker `trackers` lacks takes the name of the Adapter with its id, as one just added; any other missing id reads as itself. */
export function namesOf(trackers: TrackerListOutput | undefined, adapters: AdapterListOutput | undefined): Names {
  const adapter = (id: string) => adapters?.adapters.find((a) => a.id === id)?.name ?? id;
  const tracker = (id: string) => trackers?.trackers.find((t) => t.id === id)?.name ?? adapter(id);
  const item = (kind: string, id: string) => (kind === "tracker" ? tracker(id) : kind === "adapter" ? adapter(id) : id);
  return { tracker, adapter, item };
}

export function useNames(): Names {
  const trackers = useTrackerList();
  const adapters = useAdapterList();
  const names = namesOf(trackers.status === "ready" ? trackers.value : undefined, adapters.status === "ready" ? adapters.value : undefined);
  // No id stands in for a name still being read.
  return trackers.status === "loading" ? { ...names, tracker: () => "" } : names;
}

/** A name, its id behind it when they differ. */
export const Named = ({ id, name }: { id: string; name: string }) => (name === id ? <>{id}</> : <span title={id}>{name}</span>);

export function TrackerName({ id }: { id: string }) {
  return <Named id={id} name={useNames().tracker(id)} />;
}

/** Several Trackers, comma-joined; `link` gives each name's page. */
export function TrackerNames({ ids, link }: { ids: string[]; link?: (id: string) => string }) {
  const names = useNames();
  return ids.map((id, index) => {
    const named = <Named id={id} name={names.tracker(id)} />;
    return (
      <span key={index}>
        {index > 0 && ", "}
        {link ? <Link to={link(id)}>{named}</Link> : named}
      </span>
    );
  });
}
