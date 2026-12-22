// The head of a Title's page and of its Want's page, drawn once for both (#2005): poster, name, the one row of
// actions, Tags, then the page's facts. Every action is in the row on both pages, offered by the same rules.
import { type FormEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { call } from "./api";
import { AskAgain, CancelWant } from "./cancel-want";
import { AttemptFacts, ErrorBox, KindTag, Loading, Poster, ReleaseName, Tags, mediaPathPage, useAction, useLoad, useMediaPaths, Year } from "./common";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { Confirm } from "./confirm";
import { Help } from "./help";
import { FieldError, judged } from "./fields";
import { named } from "./live";
import { MissedWords, missedMore } from "./missed-words";
import { say, titleNamed } from "./notice";
import { hasTag, TAG_MAX_CHARS, tagOf, tagSuggestions, tagTooLong, typedTag } from "./placement-rules";
import type { PickAt } from "./release-pick";
import { useFocusBack } from "./panel";
import { heldRunningSeconds, offersRematch, rematchInput } from "./rematch";
import { Link, navigate } from "./router";
import type {
  DatedPart,
  DownloadProgress,
  MatchAttemptListOutput,
  Missed,
  OperationError,
  Part,
  PlacementExplainOutput,
  TagListOutput,
  Title,
  TitleFile,
  TitleMetadata,
  TitleRefreshOutput,
  TitleMoveOutput,
  TitleRemoveOutput,
  Want,
  WantDetail,
  WantGetOutput,
  WantSearchOutput,
  WantState,
} from "./types";
import { TitleSearch, picksChanged } from "./unmatched";
import { asks } from "./scope-adding";
import { offers } from "./want-actions";
import {
  BY_RULES_LABEL,
  DOWNLOAD_WORDS,
  METADATA_SOURCE_LABEL,
  MOVE_METHOD_LABEL,
  MOVE_REFUSED_LABEL,
  NO_MEDIA_PATH_LABEL,
  RELEASE_CHOICE_LABEL,
  REMOVED_LABEL,
  SHOW_STATUS_LABEL,
  TASK_WORDS,
  notSearchedLabel,
  episodesLabel,
  isShow,
  durationLabel,
  partNumbers,
  removeTitleQuestion,
  sizeLabel,
  withoutYear,
} from "./words";

/** `facts` sits on the right. */
export function TitleHead(props: {
  title: Title;
  /** A film's running time, in the facts line. */
  minutes?: number;
  /** Where the poster leads; the name is never a link. */
  posterTo?: string;
  /** A line under the facts line, such as why the Title has no match. */
  lead?: ReactNode;
  /** What the page shows of the Title, when it is not the Title itself: the browser title says it (`page-name.ts`). */
  page?: string;
  actions: ReactNode;
  /** The panel a head button opened, under the buttons (`HeadPanels`). */
  panel?: ReactNode;
  facts: ReactNode;
}) {
  const { title, minutes, posterTo, lead, actions, panel, facts, page } = props;
  const show = isShow(title.kind);
  return (
    <header className="title-head">
      {posterTo ? (
        <Link to={posterTo} className="gate">
          <Poster url={title.poster} />
        </Link>
      ) : (
        <div className="gate">
          <Poster url={title.poster} />
        </div>
      )}
      <div>
        <h1 data-page={page}>{withoutYear(title.name, title.year)}</h1>
        <p className="meta">
          <KindTag kind={title.kind} />
          <Year year={title.year} />
          {show && title.status && <span>{SHOW_STATUS_LABEL[title.status]}</span>}
          {!show && minutes != null && <span className="figure">{durationLabel(minutes * 60)}</span>}
          {show && title.ids.tvdb_id != null ? (
            <a href={`https://thetvdb.com/dereferrer/series/${title.ids.tvdb_id}`} target="_blank" rel="noreferrer">
              {METADATA_SOURCE_LABEL.tvdb}
            </a>
          ) : (
            title.ids.tmdb_id != null && (
              <a href={`https://www.themoviedb.org/${show ? "tv" : "movie"}/${title.ids.tmdb_id}`} target="_blank" rel="noreferrer">
                {METADATA_SOURCE_LABEL.tmdb}
              </a>
            )
          )}
          {title.ids.imdb_id && (
            <a href={`https://www.imdb.com/title/${title.ids.imdb_id}/`} target="_blank" rel="noreferrer">
              IMDb
            </a>
          )}
          <Link to={`/activity?title=${title.id}`}>Activity</Link>
        </p>
        {lead}
        <div className="actions head-actions">{actions}</div>
        {panel}
        <TagEditor title={title} />
      </div>
      {facts}
    </header>
  );
}

/** The panel a head button has open: Pick Release at a film, season or episode, Change match, Move to or Remove. */
export type HeadPanel = { pick: PickAt } | { rematch: true } | { move: true } | { remove: true } | undefined;

/**
 * Ask again, Search now, Pick Release, Change match…, Cancel Want…, Move to… and Remove…, each where its rule offers it.
 * A button that opens a panel stays, pressed, while its panel is open; a second click closes it.
 */
export function HeadActions(props: {
  title: Title;
  want: Want | WantDetail | null;
  parts: DatedPart[];
  downloads: DownloadProgress[];
  panel: HeadPanel;
  onPanel: (panel: HeadPanel) => void;
  onCanceled?: () => void;
  /** The served Want state the page's other `want_get` reads key on, so the page makes one read. */
  wantState?: WantState | null;
}) {
  const { title, want, parts, downloads, panel, onPanel, onCanceled, wantState } = props;
  const detail = useWantDetail(want, wantState);
  const plan = useSearchPlan(title);
  const refused = plan?.not_searched != null;
  const wantable = offersRematch(title, want);
  const show = isShow(title.kind);
  const pickable = wantable && (!want || offers(want.state, "pick")) && (show ? parts.some((part) => part.season != null && part.state !== "skipped" && part.out) : !!parts[0]?.out);
  const picking = panel !== undefined && "pick" in panel;
  const rematching = panel !== undefined && "rematch" in panel;
  const moving = panel !== undefined && "move" in panel;
  const removing = panel !== undefined && "remove" in panel;
  return (
    <>
      {want && detail?.ask_again && offers(want.state, "ask_again") && <AskAgain want={want} scope={detail.ask_again} />}
      <SearchNow title={title} want={want} parts={parts} planned={plan?.part_ids ?? []} refused={refused} />
      {/* No search can run: a pick would list nothing, so no button. */}
      {pickable && (!refused || picking) && (
        <button type="button" aria-pressed={picking} onClick={() => onPanel(picking ? undefined : { pick: {} })}>
          {RELEASE_CHOICE_LABEL.pick}
        </button>
      )}
      {wantable && <ChangeMatch title={title} open={rematching} onToggle={() => onPanel(rematching ? undefined : { rematch: true })} />}
      {want && offers(want.state, "cancel") && <CancelWant want={want} downloads={downloads} onChanged={onCanceled} />}
      {parts.some((part) => part.state === "available") && (
        <button type="button" aria-pressed={moving} onClick={() => onPanel(moving ? undefined : { move: true })}>
          Move to…
        </button>
      )}
      {/* At the row's far end, apart from the routine actions. */}
      <button type="button" className="head-remove" aria-pressed={removing} onClick={() => onPanel(removing ? undefined : { remove: true })}>
        Remove…
      </button>
    </>
  );
}

/** Change match, Move to and Remove open here, under the head's buttons; Pick Release opens where it was asked. */
export function HeadPanels(props: { title: Title; want: Want | WantDetail | null; files: TitleFile[]; panel: HeadPanel; onPanel: (panel: HeadPanel) => void }) {
  const { title, want, files, panel, onPanel } = props;
  const close = () => onPanel(undefined);
  if (panel === undefined) return null;
  if ("rematch" in panel) return <Rematch title={title} files={files} onDone={close} />;
  if ("move" in panel) return <MoveTo title={title} onDone={close} />;
  if ("remove" in panel) return <Remove title={title} wanted={!asks(want)} onDone={close} />;
  return null;
}

/** The Want's full read, as `want_get` serves it; the Want itself when it already is one. */
export function useWantDetail(want: Want | WantDetail | null, state?: WantState | null): WantDetail | undefined {
  const full = want && "missed" in want ? want : undefined;
  // Keyed by the served state as well, so a Download's new word, which re-reads only `title_get`, moves it too.
  const key = want && !full ? `want_get:${want.id}:${state ?? want.state}` : "want_get:none";
  const loaded = useLoad(
    key,
    async () => (want && !full ? (await call<WantGetOutput>("want_get", { want_id: want.id })).want : null),
    (change) =>
      key !== "want_get:none" &&
      (change.kind === "event" ? change.event.name !== "feed_gap" : change.kind === "nudge" && change.nudge.name === "job"),
  );
  return full ?? (loaded.status === "ready" ? (loaded.value ?? undefined) : undefined);
}

/** Which Parts a search now would search, and why it would search none. */
function useSearchPlan(title: Title): WantSearchOutput | undefined {
  const loaded = useLoad(
    `want_search:plan:${title.id}`,
    () => call<WantSearchOutput>("want_search", { title_id: title.id, plan: true }),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "job") ||
      (change.kind === "event" && (named(change.event).titles.includes(title.id) || change.event.name === "config_applied")),
  );
  return loaded.status === "ready" ? loaded.value : undefined;
}

