// The settings lines of a Title's page. Each edits the page's draft; Search now, Cancel… and Remove… act at once.
import type { ReactNode } from "react";
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { RunningDownload } from "./cancel-download";
import { ErrorBox, PathName, ReleaseName, WantLine, WantPill, When, useAction, useChoices } from "./common";
import { Help } from "./help";
import { ProfileSelect } from "./profile-select";
import { isWantable } from "./rematch";
import { offersNewEpisodes } from "./scope";
import { asks } from "./scope-adding";
import { SettingLine } from "./setting-line";
import { overTarget } from "./size-scale";
import { Switch } from "./switch";
import { useRoots } from "./title-dialogs";
import { newEpisodesOn, tagAdded, tagRemoved, type EditKey, type TitleEdits } from "./title-draft";
import { ChangeMatch, MediaPathLine, SearchNow, TagAdder, canPick, missedLines, useSearchPlan, useTagOrder, useWantDetail, type HeadPanel } from "./title-head";
import { placesOf } from "./title-places";
import type { DatedPart, TitleGetOutput, TitleMoveOutput, Warning } from "./types";
import { METADATA_SOURCE_LABEL, RELEASE_CHOICE_LABEL, WANTED_LABEL, episodesLabel, isShow, newestFirst, partNumbers, releaseWords, troubled, withoutYear } from "./words";
import { WantFileAgain } from "./pages/Warnings";

export function TitleLines(props: {
  got: TitleGetOutput;
  edits: TitleEdits;
  refused: Partial<Record<EditKey, string>>;
  again: Map<string, Warning>;
  onEdit: (change: TitleEdits) => void;
  onPanel: (panel: HeadPanel) => void;
}) {
  const { got, edits, refused, again, onEdit, onPanel } = props;
  const { title, want } = got;
  const show = isShow(title.kind);
  const line = (key: Exclude<EditKey, `season.${number}`>) => ({ changed: key in edits, error: refused[key] });
  const undo = (key: Exclude<keyof TitleEdits, "seasons">) => edits[key] !== undefined && <ButtonSecondary onClick={() => onEdit({ [key]: undefined })}>Undo</ButtonSecondary>;
  const { ids } = title;
  const source = show && ids.tvdb_id != null ? METADATA_SOURCE_LABEL.tvdb : METADATA_SOURCE_LABEL.tmdb;
  const entry = (one: { name: string; year?: number | null }) => `${source}: ${withoutYear(one.name, one.year)}${one.year == null ? "" : `, ${one.year}`}`;
  return (
    <div className="setting-lines">
      <SettingLine label="Profile" {...line("profile")}>
        <ProfileSelect
          brief
          value={edits.profile ?? title.profile_id ?? ""}
          onChange={(profile) => onEdit({ profile })}
          // None puts a held Title back with no Profile and its Want canceled (BEHAVIORS 2.17).
          none={got.parts_available > 0}
        />
      </SettingLine>
      {!show && got.media_files.length === 0 && isWantable(title) && (
        <SettingLine label={WANTED_LABEL} {...line("wanted")}>
          <Switch label={WANTED_LABEL} on={edits.wanted ?? !asks(want)} onChange={(wanted) => onEdit({ wanted })} />
        </SettingLine>
      )}
      <ReleaseLine got={got} edits={edits} again={again} {...line("release")} undo={undo("release")} onPanel={onPanel} />
      <SettingLine
        label="Media path"
        {...line("move")}
        actions={
          got.media_files.length > 0 && (
            <>
              {undo("move")}
              <ButtonSecondary onClick={() => onPanel({ move: true })}>Move to…</ButtonSecondary>
            </>
          )
        }
      >
        <div className="setting-line-stack">
          {edits.move ? <Moved got={got} plan={edits.move} /> : <MediaPathLine title={title} files={got.media_files} />}
          {got.suggested_media_path_id && !edits.move && <Suggested titleId={title.id} to={got.suggested_media_path_id} onMove={(move) => onEdit({ move })} />}
        </div>
      </SettingLine>
      <SettingLine label="Tags" {...line("tags")}>
        <TagLine got={got} edits={edits} onEdit={onEdit} />
      </SettingLine>
      {show && offersNewEpisodes(title.status) && (
        <SettingLine
          label={
            <>
              New episodes <Help about="New episodes" tip="title.new_episodes" />
            </>
          }
          {...line("newEpisodes")}
        >
          <Switch label="New episodes" on={newEpisodesOn(got, edits)} disabled={!isWantable(title)} onChange={(newEpisodes) => onEdit({ newEpisodes })} />
        </SettingLine>
      )}
      <SettingLine
        label="Match"
        {...line("match")}
        actions={
          <>
            {undo("match")}
            <ChangeMatch title={title} want={want} onOpen={() => onPanel({ rematch: true })} />
          </>
        }
      >
        <div className="setting-line-stack">
          {edits.match ? (
            <>
              <s className="tone-info">{entry(title)}</s>
              <span className="tone-pending">{entry(edits.match)}</span>
            </>
          ) : (
            entry(title)
          )}
        </div>
      </SettingLine>
      <SettingLine {...line("locked")}>
        <span className="locked-line">
          <Switch label="Locked" on={edits.locked ?? title.locked} onChange={(locked) => onEdit({ locked })} />
          Locked <Help about="Locked" tip="title.locked" />
        </span>
        <ButtonSecondary onClick={() => onPanel({ remove: true })}>Remove…</ButtonSecondary>
      </SettingLine>
    </div>
  );
}

