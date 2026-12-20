// Pick Release's list: what every Tracker has, best first; a row picked for Add, or taken at once.
import { Fragment, type ReactNode, type Ref, useEffect, useState } from "react";
import { call } from "./api";
import { ErrorBox, Loading, StatePill, useAction, useLoad, type Loaded, ReleaseName, sameRelease } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { Comparisons } from "./comparison";
import { Help } from "./help";
import { useClientDown } from "./hard-errors";
import { useFocusBack } from "./panel";
import { AskedTerms, TrackerName, TrackerNames } from "./tracker-names";
import type { ExternalIds, Kind, ListedRelease, NotSearched, ReleaseListOutput, Tag, WantSearchOutput } from "./types";
import { JOB_OUTCOME_LABEL, PART_STATE_LABEL, RELEASE_CHOICE_LABEL, RULED_OUT_LABEL, WANT_STATE_LABEL, qualityLeadAndHdr, sizeTextLabel } from "./words";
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

/** Best, then the Releases that fit, then those ruled out: one body each, in the served order. */
function groupsOf(releases: ListedRelease[]) {
  return [
    { group: "best", rows: releases.filter((release) => release.best) },
    { group: "fits", rows: releases.filter((release) => !release.best && !isRuledOut(release)) },
    { group: "ruled-out", rows: releases.filter(isRuledOut) },
  ].filter(({ rows }) => rows.length > 0);
}

/** The add dialog picks a Release for Add to take; a Title's or Want's panel takes it at once. */
type Choice =
  | { picked?: string; onPick: (name: string) => void }
  | { take: { busy: boolean; blocked: boolean; onTake: (name: string) => void } };

export function ReleasePicker(props: { list: ReleaseListOutput } & Choice) {
  const { list } = props;
  const { releases, unsearched, terms, running_release: running } = list;
  // A Take over a running Download asks first, naming both (BEHAVIORS.md 1.24); every other Take is one click.
  const confirm = useConfirm<string>();
  const [asked, setAsked] = useState<string>();
  const take = "take" in props ? props.take : undefined;
  const pick = "onPick" in props ? props : undefined;
  const choose = (name: string) => {
    if (!("take" in props)) return props.onPick(name);
    if (!running) return props.take.onTake(name);
    setAsked(name);
    confirm.ask(name);
  };
  return (
    <div className="release-pick">
      {releases.length > 0 && (
        <table className="list releases stack pick-list">
          <thead>
            <tr>
              <th aria-label={take ? "Take" : "Pick"} />
              <th>Release</th>
              <th>Tracker</th>
              <th>Quality</th>
              <th>Size</th>
              <th>Seeds</th>
            </tr>
          </thead>
          {groupsOf(releases).map(({ group, rows }) => (
            <tbody key={group} className={group}>
              {group === "ruled-out" && (
                <tr className="pick-group">
                  <th colSpan={COLUMNS} scope="rowgroup">
                    {RULED_OUT_LABEL}
                  </th>
                </tr>
              )}
              {rows.map((release) => (
                <Fragment key={release.name}>
                  <Row
                    release={release}
                    verb={take ? "Take" : "Pick"}
                    on={pick?.picked === release.name}
                    busy={!!take?.busy || !!take?.blocked || confirm.asking !== undefined}
                    opener={asked === release.name ? confirm.opener : undefined}
                    onChoose={choose}
                  />
                  {take && running && confirm.asking === release.name && (
                    <tr className="confirm-row">
                      <td colSpan={COLUMNS}>
                        <Confirm
                          as="span"
                          action="Replace"
                          busy={take.busy}
                          onConfirm={() => take.onTake(release.name)}
                          onBack={confirm.back}
                        >
                          Replace <ReleaseName name={running} /> with <ReleaseName name={release.name} />?
                        </Confirm>
                      </td>
                    </tr>
                  )}
                </Fragment>
              ))}
            </tbody>
          ))}
        </table>
      )}
      {releases.length === 0 && terms.length > 0 && (
        <p className="muted">
          Asked <AskedTerms terms={terms} />
        </p>
      )}
      {unsearched.length > 0 && <p className="trouble">Search failed: <TrackerNames ids={unsearched} /></p>}
    </div>
  );
}

