import { useEffect, useState } from "react";
import { call, type OperationError } from "../api";
import { WantActions } from "../actions";
import {
  DownloadBar,
  Empty,
  ErrorBox,
  KindTag,
  Loading,
  PartPill,
  Poster,
  StatePill,
  announceChange,
  toOperationError,
  useLoad,
} from "../common";
import { ScopePicker, ScopePreview, type Episode } from "../scope";
import type {
  DownloadProgress,
  LibraryUnmatchedOutput,
  MediaFile,
  Part,
  PartGroup,
  PartState,
  RefusalClearOutput,
  RefusalListOutput,
  Scope,
  TitleGetOutput,
  Want,
  WantRescopeOutput,
  WantSearchOutput,
} from "../types";
import {
  UNMATCHABLE_LABEL,
  WANT_STATE_LABEL,
  dateLabel,
  episodeCode,
  episodesLabel,
  fileLabel,
  helpLabel,
  isShow,
  partNumbers,
  percent,
  scopeLabel,
  seasonLabel,
  timeLabel,
} from "../words";

export function TitlePage({ titleId }: { titleId: string }) {
  // Bumped after a Want changes, to read the Title again.
  const [version, setVersion] = useState(0);
  // What the last search or clear did; the Part's new state alone is easy to miss.
  const [notice, setNotice] = useState<string>();
  const loaded = useLoad(
    () => call<TitleGetOutput>("title_get", { title_id: titleId }),
    [titleId, version],
    (value) =>
      value.downloads.length > 0 ||
      value.seasons.some((group) => group.parts.some((part) => RUNNING.includes(part.state))),
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { title, seasons, media_files: files, wants, downloads } = loaded.value;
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
  // A Download for several episodes gets one bar above the seasons; its episodes point to it.
  const shared = downloads.filter((download) => download.part_ids.length > 1);
  const parts = seasons.flatMap((group) => group.parts);
  // At most one Want per Title is not cancelled.
  const want = wants.find((w) => w.state !== "cancelled");
  const changed = (said?: string) => {
    if (said !== undefined) setNotice(said);
    setVersion((v) => v + 1);
    announceChange();
  };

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
          <Wants wants={wants} seasons={seasons} onChanged={changed} />
          {notice && <p className="notice">{notice}</p>}
        </div>
      </header>

      <NeedsHelp
        titleId={titleId}
        parts={parts.filter((part) => part.state === "needs_help")}
        want={want}
        onChanged={changed}
      />

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes known yet">
            The show's episodes appear once its Want is matched to the metadata source.
          </Empty>
        ) : (
          <>
            {shared.length > 0 && (
              <section className="panel">
                <h2>In the download client</h2>
                <ul className="shared">
                  {shared.map((download) => (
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
    </article>
  );
}

function Wants(props: { wants: Want[]; seasons: PartGroup[]; onChanged: (notice?: string) => void }) {
  const { wants, seasons, onChanged } = props;
  const [editing, setEditing] = useState<string>();
  if (wants.length === 0) {
    return <p className="muted">Not wanted: in the library from a scan, nothing is being fetched for it.</p>;
  }
  const episodes: Episode[] = seasons.flatMap((group) =>
    group.parts.flatMap((part) =>
      part.season != null && part.number != null ? [{ season: part.season, number: part.number }] : [],
    ),
  );
  return (
    <ul className="wants-inline">
      {wants.map((want) => (
        <li key={want.id}>
          <div className="want-line">
            <StatePill state={want.state} label={WANT_STATE_LABEL[want.state]} />
            <span>
              {scopeLabel(want.scope, want.title.kind)} · Profile <b>{want.profile_id}</b> · Library{" "}
              <b>{want.library_id}</b> · added {dateLabel(want.added_at)}
            </span>
            {isShow(want.title.kind) && want.state !== "cancelled" && episodes.length > 0 && editing !== want.id && (
              <button type="button" onClick={() => setEditing(want.id)}>
                Change episodes
              </button>
            )}
            {(want.state === "active" || want.state === "stuck") &&
              seasons.some((group) => group.parts.some((p) => p.state === "missing")) && (
                <SearchNow want={want} onChanged={onChanged} />
              )}
            <WantActions want={want} onChanged={() => onChanged()} />
          </div>
          {editing === want.id && (
            <ScopeEditor
              want={want}
              episodes={episodes}
              onDone={(changed) => {
                setEditing(undefined);
                if (changed) onChanged();
              }}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

/** The Scope picker on an existing Want, previewed by `want_rescope`'s plan before saving. */
function ScopeEditor(props: { want: Want; episodes: Episode[]; onDone: (changed: boolean) => void }) {
  const { want, episodes, onDone } = props;
  const [scope, setScope] = useState<Scope>(want.scope);
  const [plan, setPlan] = useState<WantRescopeOutput>();
  const [error, setError] = useState<OperationError>();
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let current = true;
    setPlan(undefined);
    const timer = setTimeout(() => {
      call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope, plan: true }).then(
        (planned) => {
          if (!current) return;
          setPlan(planned);
          setError(undefined);
        },
        (e: unknown) => current && setError(toOperationError(e)),
      );
    }, 150);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [want.id, scope]);

  const save = () => {
    setSaving(true);
    call<WantRescopeOutput>("want_rescope", { want_id: want.id, scope })
      .then(() => onDone(true))
      .catch((e: unknown) => {
        setError(toOperationError(e));
        setSaving(false);
      });
  };

  return (
    <div className="panel scope-editor">
      <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
      {plan && <ScopePreview wanted={plan.unskipped.length} skipped={plan.skipped.length} existing />}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        <button type="button" className="primary" disabled={saving || !plan} onClick={save}>
          Save
        </button>
        <button type="button" onClick={() => onDone(false)}>
          Close
        </button>
      </div>
    </div>
  );
}

/** Starts a search for every missing film or episode of the Want. */
function SearchNow({ want, onChanged }: { want: Want; onChanged: (notice: string) => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const search = () => {
    setBusy(true);
    setError(undefined);
    call<WantSearchOutput>("want_search", { want_id: want.id })
      .then(({ jobs }) => onChanged(searchedWords(jobs.length)))
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <>
      <button type="button" disabled={busy} onClick={search}>
        Search now
      </button>
      {error && <ErrorBox error={error} />}
    </>
  );
}

function searchedWords(jobs: number): string {
  return jobs === 0
    ? "Nothing to search: it is already being worked on."
    : `Searching now${jobs > 1 ? ` (${jobs} searches)` : ""}. Activity follows it.`;
}

/**
 * Why each Part that needs help does: the Releases given up on, newest first. Clearing
 * forgets them, so Decide may pick them again, and searches at once.
 */
function NeedsHelp(props: {
  titleId: string;
  parts: Part[];
  want?: Want;
  onChanged: (notice: string) => void;
}) {
  const { titleId, parts, want, onChanged } = props;
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const ids = parts.map((part) => part.id).join(",");
  const loaded = useLoad(
    () => (ids ? call<RefusalListOutput>("refusal_list", { title_id: titleId }) : Promise.resolve({ refusals: [] })),
    [titleId, ids],
  );
  if (parts.length === 0) return null;
  const refusals = loaded.status === "ready" ? loaded.value.refusals : [];
  const film = parts.length === 1 && parts[0]?.season == null;

  const clear = async () => {
    setBusy(true);
    setError(undefined);
    let cleared = 0;
    const forgot = () => `Forgot ${cleared} ${cleared === 1 ? "release" : "releases"}.`;
    try {
      for (const part of parts) {
        cleared += (await call<RefusalClearOutput>("refusal_clear", { part_id: part.id })).cleared;
      }
      if (want?.state === "paused") {
        onChanged(`${forgot()} The Want is paused; it searches again once resumed.`);
      } else if (want) {
        const { jobs } = await call<WantSearchOutput>("want_search", { want_id: want.id });
        onChanged(`${forgot()} ${searchedWords(jobs.length)}`);
      } else {
        onChanged(forgot());
      }
      setConfirming(false);
    } catch (e: unknown) {
      const failed = toOperationError(e);
      setError(failed);
      // Some Parts are already cleared: reread, and say so in the notice, since this panel
      // and its error go away once no Part needs help.
      if (cleared > 0) onChanged(`${forgot()} Then it failed: ${failed.message}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel needs-help">
      <h2>{film ? "Why it needs help" : `${parts.length} ${parts.length === 1 ? "episode needs" : "episodes need"} help`}</h2>
      <p className="muted">Bowerbird gave up on each release below and stopped searching.</p>
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {parts.map((part) => {
        const mine = refusals.filter((refusal) => refusal.part_id === part.id);
        return (
          <div key={part.id}>
            {!film && (
              <h3>
                {episodeCode(part.season, part.number)} {part.name}
              </h3>
            )}
            {loaded.status === "ready" && mine.length === 0 ? (
              <p className="muted">No release was given up on; a later step failed. Activity has the details.</p>
            ) : (
              <ul className="refusals">
                {mine.map((refusal) => (
                  <li key={refusal.id}>
                    <code>{refusal.release_name}</code>
                    <span>{refusal.reason}</span>
                    <span className="muted">{timeLabel(refusal.refused_at)}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        );
      })}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        {confirming ? (
          <span className="confirm" role="alert">
            Forget these releases and search again? Any of them may be chosen again.{" "}
            <button type="button" className="primary" disabled={busy} onClick={() => void clear()}>
              Clear and search again
            </button>{" "}
            <button type="button" disabled={busy} onClick={() => setConfirming(false)}>
              Keep them
            </button>
          </span>
        ) : (
          <button type="button" className="primary" onClick={() => setConfirming(true)}>
            Clear and search again…
          </button>
        )}
      </div>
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
      {files.length === 0 ? <p className="muted">No file in the library.</p> : <Files files={files} />}
      {files.length > 0 && <ExtraVideos files={files} />}
    </section>
  );
}

/** Other videos the last scan found beside the film's file and left alone. */
function ExtraVideos({ files }: { files: MediaFile[] }) {
  const loaded = useLoad(() => call<LibraryUnmatchedOutput>("library_unmatched"), []);
  if (loaded.status !== "ready") return null;
  const skipped = files.flatMap((file) => {
    const slash = file.path.lastIndexOf("/");
    if (slash < 0) return [];
    const folder = file.path.slice(0, slash + 1);
    return (loaded.value.libraries[file.library_id] ?? []).filter(
      (unmatched) => unmatched.reason === "extra_video" && unmatched.path.startsWith(folder),
    );
  });
  if (skipped.length === 0) return null;
  return (
    <>
      <h3>Also in the folder, not used</h3>
      <ul className="files">
        {skipped.map((unmatched) => (
          <li key={unmatched.path}>
            <code>{unmatched.path}</code>
            <span className="muted">{UNMATCHABLE_LABEL[unmatched.reason]}</span>
          </li>
        ))}
      </ul>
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
  // Counts episodes not out yet, as #176 asked ("4 of 8 in library, 4 not out yet"). The
  // Library card's parts_wanted leaves them out, so the two "of" numbers differ.
  const wanted = group.parts.filter((part) => part.state !== "skipped").length;
  const [unreleased, help] = [count("unreleased"), count("needs_help")];
  return (
    <section className="panel">
      <div className="panel-head">
        <h2>{seasonLabel(group.season)}</h2>
        <span className="count">
          {count("available")} of {wanted} in library
          {unreleased > 0 && `, ${unreleased} not out yet`}
          {help > 0 && `, ${helpLabel(help)}`}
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
                  {download && download.part_ids.length === 1 ? (
                    <DownloadBar download={download} compact />
                  ) : download ? (
                    <span>
                      {download.state === "queued" ? "Queued with other episodes" : `With other episodes, ${percent(download.progress)}`}
                    </span>
                  ) : (
                    <ReleaseDate part={part} />
                  )}
                </td>
                <td className="files-cell">
                  {files.map((file) => (
                    <span key={file.id} className="file" title={file.path}>
                      {fileLabel(file)}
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

const RUNNING: PartState[] = ["searching", "downloading", "processing"];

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
    <ul className="files">
      {files.map((file) => (
        <li key={file.id}>
          <code>{file.path}</code>
          <span className="muted">
            {fileLabel(file)} · Library {file.library_id}
          </span>
        </li>
      ))}
    </ul>
  );
}
