import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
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
  announceChange,
  toOperationError,
  useChanged,
  useLoad,
} from "../common";
import { Link, navigate } from "../router";
import type {
  DownloadProgress,
  LibraryUnmatchedOutput,
  MediaFile,
  Part,
  PartGroup,
  PartState,
  PlacementExplainOutput,
  Title,
  TitleGetOutput,
  TitleRemoveOutput,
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
  placementWords,
  progressWords,
  seasonLabel,
  wantState,
} from "../words";
import { ProfileChooser } from "./WantPage";

/** A film or show in the library: its files, Tags, Profile and where it lives. */
export function TitlePage({ titleId }: { titleId: string }) {
  const changed = useChanged();
  const loaded = useLoad(
    () => call<TitleGetOutput>("title_get", { title_id: titleId }),
    [titleId, changed],
    (value) =>
      value.downloads.length > 0 ||
      value.seasons.some((group) => group.parts.some((part) => RUNNING.includes(part.state))),
  );
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { title, seasons, media_files: files, want, downloads } = loaded.value;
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

  if (title.removed) {
    return (
      <Empty title={`${title.name} is not in the library`}>
        It was removed. <Link to="/add">Add it</Link> again to bring it back.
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
                <Link to={`/wants/${want.id}`}>What is wanted</Link>
              </span>
            </p>
          ) : (
            <p className="muted">Nothing is missing or on its way.</p>
          )}
          <TagEditor title={title} />
        </div>
      </header>

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes known yet">
            The show's episodes appear once it is matched to the metadata source.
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

      <Placement title={title} />

      <section className="panel">
        <h2>Quality</h2>
        {title.profile_id == null && (
          <p className="muted">
            No Profile: it came from disk, so Bowerbird never upgrades it. Choosing one may start upgrades.
          </p>
        )}
        <ProfileChooser
          current={title.profile_id}
          note="Changing it may start upgrades: a release in a better Tier replaces the file once it is in place."
          onChoose={(profile_id) => call<Title>("title_set", { title_id: title.id, profile_id }).then(announceChange)}
        />
        {show && <Follow title={title} />}
      </section>

      <Remove title={title} />
    </article>
  );
}

function TagEditor({ title }: { title: Title }) {
  const [typed, setTyped] = useState("");
  const [error, setError] = useState<OperationError>();
  const set = (operation: "tag_add" | "tag_remove", tag: string) => {
    setError(undefined);
    call<Title>(operation, { title_id: title.id, tag })
      .then(() => {
        setTyped("");
        announceChange();
      })
      .catch((e: unknown) => setError(toOperationError(e)));
  };
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (typed.trim()) set("tag_add", typed.trim());
  };
  return (
    <div className="tag-editor">
      <Tags tags={title.tags} onRemove={(tag) => set("tag_remove", tag)} />
      <form className="toolbar" onSubmit={add}>
        <input placeholder="Add a tag" value={typed} onChange={(event) => setTyped(event.target.value)} />
        <button type="submit" disabled={!typed.trim()}>
          Add
        </button>
      </form>
      {error && <ErrorBox error={error} />}
    </div>
  );
}

/** Which Root its files are in or would go to, and why. */
function Placement({ title }: { title: Title }) {
  const loaded = useLoad(
    () => call<PlacementExplainOutput>("placement_explain", { title_id: title.id }),
    [title.id, title.tags.join(",")],
  );
  return (
    <section className="panel">
      <h2>Where it is on disk</h2>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && <p>{placementWords(loaded.value.choice)}</p>}
    </section>
  );
}

function Follow({ title }: { title: Title }) {
  const [error, setError] = useState<OperationError>();
  const toggle = (follow: boolean) => {
    setError(undefined);
    call<Title>("title_set", { title_id: title.id, follow })
      .then(announceChange)
      .catch((e: unknown) => setError(toOperationError(e)));
  };
  return (
    <>
      <label className="check">
        <input type="checkbox" checked={title.follow} onChange={(event) => toggle(event.target.checked)} />
        <span>Get new episodes when they are announced</span>
      </label>
      {error && <ErrorBox error={error} />}
    </>
  );
}

/** Says what removing does to the files, from `title_remove`'s plan, before it happens. */
function Remove({ title }: { title: Title }) {
  const [plan, setPlan] = useState<TitleRemoveOutput>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const run = (planOnly: boolean) => {
    setBusy(true);
    setError(undefined);
    call<TitleRemoveOutput>("title_remove", { title_id: title.id, plan: planOnly })
      .then((done) => {
        if (planOnly) return setPlan(done);
        announceChange();
        navigate("/");
      })
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  const files = (n: number) => (n === 1 ? "Its file" : `Its ${n} files`);
  return (
    <section className="panel remove">
      <h2>Remove from the library</h2>
      {plan ? (
        <p className="confirm" role="alert">
          Remove {title.name}
          {title.year != null && ` (${title.year})`}? It is hidden, nothing more is fetched for it, and a scan leaves
          it alone.{" "}
          {plan.files === 0
            ? "It has no files on disk."
            : plan.deletes_files
              ? `${files(plan.files)} will be deleted from disk.`
              : `${files(plan.files)} ${plan.files === 1 ? "stays" : "stay"} on disk; Bowerbird deletes nothing.`}{" "}
          <button type="button" className="danger" disabled={busy} onClick={() => run(false)}>
            {plan.deletes_files && plan.files > 0 ? "Remove and delete files" : "Remove"}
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
    return (loaded.value.roots[file.root_id] ?? []).filter(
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
            {fileLabel(file)} · in {file.root_id}
          </span>
        </li>
      ))}
    </ul>
  );
}
