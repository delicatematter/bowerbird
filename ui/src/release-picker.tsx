// Choose's list: what every Tracker has, ranked by score.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { type Loaded, toOperationError } from "./common";
import { onChange } from "./live";
import { TrackerName } from "./tracker-names";
import { STATES } from "./states";
import type { ExternalIds, Kind, ListedRelease, RankedRelease, TitleListReleasesOutput, Tag } from "./types";
import { JOB_OUTCOME_LABEL, RELEASE_ROW_LABEL, YOUR_FILES, reasonWords, sizeLabel, sizeTextLabel } from "./words";
import { clicked, listedOf, noneRecommended, notBetter, packsOnly, topRows, type Listed, type PickAt } from "./release-pick";
import { ReleaseTable, type ReleaseRowView } from "./release-table";

/** A Title in the Library, or one not added yet as the add dialog has it. */
export type ListFor =
  | { title_id: string }
  | { kind: Kind; ids: ExternalIds; profile_id: string; tags?: Tag[]; tags_removed?: Tag[] };

type Listing = TitleListReleasesOutput & { /** Releases of single episodes were left out of a whole season's list. */ singles: boolean };

export type TitleListReleases = { loaded: Loaded<Listing | undefined>; listed: Listed };

/** The list for `at`, asked only while `on`: the held file at once, each Tracker as it answers, then the Releases. */
export function useReleaseList(of: ListFor, at: PickAt | undefined, on: boolean): TitleListReleases {
  const asked = on && at !== undefined;
  const key = asked ? JSON.stringify({ ...of, ...at }) : "";
  const [got, setGot] = useState<{ key: string; loaded: Loaded<Listing | undefined> }>();
  const [tick, setTick] = useState(0);
  const loaded: Loaded<Listing | undefined> = !asked ? { status: "ready", value: undefined } : got?.key === key ? got.loaded : { status: "loading" };
  const listed = listedOf(
    loaded.status === "ready" ? { status: "ready", asking: loaded.value?.asking ?? [], releases: loaded.value?.releases ?? [] } : loaded,
  );
  // Asked again only while the search runs: later, an ask could search every Tracker anew.
  const waiting = useRef(false);
  waiting.current = listed === "loading";
  useEffect(
    () =>
      onChange((change) => {
        if (waiting.current && (change.kind === "reload" || (change.kind === "nudge" && change.nudge.name === "release_list"))) setTick((n) => n + 1);
      }),
    [],
  );
  useEffect(() => {
    if (!asked) return;
    let current = true;
    const show = (loaded: Loaded<Listing>) => current && setGot({ key, loaded });
    call<TitleListReleasesOutput>("title_list_releases", { ...of, ...at, progress: true }).then(
      (list) => show({ status: "ready", value: packsOnly(list, at) }),
      (error: unknown) => show({ status: "failed", error: toOperationError(error) }),
    );
    return () => {
      current = false;
    };
  }, [key, tick]);
  return { loaded, listed };
}

const isRuledOut = (release: ListedRelease) => !release.best && release.ruled_out != null && release.ruled_out !== RELEASE_ROW_LABEL.maybe;

/** Why Choose lists nothing, in a word or two; null over a list, whose rows say it all, and while Trackers are asked. */
export function headWords(list: TitleListReleases): string | null {
  if (list.loaded.status !== "ready" || !list.loaded.value) return null;
  const { asking, out, releases, singles } = list.loaded.value;
  if (!out) return STATES.unreleased.word;
  if (releases.length > 0 || asking.length > 0) return null;
  return singles ? "No season pack" : JOB_OUTCOME_LABEL.nothing_found;
}

/** What is held, then the Releases to pick from, by score. A click picks one, and a second click unpicks it. `season`: a whole one is asked for. */
export function ReleasePicker({ list, season, picked, onPick }: { list: TitleListReleasesOutput; season: boolean; picked?: string; onPick: (release: ListedRelease | undefined) => void }) {
  const { releases, held_file: held } = list;
  const [all, setAll] = useState(false);
  const shown = topRows(
    releases.map((release) => listedRow(release, picked === release.name, () => onPick(clicked(release, picked)))),
    all,
  );
  const none = noneRecommended(releases);
  return (
    <div className="release-pick">
      {none !== undefined && <p>{["Nothing recommended", none && reasonWords(none)].filter(Boolean).join(": ")}</p>}
      {(held || releases.length > 0) && <ReleaseTable quality score picks rows={[...(held ? [heldRow(held, season)] : []), ...shown]} />}
      {shown.length < releases.length && <ButtonSecondary onClick={() => setAll(true)}>Show all {releases.length}</ButtonSecondary>}
    </div>
  );
}

function listedRow(release: ListedRelease, picked: boolean, onToggle: () => void): ReleaseRowView {
  // One only no better than the held file has no reason in its row, unless it cannot be picked.
  const better = notBetter(release);
  const { chosen, best, same, maybe } = RELEASE_ROW_LABEL;
  return {
    name: release.name,
    tracker: <TrackerName id={release.indexer_id} />,
    sizeText: sizeTextLabel(release.size),
    seeders: release.seeders,
    quality: release.quality,
    score: release.score,
    state: picked ? chosen : release.best ? best : release.held ? same : release.ruled_out === maybe ? maybe : undefined,
    held: false,
    picked,
    recommended: release.best,
    out: !release.pickable || (isRuledOut(release) && !better),
    fewSeeders: release.rule === "min_seeders",
    reason: better ? reasonWords(better) : release.ruled_out,
    onToggle: release.pickable ? onToggle : undefined,
  };
}

const heldRow = (held: RankedRelease, season: boolean): ReleaseRowView => ({
  name: held.name,
  tracker: held.indexer_id && <TrackerName id={held.indexer_id} />,
  sizeText: held.bytes != null && sizeLabel(held.bytes),
  seeders: held.seeders,
  quality: held.quality,
  score: held.score.total,
  state: season ? YOUR_FILES : RELEASE_ROW_LABEL.held,
  held: true,
  recommended: false,
  out: false,
  fewSeeders: false,
});
