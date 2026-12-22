// The parts of a Title's page that read more than `title_get`: its search, its Want, its match, its Tags and where it lands.
import { type FormEvent, type ReactNode, useId, useRef, useState } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ErrorBox, KindTag, PathName, ReleaseName, useAction, useLoad, useMediaPaths, Year } from "./common";
import { FieldError } from "./fields";
import { named } from "./live";
import { MissedWords, missedMore } from "./missed-words";
import { say, titleNamed } from "./notice";
import { hasTag, TAG_MAX_CHARS, tagOf, tagSuggestions, tagTooLong, typedTag } from "./placement-rules";
import type { PickAt } from "./release-pick";
import { offersRematch } from "./rematch";
import { Link } from "./router";
import { useRoots } from "./title-dialogs";
import { placesOf } from "./title-places";
import type {
  DatedPart,
  MatchAttemptListOutput,
  Missed,
  Part,
  PlacementExplainOutput,
  TagListOutput,
  Title,
  TitleFile,
  Want,
  WantDetail,
  WantGetOutput,
  WantSearchOutput,
  WantState,
} from "./types";
import { picksChanged } from "./unmatched";
import { offers } from "./want-actions";
import {
  METADATA_SOURCE_LABEL,
  NO_MEDIA_PATH_LABEL,
  SHOW_STATUS_LABEL,
  durationLabel,
  episodesLabel,
  isShow,
  notSearchedLabel,
  partNumbers,
  withoutYear,
} from "./words";

/** The name, then its Kind, year, running time or status, and where else it is. */
export function TitleName({ title, minutes, page }: { title: Title; /** A film's running time. */ minutes?: number; page?: string }) {
  const show = isShow(title.kind);
  return (
    <>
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
    </>
  );
}

/** The dialog a head button has open: Pick Release at a film, season or episode, Change match, Move to or Remove. */
export type HeadPanel = { pick: PickAt } | { rematch: true } | { move: true } | { remove: true } | undefined;

/** Whether Pick Release has something to list: matched, its Want taking a pick, and something of it out. */
export const canPick = (title: Title, want: Want | WantDetail | null, parts: DatedPart[]) =>
  offersRematch(title, want) &&
  (!want || offers(want.state, "pick")) &&
  (isShow(title.kind) ? parts.some((part) => part.season != null && part.state !== "skipped" && part.out) : !!parts[0]?.out);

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
export function useSearchPlan(title: Title): WantSearchOutput | undefined {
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
export function SearchNow(props: { title: Title; want: Want | null; parts: Part[]; planned: Part["id"][]; refused: boolean }) {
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
export function ChangeMatch({ title, want, onOpen }: { title: Title; want: Want | WantDetail | null; onOpen: () => void }) {
  const loaded = useAttempt(title);
  if (!offersRematch(title, want) || loaded.status !== "ready" || loaded.value.items.length > 0) return null;
  return <ButtonSecondary onClick={onOpen}>Change match…</ButtonSecondary>;
}

/** Why its missing Parts are not on their way: each last search that took nothing, on a line. */
export function missedLines(want: WantDetail, parts: Part[]): ReactNode[] {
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

/** A Title's Tags in order, the Classifier's first, then those people added; `film` or `show` cannot be removed. */
export function useTagOrder(title: Title): { ordered: string[]; fixed: string[] } {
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
  return {
    // The Classifier's in place when one is added.
    ordered: derived ? [...title.tags.filter((tag) => derived.has(tag)), ...title.tags.filter((tag) => !derived.has(tag))] : title.tags,
    // The kind badge says it already; removed, it would stay gone through every refresh
    // and the Media path holding it would lose the Title.
    fixed: [title.kind].filter((tag) => !derived || derived.has(tag)),
  };
}

/** The Add Tag box: known Tags offered as it is typed, Enter adds. */
export function TagAdder({ has, onAdd }: { has: string[]; onAdd: (tag: string) => void }) {
  const [typed, setTyped] = useState("");
  // The box holds what tag_add will keep, as it is typed.
  const form = tagOf(typed);
  const tooLong = tagTooLong(form);
  const mediaPaths = useMediaPaths();
  const knownTags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  const offered = form ? tagSuggestions(form, knownTags).filter((tag) => !hasTag(has, tag)) : [];
  const suggestions = useId();
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!form || tooLong) return;
    onAdd(form);
    setTyped("");
  };
  return (
    <form className="toolbar" onSubmit={add}>
      <input
        aria-label="Add Tag"
        placeholder="Add Tag"
        list={suggestions}
        value={typed}
        aria-invalid={tooLong || undefined}
        onChange={(event) => setTyped(typedTag(event.target.value))}
      />
      <datalist id={suggestions}>
        {offered.map((tag) => (
          <option key={tag} value={tag} />
        ))}
      </datalist>
      {tooLong && <FieldError>At most {TAG_MAX_CHARS} characters</FieldError>}
    </form>
  );
}

const usePlacement = (title: Title) =>
  useLoad(
    `placement_explain:${title.id}:${title.tags.join(",")}`,
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );

/**
 * Where a Title is on disk: a film's files whole, a show's folder; with nothing on disk, the Media path its files would
 * land in.
 */
export function MediaPathLine({ title, files }: { title: Title; files: TitleFile[] }) {
  const roots = useRoots();
  if (files.length === 0) return <LandsIn title={title} />;
  if (roots.size === 0) return null;
  return (
    <>
      {placesOf(files, isShow(title.kind)).map(({ media_path_id, path }) => (
        <PathName key={`${media_path_id}/${path}`} path={`${roots.get(media_path_id) ?? media_path_id}/${path}`} />
      ))}
    </>
  );
}

function LandsIn({ title }: { title: Title }) {
  const loaded = usePlacement(title);
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed" && loaded.error.kind !== "not_found") return <ErrorBox error={loaded.error} />;
  const choice = loaded.status === "ready" ? loaded.value.choice : null;
  return choice ? <PathName path={choice.path} /> : <Link to="/settings/storage">{NO_MEDIA_PATH_LABEL}</Link>;
}
