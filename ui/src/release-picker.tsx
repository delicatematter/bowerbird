// Pick release's list: what every Tracker has, best first, one row selected.
import { call } from "./api";
import { useLoad, type Loaded } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { TrackerName, TrackerNames } from "./tracker-names";
import type { ExternalIds, Kind, ListedRelease, ReleaseListOutput, Tag } from "./types";
import { PART_STATE_LABEL, qualityLead } from "./words";
import { listedOf, type Listed, type PickAt } from "./release-pick";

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

/** Why there is nothing to pick, in a word or two; null while there is. */
export function nothingWords(list: ReleaseList): string | null {
  if (list.listed !== "nothing" || list.loaded.status !== "ready" || !list.loaded.value) return null;
  const { out, releases } = list.loaded.value;
  if (!out) return PART_STATE_LABEL.unreleased;
  return releases.length === 0 ? "Nothing found" : "Nothing to pick";
}

export function ReleasePicker(props: { list: ReleaseListOutput; picked?: string; onPick: (name: string) => void }) {
  const { list, picked, onPick } = props;
  const { releases, unsearched, terms } = list;
  return (
    <div className="release-pick">
      {releases.length > 0 && (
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
      {releases.length === 0 && terms.length > 0 && (
        <p className="muted">
          Asked{" "}
          {terms.map((one, index) => (
            <span key={index}>
              {index > 0 && ", "}
              <TrackerName id={one.indexer_id} /> <code>{one.terms}</code>
            </span>
          ))}
        </p>
      )}
      {unsearched.length > 0 && <p className="field-error">Search failed: <TrackerNames ids={unsearched} /></p>}
    </div>
  );
}

/** Take for the picked Release. One replacing a running Download asks first, naming both. */
export function TakeButton(props: { running?: string | null; picked?: string; busy: boolean; onTake: () => void }) {
  const { running, picked, busy, onTake } = props;
  const confirm = useConfirm();
  if (running && picked && confirm.asking) {
    return (
      <Confirm as="span" back="Keep" busy={busy} onBack={confirm.back}>
        Replace <code className="release">{running}</code> with <code className="release">{picked}</code>?{" "}
        <button type="button" className="danger" disabled={busy} onClick={onTake}>
          Replace
        </button>
      </Confirm>
    );
  }
  return (
    <button
      ref={confirm.opener}
      type="button"
      className="primary"
      disabled={busy || !picked}
      onClick={running ? () => confirm.ask(true) : onTake}
    >
      Take
    </button>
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
      <td data-label="Tracker">
        <TrackerName id={release.indexer_id} />
      </td>
      <td data-label="Quality">{qualityLead(release.quality)}</td>
      <td data-label="Size">{release.size ?? ""}</td>
      <td data-label="Seeds" className="figure">
        {release.seeders ?? ""}
      </td>
    </tr>
  );
}