/** The Media path its Tags now match: a click drafts the move, Save makes it. */
function Suggested({ titleId, to, onMove }: { titleId: string; to: string; onMove: (plan: TitleMoveOutput) => void }) {
  const action = useAction();
  const plan = () => call<TitleMoveOutput>("title_move", { title_id: titleId, media_path_id: to, plan: true });
  return (
    <span className="suggested">
      Placement rules now pick {to}
      <ButtonSecondary disabled={action.pending} onClick={() => void action.run(plan, onMove)}>
        Move to {to}
      </ButtonSecondary>
      {action.error && <ErrorBox error={action.error} />}
    </span>
  );
}

/** What it looks for or downloads, or the Release picked for a film. */
function ReleaseLine(props: { got: TitleGetOutput; edits: TitleEdits; again: Map<string, Warning>; changed: boolean; error?: string; undo: ReactNode; onPanel: (panel: HeadPanel) => void }) {
  const { got, edits, again, changed, error, undo, onPanel } = props;
  const { title, want, downloads, jobs } = got;
  const show = isShow(title.kind);
  const parts = got.seasons.flatMap((group) => group.parts ?? []);
  const plan = useSearchPlan(title);
  const refused = plan?.not_searched != null;
  const incomplete = show ? undefined : parts.flatMap((part) => again.get(part.id) ?? [])[0];
  return (
    <SettingLine
      label="Release"
      changed={changed}
      error={error}
      actions={
        <>
          {undo}
          <SearchNow title={title} want={want} parts={parts} planned={plan?.part_ids ?? []} refused={refused} />
          {!show && canPick(title, want, parts) && !refused && <ButtonSecondary onClick={() => onPanel({ pick: {} })}>{RELEASE_CHOICE_LABEL.pick}…</ButtonSecondary>}
        </>
      }
    >
      <div className="setting-line-stack">
        {edits.release ? (
          <span className="tone-pending">
            <ReleaseName name={edits.release.name} />
          </span>
        ) : downloads.length > 0 ? (
          byEpisode(downloads, parts).map(({ download, episodes }) => (
            <div key={download.client_download_id}>
              {show && <b>{episodes}</b>}
              <RunningDownload titleId={title.id} jobs={jobs} download={download} />
            </div>
          ))
        ) : (
          <Looking got={got} parts={parts} />
        )}
        {incomplete && <WantFileAgain warning={incomplete} />}
      </div>
    </SettingLine>
  );
}

