import { useEffect, useState, type FormEvent } from "react";
import { call } from "../api";
import {
  DownloadBar,
  Empty,
  Bar,
  Frames,
  ErrorBox,
  KindTag,
  Loading,
  PartPill,
  Poster,
  StatePill,
  Tags,
  WantPill,
  useAction,
  useLoad,
  type Loaded,
} from "../common";
import { type LiveMessage, liveDownload, named, useNow } from "../live";
import { Link, navigate } from "../router";
import { AddDialog, SearchLink, addWant, type Pick } from "../search";
import { scopeAdding } from "../scope-adding";
import type {
  DownloadProgress,
  LibraryUnmatchedOutput,
  MatchAttemptListOutput,
  MediaFile,
  Part,
  PartGroup,
  PartState,
  PlacementExplainOutput,
  Kind,
  Scope,
  TagListOutput,
  Title,
  TitleGetOutput,
  TitleRemoveOutput,
  IndexerListOutput,
  Job,
  WantSearchOutput,
  Warning,
} from "../types";
import {
  UNCHECKED_LABEL,
  UNMATCHABLE_SHORT,
  WANT_STATE_LABEL,
  dateLabel,
  downloadsLabel,
  episodeCode,
  episodesLabel,
  fileLabel,
  jobWord,
  isShow,
  pad,
  partNumbers,
  percent,
  countOf,
  countsWords,
  GONE_LABEL,
  qualityLabel,
  seasonLabel,
  sizeLabel,
  newestFirst,
  titleState,
} from "../words";
import { ProfileSetting } from "../profile-select";
import { type Frame, framesOf } from "../frames";
import { AttemptPick, picksChanged } from "./OnDisk";
import { Tooltip } from "../tooltip";

/** Whether a change from the Live stream touches this Title: an Event naming it, its metadata read again, a Job
 * moving, or a Download for its Parts that the page does not show yet. */
export function touchesTitle(change: LiveMessage, got: TitleGetOutput): boolean {
  if (change.kind === "event") return named(change.event).titles.includes(got.title.id);
  if (change.kind !== "nudge") return false;
  if (change.nudge.name === "job") return true;
  if (change.nudge.name === "title") return change.nudge.title_id === got.title.id;
  if (change.nudge.name !== "download") return false;
  const { download } = change.nudge;
  const mine = got.seasons.some((group) => group.parts.some((part) => download.part_ids.includes(part.id)));
  return mine && !got.downloads.some((d) => d.client_download_id === download.client_download_id);
}

/** The header tab a Title's page lights. */
export type TitleTab = "library" | "wants";

export type LitTab = { titleId: string; tab: TitleTab };

/** A wanted Title that is not Held is not in the Library (#340), so it belongs to Wants. */
function tabOf(loaded: Loaded<TitleGetOutput>): TitleTab | undefined {
  if (loaded.status === "loading") return undefined;
  if (loaded.status === "ready" && loaded.value.want && loaded.value.media_files.length === 0) return "wants";
  return "library";
}