/** Why a search started nothing; Already running only when no other cause holds. */
export function searchedNotice({ jobs, not_searched }: WantSearchOutput): string | undefined {
  if (not_searched) return notSearchedLabel(not_searched);
  return jobs.length === 0 ? "Already running" : undefined;
}

/**
 * Search now for what is missing, where the Want's state offers it, and for a held file the Profile wants better
 * than (#640), Want or not. Without a Tracker it stays, off: the state says why.
 */
function SearchNow(props: { title: Title; want: Want | null; parts: Part[]; planned: Part["id"][]; refused: boolean }) {
  const { title, want, parts, planned, refused } = props;
  // Nothing is searched until the Want is matched (BEHAVIORS.md 1.2).
  if (want && !want.matched) return null;
  const missing = !!want?.matched && offers(want.state, "search") && parts.some((part) => part.state === "missing");
  const better = parts.some((part) => part.state === "available" && planned.includes(part.id));
  if (!missing && !better) return null;
  return <SearchNowButton title={title} disabled={refused} />;
}

/** The one Search now button: the Title's page and a Stopped Want's card draw it. */
export function SearchNowButton({ title, disabled }: { title: Title; disabled?: boolean }) {
  const action = useAction();
  const search = () =>
    action.run(
      () => call<WantSearchOutput>("want_search", { title_id: title.id }),
      (answer) => {
        const word = searchedNotice(answer);
        if (word) say({ word, ...titleNamed(title) });
      },
    );
  return (
    <>
      <button type="button" disabled={action.pending || disabled} onClick={search}>
        Search now
      </button>
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Why the worker left a Title taken in from disk without details, if it did. */
export function useAttempt(title: Title) {
  return useLoad(
    `match_attempt_list:title:${title.id}`,
    () => call<MatchAttemptListOutput>("match_attempt_list", { title_id: title.id, limit: 1 }),
    picksChanged,
  );
}

/** Not offered while the Match panel is the picker: the worker has not matched it. */
function ChangeMatch({ title, open, onToggle }: { title: Title; open: boolean; onToggle: () => void }) {
  const loaded = useAttempt(title);
  if (loaded.status !== "ready" || loaded.value.items.length > 0) return null;
  return (
    <button type="button" aria-pressed={open} onClick={onToggle}>
      Change match…
    </button>
  );
}

/** Pick another entry for a matched Title; its files and Want stay. Opens on its name field; Escape gives focus back to Change match. */
function Rematch({ title, files, onDone }: { title: Title; files: TitleFile[]; onDone: () => void }) {
  const pick = useAction();
  const panel = useFocusBack<HTMLElement>(onDone);
  useEffect(() => panel.current?.querySelector("input")?.focus(), []);
  const choose = (picked: TitleMetadata) => pick.run(() => call<TitleRefreshOutput>("title_refresh", rematchInput(title, picked)), onDone);
  return (
    <section ref={panel} className="panel">
      <h2>Change match</h2>
      <TitleSearch
        kinds={[title.kind]}
        first={{ kind: title.kind, name: title.name, year: "" }}
        onPick={choose}
        onClose={onDone}
        busy={pick.pending}
        matchedTitleId={title.id}
        heldSeconds={isShow(title.kind) ? undefined : heldRunningSeconds(files)}
      />
      {pick.error && <ErrorBox error={pick.error} />}
    </section>
  );
}

/**
 * Move to (#2128): `title_move`'s plan for the Media path picked, then the move it showed. Nothing is picked until the person picks (#2194): until then only what holds for every pick shows.
 */
function MoveTo({ title, onDone }: { title: Title; onDone: () => void }) {
  const [plan, setPlan] = useState<TitleMoveOutput>();
  const [chosen, setChosen] = useState<string>();
  const planning = useAction();
  const moving = useAction();
  const busy = planning.pending || moving.pending;
  const panel = useFocusBack<HTMLElement>(onDone);
  const select = useId();
  const preview = (to?: string) =>
    planning.run(() => call<TitleMoveOutput>("title_move", { title_id: title.id, plan: true, ...(to ? { media_path_id: to } : {}) }), setPlan);
  useEffect(() => {
    void preview();
  }, []);
  // A refused apply plans the pick again, so Move applies only what is shown.
  const apply = (shown: TitleMoveOutput) =>
    moving
      .run(
        () => call<TitleMoveOutput>("title_move", { title_id: title.id, media_path_id: shown.to, files: shown.files }),
        () => {
          onDone();
          say({ word: TASK_WORDS.queued, ...titleNamed(title) });
        },
      )
      .then((moved) => {
        if (!moved) void preview(shown.to);
      });
  // The plan for the pick only: the one before it, or a failed re-plan's, is for another Media path.
  const shown = chosen !== undefined && plan?.to === chosen ? plan : undefined;
  return (
    <section ref={panel} className="panel">
      <h2>Move to</h2>
      {!plan && planning.pending && <Loading />}
      {plan && (
        <div className="move-to">
          <dl className="facts">
            <dt>
              <label htmlFor={select}>Media path</label>
            </dt>
            <dd>
              <select
                id={select}
                autoFocus
                value={chosen ?? ""}
                disabled={busy}
                onChange={(e) => {
                  setChosen(e.target.value);
                  void preview(e.target.value);
                }}
              >
                {chosen === undefined && (
                  <option value="" disabled>
                    None
                  </option>
                )}
                {plan.offered.map((id) => (
                  <option key={id} value={id}>
                    {id === plan.by_rules ? `${id} · ${BY_RULES_LABEL}` : id}
                  </option>
                ))}
              </select>
            </dd>
          </dl>
          {plan.files.length > 0 && (
            <div className="table-scroll">
              <table className="stack">
                <thead>
                  <tr>
                    <th>File</th>
                    <th>Size</th>
                    {shown && <th>How</th>}
                  </tr>
                </thead>
                <tbody>
                  {plan.files.map((file) => (
                    <tr key={file.path}>
                      <td data-label="File">
                        {file.path}
                        {file.seeding && (
                          <>
                            {" "}
                            <span className="pill">{DOWNLOAD_WORDS.seeding}</span>
                          </>
                        )}
                      </td>
                      <td data-label="Size" className="figure">
                        {sizeLabel(file.bytes)}
                      </td>
                      {shown && <td data-label="How">{MOVE_METHOD_LABEL[file.method]}</td>}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {shown?.copies && (
            <dl className="facts">
              <dt>Needs</dt>
              <dd className="figure">{sizeLabel(shown.needs_bytes)}</dd>
              <dt>Free</dt>
              <dd className="figure">{shown.free_bytes == null ? "Unknown" : sizeLabel(shown.free_bytes)}</dd>
              {shown.deletes_folder && (
                <>
                  <dt>Deletes</dt>
                  <dd>
                    <code>{shown.deletes_folder}</code>
                  </dd>
                </>
              )}
            </dl>
          )}
          {shown && shown.refused.length > 0 && (
            <ul>
              {shown.refused.map((refusal) => (
                <li key={`${refusal.cause}:${refusal.reason}`}>
                  <span className="pill pill-trouble">{MOVE_REFUSED_LABEL[refusal.cause]}</span> {refusal.reason}
                </li>
              ))}
            </ul>
          )}
          <div className="actions">
            <ButtonPrimary disabled={busy || !shown || shown.refused.length > 0} onClick={() => shown && apply(shown)}>
              {moving.pending ? "Moving…" : "Move"}
            </ButtonPrimary>
            <ButtonSecondary disabled={busy} onClick={onDone}>
              Cancel
            </ButtonSecondary>
          </div>
        </div>
      )}
      {planning.error && <ErrorBox error={planning.error} />}
      {moving.error && <ErrorBox error={moving.error} />}
    </section>
  );
}

/**
 * Says what removing does to the files and its Want, from `title_remove`'s plan, before it happens. A plan refused
 * (Shadow while removing deletes files) leaves Remove off, its reason behind the `?`.
 */
function Remove({ title, wanted, onDone }: { title: Title; wanted: boolean; onDone: () => void }) {
  const [plan, setPlan] = useState<TitleRemoveOutput>();
  const planning = useAction();
  const removing = useAction();
  const busy = planning.pending || removing.pending;
  const panel = useFocusBack<HTMLElement>(onDone);
  const ask = () => planning.run(() => call<TitleRemoveOutput>("title_remove", { title_id: title.id, plan: true }), setPlan);
  useEffect(() => {
    void ask();
  }, []);
  // A refused apply plans again, so Remove applies only what is shown.
  const apply = (shown: TitleRemoveOutput) =>
    removing
      .run(
        () => call<TitleRemoveOutput>("title_remove", { title_id: title.id, deletes_files: shown.deletes_files }),
        () => {
          say({ word: REMOVED_LABEL, ...titleNamed(title) });
          navigate("/");
        },
      )
      .then((removed) => {
        if (!removed) {
          setPlan(undefined);
          void ask();
        }
      });
  const refusal = planning.error && !TRANSIENT.includes(planning.error.kind) ? planning.error : undefined;
  return (
    <section ref={panel} className="panel">
      <h2>Remove</h2>
      {!plan && !refusal && planning.pending && <Loading />}
      {(plan || refusal) && (
        <Confirm
          as="div"
          action={removing.pending ? "Removing…" : plan?.deletes_files && plan.files > 0 ? "Remove and delete files" : "Remove"}
          busy={busy}
          refused={!plan}
          onConfirm={() => plan && apply(plan)}
          onBack={onDone}
        >
          {removeTitleQuestion(title, plan, wanted)}
          {refusal && (
            <>
              {" "}
              <Help text={refusal.message} about="Remove" />
            </>
          )}
          {plan && plan.kept.length > 0 && (
            <>
              {" "}Kept, shared with others:
              <ul>
                {plan.kept.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            </>
          )}
        </Confirm>
      )}
      {planning.error && !refusal && <ErrorBox error={planning.error} />}
      {removing.error && <ErrorBox error={removing.error} />}
    </section>
  );
}

/** A plan that failed for these may work on a retry: its error shows in full, not as a refusal. */
const TRANSIENT: OperationError["kind"][] = ["unavailable", "internal"];

/**
 * A Want's last and next search, each last search that took nothing on a line under it: why its missing Parts are not on
 * their way. The Want's page and its Title's page draw it here, so both read it one way.
 */
export function SearchFacts({ want, parts }: { want: WantDetail; parts: Part[] }) {
  return <AttemptFacts want={want} missed={missedLines(want, parts)} />;
}

function missedLines(want: WantDetail, parts: Part[]): ReactNode[] {
  const show = isShow(want.title.kind);
  const label = (ids: Part["id"][]) =>
    show ? episodesLabel(partNumbers(ids.flatMap((id) => parts.find((part) => part.id === id) ?? []))) : "";
  if (!want.matched) return [];
  if (want.not_searched === "no_tracker") {
    const missing = parts.filter((part) => part.state === "missing");
    // The state No Tracker says it already.
    if (missing.length === 0 || want.state === "read_only" || want.state === "no_tracker") return [];
    const which = label(missing.map((part) => part.id));
    return [
      <span key="no_tracker">
        {which && `${which} · `}
        <Link to="/settings/trackers">No Tracker</Link>
      </span>,
    ];
  }
  // The row's word says Nothing found yet; a miss's lead would say it twice.
  const leadSaid = (missed: Missed) => want.last_attempt?.outcome === "nothing_found_yet" && missed.outcome === "nothing_found";
  return want.missed.flatMap((missed) => {
    const which = label(missed.part_ids);
    const more = !leadSaid(missed) || missedMore(missed);
    // A show's line still names which episodes found nothing.
    if (!more && !which) return [];
    return [
      <span key={missed.job_id}>
        {which}
        {which && more && " · "}
        {more && <MissedWords missed={missed} leadSaid={leadSaid(missed)} />}
        {/* A block of its own: a " · " before it would end the line above. */}
        {missed.best && <ReleaseName name={missed.best.release_name} />}
      </span>,
    ];
  });
}

/** The Classifier's Tags first, then those people added; `film` or `show` cannot be removed. */
export function TagEditor({ title }: { title: Title }) {
  const [typed, setTyped] = useState("");
  const action = useAction();
  const [removing, setRemoving] = useState<string[]>([]);
  useEffect(() => {
    setRemoving((before) => before.filter((tag) => title.tags.includes(tag)));
  }, [title.tags.join(",")]);
  useEffect(() => {
    if (action.error) setRemoving([]);
  }, [action.error]);
  const adder = useAction();
  // The box holds what tag_add will keep, as it is typed.
  const form = tagOf(typed);
  const tooLong = tagTooLong(form);
  const mediaPaths = useMediaPaths();
  const knownTags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  const offered = form ? tagSuggestions(form, knownTags).filter((tag) => !hasTag(title.tags, tag)) : [];
  const suggestions = useId();
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!form || tooLong || adder.pending) return;
    adder.run(() => call<Title>("tag_add", { title_id: title.id, tag: form }), () => setTyped(""));
  };
  const origins = useLoad(
    `tag_list:${title.id}:${title.tags.join(",")}`,
    () => call<TagListOutput>("tag_list", { title_id: title.id }),
    false,
  );
  // The last origins hold while an add or remove reloads them, so the row does not reorder.
  const lastOrigins = useRef<{ titleId: string; derived: Set<string> } | null>(null);
  if (origins.status === "ready")
    lastOrigins.current = {
      titleId: title.id,
      derived: new Set(origins.value.tags.filter((tag) => tag.origin === "classifier").map((tag) => tag.tag)),
    };
  const derived = lastOrigins.current?.titleId === title.id ? lastOrigins.current.derived : null;
  // The kind badge says it already; removed, it would stay gone through every refresh
  // and the Media path holding it would lose the Title.
  const fixed = [title.kind].filter((tag) => !derived || derived.has(tag));
  const remove = (tag: string) => {
    setRemoving((before) => [...before, tag]);
    action.run(() => call<Title>("tag_remove", { title_id: title.id, tag }));
  };
  // The Classifier's first, then those people added, alphabetically; adding one leaves the
  // Classifier's in place.
  const ordered = derived
    ? [...title.tags.filter((tag) => derived.has(tag)), ...title.tags.filter((tag) => !derived.has(tag))]
    : title.tags;
  return (
    <div className="tag-editor">
      <Tags tags={ordered} onRemove={remove} fixed={fixed} pending={removing} tipped={isShow(title.kind)} />
      <form className="toolbar" onSubmit={add}>
        <input
          aria-label="Add Tag"
          placeholder="Add Tag"
          list={suggestions}
          value={typed}
          aria-invalid={tooLong || undefined}
          onChange={(event) => {
            setTyped(typedTag(event.target.value));
            adder.clear();
          }}
        />
        <datalist id={suggestions}>
          {offered.map((tag) => (
            <option key={tag} value={tag} />
          ))}
        </datalist>
        <button type="submit" disabled={!form || tooLong || adder.pending}>
          Add
        </button>
        {adder.error && judged(adder.error) && <FieldError>{adder.error.message}</FieldError>}
        {tooLong && <FieldError>At most {TAG_MAX_CHARS} characters</FieldError>}
      </form>
      {adder.error && !judged(adder.error) && <ErrorBox error={adder.error} />}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** The Media path its files are in, or the one a Want would place them in. */
export function MediaPathValue({ title }: { title: Title }) {
  const loaded = useLoad(
    `placement_explain:${title.id}:${title.tags.join(",")}`,
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed")
    return loaded.error.kind === "not_found" ? <Link to="/settings/storage">{NO_MEDIA_PATH_LABEL}</Link> : <ErrorBox error={loaded.error} />;
  if (!loaded.value.choice) return <Link to="/settings/storage">None</Link>;
  const { media_path_id, path } = loaded.value.choice;
  return (
    <>
      <Link to={mediaPathPage(media_path_id)}>{media_path_id}</Link> <code className="muted">{path}</code>
    </>
  );
}