/** Newest first, each with the episodes it brings. */
function byEpisode(downloads: TitleGetOutput["downloads"], parts: DatedPart[]) {
  const partById = new Map(parts.map((part) => [part.id, part] as const));
  return newestFirst(
    downloads.map((download) => {
      const its = download.part_ids.flatMap((id) => partById.get(id) ?? []);
      const seasons = its.flatMap(({ season }) => season ?? []);
      return { download, episodes: episodesLabel(partNumbers(its)), season: seasons.length > 0 ? Math.min(...seasons) : null };
    }),
  );
}

/** What it looks for, in words; a state a person can clear, as the Wants page words it; then the last search and what it missed. */
function Looking({ got, parts }: { got: TitleGetOutput; parts: DatedPart[] }) {
  const { title, want, want_state: state } = got;
  const detail = useWantDetail(want, state);
  const choices = useChoices();
  const levels = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === title.profile_id)?.levels : undefined;
  const missing = parts.some((part) => part.state === "missing" || part.state === "needs_help");
  const last = detail?.last_attempt?.at ?? detail?.searched_at;
  return (
    <>
      {want && state && troubled(state) ? (
        <>
          <span>
            <WantPill state={state} kind={title.kind} />
          </span>
          {detail && <WantLine want={detail} linked={false} />}
        </>
      ) : (
        <span className="tone-info">{releaseWords(got, parts, !!levels && overTarget(levels, got.media_files), Date.now())}</span>
      )}
      {missing && last && (
        <span className="type-small tone-info">
          Last search <When at={last} />
        </span>
      )}
      {missing && detail && missedLines(detail, parts).map((line, at) => <span key={at} className="type-small tone-info">{line}</span>)}
    </>
  );
}

/** Where its files are, struck, and where Save moves them. */
function Moved({ got, plan }: { got: TitleGetOutput; plan: TitleMoveOutput }) {
  const roots = useRoots();
  const places = placesOf(got.media_files, isShow(got.title.kind)).filter((one) => one.media_path_id === plan.from);
  const at = (id: string, path: string) => `${roots.get(id) ?? id}/${path}`;
  return (
    <>
      {places.map(({ path }) => (
        <s key={path} className="tone-info">
          <PathName path={at(plan.from, path)} />
        </s>
      ))}
      {places.map(({ path }) => (
        <span key={path} className="tone-pending">
          <PathName path={at(plan.to, path)} />
        </span>
      ))}
    </>
  );
}

/** Its Tags, one removed struck, one added after them. */
function TagLine({ got, edits, onEdit }: { got: TitleGetOutput; edits: TitleEdits; onEdit: (change: TitleEdits) => void }) {
  const { title } = got;
  const { ordered, fixed } = useTagOrder(title);
  const { added, removed } = edits.tags ?? { added: [], removed: [] };
  const add = (tag: string) => onEdit({ tags: tagAdded(title, edits.tags, tag) });
  return (
    <>
      <ul className="tags">
        {[...ordered, ...added].map((tag) => {
          const off = removed.includes(tag);
          const edited = off || added.includes(tag);
          return (
            <li key={tag} className={`tag${edited ? " edited" : ""}${fixed.includes(tag) ? " fixed" : ""}`}>
              {off ? <s>{tag}</s> : tag}
              {isShow(title.kind) && <Help tip={`tag.${tag}`} about={tag} />}
              {!fixed.includes(tag) && (
                <button type="button" className="link" aria-label={`${off ? "Keep" : "Remove"} Tag ${tag}`} onClick={() => (off ? add(tag) : onEdit({ tags: tagRemoved(title, edits.tags, tag) }))}>
                  {off ? "+" : "×"}
                </button>
              )}
            </li>
          );
        })}
      </ul>
      <TagAdder has={[...title.tags, ...added]} onAdd={add} />
    </>
  );
}