/** A film or show: its files, Tags, Profile and where it lives. */
export function TitlePage(props: { titleId: string; onTab: (lit: LitTab) => void }) {
  const { titleId, onTab } = props;
  const loaded = useLoad(
    `title_get:${titleId}`,
    () => call<TitleGetOutput>("title_get", { title_id: titleId }),
    touchesTitle,
  );
  const tab = tabOf(loaded);
  useEffect(() => {
    if (tab) onTab({ titleId, tab });
  }, [titleId, tab, onTab]);
  const [asking, setAsking] = useState<{ scope?: Scope }>();
  const adding = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") {
      return (
        <Empty title="No Title here">
          <Link to="/">Back to the library</Link>
        </Empty>
      );
    }
    return <ErrorBox error={loaded.error} />;
  }
  const { title, seasons, media_files: files, want, downloads, jobs, file_gone: fileGone } = loaded.value;
  const show = isShow(title.kind);
  const gone = goneParts(fileGone);
  const parts = seasons.flatMap((group) => group.parts);
  const pick: Pick = { kind: title.kind, name: title.name, year: title.year ?? undefined, ids: title.ids, poster: title.poster };
  // want_add finds the Title by its ids; without them it is the Match panel's to settle.
  const { tmdb_id, tvdb_id, imdb_id } = title.ids;
  const wantable = !title.needs_pick && (tmdb_id != null || tvdb_id != null || imdb_id != null);
  const base: Scope = want?.scope ?? { selection: "all", future: title.follow };
  const onWant = wantable
    ? (target: { season: number; number?: number }) => setAsking({ scope: scopeAdding(seasons, target, base) })
    : undefined;
  const ordered = newestFirst(seasons);
  // One season opens: the newest that holds or wants an episode. Specials stay closed.
  const opened = ordered.find((group) => group.season !== 0 && group.parts.some((part) => part.state !== "skipped"));
  const filesByPart = new Map<string, MediaFile[]>();
  for (const file of files) {
    filesByPart.set(file.part_id, [...(filesByPart.get(file.part_id) ?? []), file]);
  }
  const downloadByPart = new Map<string, DownloadProgress>();
  for (const download of downloads) {
    for (const id of download.part_ids) downloadByPart.set(id, download);
  }
  const partById = new Map(seasons.flatMap((group) => group.parts.map((part) => [part.id, part] as const)));
  const upgrades = upgradesOf(parts, jobs);

  if (title.removed) {
    return (
      <Empty title={`${title.name} · Removed`}>
        <SearchLink>Search</SearchLink>
      </Empty>
    );
  }

  return (
    <article>
      <header className="title-head">
        <div className="gate">
          <Poster name={title.name} url={title.poster} />
        </div>
        <div>
          <h1>{title.name}</h1>
          <p className="meta">
            <KindTag kind={title.kind} />
            {title.year != null ? <span className="figure">{title.year}</span> : "Year unknown"}
            {title.ids.tmdb_id != null && (
              <a
                href={`https://www.themoviedb.org/${show ? "tv" : "movie"}/${title.ids.tmdb_id}`}
                target="_blank"
                rel="noreferrer"
              >
                TMDB
              </a>
            )}
            {title.ids.imdb_id && (
              <a href={`https://www.imdb.com/title/${title.ids.imdb_id}/`} target="_blank" rel="noreferrer">
                IMDb
              </a>
            )}
          </p>
          {!want && <Unmatched title={title} />}
          <SearchBetter title={title} parts={parts} />
          <Remove title={title} />
          <TagEditor title={title} />
        </div>
        <Facts
          title={title}
          want={want}
          parts={parts}
          outAll={loaded.value.parts_out_all}
          files={files}
          downloads={downloads}
          gone={gone}
          upgrades={upgrades}
          onWant={wantable && !want ? () => setAsking({}) : undefined}
        />
      </header>

      {!want && <Identify title={title} />}

      {asking && (
        <AddDialog
          pick={pick}
          scope={asking.scope}
          profileId={title.profile_id ?? undefined}
          held={parts.flatMap(({ season, number, state }) =>
            season != null && number != null && state === "available" ? [{ season, number }] : [],
          )}
          changing={!!want}
          adding={adding.pending}
          error={adding.error}
          onAdd={(chosen, profileId, scope, rootId) =>
            adding.run(
              () => addWant(chosen, profileId, scope, rootId),
              () => setAsking(undefined),
            )
          }
          onClose={() => {
            adding.clear();
            setAsking(undefined);
          }}
        />
      )}

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes known" />
        ) : (
          <>
            {downloads.length > 0 && (
              <section className="panel">
                <h2>Downloading</h2>
                <ul className="shared">
                  {downloads.map((download) => (
                    <li key={download.client_download_id}>
                      <b>{episodesLabel(partNumbers(download.part_ids.flatMap((id) => partById.get(id) ?? [])))}</b>
                      <DownloadBar download={download} />
                    </li>
                  ))}
                </ul>
              </section>
            )}
            {ordered.map((group) => (
              <Season
                key={group.season ?? "none"}
                group={group}
                filesByPart={filesByPart}
                downloadByPart={downloadByPart}
                gone={gone}
                upgrades={upgrades}
                open={group === opened}
                onWant={onWant}
              />
            ))}
          </>
        )
      ) : (
        <Film parts={parts} files={files} downloads={downloads} />
      )}

      <Unchecked files={files} />
    </article>
  );
}

