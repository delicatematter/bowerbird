// The parts of a Title's page that read more than `title_read`: its search, its Want, its match, its Tags and where it lands.
import { type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "./api";
import { AskingButton, ButtonSecondary } from "./button";
import { titleMark } from "./cleanup-state";
import { ErrorBox, KindTag, PathName, ReleaseName, useAction, useLoad, useMediaPaths, Year } from "./common";
import { FieldError } from "./fields";
import { useHold } from "./form-hold";
import { Help } from "./help";
import { named } from "./live";
import { sameMisses } from "./missed-groups";
import { MissedWords } from "./missed-words";
import { TrackerAnswers } from "./tracker-answers-table";
import { hasTag, TAG_MAX_CHARS, tagOf, tagSuggestions, tagTooLong, typedTag } from "./placement-rules";
import { afterPress } from "./press";
import type { PickAt } from "./release-pick";
import { offersRematch } from "./rematch";
import { Link } from "./router";
import { TagMenu } from "./tag-menu";
import { TagsBox } from "./tags-box";
import { useRoots } from "./title-dialogs";
import { NO_TAGS, tagAdded, tagRemoved, type TagEdits } from "./title-draft";
import { placesOf } from "./title-places";
import { STATES } from "./states";
import type {
  MatchAttemptListOutput,
  Missed,
  Part,
  TitleExplainPlacementOutput,
  TitleListTagsOutput,
  TitleReadOutput,
  Title,
  TitleFile,
  Want,
  WantDetail,
  TitleSearchOutput,
  WantState,
  TitleTag,
} from "./types";
import { picksChanged } from "./unmatched";
import type { At, Off } from "./want-actions";
import {
  METADATA_SOURCE_LABEL,
  ALREADY_RUNNING,
  NOTHING_TO_SEARCH,
  NOT_SEARCHED,
  NO_MEDIA_PATH_LABEL,
  SHOW_STATUS_LABEL,
  durationLabel,
  episodesLabel,
  isShow,
  partNumbers,
  withoutYear, someSeasonWanted,
} from "./words";

/** The name, then its Kind, year, running time or status, and where else it is. */
export function TitleName({ title, minutes, cleanup }: { title: Title; /** A film's running time. */ minutes?: number; /** Something of it is up for cleanup. */ cleanup: boolean }) {
  const show = isShow(title.kind);
  return (
    <>
      <h1>{withoutYear(title.name, title.year)}</h1>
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
        {cleanup && <Link to="/activity?tab=cleanup">Cleanup</Link>}
      </p>
    </>
  );
}

/** The dialog a head button has open: Choose at a film, season or episode, Change match, Move to or Remove. */
export type HeadPanel = { pick: PickAt } | { rematch: true } | { move: true } | { remove: true } | undefined;

/** Which Parts a search now would search, and why it would search none. */
export function useSearchPlan(title: Title) {
  return useLoad(
    `title_search:plan:${title.id}`,
    () => call<TitleSearchOutput>("title_search", { title_id: title.id, plan: true }),
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "job") ||
      (change.kind === "event" && (named(change.event).titles.includes(title.id) || change.event.name === "config.updated")),
  );
}

/** What its buttons go by (want-actions.ts). */
export const titleAt = (got: TitleReadOutput, plan: TitleSearchOutput | undefined): At => ({
  // A kept season of a marked show is searched for.
  marked: !!titleMark(got) && !someSeasonWanted(got),
  matched: offersRematch(got.title, got.want),
  state: got.want?.state,
  locked: got.title.locked,
  notSearched: plan?.not_searched,
  planned: plan?.part_ids ?? [],
  running: got.jobs.flatMap((job) => job.part_ids),
});

/** Why a search started nothing. `planned`: something was to be searched, so another search has it. */
export function searchedNothing({ jobs, not_searched }: Pick<TitleSearchOutput, "jobs" | "not_searched">, planned = true): string | undefined {
  if (not_searched) return `${NOT_SEARCHED}: ${STATES[not_searched].word}`;
  if (jobs.length > 0) return undefined;
  return planned ? ALREADY_RUNNING : NOTHING_TO_SEARCH;
}

