// Every page names a Tracker and a Tracker script by name, its id behind it.
import { call } from "./api";
import { useLoad } from "./common";
import type { LiveMessage } from "./live";
import type { SearchTerms, TrackerListOutput } from "./types";

// The `feed` Nudge too: a poll that signs in or has its key answered moves the Tracker's standing.
const trackerChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["config_applied", "sign_in_hold_cleared"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "feed");

export const useTrackerList = () => useLoad("tracker_list", () => call<TrackerListOutput>("tracker_list"), trackerChanged);

export type Names = {
  tracker: (id: string) => string;
  script: (id: string) => string;
  /** A Config item's: a Tracker's or a script's name, any other kind's id. */
  item: (kind: string, id: string) => string;
};

/** Names by id from `tracker_list`. A Tracker it lacks takes the name of the script with its id, as one just added; any other missing id reads as itself. */
export function namesOf(list: TrackerListOutput | undefined): Names {
  const script = (id: string) => list?.scripts.find((s) => s.id === id)?.name ?? id;
  const tracker = (id: string) => list?.trackers.find((t) => t.id === id)?.name ?? script(id);
  const item = (kind: string, id: string) => (kind === "tracker" ? tracker(id) : kind === "tracker_script" ? script(id) : id);
  return { tracker, script, item };
}

export function useNames(): Names {
  const listed = useTrackerList();
  return namesOf(listed.status === "ready" ? listed.value : undefined);
}

/** A name, its id behind it when they differ. */
export const Named = ({ id, name }: { id: string; name: string }) => (name === id ? <>{id}</> : <span title={id}>{name}</span>);

export function TrackerName({ id }: { id: string }) {
  return <Named id={id} name={useNames().tracker(id)} />;
}

/** Each Tracker a search asked, by name, with the terms it was sent. */
export function AskedTerms({ terms }: { terms: SearchTerms[] }) {
  return terms.map((one, index) => (
    <span key={index}>
      {index > 0 && ", "}
      <TrackerName id={one.indexer_id} /> <code>{one.terms}</code>
    </span>
  ));
}

/** Several Trackers, comma-joined. */
export function TrackerNames({ ids }: { ids: string[] }) {
  const names = useNames();
  return ids.map((id, index) => (
    <span key={index}>
      {index > 0 && ", "}
      <Named id={id} name={names.tracker(id)} />
    </span>
  ));
}
