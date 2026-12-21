// Pick Release's list: what every Tracker has, best first; a row picked for Add, or taken at once.
import { type ReactNode, useEffect, useState } from "react";
import { call } from "./api";
import { ErrorBox, Loading, StatePill, useAction, useLoad, type Loaded, ReleaseName, sameRelease } from "./common";
import { Confirm, useConfirm } from "./confirm";
import { Comparisons } from "./comparison";
import { Help } from "./help";
import { useClientDown } from "./hard-errors";
import { useFocusBack } from "./panel";
import { AskedTerms, TrackerName, TrackerNames } from "./tracker-names";
import type { ExternalIds, Kind, ListedRelease, NotSearched, ReleaseListOutput, Tag, WantSearchOutput } from "./types";
import { JOB_OUTCOME_LABEL, PART_STATE_LABEL, WANT_STATE_LABEL, sizeTextLabel } from "./words";
import { listedOf, type Listed, type PickAt } from "./release-pick";
import { ReleaseTable } from "./release-table";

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
  const busy = !!take?.busy || !!take?.blocked || confirm.asking !== undefined;
  const verb = take ? "Take" : "Pick";
  return (
    <div className="release-pick">
      {releases.length > 0 && (
        <ReleaseTable
          quality
          score={false}
          action={verb}
          rows={releases.map((release) => {
            const out = isRuledOut(release);
            const on = pick?.picked === release.name;
            const few = release.rule === "min_seeders";
            return {
              name: release.name,
              tracker: <TrackerName id={release.indexer_id} />,
              sizeText: sizeTextLabel(release.size),
              seeders: release.seeders,
              quality: release.quality,
              selected: release.held || on,
              recommended: release.best,
              out,
              fewSeeders: few,
              reason:
                release.ruled_out && !few ? (
                  <>
                    {release.ruled_out}
                    {!release.compared?.length && <Help text={release.reason ?? undefined} about={release.ruled_out} />}
                  </>
                ) : undefined,
              extra: release.compared?.length ? <Comparisons compared={release.compared} /> : undefined,
              action: (
                <button
                  ref={asked === release.name ? confirm.opener : undefined}
                  type="button"
                  aria-pressed={verb === "Pick" ? on : undefined}
                  aria-label={`${verb} ${release.name}`}
                  disabled={!release.pickable || busy}
                  onClick={() => choose(release.name)}
                >
                  {on ? "Picked" : out && release.pickable ? `${verb} anyway` : verb}
                </button>
              ),
              open: !!take && !!running && confirm.asking === release.name,
              expansion: take && running && (
                <Confirm as="span" action="Replace" busy={take.busy} onConfirm={() => take.onTake(release.name)} onBack={confirm.back}>
                  Replace <ReleaseName name={running} /> with <ReleaseName name={release.name} />?
                </Confirm>
              ),
            };
          })}
        />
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