/** Why the worker left a Title taken in from disk without details, if it did. */
function useAttempt(title: Title) {
  return useLoad(
    `match_attempt_list:title:${title.id}`,
    () => call<MatchAttemptListOutput>("match_attempt_list", { title_id: title.id, limit: 1 }),
    picksChanged,
  );
}

function Unmatched({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (title.needs_pick) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" label={WANT_STATE_LABEL.needs_pick} />
      </p>
    );
  }
  if (attempt?.not_found) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" label="Not found" />
        <span className="muted">
          Searched: {attempt.name}
          {attempt.year != null && ` (${attempt.year})`}
        </span>
      </p>
    );
  }
  if (attempt) {
    return (
      <p className="trouble">Lookup failed: {attempt.reason}</p>
    );
  }
  return null;
}

/** Search and pick the match of a Title taken in from disk that has none. */
function Identify({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (!attempt) return null;
  return (
    <section className="panel">
      <AttemptPick attempt={attempt} head={<h2>Match</h2>} />
    </section>
  );
}

/** The Tags the Classifier gives every Title of a kind. */
const KIND_TAGS: Record<Kind, string[]> = {
  film: ["film"],
  show: ["show"],
  daily_show: ["daily", "show"],
  anime: ["anime", "show"],
};

/** The Classifier's Tags first, then those people added apart; the kind's own cannot be removed. */
function TagEditor({ title }: { title: Title }) {
  const [typed, setTyped] = useState("");
  const action = useAction();
  // A new Tag shows once the server has it: it normalises what was typed ("Stand Up" is stand-up).
  const [removing, setRemoving] = useState<string[]>([]);
  useEffect(() => {
    setRemoving((before) => before.filter((tag) => title.tags.includes(tag)));
  }, [title.tags.join(",")]);
  useEffect(() => {
    if (action.error) setRemoving([]);
  }, [action.error]);
  const add = (event: FormEvent) => {
    event.preventDefault();
    const tag = typed.trim();
    if (!tag) return;
    action.run(
      () => call<Title>("tag_add", { title_id: title.id, tag }),
      () => setTyped(""),
    );
  };
  const origins = useLoad(
    `tag_list:${title.id}:${title.tags.join(",")}`,
    () => call<TagListOutput>("tag_list", { title_id: title.id }),
    false,
  );
  const derived = new Set(
    origins.status === "ready"
      ? origins.value.tags.filter((tag) => tag.origin === "classifier").map((tag) => tag.tag)
      : [],
  );
  // The kind badge says it already; removed, it would stay gone through every refresh
  // and the Root holding it would lose the Title.
  const known = origins.status === "ready";
  const fixed = KIND_TAGS[title.kind].filter((tag) => !known || derived.has(tag));
  const remove = (tag: string) => {
    setRemoving((before) => [...before, tag]);
    action.run(() => call<Title>("tag_remove", { title_id: title.id, tag }));
  };
  // Until the origins load, every Tag shows as the Classifier's.
  const added = known ? title.tags.filter((tag) => !derived.has(tag)) : [];
  const classified = known ? title.tags.filter((tag) => derived.has(tag)) : title.tags;
  return (
    <div className="tag-editor">
      {(classified.length > 0 || added.length === 0) && (
        <Tags tags={classified} onRemove={remove} fixed={fixed} pending={removing} />
      )}
      {added.length > 0 && (
        <div className="tags-added">
          <span className="muted">Added:</span>
          <Tags tags={added} onRemove={remove} pending={removing} />
        </div>
      )}
      <form className="toolbar" onSubmit={add}>
        <input placeholder="Add a tag" value={typed} onChange={(event) => setTyped(event.target.value)} />
        <button type="submit" disabled={!typed.trim() || action.pending}>
          Add
        </button>
      </form>
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** Every fact beside the poster, as on the Want page. */
function Facts(props: {
  title: Title;
  want: TitleGetOutput["want"];
  parts: Part[];
  outAll: number;
  files: MediaFile[];
  downloads: DownloadProgress[];
  gone: Map<string, string>;
  upgrades: Map<string, Job>;
  onWant?: () => void;
}) {
  const { title, want, parts, outAll, files, downloads, gone, upgrades, onWant } = props;
  const show = isShow(title.kind);
  const part = show ? undefined : parts[0];
  const qualities = [...new Set(files.map((file) => qualityLabel({ ...file.quality, size: null })))];
  return (
    <dl className="facts">
      {want ? (
        <>
          <dt>State</dt>
          <dd>
            <WantPill state={want.state} to={`/wants/${want.id}`} />
          </dd>
        </>
      ) : show ? (
        <>
          <dt>State</dt>
          <dd>
            <ShowState title={title} parts={parts} downloads={downloads} />
          </dd>
        </>
      ) : (
        part && (
          <>
            <dt>State</dt>
            <dd className="film-state">
              <PartWord
                part={part}
                download={downloads.find((d) => d.part_ids.includes(part.id))}
                gone={gone}
                upgrade={upgrades.get(part.id)}
              />
              <ReleaseDate part={part} />
              <UpgradeRelease upgrade={upgrades.get(part.id)} />
              {part.state === "skipped" && onWant && (
                <button type="button" onClick={onWant}>
                  Want
                </button>
              )}
            </dd>
          </>
        )
      )}
      {show && parts.length > 0 && (
        <>
          <dt>Episodes</dt>
          <dd>
            {/* The total is every episode out, as on the Library card; the other counts stay the
                Want's. Its `available` matches the card's while held specials stay in the Want's
                Parts and `counted_out` counts them. */}
            {countsWords(
              { ...(want?.matched ? want.progress : stateCounts(parts)), parts: outAll },
              "",
            )}
          </dd>
        </>
      )}
      {!show && files.length > 0 && (
        <>
          <dt>Quality</dt>
          <dd>{qualities.join(" · ")}</dd>
          <dt>Size</dt>
          <dd>{sizeLabel(files.reduce((sum, file) => sum + file.bytes, 0))}</dd>
        </>
      )}
      <dt>Root</dt>
      <dd>
        <RootValue title={title} />
      </dd>
      <dt>Profile</dt>
      <dd>
        <ProfileSetting
          current={title.never_upgrade ? null : (title.profile_id ?? "")}
          onChoose={(profile_id) => call<Title>("title_set", { title_id: title.id, profile_id })}
          onNever={() => call<Title>("title_set", { title_id: title.id, never_upgrade: true })}
        />
      </dd>
      {show && (
        <>
          <dt>Follow</dt>
          <dd>
            <Follow title={title} />
          </dd>
        </>
      )}
    </dl>
  );
}

/** The Root its files are in, or the one a Want would place them in. */
export function RootValue({ title }: { title: Title }) {
  const loaded = useLoad(
    `placement_explain:${title.id}:${title.tags.join(",")}`,
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  if (loaded.status === "loading") return null;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { root_id, path } = loaded.value.choice;
  return (
    <>
      {root_id} <code className="muted">{path}</code>
    </>
  );
}

function Follow({ title }: { title: Title }) {
  const action = useAction();
  const [wanted, setWanted] = useState<boolean>();
  // The box shows the click at once, and the server's value once it answers or refuses.
  useEffect(() => setWanted(undefined), [title.follow, action.error]);
  const toggle = (follow: boolean) => {
    setWanted(follow);
    action.run(() => call<Title>("title_set", { title_id: title.id, follow }));
  };
  return (
    <>
      <label className="check">
        <input
          type="checkbox"
          checked={wanted ?? title.follow}
          disabled={action.pending}
          onChange={(event) => toggle(event.target.checked)}
        />
        <span>Get new episodes</span>
      </label>
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Search now for a held file the Profile wants better than (#640). */
function SearchBetter({ title, parts }: { title: Title; parts: Part[] }) {
  const loaded = useLoad(
    `want_search:plan:${title.id}`,
    async () => {
      const [{ part_ids }, { indexers }] = await Promise.all([
        call<WantSearchOutput>("want_search", { title_id: title.id, plan: true }),
        call<IndexerListOutput>("indexer_list"),
      ]);
      return { partIds: part_ids, hasIndexers: indexers.length > 0 };
    },
    (change) =>
      (change.kind === "nudge" && change.nudge.name === "job") ||
      (change.kind === "event" &&
        (named(change.event).titles.includes(title.id) || change.event.name === "config_applied")),
  );
  const action = useAction();
  if (loaded.status !== "ready") return null;
  const { partIds, hasIndexers } = loaded.value;
  const better = parts.some((part) => part.state === "available" && partIds.includes(part.id));
  if (!better || !hasIndexers) return null;
  return (
    <div className="actions">
      <button
        type="button"
        disabled={action.pending}
        onClick={() => action.run(() => call<WantSearchOutput>("want_search", { title_id: title.id }))}
      >
        Search now
      </button>
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** Says what removing does to the files, from `title_remove`'s plan, before it happens. */
function Remove({ title }: { title: Title }) {
  const [plan, setPlan] = useState<TitleRemoveOutput>();
  const action = useAction();
  const busy = action.pending;
  const error = action.error;
  const run = (planOnly: boolean) =>
    action.run(
      () => call<TitleRemoveOutput>("title_remove", { title_id: title.id, plan: planOnly }),
      (done) => (planOnly ? setPlan(done) : navigate("/")),
    );
  return (
    <div className="remove">
      {plan ? (
        <p className="confirm" role="alert">
          Remove {title.name}
          {title.year != null && ` (${title.year})`}?{" "}
          {plan.files === 0
            ? "No files on disk."
            : plan.deletes_files
              ? `Deletes ${countOf(plan.files, "file")} from disk.`
              : `${countOf(plan.files, "file")} ${plan.files === 1 ? "stays" : "stay"} on disk.`}{" "}
          {plan.kept.length > 0 && (
            <>
              Kept, shared with others:
              <ul>
                {plan.kept.map((reason) => (
                  <li key={reason}>{reason}</li>
                ))}
              </ul>
            </>
          )}
          <button type="button" className="danger" disabled={busy} onClick={() => run(false)}>
            {busy ? "Removing…" : plan.deletes_files && plan.files > 0 ? "Remove and delete files" : "Remove"}
          </button>{" "}
          <button type="button" disabled={busy} onClick={() => setPlan(undefined)}>
            Keep it
          </button>
        </p>
      ) : (
        <button type="button" className="danger" disabled={busy} onClick={() => run(true)}>
          Remove…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </div>
  );
}

/** The film's file paths and its Download. */
function Film({ parts, files, downloads }: { parts: Part[]; files: MediaFile[]; downloads: DownloadProgress[] }) {
  const part = parts[0];
  const download = part && downloads.find((d) => d.part_ids.includes(part.id));
  if (!download && files.length === 0) return null;
  return (
    <section className="panel">
      <h2>{files.length > 1 ? "Files" : "File"}</h2>
      {download && <DownloadBar download={download} />}
      {files.length > 0 && <Files files={files} />}
      {files.length > 0 && <ExtraVideos files={files} />}
    </section>
  );
}

/** Files whose format Bowerbird cannot read: it never saw inside them (#261). */
function Unchecked({ files }: { files: MediaFile[] }) {
  const unchecked = files.filter((file) => file.unchecked != null);
  if (unchecked.length === 0) return null;
  return (
    <section className="panel">
      <h2>Unchecked</h2>
      <table className="data">
        <tbody>
          {unchecked.map((file) => (
            <tr key={file.id}>
              <td>
                <code>{file.path}</code>
              </td>
              <td className="muted">{file.unchecked && UNCHECKED_LABEL[file.unchecked]}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** Other videos the last scan found beside the film's file and left alone. */
function ExtraVideos({ files }: { files: MediaFile[] }) {
  // Each folder once: a film's pieces share theirs.
  const folders = new Map<string, { root_id: string; under: string }>();
  for (const file of files) {
    const slash = file.path.lastIndexOf("/");
    if (slash < 0) continue;
    const under = file.path.slice(0, slash);
    folders.set(`${file.root_id}/${under}`, { root_id: file.root_id, under });
  }
  const loaded = useLoad(
    `library_unmatched:extra:${[...folders.keys()].join("|")}`,
    () =>
      Promise.all(
        [...folders.values()].map((folder) =>
          call<LibraryUnmatchedOutput>("library_unmatched", { ...folder, reasons: ["extra_video"], limit: 500 }),
        ),
      ),
    (change) => change.kind === "event" && change.event.name === "library_scanned",
  );
  if (loaded.status !== "ready") return null;
  const skipped = loaded.value.flatMap((page) => page.items);
  if (skipped.length === 0) return null;
  return (
    <>
      <h3>Not used</h3>
      <table className="data">
        <tbody>
          {skipped.map((unmatched) => (
            <tr key={`${unmatched.root_id}/${unmatched.path}`}>
              <td>
                <code>{unmatched.path}</code>
              </td>
              <td className="muted">{UNMATCHABLE_SHORT[unmatched.reason]}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}

function stateCounts(parts: Part[]) {
  const count = (state: PartState) => parts.filter((part) => part.state === state).length;
  return {
    parts: parts.length,
    available: count("available"),
    needs_help: count("needs_help"),
    missing: count("missing"),
    unreleased: count("unreleased"),
  };
}

const episodeCounts = (parts: Part[]) => countsWords(stateCounts(parts), "episode");

/** A show nobody wants as a whole: the word its Library card shows, from the same counts. */
function ShowState(props: { title: Title; parts: Part[]; downloads: DownloadProgress[] }) {
  const { title, parts, downloads } = props;
  // #643: take these counts from title_get instead of recounting `title_list`'s rule here.
  const count = (state: PartState) => parts.filter((part) => part.state === state).length;
  const unreleased = count("unreleased");
  const state = titleState({
    title,
    parts_out: parts.length - count("skipped") - unreleased,
    parts_available: count("available"),
    parts_unreleased: unreleased,
    parts_needs_help: count("needs_help"),
    want_state: null,
    downloads,
  });
  return <span className={`pill pill-${state.tone}`}>{state.word}</span>;
}

function Season(props: {
  group: PartGroup;
  filesByPart: Map<string, MediaFile[]>;
  downloadByPart: Map<string, DownloadProgress>;
  gone: Map<string, string>;
  upgrades: Map<string, Job>;
  open: boolean;
  onWant?: (target: { season: number; number?: number }) => void;
}) {
  const { group, filesByPart, downloadByPart, gone, upgrades, open, onWant } = props;
  const count = (state: PartState) => group.parts.filter((part) => part.state === state).length;
  const season = group.season;
  const want = season != null && onWant ? (number?: number) => onWant({ season, number }) : undefined;
  const held = count("available");
  const frames = framesOf(group.parts.map((part) => FRAME_OF[part.state]));
  return (
    <details className="season" open={open}>
      <summary>
        <h2>{seasonLabel(season)}</h2>
        <span className="count">{episodeCounts(group.parts)}</span>
        {want && group.parts.some((part) => part.state === "skipped") && (
          <button
            type="button"
            className="season-want"
            onClick={(e) => {
              e.preventDefault(); // inside <summary>, a click would also fold it
              want();
            }}
          >
            Want
          </button>
        )}
        {frames ? (
          <span className="strip">
            <Frames
              frames={frames}
              labels={group.parts.map((part) => (part.number == null ? "" : `E${String(part.number).padStart(2, "0")}`))}
            />
          </span>
        ) : (
          <Bar
            held={held / group.parts.length}
            fetching={(count("downloading") + count("processing")) / group.parts.length}
          />
        )}
      </summary>
      <table className="episodes">
        <tbody>
          {group.parts.map((part) => {
            const download = part.state === "downloading" ? downloadByPart.get(part.id) : undefined;
            const files = filesByPart.get(part.id) ?? [];
            return (
              <tr key={part.id} className={part.state === "skipped" ? "off" : undefined}>
                <td className="code">{episodeCode(part.season, part.number)}</td>
                <td className="name">
                  <span>{part.name}</span>
                </td>
                <td className="state">
                  <PartWord part={part} download={download} gone={gone} upgrade={upgrades.get(part.id)} />
                </td>
                <td className="value">
                  {download ? (
                    <InClient download={download} />
                  ) : files.length > 0 ? (
                    <>
                      {files.map((file) => (
                        <span key={file.id} className="file">
                          <Tooltip text={file.path} focusable>
                            {fileLabel(file)}
                          </Tooltip>
                          {file.unchecked && " · unchecked"}
                        </span>
                      ))}
                      <UpgradeRelease upgrade={upgrades.get(part.id)} />
                    </>
                  ) : (
                    <ReleaseDate part={part} />
                  )}
                </td>
                <td className="act">
                  {want && part.state === "skipped" && part.number != null && (
                    <button type="button" onClick={() => want(part.number ?? undefined)}>
                      Want
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </details>
  );
}

const FRAME_OF: Record<PartState, Frame> = {
  available: "held",
  downloading: "fetching",
  processing: "fetching",
  searching: "wanted",
  missing: "wanted",
  needs_help: "wanted",
  unreleased: "upcoming",
  skipped: "off",
};

/** Each Part whose file went, to its `file_gone` Warning. */
function goneParts(warnings: Warning[]): Map<string, string> {
  const gone = new Map<string, string>();
  for (const warning of warnings) for (const part of warning.parts) gone.set(part.id, warning.id);
  return gone;
}

/** Gone, opening the Warning, while its file is gone and nobody wants it again; a held Part's running upgrade
 * in its stead. */
function PartWord(props: { part: Part; download?: DownloadProgress; gone: Map<string, string>; upgrade?: Job }) {
  const { part, download, gone, upgrade } = props;
  if (upgrade) return <UpgradeWord job={upgrade} />;
  const warning = part.state === "skipped" ? gone.get(part.id) : undefined;
  if (warning) {
    return (
      <Link to={`/settings/warnings/${warning}`} className="pill pill-trouble">
        {GONE_LABEL}
      </Link>
    );
  }
  return <PartPill part={part} download={download} />;
}

/** Each held Part a running Job holds: its upgrade, which no Want shows. */
function upgradesOf(parts: Part[], jobs: Job[]): Map<string, Job> {
  const upgrades = new Map<string, Job>();
  for (const part of parts) {
    if (part.state !== "available") continue;
    const job = jobs.find((one) => one.part_ids.includes(part.id));
    if (job) upgrades.set(part.id, job);
  }
  return upgrades;
}

/** An upgrade's word, as Activity's, with its percent while the client downloads it. */
function UpgradeWord({ job }: { job: Job }) {
  useNow();
  const download = job.download && liveDownload(job.download);
  const queued = download?.state === "queued";
  const { word, tone } = jobWord(job, queued);
  const label = job.stage === "fetch" && download && !queued ? downloadsLabel([download]) : word;
  return <span className={`pill pill-${tone}`}>{label}</span>;
}

function UpgradeRelease({ upgrade }: { upgrade?: Job }) {
  if (!upgrade?.release_name) return null;
  return <code className="release muted">{upgrade.release_name}</code>;
}

/** An episode row's share of a Download, whose bar is in the panel above the seasons. */
function InClient({ download }: { download: DownloadProgress }) {
  useNow();
  const live = liveDownload(download);
  if (live.state === "queued") return <span>Queued</span>;
  return <span>{percent(live.progress)}</span>;
}

function ReleaseDate({ part }: { part: Part }) {
  const { air, digital, physical, cinema } = part.release_dates;
  const date = air ?? digital ?? physical ?? cinema;
  if (!date || part.state === "available") return null;
  // By the date, not the state: a `skipped` episode may not be out yet.
  const now = new Date();
  const today = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  return (
    <span className="muted">
      {" "}
      {date.slice(0, 10) > today ? "Out" : "Out since"} {dateLabel(date)}
    </span>
  );
}

/** One file is its path; several keep a quality and size each. */
function Files({ files }: { files: MediaFile[] }) {
  const one = files[0];
  if (files.length === 1 && one) {
    return (
      <p>
        <code>{one.path}</code>
      </p>
    );
  }
  return (
    <table className="data">
      <thead>
        <tr>
          <th>Path</th>
          <th>Quality</th>
          <th>Size</th>
        </tr>
      </thead>
      <tbody>
        {files.map((file) => (
          <tr key={file.id}>
            <td>
              <code>{file.path}</code>
            </td>
            <td>{qualityLabel({ ...file.quality, size: null })}</td>
            <td className="num">{sizeLabel(file.bytes)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
