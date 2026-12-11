import { useEffect, useState } from "react";
import { call, type OperationError } from "../api";
import { WantActions } from "../actions";
import { Empty, ErrorBox, KindTag, Loading, Poster, StatePill, toOperationError, useLoad } from "../common";
import { ScopePicker, ScopePreview, type Episode } from "../scope";
import type {
  LibraryUnmatchedOutput,
  MediaFile,
  Part,
  PartGroup,
  Scope,
  TitleGetOutput,
  Want,
  WantRescopeOutput,
} from "../types";
import {
  PART_STATE_LABEL,
  UNMATCHABLE_LABEL,
  WANT_STATE_LABEL,
  dateLabel,
  episodeCode,
  fileLabel,
  isShow,
  scopeLabel,
  seasonLabel,
} from "../words";

export function TitlePage({ titleId }: { titleId: number }) {
  // Bumped after a Want changes, to read the Title again.
  const [version, setVersion] = useState(0);
  const loaded = useLoad(() => call<TitleGetOutput>("title_get", { title_id: titleId }), [titleId, version]);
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
          <Wants wants={wants} seasons={seasons} onChanged={() => setVersion((v) => v + 1)} />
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

function Wants(props: { wants: Want[]; seasons: PartGroup[]; onChanged: () => void }) {
  const { wants, seasons, onChanged } = props;
  const [editing, setEditing] = useState<number>();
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
            <WantActions want={want} onChanged={onChanged} />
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
