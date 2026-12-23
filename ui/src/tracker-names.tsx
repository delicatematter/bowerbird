// Every page names a Tracker and an Adapter by name, its id behind it.
import { call } from "./api";
import { useLoad } from "./common";
import type { LiveMessage } from "./live";
import { Link } from "./router";
import type { AdapterListOutput, SearchTerms, TrackerListOutput } from "./types";
import { countOf } from "./words";

// The `feed` Nudge too: a poll that signs in or has its key answered moves the Tracker's standing.
const trackerChanged = (change: LiveMessage) =>
  (change.kind === "event" && ["config_applied", "sign_in_hold_cleared"].includes(change.event.name)) ||
  (change.kind === "nudge" && change.nudge.name === "feed");

export const useTrackerList = () => useLoad("tracker_list", () => call<TrackerListOutput>("tracker_list"), trackerChanged);

const adaptersChanged = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

export const useAdapterList = () => useLoad("adapter_list", () => call<AdapterListOutput>("adapter_list"), adaptersChanged);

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

/** Each Tracker a search asked, by name, with the terms it was sent and the Releases they brought. */
export function AskedTerms({ terms }: { terms: SearchTerms[] }) {
  return terms.map((one, index) => (
    <span key={index}>
      {index > 0 && ", "}
      <TrackerName id={one.indexer_id} /> <code>{one.terms}</code> · {countOf(one.releases, "Release")}
    </span>
  ));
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
