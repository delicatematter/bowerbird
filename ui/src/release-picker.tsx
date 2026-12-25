// Pick Release's list: what every Tracker has, ranked by score.
import { useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { type Loaded, useLoad } from "./common";
import { Comparisons } from "./comparison";
import { TrackerAnswers } from "./tracker-answers-table";
import { TrackerName } from "./tracker-names";
import { STATES } from "./states";
import type { ExternalIds, Kind, ListedRelease, RankedRelease, TitleListReleasesOutput, Tag } from "./types";
import { JOB_OUTCOME_LABEL, RELEASE_ROW_LABEL, capitalized, reasonWords, sizeLabel, sizeTextLabel } from "./words";
import { listedOf, packsOnly, topRows, type Listed, type PickAt } from "./release-pick";
import { ReleaseTable, type ReleaseRowView } from "./release-table";

/** A Title in the Library, or one not added yet as the add dialog has it. */
export type ListFor =
  | { title_id: string }
  | { kind: Kind; ids: ExternalIds; profile_id: string; tags?: Tag[]; tags_removed?: Tag[] };

type Listing = TitleListReleasesOutput & { /** Releases of single episodes were left out of a whole season's list. */ singles: boolean };

export type TitleListReleases = { loaded: Loaded<Listing | undefined>; listed: Listed };

/** The list for `at`, asked only while `on`. */
export function useReleaseList(of: ListFor, at: PickAt | undefined, on: boolean): TitleListReleases {
  const asked = on && at !== undefined;
  const key = asked ? `title_list_releases:${JSON.stringify({ ...of, ...at })}` : "title_list_releases:off";
  // No live refresh: each load asks every Tracker, so it runs only when what is asked changes.
  const loaded = useLoad(key, async () => (asked ? packsOnly(await call<TitleListReleasesOutput>("title_list_releases", { ...of, ...at }), at) : undefined), false);
  const listed = listedOf(
    loaded.status === "ready" ? { status: "ready", releases: loaded.value?.releases ?? [] } : loaded,
  );
  return { loaded, listed };
}

const isRuledOut = (release: ListedRelease) => !release.best && release.ruled_out !== null;

/** Ruled out by the rules, not only no better than the held file, which alone comes with its comparison: the Tuner's line. */
const isRefused = (release: ListedRelease) => isRuledOut(release) && !release.compared?.length;

/** Why Pick Release lists nothing, in a word or two; null over a list, whose rows say it all. */
export function headWords(list: TitleListReleases): string | null {
  if (list.loaded.status !== "ready" || !list.loaded.value) return null;
  const { out, releases, singles } = list.loaded.value;
  if (!out) return STATES.unreleased.word;
  if (releases.length > 0) return null;
  return singles ? "No season pack" : JOB_OUTCOME_LABEL.nothing_found;
}

/** The Releases to pick from, by score, the held file among them. A click picks one and opens how it compares. */
export function ReleasePicker({ list, picked, onPick }: { list: TitleListReleasesOutput; picked?: string; onPick: (release: ListedRelease) => void }) {
  const { releases, unsearched, terms, held_file: held } = list;
  const [open, setOpen] = useState<string>();
  const [all, setAll] = useState(false);
  const rowOf = (release: ListedRelease) => {
    const { compared, name, pickable, reason } = release;
    return listedRow(release, {
      picked: picked === name,
      open: open === name,
      onToggle: pickable || compared?.length || reason ? () => {
        setOpen(open === name ? undefined : name);
        if (pickable) onPick(release);
      } : undefined,
    });
  };
  const rows = [...releases.map(rowOf), ...(held ? [heldRow(held)] : [])];
  const shown = topRows(rows, all);
  return (
    <div className="release-pick">
      {releases.length > 0 && <ReleaseTable quality score picks rows={shown} />}
      {shown.length < rows.length && <ButtonSecondary onClick={() => setAll(true)}>Show all {rows.length}</ButtonSecondary>}
      <TrackerAnswers terms={terms} unsearched={unsearched} />
    </div>
  );
}

function listedRow(release: ListedRelease, row: { picked: boolean; open: boolean; onToggle?: () => void }): ReleaseRowView {
  return {
    name: release.name,
    tracker: <TrackerName id={release.indexer_id} />,
    sizeText: sizeTextLabel(release.size),
    seeders: release.seeders,
    quality: release.quality,
    score: release.score,
    state: release.held ? RELEASE_ROW_LABEL.held : release.ruled_out === RELEASE_ROW_LABEL.maybe ? RELEASE_ROW_LABEL.maybe : release.best ? RELEASE_ROW_LABEL.best : undefined,
    current: release.held,
    picked: row.picked,
    recommended: release.best,
    out: isRefused(release),
    fewSeeders: release.rule === "min_seeders",
    reason: release.ruled_out,
    open: row.open,
    expansion: release.compared?.length ? <Comparisons compared={release.compared} /> : release.reason && <p className="muted">{capitalized(reasonWords(release.reason))}</p>,
    onToggle: row.onToggle,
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
  current: true,
  recommended: false,
  out: false,
  fewSeeders: false,
});
