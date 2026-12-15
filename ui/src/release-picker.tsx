// Pick release's list: what every Tracker has, best first, one row selected.
import { call } from "./api";
import { ErrorBox, Loading, useLoad } from "./common";
import type { ExternalIds, Kind, ListedRelease, ReleaseListOutput, Tag } from "./types";
import { PART_STATE_LABEL, qualityLead } from "./words";
import type { PickAt } from "./release-pick";

/** A Title in the Library, or one not added yet as the add dialog has it. */
export type ListFor =
  | { title_id: string }
  | { kind: Kind; ids: ExternalIds; profile_id: string; tags?: Tag[] };

export function ReleasePicker(props: {
  of: ListFor;
  at: PickAt;
  picked?: string;
  onPick: (name: string) => void;
}) {
  const { of, at, picked, onPick } = props;
  const key = `release_list:${JSON.stringify({ ...of, ...at })}`;
  // No live refresh: each load asks every Tracker, so it runs only when what is asked changes.
  const listed = useLoad(key, () => call<ReleaseListOutput>("release_list", { ...of, ...at }), false);
  if (listed.status === "loading") return <Loading />;
  if (listed.status === "failed") return <ErrorBox error={listed.error} />;
  const { releases, unsearched } = listed.value;
  return (
    <div className="release-pick">
      {releases.length === 0 ? (
        <p className="muted">Nothing found</p>
      ) : (
        <table className="list releases stack pick-list">
          <thead>
            <tr>
              <th aria-label="Pick" />
              <th>Release</th>
              <th>Tracker</th>
              <th>Quality</th>
              <th>Size</th>
              <th>Seeds</th>
            </tr>
          </thead>
          <tbody>
            {releases.map((release) => (
              <Row key={release.name} release={release} on={picked === release.name} onPick={onPick} />
            ))}
          </tbody>
        </table>
      )}
      {unsearched.length > 0 && <p className="field-error">Search failed: {unsearched.join(", ")}</p>}
    </div>
  );
}

function Row({ release, on, onPick }: { release: ListedRelease; on: boolean; onPick: (name: string) => void }) {
  return (
    <tr className={on ? "on" : undefined}>
      <td data-label="Pick">
        <button
          type="button"
          className={on ? "primary" : undefined}
          aria-pressed={on}
          disabled={!release.pickable}
          onClick={() => onPick(release.name)}
        >
          {on ? "Picked" : "Pick"}
        </button>
      </td>
      <td className="release-name" data-label="Release">
        <code className="release">{release.name}</code>
        {release.best && <span className="pill best">Best</span>}
        {release.held && <span className="pill">{PART_STATE_LABEL.available}</span>}
        {release.ruled_out && <span className={release.pickable ? "pill" : "pill pill-trouble"}>{release.ruled_out}</span>}
      </td>
      <td data-label="Tracker">{release.indexer_id}</td>
      <td data-label="Quality">{qualityLead(release.quality)}</td>
      <td data-label="Size">{release.size ?? ""}</td>
      <td data-label="Seeds" className="figure">
        {release.seeders ?? ""}
      </td>
    </tr>
  );
}