/** A search at a click, of the Title or one season, and why it started nothing, until its Want's state changes. */
export function useSearch(title: Title, state: WantState | undefined, planned: boolean, season?: number) {
  const action = useAction();
  const [nothing, setNothing] = useState<string>();
  useEffect(() => setNothing(undefined), [state]);
  const run = () => {
    setNothing(undefined);
    void action.run(
      () => call<TitleSearchOutput>("title_search", { title_id: title.id, season }),
      (answer) => setNothing(searchedNothing(answer, planned)),
    );
  };
  return { run, nothing, pending: action.pending, error: action.error };
}

/** A spinner covers its word while it asks (rule 25). */
export const SearchButton = ({ off, waits, ...props }: { off?: Off; waits: boolean; label?: string; children: string; onClick: () => void }) =>
  off && !waits ? <ButtonSecondary {...props} off={off} /> : <AskingButton {...props} waits={waits} />;

/** Search for what is missing and for a better copy of a held file. Its answer stands before it: in a right-aligned row nothing moves (rule 34). */
export function SearchNow({ title, state, planned, off }: { title: Title; state?: WantState; planned: boolean; off?: Off }) {
  const search = useSearch(title, state, planned);
  return (
    <>
      <span className="tone-info" role="status">
        {search.nothing}
      </span>
      <SearchButton off={off} waits={search.pending} onClick={search.run}>
        {isShow(title.kind) ? "Search wanted seasons" : "Search"}
      </SearchButton>
      {search.error && <ErrorBox error={search.error} />}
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
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (attempt && attempt.candidates.length === 0) return <ButtonSecondary onClick={onOpen}>Search…</ButtonSecondary>;
  if (!offersRematch(title, want) || loaded.status !== "ready" || loaded.value.items.length > 0) return null;
  return <ButtonSecondary onClick={onOpen}>Change match…</ButtonSecondary>;
}

/** Why its missing Parts are not on their way: each last search that took nothing, on a line; those that came to the same share one. */
export function missedLines(want: WantDetail, parts: Part[]): ReactNode[] {
  const show = isShow(want.title.kind);
  const label = (ids: Part["id"][]) =>
    show ? episodesLabel(partNumbers(ids.flatMap((id) => parts.find((part) => part.id === id) ?? [])).sort((a, b) => a.season - b.season || a.number - b.number)) : "";
  if (!want.matched) return [];
  if (want.not_searched === "no_tracker") {
    const missing = parts.filter((part) => part.state === "missing");
    // The state No Tracker says it already.
    if (missing.length === 0 || want.state === "read_only" || want.state === "no_tracker") return [];
    const which = label(missing.map((part) => part.id));
    return [
      <span key="no_tracker">
        {which && `${which} · `}
        <Link to="/settings/trackers">No tracker</Link>
      </span>,
    ];
  }
  // The row's word says Nothing found yet; a miss's lead would say it twice. Where no Tracker answered, the lead names those the table lists.
  const leadSaid = (missed: Missed) =>
    (want.last_attempt?.outcome === "nothing_found_yet" && missed.outcome === "nothing_found") || (missed.asked === 0 && missed.releases === 0 && missed.unsearched.length > 0);
  return sameMisses(want.missed).flatMap((same) => {
    const [missed] = same;
    const which = label(same.flatMap((one) => one.part_ids));
    const more = !leadSaid(missed) || !!missed.best;
    // A show's line still names which episodes found nothing.
    if (!more && !which && missed.terms.length + missed.unsearched.length === 0) return [];
    return [
      <span key={missed.job_id}>
        {which}
        {which && more && " · "}
        {more && <MissedWords missed={missed} leadSaid={leadSaid(missed)} />}
        {/* A block of its own: a " · " before it would end the line above. */}
        {missed.best && same.length === 1 && <ReleaseName name={missed.best.release_name} />}
        {/* What was asked differs by episode: a shared line leaves it to Activity. */}
        <TrackerAnswers terms={same.length === 1 ? missed.terms : missed.terms.map((one) => ({ ...one, terms: null }))} unsearched={missed.unsearched} />
      </span>,
    ];
  });
}

/** A Title's Tags in order, the rules' first, then those people added. `from`: what each comes from, once read. */
export function useTagOrder(title: Title): { ordered: string[]; from: TitleTag[] } {
  const origins = useLoad(
    `title_list_tags:${title.id}:${title.tags.join(",")}`,
    () => call<TitleListTagsOutput>("title_list_tags", { title_id: title.id }),
    false,
  );
  // The last origins hold while an add or remove reloads them, so nothing on the row moves.
  const lastOrigins = useRef<{ titleId: string; tags: TitleTag[]; derived: Set<string> } | null>(null);
  if (origins.status === "ready")
    lastOrigins.current = {
      titleId: title.id,
      tags: origins.value.tags,
      derived: new Set(origins.value.tags.filter((tag) => tag.shown && tag.origin !== "added").map((tag) => tag.tag)),
    };
  const last = lastOrigins.current?.titleId === title.id ? lastOrigins.current : null;
  const derived = last?.derived;
  return {
    from: last?.tags ?? [],
    // The rules' in place when one is added.
    ordered: derived ? [...title.tags.filter((tag) => derived.has(tag)), ...title.tags.filter((tag) => !derived.has(tag))] : title.tags,
  };
}

/** Tags to change, `listed` of those it has: one removed struck, one added after them. */
export function TagEditor({ of, listed, edits, onEdit }: { of: Pick<Title, "kind" | "tags">; listed: string[]; edits?: TagEdits; onEdit: (tags: TagEdits) => void }) {
  const { added, removed } = edits ?? NO_TAGS;
  const add = (tag: string) => onEdit(tagAdded(of, edits, tag));
  return (
    <ul className="tags tag-editor">
      {[...listed, ...added].map((tag) => {
        const off = removed.includes(tag);
        const edited = off || added.includes(tag);
        return (
          <li key={tag} className={`tag${edited ? " edited" : ""}`}>
            {off ? <s>{tag}</s> : tag}
            {isShow(of.kind) && <Help tip={`tag.${tag}`} about={tag} />}
            <button type="button" className="link" aria-label={`${off ? "Keep" : "Remove"} tag ${tag}`} onClick={() => (off ? add(tag) : onEdit(tagRemoved(of, edits, tag)))}>
              {off ? "+" : "×"}
            </button>
          </li>
        );
      })}
      <li>
        <TagAdder has={[...of.tags, ...added]} onAdd={add} />
      </li>
    </ul>
  );
}

/** The Add Tag box: known Tags offered as it is typed. Enter adds, and so does leaving the box, so no Save drops a typed Tag. */
export function TagAdder({ has, word = "Add tag", facts, onAdd }: { has: string[]; /** Its label. */ word?: string; /** Offers the facts an Automation adds as Tags, but for those held. */ facts?: { held: string[]; onAdd: (fact: string) => void }; onAdd: (tag: string) => void }) {
  const [typed, setTyped] = useState("");
  // The box holds what a save will keep, as it is typed.
  const form = tagOf(typed);
  const tooLong = tagTooLong(form);
  const mediaPaths = useMediaPaths();
  const knownTags = mediaPaths.status === "ready" ? mediaPaths.value.tags : [];
  useHold(tooLong);
  const add = () => {
    if (!form || tooLong) return;
    onAdd(form);
    setTyped("");
  };
  return (
    <div className="toolbar" onBlur={() => afterPress(add)}>
      {facts ? (
        <TagMenu
          label={word}
          typed={typed}
          tags={form ? tagSuggestions(typed, knownTags).filter((tag) => !hasTag(has, tag)) : []}
          held={facts.held}
          invalid={tooLong}
          onType={(text) => setTyped(typedTag(text))}
          onEnter={add}
          onTag={(tag) => {
            onAdd(tag);
            setTyped("");
          }}
          onFact={(fact) => {
            facts.onAdd(fact);
            setTyped("");
          }}
        />
      ) : (
        <TagsBox
          label={word}
          placeholder={word}
          typed={typed}
          known={form ? knownTags : []}
          has={(tag) => hasTag(has, tag)}
          invalid={tooLong}
          onType={(text) => setTyped(typedTag(text))}
          onEnter={add}
        />
      )}
      {tooLong && <FieldError>At most {TAG_MAX_CHARS} characters</FieldError>}
    </div>
  );
}

const usePlacement = (title: Title) =>
  useLoad(
    `title_explain_placement:${title.id}:${title.tags.join(",")}`,
    () => call<TitleExplainPlacementOutput>("title_explain_placement", { title_id: title.id }),
    (change) => change.kind === "event" && (change.event.name === "config.updated" || named(change.event).titles.includes(title.id)),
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
