import { useEffect, useState, type FormEvent } from "react";
import { call } from "../api";
import {
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  PartPill,
  Poster,
  StatePill,
  Tags,
  useAction,
  useLoad,
} from "../common";
import { type LiveMessage, liveDownload, named, useNow } from "../live";
import { Link, navigate, redirect } from "../router";
import { SearchLink } from "../search";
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
  TagListOutput,
  Title,
  TitleGetOutput,
  TitleRemoveOutput,
  WouldTake,
} from "../types";
import {
  JOB_STATE_LABEL,
  UNCHECKED_LABEL,
  UNMATCHABLE_SHORT,
  WANT_STATE_LABEL,
  dateLabel,
  episodeCode,
  episodesLabel,
  fileLabel,
  helpLabel,
  isShow,
  partNumbers,
  percent,
  progressWords,
  qualityLabel,
  seasonLabel,
  sizeLabel,
  timeLabel,
  wantState,
} from "../words";
import { AttemptPick, picksChanged } from "./OnDisk";
import { ProfileChooser } from "./WantPage";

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

/** A film or show in the library: its files, Tags, Profile and where it lives. */
export function TitlePage({ titleId }: { titleId: string }) {
  const loaded = useLoad(
    `title_get:${titleId}`,
    () => call<TitleGetOutput>("title_get", { title_id: titleId }),
    touchesTitle,
  );
  // Wanted with nothing on disk, it is only a Want (#340): its page is the Want's.
  // Relies on title_get returning live files only (as IN_LIBRARY counts them), or
  // this and WantPage would redirect to each other.
  const wantOnly =
    loaded.status === "ready" && loaded.value.media_files.length === 0 && !loaded.value.title.removed
      ? loaded.value.want?.id
      : undefined;
  useEffect(() => {
    if (wantOnly) redirect(`/wants/${wantOnly}`);
  }, [wantOnly]);
  if (loaded.status === "loading" || wantOnly) return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { title, seasons, media_files: files, want, downloads, would_take: wouldTake } = loaded.value;
  const show = isShow(title.kind);
  const filesByPart = new Map<string, MediaFile[]>();
  for (const file of files) {
    filesByPart.set(file.part_id, [...(filesByPart.get(file.part_id) ?? []), file]);
  }
  const downloadByPart = new Map<string, DownloadProgress>();
  for (const download of downloads) {
    for (const id of download.part_ids) downloadByPart.set(id, download);
  }
  const partById = new Map(seasons.flatMap((group) => group.parts.map((part) => [part.id, part] as const)));
  const parts = seasons.flatMap((group) => group.parts);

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
        <Poster name={title.name} url={title.poster} />
        <div>
          <h1>{title.name}</h1>
          <p className="card-meta">
            {title.year ?? "Year unknown"} · <KindTag kind={title.kind} />
            {title.ids.tmdb_id != null && (
              <>
                {" · "}
                <a
                  href={`https://www.themoviedb.org/${show ? "tv" : "movie"}/${title.ids.tmdb_id}`}
                  target="_blank"
                  rel="noreferrer"
                >
                  TMDB
                </a>
              </>
            )}
            {title.ids.imdb_id && (
              <>
                {" · "}
                <a href={`https://www.imdb.com/title/${title.ids.imdb_id}/`} target="_blank" rel="noreferrer">
                  IMDb
                </a>
              </>
            )}
          </p>
          {want ? (
            <p className="want-line">
              <StatePill state={wantState(want)} label={WANT_STATE_LABEL[wantState(want)]} />
              <span>
                {want.matched && `${progressWords(want.progress, title.kind)} · `}
                <Link to={`/wants/${want.id}`}>Want</Link>
              </span>
            </p>
          ) : (
            <Unmatched title={title} />
          )}
          <TagEditor title={title} />
        </div>
      </header>

      {!want && <Identify title={title} />}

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
            {seasons.map((group) => (
              <Season
                key={group.season ?? "none"}
                group={group}
                filesByPart={filesByPart}
                downloadByPart={downloadByPart}
              />
            ))}
          </>
        )
      ) : (
        <Film parts={parts} files={files} downloads={downloads} />
      )}

      <WouldTakePanel chosen={wouldTake} parts={parts} show={show} />

      <Unchecked files={files} />

      <Placement title={title} />

      <section className="panel">
        <h2>Profile</h2>
        {title.profile_id == null && !title.never_upgrade && (
          <p className="muted">
            No Profile: it was found on disk, so it is not upgraded until it has one. Choose one here, or give the
            Library a Profile for what it finds on disk (<code>adopted_profile</code> in Config) and the next scan
            gives it that one.
          </p>
        )}
        <ProfileChooser
          current={title.never_upgrade ? null : (title.profile_id ?? "")}
          note="Changing it may start upgrades: a release at a higher level, or on target where the file is not, replaces the file once it is in place."
          onChoose={(profile_id) => call<Title>("title_set", { title_id: title.id, profile_id })}
          onNever={() => call<Title>("title_set", { title_id: title.id, never_upgrade: true })}
        />
        {show && <Follow title={title} />}
      </section>

      <Remove title={title} />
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
  // Shown at once, until the server's answer agrees.
  const [adding, setAdding] = useState<string[]>([]);
  const [removing, setRemoving] = useState<string[]>([]);
  useEffect(() => {
    setAdding((before) => before.filter((tag) => !title.tags.includes(tag)));
    setRemoving((before) => before.filter((tag) => title.tags.includes(tag)));
  }, [title.tags.join(",")]);
  useEffect(() => {
    if (!action.error) return;
    setAdding([]);
    setRemoving([]);
  }, [action.error]);
  const set = (operation: "tag_add" | "tag_remove", tag: string) => {
    if (operation === "tag_add") setAdding((before) => [...before, tag]);
    else setRemoving((before) => [...before, tag]);
    action.run(() => call<Title>(operation, { title_id: title.id, tag }));
  };
  const add = (event: FormEvent) => {
    event.preventDefault();
    const tag = typed.trim();
    if (!tag) return;
    setTyped("");
    set("tag_add", tag);
  };
  const tags = [...title.tags, ...adding.filter((tag) => !title.tags.includes(tag))];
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
  // and the Placement script would lose it.
  const known = origins.status === "ready";
  const fixed = KIND_TAGS[title.kind].filter((tag) => !known || derived.has(tag));
  const remove = (tag: string) => set("tag_remove", tag);
  const pending = [...adding, ...removing];
  // Until the origins load, every Tag shows as the Classifier's.
  const added = known ? tags.filter((tag) => !derived.has(tag)) : [];
  const classified = known ? tags.filter((tag) => derived.has(tag)) : tags;
  return (
    <div className="tag-editor">
      {(classified.length > 0 || added.length === 0) && (
        <Tags tags={classified} onRemove={remove} fixed={fixed} pending={pending} />
      )}
      {added.length > 0 && (
        <div className="tags-added">
          <span className="muted">Added:</span>
          <Tags tags={added} onRemove={remove} pending={pending} />
        </div>
      )}
      <form className="toolbar" onSubmit={add}>
        <input placeholder="Add a tag" value={typed} onChange={(event) => setTyped(event.target.value)} />
        <button type="submit" disabled={!typed.trim()}>
          Add
        </button>
      </form>
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

/** The Root its files are in, or would go to and why. */
function Placement({ title }: { title: Title }) {
  const loaded = useLoad(
    `placement_explain:${title.id}:${title.tags.join(",")}`,
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  return (
    <section className="panel">
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && (
        <dl className="fields">
          <dt>Root</dt>
          <dd>
            {loaded.value.choice.root_id} <code>{loaded.value.choice.path}</code>
            {!loaded.value.choice.already_there && (
              <span className="muted"> · not there yet: {loaded.value.choice.reason}</span>
            )}
          </dd>
        </dl>
      )}
    </section>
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
  const files = (n: number) => (n === 1 ? "1 file" : `${n} files`);
  return (
    <section className="panel remove">
      {plan ? (
        <p className="confirm" role="alert">
          Remove {title.name}
          {title.year != null && ` (${title.year})`}?{" "}
          {plan.files === 0
            ? "No files on disk."
            : plan.deletes_files
              ? `Deletes ${files(plan.files)} from disk.`
              : `${files(plan.files)} ${plan.files === 1 ? "stays" : "stay"} on disk.`}{" "}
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
        <button type="button" disabled={busy} onClick={() => run(true)}>
          Remove…
        </button>
      )}
      {error && <ErrorBox error={error} />}
    </section>
  );
}

function Film(props: { parts: Part[]; files: MediaFile[]; downloads: DownloadProgress[] }) {
  const { parts, files, downloads } = props;
  const part = parts[0];
  const download = part && downloads.find((d) => d.part_ids.includes(part.id));
  return (
    <section className="panel">
      <h2>File</h2>
      {part && (
        <p>
          <PartPill part={part} download={download} />
          <ReleaseDate part={part} />
        </p>
      )}
      {download && <DownloadBar download={download} />}
      {files.length === 0 ? <p className="muted">No file</p> : <Files files={files} />}
      {files.length > 0 && <ExtraVideos files={files} />}
    </section>
  );
}

/** Shadow mode: what Bowerbird would have grabbed for this Title, upgrades of its files too. */
function WouldTakePanel({ chosen, parts, show }: { chosen: WouldTake[]; parts: Part[]; show: boolean }) {
  if (chosen.length === 0) return null;
  return (
    <section className="panel">
      <div className="panel-head">
        <h2>Would take</h2>
        <span className="pill pill-wait">{JOB_STATE_LABEL.shadowed}</span>
      </div>
      <ul className="refusals">
        {chosen.map((one) => {
          const which = episodesLabel(partNumbers(one.part_ids.flatMap((id) => parts.find((p) => p.id === id) ?? [])));
          const perEpisode = show && one.quality.size != null ? " per episode" : "";
          return (
            <li key={one.job_id}>
              <code>{one.release_name}</code>
              <span>
                {show && which && <b>{which} · </b>}
                {qualityLabel(one.quality)}
                {perEpisode}
                {one.level && ` · ${one.level}`}
              </span>
              <span className="muted">Chosen {timeLabel(one.decided_at)}</span>
            </li>
          );
        })}
      </ul>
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

function Season(props: {
  group: PartGroup;
  filesByPart: Map<string, MediaFile[]>;
  downloadByPart: Map<string, DownloadProgress>;
}) {
  const { group, filesByPart, downloadByPart } = props;
  const count = (state: PartState) => group.parts.filter((part) => part.state === state).length;
  const [unreleased, help] = [count("unreleased"), count("needs_help")];
  const wanted = group.parts.filter((part) => part.state !== "skipped").length - unreleased;
  return (
    <section className="panel">
      <div className="panel-head">
        <h2>{seasonLabel(group.season)}</h2>
        <span className="count">
          {[
            wanted > 0 && `${count("available")} of ${wanted} in library`,
            unreleased > 0 && `${unreleased} not out yet`,
            wanted === 0 && unreleased === 0 && "None wanted",
            help > 0 && helpLabel(help),
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
      </div>
      <table className="episodes">
        <tbody>
          {group.parts.map((part) => {
            const download = part.state === "downloading" ? downloadByPart.get(part.id) : undefined;
            const files = filesByPart.get(part.id) ?? [];
            return (
              <tr key={part.id} className={part.state === "skipped" ? "off" : undefined}>
                <td className="code">{episodeCode(part.season, part.number)}</td>
                <td className="name">{part.name}</td>
                <td className="state">
                  <PartPill part={part} download={download} />
                </td>
                <td className="when muted">
                  {download ? <InClient download={download} /> : <ReleaseDate part={part} />}
                </td>
                <td className="files-cell">
                  {files.map((file) => (
                    <span key={file.id} className="file" title={file.path}>
                      {fileLabel(file)}
                      {file.unchecked && " · unchecked"}
                    </span>
                  ))}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </section>
  );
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
  return (
    <span className="muted">
      {" "}
      {part.state === "unreleased" ? "Out" : "Out since"} {dateLabel(date)}
    </span>
  );
}

function Files({ files }: { files: MediaFile[] }) {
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
