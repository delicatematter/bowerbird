import { call } from "../api";
import { Empty, ErrorBox, KindTag, Loading, Poster, StatePill, useLoad } from "../common";
import type { MediaFile, Part, PartGroup, TitleGetOutput, Want } from "../types";
import {
  PART_STATE_LABEL,
  WANT_STATE_LABEL,
  dateLabel,
  episodeCode,
  fileLabel,
  isShow,
  scopeLabel,
  seasonLabel,
} from "../words";

export function TitlePage({ titleId }: { titleId: number }) {
  const loaded = useLoad(() => call<TitleGetOutput>("title_get", { title_id: titleId }), [titleId]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { title, seasons, media_files: files, wants } = loaded.value;
  const show = isShow(title.kind);
  const filesByPart = new Map<number, MediaFile[]>();
  for (const file of files) {
    filesByPart.set(file.part_id, [...(filesByPart.get(file.part_id) ?? []), file]);
  }

  return (
    <article>
      <header className="title-head">
        <Poster name={title.name} />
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
          <Wants wants={wants} />
        </div>
      </header>

      {show ? (
        seasons.length === 0 ? (
          <Empty title="No episodes known yet">
            The show's episodes appear once its Want is matched to the metadata source.
          </Empty>
        ) : (
          seasons.map((group) => (
            <Season key={group.season ?? "none"} group={group} filesByPart={filesByPart} />
          ))
        )
      ) : (
        <Film parts={seasons.flatMap((group) => group.parts)} files={files} />
      )}
    </article>
  );
}

function Wants({ wants }: { wants: Want[] }) {
  if (wants.length === 0) {
    return <p className="muted">Not wanted: in the library from a scan, nothing is being fetched for it.</p>;
  }
  return (
    <ul className="wants-inline">
      {wants.map((want) => (
        <li key={want.id}>
          <StatePill state={want.state} label={WANT_STATE_LABEL[want.state]} />
          <span>
            {scopeLabel(want.scope, want.title.kind)} · Profile <b>{want.profile_id}</b> · Library{" "}
            <b>{want.library_id}</b> · added {dateLabel(want.added_at)}
          </span>
        </li>
      ))}
    </ul>
  );
}

function Film({ parts, files }: { parts: Part[]; files: MediaFile[] }) {
  const part = parts[0];
  return (
    <section className="panel">
      <h2>File</h2>
      {part && (
        <p>
          <StatePill state={part.state} label={PART_STATE_LABEL[part.state]} />
          <ReleaseDate part={part} />
        </p>
      )}
      {files.length === 0 ? <p className="muted">No file in the library.</p> : <Files files={files} />}
    </section>
  );
}

function Season({ group, filesByPart }: { group: PartGroup; filesByPart: Map<number, MediaFile[]> }) {
  const available = group.parts.filter((part) => part.state === "available").length;
  const wanted = group.parts.filter((part) => part.state !== "skipped").length;
  return (
    <section className="panel">
      <div className="panel-head">
        <h2>{seasonLabel(group.season)}</h2>
        <span className="count">
          {available} of {wanted} in library
        </span>
      </div>
      <table className="episodes">
        <tbody>
          {group.parts.map((part) => (
            <tr key={part.id} className={part.state === "skipped" ? "off" : undefined}>
              <td className="code">{episodeCode(part.season, part.number)}</td>
              <td className="state">
                <StatePill state={part.state} label={PART_STATE_LABEL[part.state]} />
              </td>
              <td className="when muted">
                <ReleaseDate part={part} />
              </td>
              <td>
                {(filesByPart.get(part.id) ?? []).map((file) => (
                  <span key={file.id} className="file" title={file.path}>
                    {fileLabel(file)}
                  </span>
                ))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

function ReleaseDate({ part }: { part: Part }) {
  const { air, digital, physical, cinema } = part.release_dates;
  const date = air ?? digital ?? physical ?? cinema;
  if (!date || part.state === "available") return null;
  return <span className="muted"> {part.state === "unreleased" ? "Out" : "Out since"} {date}</span>;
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
