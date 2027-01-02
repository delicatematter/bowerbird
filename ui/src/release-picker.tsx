// Choose's list: what every Tracker has, ranked by score.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { type FailedRead, type Loaded, toOperationError } from "./common";
import { readToday } from "./free-text";
import { onChange } from "./live";
import { trackerAnswers } from "./tracker-answers";
import { TrackerName } from "./tracker-names";
import { STATES } from "./states";
import type { ExternalIds, Kind, ListedRelease, RankedRelease, TitleListReleasesOutput, Tag } from "./types";
import { DOING_LABEL, JOB_OUTCOME_LABEL, RELEASE_ROW_LABEL, YOUR_FILES, dotJoined, noneRecommendedWords, reasonWords, sizeLabel, sizeTextLabel } from "./words";
import { clicked, listedOf, noneRecommended, notBetter, packsOnly, topRows, type Listed, type PickAt } from "./release-pick";
import { ReleaseTable, type ReleaseRowView } from "./release-table";

/** A Title in the Library, or one not added yet as the add dialog has it. */
export type ListFor =
  | { title_id: string }
  | { kind: Kind; ids: ExternalIds; profile_id: string; tags?: Tag[]; tags_removed?: Tag[] };

type Listing = TitleListReleasesOutput & { /** Releases of single episodes were left out of a whole season's list. */ singles: boolean };

export type TitleListReleases = { loaded: Loaded<Listing | undefined>; listed: Listed; /** A Tracker is still asked, with Releases listed or not. */ searching: boolean };

/** The list for `at`, asked only while `on`: the held file at once, then each Tracker's Releases as it answers. */
export function useReleaseList(of: ListFor, at: PickAt | undefined, on: boolean): TitleListReleases {
  const asked = on && at !== undefined;
  const key = asked ? JSON.stringify({ ...of, ...at }) : "";
  const [got, setGot] = useState<{ key: string; loaded: Loaded<Listing | undefined> }>();
  const [tick, setTick] = useState(0);
  const loaded: Loaded<Listing | undefined> = !asked ? { status: "ready", value: undefined } : got?.key === key ? got.loaded : { status: "loading" };
  const listed = listedOf(
    loaded.status === "ready" ? { status: "ready", asking: loaded.value?.asking ?? [], releases: loaded.value?.releases ?? [] } : loaded,
  );
  const searching = loaded.status === "loading" || (loaded.status === "ready" && !!loaded.value?.asking.length);
  // The first ask for a film, a season or an episode asks the Trackers that failed before once more; the rest follow
  // it, as a page that waits or tries another Profile would search in a loop.
  const opened = useRef<string>(undefined);
  // Asked again only while the search runs: later, an ask could search every Tracker anew.
  const waiting = useRef(false);
  waiting.current = searching;
  useEffect(
    () =>
      onChange((change) => {
        if (waiting.current && (change.kind === "reload" || (change.kind === "nudge" && change.nudge.name === "release_list"))) setTick((n) => n + 1);
      }),
    [],
  );
  useEffect(() => {
    if (!asked) {
      opened.current = undefined;
      return;
    }
    const subject = JSON.stringify("title_id" in of ? [of.title_id, at] : [of.kind, of.ids, at]);
    const follow = opened.current === subject;
    opened.current = subject;
    let current = true;
    const show = (loaded: Loaded<Listing>) => current && setGot({ key, loaded });
    call<TitleListReleasesOutput>("title_list_releases", { ...of, ...at, progress: true, follow }).then(
      (list) => show({ status: "ready", value: packsOnly(list, at) }),
      (error: unknown) => {
        const retry = () => {
          opened.current = undefined;
          setGot({ key, loaded: { status: "failed", error: { ...failed, retrying: true } } });
          setTick((n) => n + 1);
        };
        const failed: FailedRead = { ...toOperationError(error), retry };
        show({ status: "failed", error: failed });
      },
    );
    return () => {
      current = false;
    };
  }, [key, tick]);
  return { loaded, listed, searching };
}

/** The best one can be the running Download's: it reads Recommended, and why it cannot be chosen. */
const isRuledOut = (release: ListedRelease) => !(release.best && release.pickable) && release.ruled_out != null && readToday(release.ruled_out) !== RELEASE_ROW_LABEL.maybe;

/** Why Choose lists nothing, in a word or two; null over a list, whose rows say it all, and while Trackers are asked. */
export function headWords(list: TitleListReleases): string | null {
  if (list.loaded.status !== "ready" || !list.loaded.value) return null;
  const { asking, out, releases, singles, terms, unsearched } = list.loaded.value;
  if (!out) return STATES.unreleased.word;
  if (releases.length > 0 || asking.length > 0) return null;
  if (singles) return "No season pack";
  return JOB_OUTCOME_LABEL[trackerAnswers(terms, unsearched).every(({ failed }) => failed) ? "failed" : "nothing_found"];
}

/** What is held, then the Releases to pick from, by score. A click picks one, and a second click unpicks it. `season`: a whole one is asked for. */
export function ReleasePicker({ list, season, picked, onPick }: { list: TitleListReleasesOutput; season: boolean; picked?: string; onPick: (release: ListedRelease | undefined) => void }) {
  const { asking, releases, held_file: held } = list;
  const searching = asking.length > 0;
  const [all, setAll] = useState(false);
  const shown = topRows(
    releases.map((release) => listedRow(release, picked === release.name, () => onPick(clicked(release, picked)))),
    all,
  );
  const none = noneRecommended(releases);
  return (
    <div className="release-pick">
      {searching ? <p className="muted">{DOING_LABEL.Search}</p> : none !== undefined && <p>{noneRecommendedWords(none)}</p>}
      {(held || releases.length > 0) && <ReleaseTable quality score picks rows={[...(held ? [heldRow(held, season)] : []), ...shown]} />}
      {shown.length < releases.length && <ButtonSecondary onClick={() => setAll(true)}>Show all {releases.length}</ButtonSecondary>}
    </div>
  );
}

function listedRow(release: ListedRelease, picked: boolean, onToggle: () => void): ReleaseRowView {
  // One only no better than the held file has no reason in its row, unless it cannot be picked.
  const better = notBetter(release);
  const reason = isRuledOut(release) && !(better && release.pickable);
  const { chosen, best, same, maybe } = RELEASE_ROW_LABEL;
  const is = release.best ? best : release.held ? same : readToday(release.ruled_out) === maybe && maybe;
  return {
    name: release.name,
    tracker: <TrackerName id={release.tracker_id} />,
    sizeText: sizeTextLabel(release.size),
    seeders: release.seeders,
    quality: release.quality,
    score: release.score,
    state: dotJoined([picked && chosen, is]) || undefined,
    held: false,
    picked,
    recommended: release.best,
    // Faded as a button that is off: one a Rule refuses can still be chosen.
    out: !release.pickable,
    fewSeeders: release.rule === "min_seeders",
    reason: reason && (better ? reasonWords(better.reason) : release.ruled_out),
    onToggle: release.pickable ? onToggle : undefined,
  };
}

const heldRow = (held: RankedRelease, season: boolean): ReleaseRowView => ({
  name: held.name,
  tracker: held.tracker_id && <TrackerName id={held.tracker_id} />,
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