const COLUMNS = 6;

/**
 * Pick Release on a stored Title: the list for `at`, each row taking its Release in one click. The panel comes
 * into view as it opens and again once its list is in, moving the page only as far as it must. Its root takes focus
 * as it opens, not its first control: on a Want or a Warning with no children that control would be Close.
 */
export function PickPanel(props: {
  heading: ReactNode;
  list: ReleaseList;
  take: (name: string) => Promise<WantSearchOutput>;
  onTaken: (answer: WantSearchOutput) => void;
  onClose: () => void;
  children?: ReactNode;
}) {
  const { heading, list, take, onTaken, onClose, children } = props;
  const { pending: busy, error, run } = useAction();
  const [refused, setRefused] = useState<NotSearched>();
  const panel = useFocusBack<HTMLElement>(onClose);
  const status = list.loaded.status;
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);
  // `useFocusBack` brings the panel into view as it opens; the list it grows by once loaded is brought in here.
  useEffect(() => {
    if (status !== "loading") panel.current?.scrollIntoView({ block: "nearest" });
  }, [status]);
  const head = headWords(list);
  // One rule for every row: with the client down nothing can be taken, and the cause shows once here.
  const clientDown = useClientDown();
  const onTake = (name: string) => {
    setRefused(undefined);
    run(
      () => take(name),
      (answer) => (answer.not_searched ? setRefused(answer.not_searched) : onTaken(answer)),
    );
  };
  return (
    <section className="panel pick-panel" ref={panel} tabIndex={-1}>
      <h2>{heading}</h2>
      {children}
      {list.loaded.status === "loading" && <Loading />}
      {list.loaded.status === "failed" && <ErrorBox error={list.loaded.error} />}
      {head && <p className="muted">{head}</p>}
      {clientDown && list.loaded.status === "ready" && !!list.loaded.value?.releases.length && <p className="trouble">{clientDown}</p>}
      {list.loaded.status === "ready" && list.loaded.value && (
        <ReleasePicker list={list.loaded.value} take={{ busy, blocked: !!clientDown, onTake }} />
      )}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        {refused && <StatePill state={refused} label={WANT_STATE_LABEL[refused]} />}
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </section>
  );
}

function Row(props: {
  release: ListedRelease;
  verb: "Pick" | "Take";
  on: boolean;
  busy: boolean;
  opener?: Ref<HTMLButtonElement>;
  onChoose: (name: string) => void;
}) {
  const { release, verb, on, busy, opener, onChoose } = props;
  const ruledOut = isRuledOut(release);
  return (
    <tr className={on ? "on" : ruledOut ? "off" : undefined}>
      <td>
        <button
          ref={opener}
          type="button"
          className={on ? "primary" : undefined}
          aria-pressed={verb === "Pick" ? on : undefined}
          disabled={!release.pickable || busy}
          onClick={() => onChoose(release.name)}
        >
          {on ? "Picked" : ruledOut && release.pickable ? `${verb} anyway` : verb}
        </button>
      </td>
      <td className="release-name" data-label="Release">
        <ReleaseName name={release.name} />
        {release.best && <span className="pill best">{RELEASE_CHOICE_LABEL.best}</span>}
        {release.held && <span className="pill">{PART_STATE_LABEL.available}</span>}
        {release.ruled_out && (
          <span className="ruled-out">
            {release.ruled_out}
            {!release.compared?.length && <Help text={release.reason ?? undefined} about={release.ruled_out} />}
          </span>
        )}
        <Comparisons compared={release.compared ?? []} />
      </td>
      <td data-label="Tracker">
        <TrackerName id={release.indexer_id} />
      </td>
      <td data-label="Quality">{qualityLeadAndHdr(release.quality)}</td>
      <td data-label="Size" className="pick-size">
        {sizeTextLabel(release.size)}
        {release.per_hour && <span className="per-hour">{release.size && " · "}{release.per_hour}</span>}
      </td>
      <td data-label="Seeds" className="figure">
        {release.seeders ?? ""}
      </td>
    </tr>
  );
}
