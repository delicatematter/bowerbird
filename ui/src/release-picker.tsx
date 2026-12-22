// Pick Release's list: what every Tracker has, ranked by score.
import { call } from "./api";
import { type Loaded, sameRelease, useLoad } from "./common";
import { Comparisons } from "./comparison";
import { Help } from "./help";
import { AskedTerms, TrackerName, TrackerNames } from "./tracker-names";
import type { ExternalIds, Kind, ListedRelease, RankedRelease, ReleaseListOutput, Tag } from "./types";
import { JOB_OUTCOME_LABEL, PART_STATE_LABEL, RELEASE_ROW_LABEL, sizeLabel, sizeTextLabel } from "./words";
import { listedOf, type Listed, type PickAt } from "./release-pick";
import { ReleaseTable, type ReleaseRowView } from "./release-table";

/** A Title in the Library, or one not added yet as the add dialog has it. */
export type ListFor =
  | { title_id: string }
  | { kind: Kind; ids: ExternalIds; profile_id: string; tags?: Tag[] };

export type ReleaseList = { loaded: Loaded<ReleaseListOutput | undefined>; listed: Listed };

/** The list for `at`, asked only while `on`. */
export function useReleaseList(of: ListFor, at: PickAt | undefined, on: boolean): ReleaseList {
  const asked = on && at !== undefined;
  const key = asked ? `release_list:${JSON.stringify({ ...of, ...at })}` : "release_list:off";
  // No live refresh: each load asks every Tracker, so it runs only when what is asked changes.
  const loaded = useLoad(key, async () => (asked ? call<ReleaseListOutput>("release_list", { ...of, ...at }) : undefined), false);
  const listed = listedOf(
    loaded.status === "ready" ? { status: "ready", releases: loaded.value?.releases ?? [] } : loaded,
  );
  return { loaded, listed };
}

const isRuledOut = (release: ListedRelease) => !release.best && release.ruled_out !== null;

/** Pick Release's head in a word or two: nothing out, nothing found, or none that fits. */
export function headWords(list: ReleaseList): string | null {
  if (list.loaded.status !== "ready" || !list.loaded.value) return null;
  const { out, releases, running_release } = list.loaded.value;
  if (!out) return PART_STATE_LABEL.unreleased;
  if (releases.length === 0) return JOB_OUTCOME_LABEL.nothing_found;
  const fits = (release: ListedRelease) =>
    release.best || (release.pickable && !isRuledOut(release)) || sameRelease(release.name, running_release);
  return releases.some(fits) ? null : JOB_OUTCOME_LABEL.none_fit;
}

/** The Releases to pick from, by score, the held file among them; the recommended one leads, as its Tracker's points may not count in it. A click picks one. */
export function ReleasePicker({ list, picked, onPick }: { list: ReleaseListOutput; picked?: string; onPick: (release: ListedRelease) => void }) {
  const { releases, unsearched, terms, held_file: held } = list;
  const rows = [...releases.map((release) => listedRow(release, picked, onPick)), ...(held ? [heldRow(held)] : [])].sort(
    (a, b) => Number(b.recommended) - Number(a.recommended) || (b.score ?? 0) - (a.score ?? 0),
  );
  return (
    <div className="release-pick">
      {releases.length > 0 && <ReleaseTable quality score picks rows={rows} />}
      {releases.length === 0 && terms.length > 0 && (
        <p className="muted">
          Asked <AskedTerms terms={terms} />
        </p>
      )}
      {unsearched.length > 0 && <p className="trouble">Search failed: <TrackerNames ids={unsearched} /></p>}
    </div>
  );
}

function listedRow(release: ListedRelease, picked: string | undefined, onPick: (release: ListedRelease) => void): ReleaseRowView {
  return {
    name: release.name,
    tracker: <TrackerName id={release.indexer_id} />,
    sizeText: sizeTextLabel(release.size),
    seeders: release.seeders,
    quality: release.quality,
    score: release.score,
    state: release.held ? RELEASE_ROW_LABEL.held : release.best ? RELEASE_ROW_LABEL.best : undefined,
    selected: picked === release.name,
    recommended: release.best,
    out: isRuledOut(release),
    fewSeeders: release.rule === "min_seeders",
    reason: release.ruled_out ? (
      <>
        {release.ruled_out}
        {!release.compared?.length && <Help text={release.reason ?? undefined} about={release.ruled_out} />}
      </>
    ) : undefined,
    extra: release.compared?.length ? <Comparisons compared={release.compared} /> : undefined,
    onToggle: release.pickable ? () => onPick(release) : undefined,
  };
}

const heldRow = (held: RankedRelease): ReleaseRowView => ({
  name: held.name,
  tracker: held.indexer_id && <TrackerName id={held.indexer_id} />,
  sizeText: held.bytes != null && sizeLabel(held.bytes),
  seeders: held.seeders,
  quality: held.quality,
  score: held.score.total,
  state: RELEASE_ROW_LABEL.held,
  selected: false,
  recommended: false,
  out: false,
  fewSeeders: false,
});
